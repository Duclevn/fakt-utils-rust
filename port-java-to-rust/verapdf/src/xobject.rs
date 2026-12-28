//! What a content stream refers to: images, forms, JPEG 2000 data and extended graphics states.

use crate::color::{self, Group, Kind as SpaceKind, Space, SpaceRef, plain_space_node, space, space_link};
use crate::content::{Content, Parents, State};
use crate::cos::{Kind, Obj};
use crate::ctx::{Ctx, object_id};
use crate::engine::{Node, NodeRef, Nodes, one};
use crate::expr::Val;
use crate::model::{Plain, name_node};
use crate::resources::{Handler, Resources, XObject};
use crate::tokens::image_key;
use std::cell::OnceCell;
use std::rc::Rc;

pub enum External {
    Image(Rc<Image>),
    Form(Rc<Form>),
    PostScript(NodeRef),
}

impl External {
    /// `GFPDXObject.getTypedPDXObject`.
    pub fn new(x: &XObject, handler: &Rc<Handler>, state: &State, cx: &Rc<Ctx>) -> External {
        match x.object.name_key("Subtype").as_deref() {
            Some("Image") => {
                let (handler, fill) = (handler.clone(), state.fill.clone());
                let image = Image { kind: "PDXImage", object: x.object.clone(), from: x.from.clone(), handler, fill, jpx: OnceCell::new() };
                External::Image(Rc::new(image))
            }
            Some("Form") => External::Form(Form::new(&x.object, handler, Some(state.clone()), cx)),
            _ => {
                let props = vec![("Subtype", x.object.name_key("Subtype").into()), ("containsOPI", x.object.known("OPI").into())];
                let id = object_id(&x.object, "PDXObject");
                External::PostScript(Rc::new(Plain { kind: "PDXObject", id, props, links: Vec::new() }))
            }
        }
    }

    pub fn node(&self) -> NodeRef {
        match self {
            External::Image(i) => i.clone(),
            External::Form(f) => f.clone(),
            External::PostScript(p) => p.clone(),
        }
    }

    pub fn is_transparent(&self, cx: &Rc<Ctx>) -> bool {
        match self {
            External::Image(i) => i.object.key("SMask").is_stream() || i.object.integer_key("SMaskInData").is_some_and(|n| n as i32 > 0),
            External::Form(f) => f.is_transparent(cx),
            External::PostScript(_) => false,
        }
    }
}

/// `GFPDXImage`, and the masks of one.
pub struct Image {
    kind: &'static str,
    object: Obj,
    from: Option<Rc<Resources>>,
    handler: Rc<Handler>,
    /// The colour space an image mask is filled with.
    fill: Option<SpaceRef>,
    jpx: OnceCell<Option<Jpeg2000>>,
}

impl Image {
    fn other(&self, kind: &'static str, object: Obj, fill: Option<SpaceRef>) -> NodeRef {
        Rc::new(Image { kind, object, from: self.from.clone(), handler: self.handler.clone(), fill, jpx: OnceCell::new() })
    }

    fn jpx(&self, cx: &Rc<Ctx>) -> Option<&Jpeg2000> {
        let read = || {
            let filters = self.object.key("Filter");
            let is_jpx = match filters.kind() {
                Kind::Name => filters.name().as_deref() == Some("JPXDecode"),
                Kind::Array => {
                    let names: Vec<_> = filters.array()?.iter().map(Obj::name).collect();
                    names.iter().all(Option::is_some) && names.iter().any(|n| n.as_deref() == Some("JPXDecode"))
                }
                _ => false,
            };
            is_jpx.then(|| Jpeg2000::read(self.object.stream().as_ref().map_or(&[], |s| s.raw()), cx))
        };
        self.jpx.get_or_init(read).as_ref()
    }

    fn space(&self, cx: &Rc<Ctx>) -> Nodes {
        if self.object.key("ImageMask").boolean() == Some(true) {
            return match &self.fill {
                Some(fill) => space_link(Some(fill), cx),
                None => Vec::new(),
            };
        }
        let raw = self.object.key("ColorSpace");
        let name = raw.name().or_else(|| if raw.len() == 1 { raw.at(0).name() } else { None });
        let found = match name {
            Some(name) => self.handler.space(&name, true, cx),
            None => {
                let own = match raw.array() {
                    Some(_) => space(&raw, self.from.as_ref(), false, cx),
                    None => self.jpx(cx).and_then(|j| j.space.clone()),
                };
                own.map(|own| {
                    let instead = if self.handler.uses_default(own.name()) { self.handler.space(own.name(), false, cx) } else { None };
                    instead.unwrap_or(own)
                })
            }
        };
        found.map(|s| space_link(Some(&s), cx)).unwrap_or_default()
    }
}

impl Node for Image {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, self.kind)
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "Subtype" => o.name_key("Subtype").into(),
            "containsOPI" => o.known("OPI").into(),
            "containsAlternates" => o.known("Alternates").into(),
            "Interpolate" => o.key("Interpolate").boolean().unwrap_or(false).into(),
            "BitsPerComponent" => o.integer_key("BitsPerComponent").into(),
            "isMask" => (self.kind == "PDMaskImage").into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.object;
        let stream = |key: &str| Some(o.key(key)).filter(Obj::is_stream);
        match (name, self.kind) {
            ("Intent", "PDXImage" | "PDSMaskImage") => name_node("CosRenderingIntent", &o.key("Intent")),
            ("imageCS", "PDXImage") => self.space(cx),
            ("jpxStream", _) => {
                self.jpx(cx).map(|j| j.node(!matches!(o.key("ColorSpace").kind(), Kind::Null) && !o.key("ColorSpace").is_empty())).into_iter().collect()
            }
            ("SMask", "PDXImage" | "PDMaskImage") => stream("SMask").map(|s| self.other("PDSMaskImage", s, None)).into_iter().collect(),
            ("Mask", "PDXImage") => stream("Mask").map(|s| self.other("PDMaskImage", s, None)).into_iter().collect(),
            ("Alternates", "PDXImage" | "PDMaskImage") => {
                let Some(alternates) = o.key("Alternates").array() else { return Vec::new() };
                let mut out = Vec::new();
                for a in alternates.iter().filter(|a| a.is_dict()) {
                    let image = a.key("Image");
                    if !image.is_stream() {
                        cx.fail("NullPointerException");
                        return Vec::new();
                    }
                    out.push(self.other("PDXImage", image, self.fill.clone()));
                }
                out
            }
            _ => Vec::new(),
        }
    }
}

/// `GFPDInlineImage`.
pub struct InlineImage {
    object: Obj,
    handler: Rc<Handler>,
    fill: Option<SpaceRef>,
}

impl InlineImage {
    pub fn new(object: Obj, handler: Rc<Handler>, fill: Option<SpaceRef>) -> InlineImage {
        InlineImage { object, handler, fill }
    }

    fn space(&self, cx: &Rc<Ctx>) -> Nodes {
        let node = |s: Option<&SpaceRef>| plain_space_node(s, cx).into_iter().collect::<Nodes>();
        if image_key(&self.object, "IM", "ImageMask").boolean() == Some(true) {
            return match &self.fill {
                Some(fill) => space_link(Some(fill), cx),
                None => Vec::new(),
            };
        }
        let mut cs = image_key(&self.object, "CS", "ColorSpace");
        let (own, page) = (self.handler.own.as_ref(), self.handler.page.as_ref());
        if let Some(name) = cs.name() {
            let name = match name.as_str() {
                "G" => "DeviceGray",
                "RGB" => "DeviceRGB",
                "CMYK" => "DeviceCMYK",
                "I" => "Indexed",
                n => n,
            };
            if let Some(r) = own.or(page)
                && let Some(d) = color::default_name(r, name)
                && let Some(s) = r.space(d, false, cx)
            {
                return node(Some(&s));
            }
            cs = Obj::name_of(name);
        }
        let found = own.and_then(|r| space(&cs, Some(r), false, cx)).or_else(|| space(&cs, page, false, cx));
        node(found.as_ref())
    }
}

impl Node for InlineImage {
    fn kind(&self) -> &'static str {
        "PDInlineImage"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDInlineImage")
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "Subtype" => Val::Null,
            "containsOPI" => o.known("OPI").into(),
            "containsAlternates" => o.known("Alternates").into(),
            "Interpolate" => image_key(o, "I", "Interpolate").boolean().unwrap_or(false).into(),
            "BitsPerComponent" => image_key(o, "BPC", "BitsPerComponent").integer().into(),
            "isMask" => false.into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        match name {
            "Intent" => name_node("CosRenderingIntent", &self.object.key("Intent")),
            "imageCS" => self.space(cx),
            "F" => {
                let filters = image_key(&self.object, "F", "Filter");
                match filters.array() {
                    Some(a) if a.iter().all(|f| f.kind() == Kind::Name) => a.iter().flat_map(|f| name_node("CosIIFilter", f)).collect(),
                    Some(_) => Vec::new(),
                    None => name_node("CosIIFilter", &filters),
                }
            }
            _ => Vec::new(),
        }
    }
}

/// `GFPDXForm`.
pub struct Form {
    object: Obj,
    handler: Rc<Handler>,
    state: Option<State>,
    blending: Option<SpaceRef>,
    content: OnceCell<Rc<Content>>,
}

impl Form {
    pub fn new(object: &Obj, handler: &Rc<Handler>, state: Option<State>, cx: &Rc<Ctx>) -> Rc<Form> {
        let handler = handler.extended(Resources::of(object));
        let mut form = Form { object: object.clone(), handler, state, blending: None, content: OnceCell::new() };
        form.blending = color::form_blending(&form, cx);
        Rc::new(form)
    }

    pub fn group(&self) -> Option<Obj> {
        Some(self.object.key("Group")).filter(Obj::is_dict)
    }

    fn content(&self, cx: &Rc<Ctx>) -> &Rc<Content> {
        let c = self.content.get_or_init(|| Content::new(self.object.clone(), self.handler.clone(), self.state.clone(), Parents::of(&self.object)));
        // Java reads the stream here, for whether it is transparent.
        c.operators(cx);
        c
    }

    pub fn is_transparent(&self, cx: &Rc<Ctx>) -> bool {
        let content = self.content(cx).is_transparent(cx);
        content || self.group().is_some_and(|g| g.name_key("S").as_deref() == Some("Transparency"))
    }
}

impl Node for Form {
    fn kind(&self) -> &'static str {
        "PDXForm"
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "Subtype" => o.name_key("Subtype").into(),
            "Subtype2" => o.name_key("Subtype2").into(),
            "containsOPI" => o.known("OPI").into(),
            "containsPS" => o.known("PS").into(),
            "containsRef" => o.known("Ref").into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        match name {
            "Group" => one(self.group().map(|object| Group { object, resources: self.handler.own.clone() })),
            "contentStream" => vec![self.content(cx).clone()],
            "transparencyColorSpace" => color::into_blending(&self.blending),
            "parentTransparencyColorSpace" => {
                let around = cx.blending.borrow().clone();
                color::out_of_blending(&self.blending, around, cx)
            }
            _ => Vec::new(),
        }
    }
}

struct Jpeg2000 {
    channels: u64,
    specs: u64,
    approximate: u64,
    method: u64,
    enumerated: Option<u64>,
    depth: i64,
    bpcc: bool,
    space: Option<SpaceRef>,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn number(&mut self, n: usize) -> Option<i64> {
        Some(self.take(n)?.iter().fold(0i64, |r, &b| (r << 8).wrapping_add(i64::from(b))))
    }

    fn skip(&mut self, n: i64) {
        self.0 = &self.0[self.0.len().min(usize::try_from(n).unwrap_or(0))..];
    }

    /// The length of a box, its type, and what of it is taken by them.
    fn head(&mut self) -> Option<(i64, &'a [u8], i64)> {
        let length = self.number(4)?;
        let kind = self.take(4)?;
        if length == 1 { Some((self.number(8)?, kind, 16)) } else { Some((length, kind, 8)) }
    }
}

/// The first colour specification, or the first marked as approximate.
#[derive(Default)]
struct Spec {
    method: Option<u64>,
    enumerated: Option<u64>,
    space: Option<SpaceRef>,
    /// Whether the space was looked for.
    known: Option<bool>,
}

impl Jpeg2000 {
    fn read(data: &[u8], cx: &Rc<Ctx>) -> Jpeg2000 {
        let mut j = Jpeg2000 { channels: 0, specs: 0, approximate: 0, method: 0, enumerated: None, depth: 0, bpcc: false, space: None };
        let mut b = Bytes(data);
        if b.take(12) != Some(&[0, 0, 0, 12, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A]) {
            return j;
        }
        let left = loop {
            let Some((length, kind, taken)) = b.head() else { return j };
            let left = length.wrapping_sub(taken);
            if kind == b"jp2h" {
                if length == 0 {
                    break 0;
                }
                if left <= 0 {
                    return j;
                }
                break left;
            }
            if length == 0 || left < 0 {
                return j;
            }
            b.skip(left);
        };
        let (mut first, mut approximate) = (Spec::default(), Spec::default());
        j.boxes(b, left, &mut first, &mut approximate, cx);
        let chosen = if j.approximate > 0 { approximate } else { first };
        if j.approximate > 0 || j.specs == 1 {
            j.method = chosen.method.unwrap_or(0);
            j.enumerated = chosen.enumerated;
            j.space = chosen.space;
        }
        j
    }

    /// Stops, as Java does, at the first box that is not as it should be.
    fn boxes(&mut self, mut b: Bytes, mut left: i64, first: &mut Spec, approximate: &mut Spec, cx: &Rc<Ctx>) -> Option<()> {
        let to_the_end = left == 0;
        loop {
            let (length, kind, taken) = b.head()?;
            if length < 0 || (!to_the_end && (length == 0 || length > left)) {
                return None;
            }
            let inside = length - taken;
            match kind {
                b"ihdr" => {
                    if inside != 14 && length != 0 {
                        return None;
                    }
                    b.skip(8);
                    self.channels = b.number(2)? as u64;
                    self.depth = i64::from(b.take(1)?[0] as i8) + 1;
                    b.skip(3);
                }
                b"bpcc" => {
                    self.bpcc = true;
                    b.skip(inside);
                }
                b"colr" => {
                    if inside < 3 {
                        return None;
                    }
                    self.specs += 1;
                    let method = b.number(1)? as u64;
                    first.method.get_or_insert(method);
                    b.skip(1);
                    let is_approximate = b.number(1)? == 1;
                    if is_approximate {
                        self.approximate += 1;
                        approximate.method.get_or_insert(method);
                    }
                    let mut read = 3;
                    if method == 1 {
                        if inside < 7 {
                            return None;
                        }
                        let value = b.number(4)? as u64;
                        read += 4;
                        if first.enumerated.is_none() {
                            first.enumerated = Some(value);
                            first.space = enumerated_space(value);
                            first.known = Some(first.space.is_some());
                        }
                        if is_approximate && approximate.enumerated.is_none() {
                            approximate.enumerated = Some(value);
                            approximate.space = enumerated_space(value);
                        }
                    } else if method == 2 {
                        let size = (inside - read) as i32;
                        let Ok(size) = usize::try_from(size) else {
                            cx.fail("NegativeArraySizeException");
                            return None;
                        };
                        let profile = b.take(size)?;
                        read += size as i64;
                        if first.known.is_none() {
                            first.space = profile_space(profile, cx);
                            first.known = Some(first.space.is_some());
                        }
                        if is_approximate && approximate.space.is_none() {
                            approximate.space = profile_space(profile, cx);
                        }
                    }
                    b.skip(inside - read);
                }
                _ => b.skip(inside),
            }
            left -= length;
            if (to_the_end && length == 0) || (!to_the_end && left == 0) {
                return Some(());
            }
        }
    }

    fn node(&self, has_space: bool) -> NodeRef {
        let props = vec![
            ("nrColorChannels", (self.channels as i64).into()),
            ("nrColorSpaceSpecs", (self.specs as i64).into()),
            ("nrColorSpacesWithApproxField", (self.approximate as i64).into()),
            ("colrMethod", (self.method as i64).into()),
            ("colrEnumCS", self.enumerated.map(|e| e as i64).into()),
            ("bitDepth", self.depth.into()),
            ("bpccBoxPresent", self.bpcc.into()),
            ("hasColorSpace", has_space.into()),
        ];
        Rc::new(Plain { kind: "JPEG2000", id: None, props, links: Vec::new() })
    }
}

fn enumerated_space(value: u64) -> Option<SpaceRef> {
    Some(match value {
        12 => Space::device("DeviceCMYK")?,
        14 => Space::bare(SpaceKind::Lab),
        17 => Space::bare(SpaceKind::Icc(1, None)),
        16 | 18 | 20 | 21 | 24 => Space::bare(SpaceKind::Icc(3, None)),
        _ => return None,
    })
}

fn profile_space(profile: &[u8], cx: &Rc<Ctx>) -> Option<SpaceRef> {
    let components = match profile.get(16..20)? {
        b"GRAY" => 1,
        b"XYZ " | b"Lab " | b"Luv " | b"YCbr" | b"Yxy " | b"RGB " | b"HSV " | b"HLS " | b"CMY " => 3,
        b"CMYK" => 4,
        [d @ b'2'..=b'9', b'C', b'L', b'R'] => i32::from(d - b'0'),
        [d @ b'A'..=b'F', b'C', b'L', b'R'] => i32::from(d - b'A') + 10,
        _ => return None,
    };
    Some(Space::of_profile(components, profile, cx))
}

/// `GFPDExtGState`.
struct ExtGState(Obj);

pub fn state_node(o: &Obj) -> NodeRef {
    Rc::new(ExtGState(o.clone()))
}

impl Node for ExtGState {
    fn kind(&self) -> &'static str {
        "PDExtGState"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.0, "PDExtGState")
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "containsTR" => self.0.known("TR").into(),
            "containsTR2" => self.0.known("TR2").into(),
            "TR2NameValue" => self.0.name_key("TR2").into(),
            "containsHTP" => self.0.known("HTP").into(),
            "containsHTO" => self.0.known("HTO").into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        match name {
            "RI" => name_node("CosRenderingIntent", &self.0.key("RI")),
            "HT" => {
                let h = self.0.key("HT");
                if h.has_dict() || h.kind() == Kind::Name { one(Some(Halftone { object: h, colorant: None })) } else { Vec::new() }
            }
            "bm" => {
                let mut mode = self.0.key("BM");
                if cx.part3()
                    && let Some(a) = mode.array()
                    && let Some(first) = a.iter().find(|m| m.kind() == Kind::Name)
                {
                    mode = first.clone();
                }
                name_node("CosBM", &mode)
            }
            "customFunctions" => ["TR", "TR2"]
                .iter()
                .flat_map(|k| {
                    let f = self.0.key(k);
                    match f.array() {
                        Some(a) => a.iter().filter_map(color::function).collect(),
                        None if f.is_stream() => color::function(&f).into_iter().collect::<Nodes>(),
                        None => Vec::new(),
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

struct Halftone {
    object: Obj,
    colorant: Option<Rc<str>>,
}

impl Halftone {
    fn number(&self) -> Option<i64> {
        match self.object.name() {
            Some(n) => (n == "Default").then_some(1),
            None => self.object.integer_key("HalftoneType"),
        }
    }
}

impl Node for Halftone {
    fn kind(&self) -> &'static str {
        "PDHalftone"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDHalftone")
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "HalftoneType" => self.number().into(),
            "HalftoneName" => match self.object.name() {
                Some(n) => (n != "Default").then_some(n).into(),
                None => self.object.string_key("HalftoneName").into(),
            },
            "colorantName" => self.colorant.as_deref().map(str::to_string).into(),
            "TransferFunction" => {
                let f = self.object.key("TransferFunction");
                match f.kind() {
                    _ if f.is_empty() => Val::Null,
                    Kind::Null => Val::Null,
                    Kind::Name => f.name().into(),
                    // Whatever Java writes for it, it is not one of the names a rule looks for.
                    _ => "".into(),
                }
            }
            _ => return None,
        })
    }

    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        match name {
            "halftones" if self.number() == Some(5) => {
                let entries = self.object.entries().into_iter().filter(|(_, v)| v.has_dict());
                entries.map(|(k, v)| Rc::new(Halftone { object: v, colorant: Some(k) }) as NodeRef).collect()
            }
            "customFunction" => color::function(&self.object.key("TransferFunction")).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}
