//! Colour spaces, the patterns among them, shadings, functions and ICC profiles.

use crate::content::{Pattern, State};
use crate::xobject::Form;
use crate::cos::{Dict, Lexer, Obj, Stream, Tok, same};
use crate::ctx::{Ctx, key_text, object_id};
use crate::engine::{Node, NodeRef, Nodes, one};
use crate::expr::Val;
use crate::model::{Plain, cos, name_node};
use crate::resources::{Handler, Resources};
use md5::{Digest, Md5};
use std::rc::Rc;

#[derive(Clone)]
pub enum Kind {
    Gray,
    Rgb,
    Cmyk,
    CalGray,
    CalRgb,
    Lab,
    /// The number of components and the stream of the profile.
    Icc(i32, Option<Obj>),
    Separation,
    DeviceN,
    Indexed,
    /// `/Pattern`, with the space under it.
    Pattern(Option<SpaceRef>),
    Tiling,
    Shading,
}

pub struct Space {
    pub kind: Kind,
    pub object: Obj,
    resources: Option<Rc<Resources>>,
    was_default: bool,
}

pub type SpaceRef = Rc<Space>;

pub fn device_name(name: &str) -> bool {
    matches!(name, "DeviceRGB" | "DeviceGray" | "DeviceCMYK")
}

/// The name of the space that takes the place of a device space, where there is one.
pub fn default_name(r: &Resources, name: &str) -> Option<&'static str> {
    let d = match name {
        "DeviceCMYK" => "DefaultCMYK",
        "DeviceRGB" => "DefaultRGB",
        "DeviceGray" => "DefaultGray",
        _ => return None,
    };
    r.has_space(d).then_some(d)
}

/// `ColorSpaceFactory.getColorSpace` of the parser.
pub fn space(base: &Obj, r: Option<&Rc<Resources>>, was_default: bool, cx: &Rc<Ctx>) -> Option<SpaceRef> {
    cx.deeper(|| {
        if let Some(name) = base.name() {
            return named_space(&name, r, was_default, cx);
        }
        if base.array().is_some() {
            return array_space(base, r, was_default, cx);
        }
        if !base.has_dict() {
            return None;
        }
        let kind = match base.integer_key("PatternType")? as i32 {
            1 => Kind::Tiling,
            2 => Kind::Shading,
            _ => return None,
        };
        Some(Space::new(kind, base, r, false))
    })
}

fn named_space(name: &str, r: Option<&Rc<Resources>>, was_default: bool, cx: &Rc<Ctx>) -> Option<SpaceRef> {
    if let Some(r) = r
        && !was_default
        && let Some(d) = default_name(r, name)
    {
        return r.space(d, true, cx);
    }
    Space::device(name).or_else(|| r.filter(|r| r.has_space(name)).and_then(|r| r.space(name, false, cx)))
}

fn array_space(base: &Obj, r: Option<&Rc<Resources>>, was_default: bool, cx: &Rc<Ctx>) -> Option<SpaceRef> {
    match base.len() {
        0 => return None,
        1 => return space(&base.at(0), r, was_default, cx),
        _ => {}
    }
    let kind = match base.at(0).name()?.as_str() {
        "CalGray" => Kind::CalGray,
        "CalRGB" => Kind::CalRgb,
        "Lab" => Kind::Lab,
        "ICCBased" => {
            let stream = base.at(1);
            if stream.is_stream() {
                Kind::Icc(profile_components(&stream, cx), Some(stream))
            } else {
                Kind::Icc(-1, None)
            }
        }
        "Separation" => Kind::Separation,
        "DeviceN" => Kind::DeviceN,
        "Indexed" => return Some(Space::new(Kind::Indexed, base, r, false)),
        "Pattern" => {
            let under = base.at(1);
            let under = if under.is_empty() { None } else { space(&under, r, false, cx) };
            return Some(Space::new(Kind::Pattern(under), &Obj::name_of("Pattern"), None, false));
        }
        "CalCMYK" => return named_space("DeviceCMYK", r, was_default, cx),
        _ => return None,
    };
    Some(Space::new(kind, base, r, was_default))
}

fn profile_components(stream: &Obj, cx: &Rc<Ctx>) -> i32 {
    if Profile(stream.clone()).breaks() {
        cx.fail("NegativeArraySizeException");
    }
    stream.integer_key("N").map_or(-1, |n| n as i32)
}

impl Space {
    fn new(kind: Kind, object: &Obj, r: Option<&Rc<Resources>>, was_default: bool) -> SpaceRef {
        Rc::new(Space { kind, object: object.clone(), resources: r.cloned(), was_default })
    }

    /// The spaces that a name alone is enough for.
    pub fn device(name: &str) -> Option<SpaceRef> {
        let kind = match name {
            "DeviceGray" => Kind::Gray,
            "DeviceRGB" => Kind::Rgb,
            "DeviceCMYK" => Kind::Cmyk,
            "Pattern" => Kind::Pattern(None),
            _ => return None,
        };
        Some(Space::new(kind, &Obj::name_of(name), None, false))
    }

    /// The space of a JPEG 2000 image without anything written about it.
    pub fn bare(kind: Kind) -> SpaceRef {
        Space::new(kind, &Obj::Empty, None, false)
    }

    /// The space of a profile inside a JPEG 2000 image.
    pub fn of_profile(components: i32, profile: &[u8], cx: &Rc<Ctx>) -> SpaceRef {
        let mut dict = Dict::default();
        dict.set("N", Obj::Int(components.into()));
        let stream = Obj::Stream(Rc::new(Stream::of(dict, profile.to_vec())));
        Space::new(Kind::Icc(profile_components(&stream, cx), Some(stream.clone())), &stream, None, false)
    }

    pub fn is_device(&self) -> bool {
        matches!(self.kind, Kind::Gray | Kind::Rgb | Kind::Cmyk)
    }

    pub fn is_pattern(&self) -> bool {
        matches!(self.kind, Kind::Pattern(_) | Kind::Tiling | Kind::Shading)
    }

    pub fn is_uncolored(&self) -> bool {
        self.object.integer_key("PaintType") == Some(2)
    }

    pub fn under(&self) -> Option<SpaceRef> {
        if let Kind::Pattern(under) = &self.kind { under.clone() } else { None }
    }

    /// `getType`.
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Gray => "DeviceGray",
            Kind::Rgb => "DeviceRGB",
            Kind::Cmyk => "DeviceCMYK",
            Kind::CalGray => "CalGray",
            Kind::CalRgb => "CalRGB",
            Kind::Lab => "Lab",
            Kind::Icc(..) => "ICCBased",
            Kind::Separation => "Separation",
            Kind::DeviceN => "DeviceN",
            Kind::Indexed => "Indexed",
            Kind::Pattern(_) | Kind::Tiling | Kind::Shading => "Pattern",
        }
    }

    /// What a transparency group is known by: the colour space of the profile, or the type.
    pub fn group_type(&self) -> Option<String> {
        match &self.kind {
            Kind::Icc(_, profile) => profile.as_ref().and_then(|p| Profile(p.clone()).color_space()),
            _ => Some(self.name().into()),
        }
    }

    fn base(&self, cx: &Rc<Ctx>) -> Option<SpaceRef> {
        let at = if matches!(self.kind, Kind::Indexed) { 1 } else { 2 };
        space(&self.object.at(at), self.resources.as_ref(), self.was_default, cx)
    }

    /// The names of a separation or of a DeviceN space, whatever they are.
    pub fn colorants(&self) -> Vec<Obj> {
        match self.kind {
            Kind::Separation => vec![self.object.at(1)],
            Kind::DeviceN => self.object.at(1).array().map(|a| a.items.clone()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn all_colorants_known(&self) -> bool {
        let attributes = self.object.at(4);
        let mut known: Vec<String> = Vec::new();
        if attributes.is_dict() {
            let colorants = attributes.key("Colorants");
            if colorants.is_dict() {
                known.extend(colorants.entries().iter().map(|(k, _)| k.to_string()));
            }
            if let Some(components) = attributes.key("Process").key("Components").array() {
                known.extend(components.iter().filter_map(Obj::name));
            }
        }
        self.colorants().iter().all(|c| match c.name() {
            Some(n) => matches!(n.as_str(), "None" | "Cyan" | "Magenta" | "Yellow" | "Black") || known.contains(&n),
            None => false,
        })
    }

    /// `getareTintAndAlternateConsistent`: with all the separations of the same name met so far.
    fn consistent(self: &Rc<Space>, cx: &Rc<Ctx>) -> bool {
        let name = self.object.at(1).string();
        if cx.inconsistent.borrow().contains(&name) {
            return false;
        }
        let others = cx.separations.borrow().get(&name).cloned().unwrap_or_default();
        for other in others.iter().filter(|o| !Rc::ptr_eq(o, self)) {
            let (Some(a), Some(b)) = (other.base(cx), self.base(cx)) else {
                cx.fail("NullPointerException");
                return false;
            };
            if !same(&a.object, &b.object) || !same(&other.object.at(3), &self.object.at(3)) {
                cx.inconsistent.borrow_mut().insert(name);
                return false;
            }
        }
        true
    }

    fn profile(&self) -> Option<Profile> {
        if let Kind::Icc(_, Some(p)) = &self.kind { Some(Profile(p.clone())) } else { None }
    }

    fn profile_key(&self) -> Option<String> {
        self.profile().and_then(|p| p.0.ref_key()).map(key_text)
    }
}

/// How something is painted: the overprint mode and whether it overprints, and the graphics state for a pattern.
#[derive(Clone, Copy, Default)]
pub struct Paint<'a> {
    pub opm: i32,
    pub overprint: bool,
    pub state: Option<&'a State>,
}

/// `ColorSpaceFactory.getColorSpace` of the model. Nothing for a pattern space without a pattern.
pub fn space_node(s: Option<&SpaceRef>, handler: &Rc<Handler>, paint: Paint, cx: &Rc<Ctx>) -> Option<NodeRef> {
    // What is no colour space passes for DeviceGray.
    let Some(s) = s else { return Some(Rc::new(Plain::of("PDDeviceGray"))) };
    let kind = match &s.kind {
        Kind::Gray => return Some(Rc::new(Plain::of("PDDeviceGray"))),
        Kind::Rgb => return Some(Rc::new(Plain::of("PDDeviceRGB"))),
        Kind::Cmyk => return Some(Rc::new(Plain::of("PDDeviceCMYK"))),
        Kind::Pattern(_) => return None,
        Kind::Tiling => return Some(Pattern::new(s, handler, paint.state, cx)),
        Kind::Shading => {
            let shading = s.object.key("Shading");
            let id = object_id(&s.object, "PDShadingPattern");
            let links = if shading.has_dict() { vec![("shading", vec![shading_node(&shading, s.resources.as_ref())])] } else { Vec::new() };
            return Some(Rc::new(Plain { kind: "PDShadingPattern", id, props: Vec::new(), links }));
        }
        Kind::CalGray => "PDCalGray",
        Kind::CalRgb => "PDCalRGB",
        Kind::Lab => "PDLab",
        Kind::Icc(4, _) => "PDICCBasedCMYK",
        Kind::Icc(..) => "PDICCBased",
        Kind::Separation => "PDSeparation",
        Kind::DeviceN => "PDDeviceN",
        Kind::Indexed => "PDIndexed",
    };
    let (opm, overprint) = if kind == "PDICCBasedCMYK" { (paint.opm, paint.overprint) } else { (0, false) };
    let key = (Rc::as_ptr(s) as usize, opm, overprint);
    if let Some((_, node)) = cx.spaces.borrow().get(&key) {
        return Some(node.clone());
    }
    if kind == "PDSeparation" {
        cx.separations.borrow_mut().entry(s.object.at(1).string()).or_default().push(s.clone());
    }
    let node: NodeRef = Rc::new(SpaceNode { space: s.clone(), kind, opm, overprint });
    cx.spaces.borrow_mut().insert(key, (s.clone(), node.clone()));
    Some(node)
}

/// The same outside a content stream.
pub fn plain_space_node(s: Option<&SpaceRef>, cx: &Rc<Ctx>) -> Option<NodeRef> {
    space_node(s, &Handler::empty(), Paint::default(), cx)
}

/// A link to a space that Java puts into its list without looking: a pattern space without a pattern is an error.
pub fn space_link(s: Option<&SpaceRef>, cx: &Rc<Ctx>) -> Nodes {
    match plain_space_node(s, cx) {
        Some(n) => vec![n],
        None => {
            cx.fail("ValidationException: There is a null link in an object");
            Vec::new()
        }
    }
}

struct SpaceNode {
    space: SpaceRef,
    kind: &'static str,
    opm: i32,
    overprint: bool,
}

impl Node for SpaceNode {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        let id = object_id(&self.space.object, self.kind);
        if self.kind == "PDICCBasedCMYK" {
            // Java writes the missing id of a space without a number as "null".
            return Some(format!("{} {} {}", id.as_deref().unwrap_or("null"), self.opm, self.overprint));
        }
        id
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let s = &self.space;
        Some(match name {
            "areTintAndAlternateConsistent" => s.consistent(cx).into(),
            "areColorantsPresent" => s.all_colorants_known().into(),
            "nrComponents" => s.colorants().len().into(),
            "OPM" => i64::from(self.opm).into(),
            "overprintFlag" => self.overprint.into(),
            "ICCProfileIndirect" => s.profile_key().into(),
            "ICCProfileMD5" => s.profile().and_then(|p| p.md5(cx)).into(),
            "currentTransparencyProfileIndirect" => cx.blending.borrow().as_ref().and_then(|b| b.profile_key()).into(),
            "currentTransparencyICCProfileMD5" => {
                let blending = cx.blending.borrow().clone();
                blending.and_then(|b| b.profile()).and_then(|p| p.md5(cx)).into()
            }
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let s = &self.space;
        match name {
            "alternate" | "base" => plain_space_node(s.base(cx).as_ref(), cx).into_iter().collect(),
            "colorantName" | "colorantNames" => s.colorants().iter().flat_map(|c| name_node("CosUnicodeName", c)).collect(),
            "tintTransform" => function(&s.object.at(3)).into_iter().collect(),
            "Colorants" => {
                let colorants = s.object.at(4).key("Colorants");
                if !s.object.at(4).is_dict() || !colorants.is_dict() {
                    return Vec::new();
                }
                let spaces = colorants.entries().into_iter().filter_map(|(_, v)| space(&v, s.resources.as_ref(), false, cx));
                let spaces: Vec<_> = spaces.filter(|c| matches!(c.kind, Kind::Separation)).collect();
                spaces.iter().filter_map(|c| plain_space_node(Some(c), cx)).collect()
            }
            "processColor" => {
                let process = s.object.at(4).key("Process");
                if !s.object.at(4).is_dict() || !process.is_dict() {
                    return Vec::new();
                }
                match space(&process.key("ColorSpace"), s.resources.as_ref(), s.was_default, cx) {
                    Some(c) => space_link(Some(&c), cx),
                    None => Vec::new(),
                }
            }
            "iccProfile" => s.profile().map(|p| p.node("ICCInputProfile", None)).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

struct Shading {
    object: Obj,
    resources: Option<Rc<Resources>>,
}

pub fn shading_node(object: &Obj, resources: Option<&Rc<Resources>>) -> NodeRef {
    Rc::new(Shading { object: object.clone(), resources: resources.cloned() })
}

impl Node for Shading {
    fn kind(&self) -> &'static str {
        "PDShading"
    }
    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDShading")
    }
    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        match space(&self.object.key("ColorSpace"), self.resources.as_ref(), false, cx) {
            Some(s) => space_link(Some(&s), cx),
            None => Vec::new(),
        }
    }
}

/// `GFPDGroup`.
pub struct Group {
    pub object: Obj,
    pub resources: Option<Rc<Resources>>,
}

impl Node for Group {
    fn kind(&self) -> &'static str {
        "PDGroup"
    }
    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDGroup")
    }
    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        match space(&self.object.key("CS"), self.resources.as_ref(), false, cx) {
            Some(s) => space_link(Some(&s), cx),
            None => Vec::new(),
        }
    }
}

/// `GFTransparencyColorSpace`. That its type is asked for makes it the current one.
pub struct Blending(pub Option<SpaceRef>);

impl Node for Blending {
    fn kind(&self) -> &'static str {
        "TransparencyColorSpace"
    }
    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        (name == "colorSpaceType").then(|| {
            *cx.blending.borrow_mut() = self.0.clone();
            self.0.as_ref().and_then(|s| s.group_type()).into()
        })
    }
}

/// The two links that go around everything painted in a transparency group: into its space, and back out of it.
pub fn into_blending(space: &Option<SpaceRef>) -> Nodes {
    one(space.clone().map(|s| Blending(Some(s))))
}

pub fn out_of_blending(space: &Option<SpaceRef>, parent: Option<SpaceRef>, cx: &Rc<Ctx>) -> Nodes {
    if space.is_none() {
        return Vec::new();
    }
    *cx.blending.borrow_mut() = space.clone();
    one(Some(Blending(parent)))
}

/// `FunctionFactory.createFunction` of what is a dictionary or a stream.
pub fn function(object: &Obj) -> Option<NodeRef> {
    object.has_dict().then(|| Rc::new(Function(object.clone())) as NodeRef)
}

struct Function(Obj);

impl Node for Function {
    fn kind(&self) -> &'static str {
        match self.0.integer_key("FunctionType").map(|t| t as i32) {
            Some(0) => "PDType0Function",
            Some(2) => "PDType2Function",
            Some(3) => "PDType3Function",
            Some(4) => "PDType4Function",
            _ => "PDFunction",
        }
    }

    fn id(&self) -> Option<String> {
        object_id(&self.0, self.kind())
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        if name == "Functions" {
            return self.0.key("Functions").array().map(|a| a.iter().filter_map(function).collect()).unwrap_or_default();
        }
        let Some(stream) = self.0.stream() else { return Vec::new() };
        let mut lex = Lexer::new(stream.data());
        let mut out = Vec::new();
        while lex.token.kind != Tok::Eof {
            if lex.next().is_err() {
                return Vec::new();
            }
            match lex.token.kind {
                Tok::Integer => out.push(cos(&Obj::Int(lex.token.integer), cx)),
                Tok::Real => out.push(cos(&Obj::Real(lex.token.real), cx)),
                _ => {}
            }
        }
        out
    }
}

/// `ICCProfile`: the stream of one.
#[derive(Clone)]
pub struct Profile(pub Obj);

fn number(b: &[u8], at: usize) -> i32 {
    i32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn latin1(b: &[u8]) -> Option<String> {
    b.iter().any(|&b| b != 0).then(|| b.iter().map(|&b| char::from(b)).collect())
}

impl Profile {
    fn data(&self) -> Rc<[u8]> {
        self.0.stream().map(|s| s.data()).unwrap_or_else(|| Rc::from([]))
    }

    fn header(&self, at: usize, length: usize) -> Option<String> {
        latin1(self.data().get(at..at + length).filter(|_| at + length <= 128)?)
    }

    pub fn color_space(&self) -> Option<String> {
        self.header(16, 4)
    }

    fn version(&self) -> Option<f64> {
        let d = self.data();
        (d.len() > 9).then(|| format!("{}.{}", d[8], d[9] >> 4).parse().unwrap())
    }

    /// The id of the profile, or the checksum it should be.
    pub fn md5(&self, cx: &Rc<Ctx>) -> Option<String> {
        if let Some(id) = self.header(84, 16) {
            return Some(id);
        }
        let d = self.data();
        let size = if d.len() < 4 { d.len() as i32 } else { number(&d, 0) };
        let Ok(size) = usize::try_from(size) else {
            cx.fail("NegativeArraySizeException");
            return None;
        };
        let mut bytes = d.get(..size)?.to_vec();
        for (from, to) in [(44, 48), (64, 68), (84, 100)] {
            if let Some(part) = bytes.get_mut(from..to) {
                part.fill(0);
            }
        }
        latin1(&Md5::digest(&bytes))
    }

    pub fn node(&self, kind: &'static str, subtype: Option<String>) -> NodeRef {
        let props = vec![
            ("deviceClass", self.header(12, 4).into()),
            ("colorSpace", self.color_space().into()),
            ("version", self.version().into()),
            ("S", subtype.into()),
        ];
        Rc::new(Plain { kind, id: None, props, links: Vec::new() })
    }

    /// Whether Java's reading of the description or the copyright ends in a runtime exception: when a length in them
    /// is negative.
    pub fn breaks(&self) -> bool {
        let d = self.data();
        if d.len() < 132 {
            return false;
        }
        let (mut desc, mut copyright) = ((0, 0), (0, 0));
        let mut at = 132;
        for _ in 0..number(&d, 128) {
            if at + 12 > d.len() {
                return false;
            }
            match &d[at..at + 4] {
                b"desc" => desc = (number(&d, at + 4), number(&d, at + 8)),
                b"cprt" => copyright = (number(&d, at + 4), number(&d, at + 8)),
                _ => {}
            }
            at += 12;
        }
        let filtered = !self.0.key("Filter").is_empty();
        (desc.1 != 0 && tag_breaks(&d, desc, false, filtered)) || (copyright.1 != 0 && tag_breaks(&d, copyright, true, filtered))
    }
}

fn tag_breaks(d: &[u8], (offset, length): (i32, i32), copyright: bool, filtered: bool) -> bool {
    let Ok(at) = usize::try_from(offset) else { return filtered };
    if at + 4 > d.len() {
        return false;
    }
    match &d[at..at + 4] {
        b"mluc" => {
            if at + 16 > d.len() {
                return false;
            }
            let mut entry = at + 16;
            for _ in 0..number(d, at + 8) {
                if entry + 12 > d.len() {
                    return false;
                }
                if &d[entry..entry + 4] == b"enUS" {
                    return number(d, entry + 4) < 0 || (filtered && number(d, entry + 8) < 0);
                }
                entry += 12;
            }
            false
        }
        b"desc" => at + 12 <= d.len() && number(d, at + 8) < 0,
        _ => copyright && length < 4,
    }
}

/// The blending space of a form, `None` where the group around it already has a space of that device.
pub fn form_blending(form: &Form, cx: &Rc<Ctx>) -> Option<SpaceRef> {
    let group = form.group()?;
    if group.name_key("S").as_deref() != Some("Transparency") || group.key("I").boolean() != Some(true) {
        return None;
    }
    let own = space(&group.key("CS"), None, false, cx)?;
    let around = cx.blending.borrow().clone();
    let covered = around.is_some_and(|a| match (&own.kind, &a.kind) {
        (Kind::Rgb, Kind::CalRgb | Kind::Lab | Kind::Icc(3, _)) => true,
        (Kind::Cmyk, Kind::Icc(4, _)) => true,
        (Kind::Gray, Kind::CalGray | Kind::Icc(1, _)) => true,
        _ => false,
    });
    (!covered).then_some(own)
}
