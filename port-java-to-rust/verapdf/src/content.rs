//! Content streams: `OperatorFactory`, `OperatorParser` and the operators as the rules see them.

use crate::color::{Kind as SpaceKind, Paint, SpaceRef, shading_node, space_node};
use crate::cos::{Fault, Key, Kind, Obj};
use crate::ctx::{Ctx, object_id};
use crate::engine::{Node, NodeRef, Nodes};
use crate::expr::Val;
use crate::font::{self, Font};
use crate::model::{cos, name_node, named, text_node};
use crate::resources::{Handler, Resources, node as resources_node};
use crate::tokens::{Token, is, tokens};
use crate::xobject::{External, InlineImage, state_node};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

/// `GraphicState`.
#[derive(Clone)]
pub struct State {
    pub fill: Option<SpaceRef>,
    pub stroke: Option<SpaceRef>,
    fill_under: Option<SpaceRef>,
    stroke_under: Option<SpaceRef>,
    mode: i32,
    font: Option<Rc<Font>>,
    overprint_fill: bool,
    overprint_stroke: bool,
    opm: i32,
    /// The state at the beginning, which the patterns of a stream share, and change.
    initial: Option<Rc<RefCell<State>>>,
    /// False where colour operators do not count: in an uncoloured pattern or glyph.
    colors: bool,
}

impl State {
    pub fn new(handler: &Rc<Handler>, cx: &Rc<Ctx>) -> State {
        let gray = || handler.space("DeviceGray", true, cx);
        State {
            fill: gray(),
            stroke: gray(),
            fill_under: None,
            stroke_under: None,
            mode: 0,
            font: None,
            overprint_fill: false,
            overprint_stroke: false,
            opm: 0,
            initial: None,
            colors: true,
        }
    }

    fn fills(&self) -> bool {
        matches!(self.mode, 0 | 2 | 4 | 6)
    }

    fn strokes(&self) -> bool {
        matches!(self.mode, 1 | 2 | 5 | 6)
    }

    fn set_from(&mut self, s: &Obj, cx: &Rc<Ctx>) {
        let font = s.key("Font");
        if font.array().is_some() && font.at(0).has_dict() {
            self.font = font::get(&font.at(0), cx).or(self.font.take());
        }
        let overprint = s.key("OP").boolean();
        self.overprint_stroke = overprint.unwrap_or(self.overprint_stroke);
        self.overprint_fill = s.key("op").boolean().or(overprint).unwrap_or(self.overprint_fill);
        self.opm = s.integer_key("OPM").map_or(self.opm, |n| n as i32);
    }
}

/// `TransparencyGraphicsState`: what decides whether something painted is transparent.
#[derive(Clone)]
struct Clear {
    mask: Obj,
    stroke: f32,
    fill: f32,
    blend: Obj,
    object: Option<Rc<External>>,
    fill_space: Option<NodeRef>,
    stroke_space: Option<NodeRef>,
}

impl Clear {
    fn set_from(&mut self, s: &Obj) {
        // Java's `getKey` never gives `null`, so that what is not there takes back what was set before.
        self.mask = s.key("SMask");
        self.blend = s.key("BM");
        self.fill = s.key("ca").real().map_or(self.fill, |r| r as f32);
        self.stroke = s.key("CA").real().map_or(self.stroke, |r| r as f32);
    }

    fn base(&self) -> bool {
        if self.mask.has_dict() {
            return true;
        }
        match self.blend.kind() {
            Kind::Name => self.blend.name().as_deref() != Some("Normal"),
            Kind::Array => self.blend.len() != 1 || self.blend.at(0).name().is_some_and(|n| n != "Normal"),
            Kind::Null | Kind::Undefined => false,
            _ => true,
        }
    }
}

/// `StructureElementAccessObject`.
#[derive(Clone, Copy, Default)]
pub struct Parents {
    one: Option<i64>,
    many: Option<i64>,
}

impl Parents {
    pub fn of(owner: &Obj) -> Parents {
        Parents { one: owner.integer_key("StructParent"), many: owner.integer_key("StructParents") }
    }

    pub fn element(&self, mcid: Option<i64>, cx: &Rc<Ctx>) -> Option<Obj> {
        if let Some(one) = self.one {
            return cx.structure.parent(one, cx);
        }
        let at = usize::try_from(mcid?).ok()?;
        let parents = cx.structure.parent(self.many?, cx)?;
        (parents.len() > at).then(|| parents.at(at))
    }

    /// `hashCode`, for the id of a glyph.
    pub fn hash(&self) -> i32 {
        let of = |n: Option<i64>| n.map_or(0, |n| (n ^ (n as u64 >> 32) as i64) as i32);
        of(self.one).wrapping_mul(31).wrapping_add(of(self.many))
    }
}

/// `GFOpMarkedContent`, as the content within it sees it.
pub struct Marked {
    properties: Option<Obj>,
    around: Option<Rc<Marked>>,
}

impl Marked {
    fn text(&self, key: &str) -> Obj {
        self.properties.as_ref().map(|p| p.key(key)).filter(|t| t.kind() == Kind::Str).unwrap_or_default()
    }

    fn mcid(&self) -> Option<i64> {
        let id = self.properties.as_ref()?.key("MCID");
        if id.kind() == Kind::Int { id.integer() } else { self.around.as_ref()?.mcid() }
    }

    fn inherits(&self, key: &str) -> bool {
        !self.text(key).is_empty() || self.around.as_ref().is_some_and(|a| a.inherits(key))
    }

    /// For the id of a glyph: which dictionary it is.
    pub fn id(&self) -> usize {
        match &self.properties {
            Some(Obj::Dict(d)) => Rc::as_ptr(d) as usize,
            _ => 0,
        }
    }

    /// `MarkedContentHelper.containsStringKey`.
    pub fn contains(&self, key: &str, parents: &Parents, cx: &Rc<Ctx>) -> bool {
        self.inherits(key) || parents.element(self.inherited_mcid(), cx).is_some_and(|e| e.key(key).kind() == Kind::Str)
    }

    fn inherited_mcid(&self) -> Option<i64> {
        self.mcid().or_else(|| self.around.as_ref()?.inherited_mcid())
    }
}

/// What a text operator shows its glyphs with.
pub struct Shown {
    pub font: Option<Rc<Font>>,
    /// Java makes it as it reads the operator, and reads the font program for that.
    node: Option<NodeRef>,
    pub mode: i32,
    pub marked: Option<Rc<Marked>>,
    pub parents: Parents,
    /// `isProcessColorOperators`.
    colors: bool,
}

enum More {
    Nothing,
    Color(Option<NodeRef>),
    /// The spaces filled and stroked with, where they count.
    Painted(Option<NodeRef>, Option<NodeRef>),
    Text(Option<NodeRef>, Option<NodeRef>, Box<Shown>),
    Linked(&'static str, Nodes),
    Marked(Rc<Marked>),
    Nesting(usize),
}

struct Op {
    kind: &'static str,
    args: Vec<Obj>,
    more: More,
}

impl Op {
    fn numbers(&self, cx: &Rc<Ctx>) -> Nodes {
        let mut out = Vec::new();
        for a in &self.args {
            match a {
                Obj::Array(items) => {
                    for i in items.iter() {
                        if !matches!(i, Obj::Int(_) | Obj::Real(_)) {
                            cx.fail("ValidationException: There is a null link in an object");
                            return Vec::new();
                        }
                        out.push(cos(i, cx));
                    }
                }
                a if a.is_number() => out.push(cos(a, cx)),
                _ => {}
            }
        }
        out
    }

    fn from_end(&self, n: usize) -> Option<&Obj> {
        self.args.len().checked_sub(n).map(|i| &self.args[i])
    }

    fn number(&self, n: usize, cx: &Rc<Ctx>) -> Nodes {
        self.from_end(n).filter(|a| a.is_number()).map(|a| cos(a, cx)).into_iter().collect()
    }
}

impl Node for Op {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        match &self.more {
            More::Nesting(n) if name == "nestingLevel" => Some((*n).into()),
            _ => None,
        }
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let some = |n: &Option<NodeRef>| n.clone().into_iter().collect::<Nodes>();
        match (name, &self.more) {
            ("lineCap" | "lineJoin", _) => self.from_end(1).filter(|a| a.kind() == Kind::Int).map(|a| cos(a, cx)).into_iter().collect(),
            ("horizontalOffset" | "horizontalDisplacement", _) => self.number(2, cx),
            (
                "miterLimit"
                | "flatness"
                | "lineWidth"
                | "charSpace"
                | "wordSpace"
                | "scale"
                | "leading"
                | "rise"
                | "size"
                | "dashPhase"
                | "verticalOffset"
                | "verticalDisplacement",
                _,
            ) => self.number(1, cx),
            ("controlPoints" | "point" | "rectBox" | "matrix", _) => self.numbers(cx),
            ("dashArray", _) => self.from_end(2).filter(|a| is(Some(a), Kind::Array)).map(|a| cos(a, cx)).into_iter().collect(),
            ("fontName", _) => self.from_end(2).map(|a| name_node("CosName", a)).unwrap_or_default(),
            ("renderingIntent", _) => self.from_end(1).map(|a| name_node("CosRenderingIntent", a)).unwrap_or_default(),
            ("colorValues", _) => self.args.iter().filter(|a| a.is_number()).map(|a| cos(a, cx)).collect(),
            ("patternName", _) => self.from_end(1).map(|a| name_node("CosName", a)).unwrap_or_default(),
            ("colorSpace", More::Color(c)) => some(c),
            ("fillCS", More::Painted(f, _)) => some(f),
            ("strokeCS", More::Painted(_, s)) => some(s),
            ("fillCS", More::Text(f, _, shown)) if shown.colors => some(f),
            ("strokeCS", More::Text(_, s, shown)) if shown.colors => some(s),
            ("font", More::Text(_, _, shown)) => shown.node.iter().cloned().collect(),
            ("usedGlyphs", More::Text(_, _, shown)) => match &shown.font {
                Some(f) => font::glyphs(f, &strings(&self.args), shown, cx),
                None => Vec::new(),
            },
            ("showString", _) => self.from_end(1).map(|a| text_node("CosString", a)).unwrap_or_default(),
            ("specialStrings", _) => self.from_end(1).filter(|a| is(Some(a), Kind::Array)).map(|a| cos(a, cx)).into_iter().collect(),
            ("wordSpacing", _) => self.number(3, cx),
            ("characterSpacing", _) if self.args.len() >= 3 => self.number(2, cx),
            ("tag", _) => {
                let at = if matches!(self.kind, "Op_BMC" | "Op_MP") { 1 } else { 2 };
                self.from_end(at).map(|a| name_node("CosName", a)).unwrap_or_default()
            }
            ("properties", More::Marked(m)) => m.properties.iter().map(|p| named("CosDict", p)).collect(),
            ("Lang", More::Marked(m)) => text_node("CosLang", &m.text("Lang")),
            ("actualText", More::Marked(m)) => text_node("CosActualText", &m.text("ActualText")),
            ("alt", More::Marked(m)) => text_node("CosAlt", &m.text("Alt")),
            (_, More::Linked(l, nodes)) if *l == name => nodes.clone(),
            _ => Vec::new(),
        }
    }
}

/// `GFOpTextShow.getStrings`.
fn strings(args: &[Obj]) -> Vec<Vec<u8>> {
    match args.first().map(Obj::direct) {
        Some(Obj::Str(t)) => vec![t.bytes.clone()],
        Some(Obj::Array(a)) => a.iter().filter_map(Obj::text).map(|t| t.bytes.clone()).collect(),
        _ => Vec::new(),
    }
}

/// `GFPDContentStream`.
pub struct Content {
    /// The stream, or the array of streams of a page.
    contents: Obj,
    handler: Rc<Handler>,
    state: Option<State>,
    parents: Parents,
    operators: OnceCell<Nodes>,
    transparent: Cell<bool>,
}

impl Content {
    pub fn new(contents: Obj, handler: Rc<Handler>, state: Option<State>, parents: Parents) -> Rc<Content> {
        Rc::new(Content { contents, handler, state, parents, operators: OnceCell::new(), transparent: Cell::new(false) })
    }

    pub fn operators(&self, cx: &Rc<Ctx>) -> &Nodes {
        if self.operators.get().is_none() {
            let ops = cx.deeper(|| Some(self.parse(cx))).unwrap_or_default();
            let _ = self.operators.set(ops);
        }
        self.operators.get().unwrap()
    }

    pub fn is_transparent(&self, cx: &Rc<Ctx>) -> bool {
        self.operators(cx);
        self.transparent.get()
    }

    fn data(&self) -> Option<Rc<[u8]>> {
        if let Some(s) = self.contents.stream() {
            return Some(s.data());
        }
        let parts: Vec<_> = self.contents.array()?.iter().filter_map(Obj::stream).map(|s| s.data()).collect();
        Some(parts.join(&b'\r').into())
    }

    fn parse(&self, cx: &Rc<Ctx>) -> Nodes {
        let Some(data) = self.data() else { return Vec::new() };
        let key: Option<Key> = self.contents.object_key();
        if let Some(key) = key {
            if cx.visited.borrow().contains(&key) {
                return Vec::new();
            }
            cx.visited.borrow_mut().push(key);
        }
        let tokens = match tokens(data) {
            Ok(t) => t,
            Err(Fault::Io(_)) => return Vec::new(),
            Err(Fault::Fatal(why)) => {
                cx.fail(&why);
                return Vec::new();
            }
        };
        let (operators, transparent) = Reader::new(self, cx).read(tokens);
        self.transparent.set(transparent);
        if key.is_some() && cx.visited.borrow().last() == key.as_ref() {
            cx.visited.borrow_mut().pop();
        }
        operators
    }
}

impl Node for Content {
    fn kind(&self) -> &'static str {
        "PDContentStream"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.contents, "PDContentStream")
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "inheritedResourceNames" => self.handler.borrowed_names().into(),
            "undefinedResourceNames" => self.handler.undefined_names().into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        match name {
            "operators" => self.operators(cx).clone(),
            "resources" => self.handler.own.iter().map(resources_node).collect(),
            _ => Vec::new(),
        }
    }
}

/// `OperatorParser`, together with the loop of `OperatorFactory` around it.
struct Reader<'a> {
    content: &'a Content,
    cx: &'a Rc<Ctx>,
    handler: &'a Rc<Handler>,
    state: State,
    clear: Clear,
    states: Vec<State>,
    clears: Vec<Clear>,
    marked: Vec<Rc<Marked>>,
    out: Nodes,
    transparent: bool,
}

fn first_name(args: &[Obj]) -> Option<String> {
    args.first().filter(|a| !a.is_ref()).and_then(Obj::name)
}

fn last_name(args: &[Obj]) -> Option<String> {
    args.last().filter(|a| !a.is_ref()).and_then(Obj::name)
}

impl<'a> Reader<'a> {
    fn new(content: &'a Content, cx: &'a Rc<Ctx>) -> Reader<'a> {
        let handler = &content.handler;
        let mut state = content.state.clone().unwrap_or_else(|| State::new(handler, cx));
        state.initial = Some(Rc::new(RefCell::new(state.clone())));
        let clear = Clear { mask: Obj::Empty, stroke: 1.0, fill: 1.0, blend: Obj::Empty, object: None, fill_space: None, stroke_space: None };
        let (states, clears, marked, out) = Default::default();
        Reader { content, cx, handler, state, clear, states, clears, marked, out, transparent: false }
    }

    fn read(mut self, tokens: Vec<Token>) -> (Nodes, bool) {
        let mut args = Vec::new();
        for t in tokens {
            match t {
                Token::Operand(o) => args.push(o),
                Token::Operator(name) => self.operator(&name, std::mem::take(&mut args)),
                Token::Image(image) => self.image(image, std::mem::take(&mut args)),
            }
            if self.cx.doc.failure().is_some() {
                break;
            }
        }
        (self.out, self.transparent)
    }

    fn push(&mut self, kind: &'static str, args: Vec<Obj>, more: More) {
        self.out.push(Rc::new(Op { kind, args, more }));
    }

    fn space(&self, stroke: bool, plain: bool) -> Option<NodeRef> {
        let s = &self.state;
        let (space, overprint) = if stroke { (&s.stroke, s.overprint_stroke) } else { (&s.fill, s.overprint_fill) };
        let paint = Paint { opm: if plain { 0 } else { s.opm }, overprint: !plain && overprint, state: Some(s) };
        space_node(space.as_ref(), self.handler, paint, self.cx)
    }

    fn set_space(&mut self, stroke: bool, space: Option<SpaceRef>) {
        *(if stroke { &mut self.state.stroke } else { &mut self.state.fill }) = space;
    }

    /// `g`, `rg`, `k` and their like: the device space, or the default one in its place.
    fn device(&mut self, kind: &'static str, name: &str, stroke: bool, args: Vec<Obj>) {
        if self.state.colors {
            let s = self.handler.space(name, true, self.cx).or_else(|| crate::color::Space::device(name));
            self.set_space(stroke, s);
            let node = self.space(stroke, true);
            self.push(kind, args, More::Color(node));
        }
    }

    fn select(&mut self, stroke: bool, args: Vec<Obj>) {
        if self.state.colors {
            let s = last_name(&args).and_then(|n| self.handler.space(&n, true, self.cx));
            self.set_space(stroke, s);
            let node = self.space(stroke, true);
            self.push("OpColor", args, More::Color(node));
        }
    }

    fn pattern(&mut self, kind: &'static str, stroke: bool, args: Vec<Obj>) {
        if !self.state.colors {
            return;
        }
        let now = if stroke { self.state.stroke.clone() } else { self.state.fill.clone() };
        if let Some(now) = now.filter(|s| s.is_pattern()) {
            let pattern = last_name(&args).and_then(|n| self.handler.pattern(&n, self.cx));
            *(if stroke { &mut self.state.stroke_under } else { &mut self.state.fill_under }) = now.under();
            self.set_space(stroke, pattern);
        }
        let node = self.space(stroke, true);
        self.push(kind, args, More::Color(node));
    }

    fn paint(&mut self, kind: &'static str, fill: bool, stroke: bool, args: Vec<Obj>) {
        let f = if fill { self.space(false, false) } else { None };
        let s = if stroke { self.space(true, false) } else { None };
        self.clear.fill_space = f.clone();
        self.clear.stroke_space = s.clone();
        let more = if self.state.colors { More::Painted(f, s) } else { More::Nothing };
        self.push(kind, args, more);
        self.see(fill, stroke);
    }

    /// `TransparencyBehaviour` for what fills or strokes with a colour space.
    fn see(&mut self, fill: bool, stroke: bool) {
        let c = &self.clear;
        let pattern = |n: &Option<NodeRef>| n.as_ref().is_some_and(|n| n.is_transparent(self.cx));
        let clear =
            c.base() || (fill && c.fill < 1.0) || (stroke && c.stroke < 1.0) || (fill && pattern(&c.fill_space)) || (stroke && pattern(&c.stroke_space));
        self.transparent |= clear;
    }

    fn show(&mut self, kind: &'static str, args: Vec<Obj>) {
        let s = &self.state;
        let f = if s.fills() { self.space(false, false) } else { None };
        let k = if s.strokes() { self.space(true, false) } else { None };
        self.clear.fill_space = f.clone();
        self.clear.stroke_space = k.clone();
        let mut codes = strings(&args).concat();
        codes.sort_unstable();
        codes.dedup();
        let (fill, stroke) = (s.fills(), s.strokes());
        let node = s.font.as_ref().map(|f| font::node(f, s.mode, self.handler, s, self.cx));
        let shown = Shown {
            font: s.font.clone(),
            node: node.clone(),
            mode: s.mode,
            marked: self.marked.last().cloned(),
            parents: self.content.parents,
            colors: s.colors,
        };
        self.push(kind, args, More::Text(f, k, Box::new(shown)));
        if fill || stroke {
            let before = std::mem::replace(&mut self.transparent, false);
            self.see(fill, stroke);
            if !self.transparent
                && let Some(g) = node
            {
                self.transparent = g.glyphs_transparent(&codes, self.cx);
            }
            self.transparent |= before;
        }
    }

    fn image(&mut self, image: Obj, mut args: Vec<Obj>) {
        if self.state.colors || image.key("IM").boolean() == Some(true) {
            args.push(image);
            self.push("Op_BI", Vec::new(), More::Nothing);
            let dict = args.last().filter(|d| d.is_dict()).map(|d| named("CosDict", d)).into_iter().collect();
            let first = InlineImage::new(args[0].clone(), self.handler.clone(), self.state.fill.clone());
            self.push("Op_ID", args, More::Linked("inlineImageDictionary", dict));
            self.push("Op_EI", Vec::new(), More::Linked("inlineImage", vec![Rc::new(first)]));
        }
    }

    fn begin_marked(&mut self, kind: &'static str, args: Vec<Obj>, stay: bool) {
        let mut properties = None;
        if matches!(kind, "Op_BDC" | "Op_DP") {
            properties = match args.last() {
                Some(d) if d.is_dict() => Some(d.direct()),
                Some(Obj::Name(n)) => self.handler.properties(n).map(|p| p.direct()).filter(Obj::is_dict),
                _ => None,
            };
        }
        let around = if stay { self.marked.last().cloned() } else { None };
        let m = Rc::new(Marked { properties, around });
        if stay {
            self.marked.push(m.clone());
        }
        self.push(kind, args, More::Marked(m));
    }

    fn operator(&mut self, name: &str, args: Vec<Obj>) {
        let kind = match name {
            "d" => "Op_d",
            "i" => "Op_i",
            "J" => "Op_J_line_cap",
            "j" => "Op_j_line_join",
            "M" => "Op_M_miter_limit",
            "w" => "Op_w_line_width",
            "W" => "Op_W_clip",
            "W*" => "Op_WStar",
            "ET" => "Op_ET",
            "BT" => "Op_BT",
            "Td" => "Op_Td",
            "TD" => "Op_TD_Big",
            "Tm" => "Op_Tm",
            "T*" => "Op_T_Star",
            "Tz" => "Op_Tz",
            "Tc" => "Op_Tc",
            "Tw" => "Op_Tw",
            "TL" => "Op_Tl",
            "Ts" => "Op_Ts",
            "d0" => "Op_d0",
            "BX" => "Op_BX",
            "EX" => "Op_EX",
            "c" => "Op_c",
            "h" => "Op_h",
            "l" => "Op_l",
            "m" => "Op_m_moveto",
            "re" => "Op_re",
            "v" => "Op_v",
            "y" => "Op_y",
            "cm" => "Op_cm",
            "gs" => {
                let state = last_name(&args).and_then(|n| self.handler.state(&n));
                if let Some(s) = &state {
                    self.state.set_from(s, self.cx);
                    self.clear.set_from(s);
                }
                let nodes = state.iter().map(state_node).collect();
                return self.push("Op_gs", args, More::Linked("extGState", nodes));
            }
            "ri" => {
                if !self.state.colors {
                    return;
                }
                "Op_ri"
            }
            "BMC" => return self.begin_marked("Op_BMC", args, true),
            "BDC" => {
                self.associate(&args);
                return self.begin_marked("Op_BDC", args, true);
            }
            "EMC" => {
                self.marked.pop();
                "Op_EMC"
            }
            "MP" => return self.begin_marked("Op_MP", args, false),
            "DP" => return self.begin_marked("Op_DP", args, false),
            "G" => return self.device("Op_G_stroke", "DeviceGray", true, args),
            "g" => return self.device("Op_g_fill", "DeviceGray", false, args),
            "RG" => return self.device("Op_RG_stroke", "DeviceRGB", true, args),
            "rg" => return self.device("Op_rg_fill", "DeviceRGB", false, args),
            "K" => return self.device("Op_K_stroke", "DeviceCMYK", true, args),
            "k" => return self.device("Op_k_fill", "DeviceCMYK", false, args),
            "CS" => return self.select(true, args),
            "cs" => return self.select(false, args),
            "SCN" => return self.pattern("Op_SCN_stroke", true, args),
            "scn" => return self.pattern("Op_scn_fill", false, args),
            "SC" | "sc" => {
                if !self.state.colors {
                    return;
                }
                if name == "SC" { "Op_SC_stroke" } else { "Op_sc_fill" }
            }
            "Tj" => return self.show("Op_Tj", args),
            "TJ" => return self.show("Op_TJ_Big", args),
            "'" => return self.show("Op_Quote", args),
            "\"" => return self.show("Op_DoubleQuote", args),
            "Tr" => {
                let mode = args.first().filter(|a| is(Some(a), Kind::Int)).and_then(Obj::integer).map(|m| m as i32);
                self.state.mode = mode.filter(|m| (0..8).contains(m)).unwrap_or(0);
                "Op_Tr"
            }
            "Tf" => {
                self.state.font = first_name(&args).and_then(|n| self.handler.font(&n, self.cx));
                "Op_Tf"
            }
            "d1" => {
                self.state.colors = false;
                "Op_d1"
            }
            "b" => return self.paint("Op_b_closepath_fill_stroke", true, true, args),
            "B" => return self.paint("Op_B_fill_stroke", true, true, args),
            "b*" => return self.paint("Op_bstar_closepath_eofill_stroke", true, true, args),
            "B*" => return self.paint("Op_BStar_eofill_stroke", true, true, args),
            "f" => return self.paint("Op_f_fill", true, false, args),
            "F" => return self.paint("Op_F_fill_obsolete", true, false, args),
            "f*" => return self.paint("Op_FStar", true, false, args),
            "s" => return self.paint("Op_s_close_stroke", false, true, args),
            "S" => return self.paint("Op_S_stroke", false, true, args),
            "n" => {
                self.clear.fill_space = None;
                self.clear.stroke_space = None;
                "Op_n"
            }
            "sh" => {
                if self.state.colors {
                    let shading = last_name(&args).and_then(|n| self.handler.shading(&n));
                    let nodes = shading.iter().map(|(o, r)| shading_node(o, Some(r))).collect();
                    self.push("Op_sh", args, More::Linked("shading", nodes));
                }
                self.transparent |= self.clear.base() || self.clear.fill < 1.0;
                return;
            }
            "Q" => {
                if let Some(s) = self.states.pop() {
                    self.state = s;
                }
                if let Some(c) = self.clears.pop() {
                    self.clear = c;
                }
                "Op_Q_grestore"
            }
            "q" => {
                self.states.push(self.state.clone());
                self.clears.push(self.clear.clone());
                return self.push("Op_q_gsave", args, More::Nesting(self.states.len()));
            }
            "Do" => return self.external(args),
            _ => {
                self.push("Op_Undefined", args, More::Nothing);
                // Only a lone `EI` gets here with a name that paints.
                if name == "EI" {
                    self.transparent |= self.clear.base() || self.clear.fill < 1.0;
                }
                return;
            }
        };
        self.push(kind, args, More::Nothing);
    }

    fn external(&mut self, args: Vec<Obj>) {
        // Java looks for the structure element first, and fails where the tree of them is a loop.
        let mcid = self.marked.last().and_then(|m| m.inherited_mcid());
        self.content.parents.element(mcid, self.cx);
        let found = last_name(&args).and_then(|n| self.handler.xobject(&n));
        let object = found.map(|x| External::new(&x, self.handler, &self.state, self.cx));
        let nodes = object.iter().map(|o| o.node()).collect();
        if let Some(o) = object {
            self.clear.object = Some(Rc::new(o));
        }
        self.push("Op_Do", args, More::Linked("xObject", nodes));
        let c = &self.clear;
        let clear = c.base() || c.fill < 1.0 || c.object.as_ref().is_some_and(|o| o.is_transparent(self.cx));
        self.transparent |= clear;
    }

    /// `checkAFKey`: marked content may name the files that belong to it.
    fn associate(&mut self, args: &[Obj]) {
        if self.cx.part3()
            && let [.., Obj::Name(tag), Obj::Name(properties)] = args
            && &**tag == "AF"
            && let Some(p) = self.handler.properties(properties)
        {
            crate::files::associate(&p, self.cx);
        }
    }
}

/// `GFPDTilingPattern`.
pub struct Pattern {
    object: Obj,
    content: Rc<Content>,
}

impl Pattern {
    pub fn new(space: &SpaceRef, handler: &Rc<Handler>, state: Option<&State>, cx: &Rc<Ctx>) -> NodeRef {
        debug_assert!(matches!(space.kind, SpaceKind::Tiling));
        let handler = handler.extended(Resources::of(&space.object));
        let initial = state.and_then(|s| s.initial.clone());
        let start = initial.unwrap_or_else(|| Rc::new(RefCell::new(State::new(&handler, cx))));
        {
            let mut start = start.borrow_mut();
            if let Some(under) = state.and_then(|s| s.fill_under.clone()) {
                start.fill = Some(under);
            }
            if let Some(under) = state.and_then(|s| s.stroke_under.clone()) {
                start.stroke = Some(under);
            }
            if space.is_uncolored() {
                start.colors = false;
            }
        }
        let state = start.borrow().clone();
        let content = Content::new(space.object.clone(), handler, Some(state), Parents::of(&space.object));
        Rc::new(Pattern { object: space.object.clone(), content })
    }
}

impl Node for Pattern {
    fn kind(&self) -> &'static str {
        "PDTilingPattern"
    }
    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDTilingPattern")
    }
    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        // Java reads the stream here, for whether it is transparent.
        self.content.operators(cx);
        vec![self.content.clone()]
    }
    fn is_transparent(&self, cx: &Rc<Ctx>) -> bool {
        self.content.is_transparent(cx)
    }
}
