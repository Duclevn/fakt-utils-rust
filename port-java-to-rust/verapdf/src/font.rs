//! Fonts and the glyphs shown with them: `org.verapdf.pd.font` and `GFPDFont`, `GFGlyph` and their like.

use crate::cff::Cff;
use crate::cmap::{Map, Shared, of_stream};
use crate::content::{Content, Marked, Parents, Shown, State};
use crate::cos::{Dict, Fault, Kind, Obj, ObjectParser, Tok, unicode_name};
use crate::ctx::{Ctx, object_id};
use crate::engine::{Node, NodeRef, Nodes};
use crate::expr::Val;
use crate::hash_order::{hash_order_in, string_hash};
use crate::model::{name_node, private_use};
use crate::program::{Inside, OpenType, Program};
use crate::resources::{Handler, Resources};
use crate::source::Source;
use crate::tables::{NOTDEF, tables};
use crate::truetype::{Keyed, Simple};
use crate::type1::Type1;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::{Rc, Weak};

type Held = Rc<RefCell<Program>>;

/// Font dictionary, font name, code, rendering mode, marked content and structure parents.
type GlyphKey = (String, i32, i32, Option<usize>, i32);

#[derive(Default)]
pub struct Cache {
    pub maps: RefCell<HashMap<String, Shared>>,
    programs: RefCell<HashMap<String, Held>>,
    /// The dictionaries of fonts, by whose place here they are told apart.
    dicts: RefCell<Vec<Rc<Dict>>>,
    nodes: RefCell<HashMap<(String, i32), Rc<FontNode>>>,
    glyphs: RefCell<HashMap<GlyphKey, NodeRef>>,
}

/// The result, or what Java goes on with after an `IOException`.
fn sure<T: Default>(r: Result<T, Fault>, after: T, cx: &Rc<Ctx>) -> T {
    match r {
        Ok(v) => v,
        Err(Fault::Io(_)) => after,
        Err(Fault::Fatal(why)) => {
            cx.fail(&why);
            T::default()
        }
    }
}

/// `getDifferencesFromCosEncoding`: codes and names, in the order they are put.
pub fn differences(encoding: &Obj) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let mut code = 0i32;
    for o in encoding.key("Differences").array().iter().flat_map(|a| a.iter()) {
        match o.kind() {
            Kind::Int => code = o.integer().unwrap_or(0) as i32,
            Kind::Name if code != -1 => {
                out.push((code, o.name().unwrap_or_default()));
                code = code.wrapping_add(1);
            }
            _ => {}
        }
    }
    out
}

/// `Encoding`.
#[derive(Default)]
struct Encoding {
    table: &'static [&'static str],
    differences: HashMap<i32, String>,
}

impl Encoding {
    fn name(&self, code: i32) -> Option<&str> {
        let at = usize::try_from(code).ok()?;
        match self.differences.get(&code) {
            Some(n) => Some(n),
            None if self.table.is_empty() => None,
            None => Some(self.table.get(at).unwrap_or(&NOTDEF)),
        }
    }
}

/// `CIDWArray`.
#[derive(Default)]
struct Widths {
    single: HashMap<i32, f64>,
    ranges: Vec<(i32, i32, f64)>,
}

impl Widths {
    fn read(w: &Obj, cx: &Rc<Ctx>) -> Widths {
        let mut out = Widths::default();
        let mut i = 0;
        while i < w.len() {
            let Some(first) = w.at(i).integer() else {
                cx.fail("NullPointerException");
                break;
            };
            let (first, next) = (first as i32, w.at(i + 1));
            i += 2;
            if next.kind() == Kind::Int {
                let Some(width) = w.at(i).real() else { break };
                out.ranges.push((first, next.integer().unwrap_or(0) as i32, width));
                i += 1;
            } else if let Some(list) = next.array() {
                for (n, width) in list.iter().enumerate().filter(|(_, o)| o.is_number()) {
                    out.single.insert(first.wrapping_add(n as i32), width.real().unwrap_or(0.0));
                }
            }
        }
        out
    }

    fn get(&self, cid: i32) -> Option<f64> {
        let in_range = || self.ranges.iter().find(|(a, b, _)| (*a..=*b).contains(&cid)).map(|r| r.2);
        self.single.get(&cid).copied().or_else(in_range)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Type1,
    TrueType,
    Type3,
    Type0,
    /// The font within a Type 0 font.
    Cid,
}

/// `PDFont`.
pub struct Font {
    sort: Sort,
    /// Of a Type 0 font the dictionary of the font within it, or nothing.
    dict: Obj,
    own: Obj,
    descriptor: Obj,
    name: Option<String>,
    /// The encoding of one of the fonts a reader has, which takes the place of a missing descriptor.
    metrics: Option<&'static str>,
    program: OnceCell<Option<Held>>,
    /// `isSuccessfullyParsed`: known once a node was made of this very font.
    parsed: Cell<bool>,
    to_unicode: OnceCell<Map>,
    encoding: OnceCell<Encoding>,
    map: Option<Rc<Map>>,
    file: Option<Shared>,
    ucs: OnceCell<Option<Map>>,
    widths: OnceCell<Option<Widths>>,
}

fn descendant(own: &Obj) -> Option<Obj> {
    Some(own.key("DescendantFonts").at(0)).filter(Obj::is_dict)
}

impl Font {
    fn new(sort: Sort, own: Obj, dict: Obj) -> Font {
        let name = match sort {
            Sort::Type3 => dict.name_key("Name"),
            _ => dict.name_key("BaseFont").map(|n| unicode_name(&n)),
        };
        let mut descriptor = dict.key("FontDescriptor");
        if !descriptor.is_dict() {
            descriptor = Obj::Empty;
        }
        let mut metrics = None;
        if sort == Sort::Type1 && descriptor.entries().is_empty() {
            metrics = name.as_deref().and_then(|n| tables().standard.get(n).copied());
        }
        Font {
            sort,
            dict,
            own,
            descriptor,
            name,
            metrics,
            program: OnceCell::new(),
            parsed: Cell::new(sort == Sort::Type3),
            to_unicode: OnceCell::new(),
            encoding: OnceCell::new(),
            map: None,
            file: None,
            ucs: OnceCell::new(),
            widths: OnceCell::new(),
        }
    }

    pub fn base_font(&self) -> Obj {
        self.dict.key("BaseFont")
    }

    /// `GFIDGenerator.generateID`, with a number for the dictionary where Java has its hash.
    fn id(&self, cx: &Rc<Ctx>) -> String {
        let mut dicts = cx.fonts.dicts.borrow_mut();
        let number = match self.own.direct() {
            Obj::Dict(d) => dicts.iter().position(|o| Rc::ptr_eq(o, &d)).unwrap_or_else(|| {
                dicts.push(d);
                dicts.len() - 1
            }),
            // The descendant that a Type 0 font does not have.
            _ => usize::MAX,
        };
        let name: String = self.name.as_deref().unwrap_or("null").chars().take(127).collect();
        format!("{number} {name}")
    }

    fn is_symbolic(&self) -> bool {
        match self.metrics {
            Some(encoding) => encoding == "FontSpecific",
            None => self.flag(3),
        }
    }

    fn flag(&self, bit: i32) -> bool {
        self.descriptor.integer_key("Flags").is_some_and(|f| f as i32 & 1 << (bit - 1) != 0)
    }

    fn encoding(&self) -> &Encoding {
        self.encoding.get_or_init(|| {
            let e = self.dict.key("Encoding");
            let (name, differences) = match e.kind() {
                Kind::Name => (e.name(), HashMap::new()),
                Kind::Dict => (e.name_key("BaseEncoding"), differences(&e).into_iter().collect()),
                _ => (None, HashMap::new()),
            };
            let mut table = tables().encoding(&name.unwrap_or_default());
            if table.is_empty() && self.metrics == Some("AdobeStandardEncoding") {
                table = tables().list("t.STANDARD_ENCODING");
            }
            Encoding { table, differences }
        })
    }

    /// `isSubset`: nothing where Java runs into an exception, and does without the program.
    fn is_subset(&self) -> Option<bool> {
        let name = self.name.as_ref()?;
        if !name.is_empty() && name.chars().all(|c| c == '+') {
            return None;
        }
        Some(name.split('+').next().unwrap_or_default().encode_utf16().count() == 6)
    }

    fn program(&self, cx: &Rc<Ctx>) -> Option<&Held> {
        self.program.get_or_init(|| self.find_program(cx)).as_ref()
    }

    fn find_program(&self, cx: &Rc<Ctx>) -> Option<Held> {
        if self.metrics.is_some() || self.sort == Sort::Type3 {
            return None;
        }
        let stream = |key: &str| Some(self.descriptor.key(key)).filter(Obj::is_stream);
        let map = || match &self.file {
            Some(f) => (Rc::as_ptr(f) as *const u8 as usize).to_string(),
            None => "null".to_string(),
        };
        let place = |o: &Obj| o.object_key().map_or("direct".to_string(), |k| format!("{k:?}"));
        let source = |file: &Obj| Source::of(file, cx.doc.source().len());
        let subtype = self.dict.name_key("Subtype");
        let is_type2 = subtype.as_deref() == Some("CIDFontType2");
        let encoding = self.dict.key("Encoding");
        let first = match self.sort {
            Sort::Type1 => stream("FontFile"),
            Sort::TrueType => stream("FontFile2"),
            _ => stream("FontFile2").filter(|_| is_type2),
        };
        let glyphs = self.dict.key("CIDToGIDMap");
        let (file, id, make): (Obj, String, Box<dyn FnOnce(&Obj) -> Program>) = if let Some(file) = first {
            match self.sort {
                Sort::Type1 => (file, "Type1".into(), Box::new(|f| Program::Type1(Type1::new(source(f).data)))),
                Sort::TrueType => {
                    let symbolic = self.is_symbolic();
                    let id = format!("TrueType {symbolic} {}", place(&encoding));
                    (file, id, Box::new(move |f| Program::TrueType(Simple::new(source(f), symbolic, encoding))))
                }
                _ => {
                    let id = format!("Keyed {} {}", map(), place(&glyphs));
                    (file, id, Box::new(move |f| Program::Keyed(Keyed::new(source(f), self.file.clone(), &glyphs))))
                }
            }
        } else {
            let file = stream("FontFile3")?;
            let kind = file.key("Subtype");
            if !matches!(kind.kind(), Kind::Name | Kind::Undefined | Kind::Null) && matches!(self.sort, Sort::Cid | Sort::Type0) {
                cx.fail("ClassCastException: the Subtype of a font program is no name");
                return None;
            }
            let subset = self.is_subset()?;
            let kind = kind.name();
            let is_cff = match self.sort {
                Sort::Type1 => kind.as_deref() == Some("Type1C"),
                Sort::TrueType => false,
                _ => kind.as_deref() == Some("CIDFontType0C"),
            };
            if is_cff {
                (file, format!("CFF {} {subset}", map()), Box::new(move |f| Program::Cff(Cff::new(source(f), self.file.clone(), subset))))
            } else if self.sort == Sort::TrueType || kind.as_deref() == Some("OpenType") {
                let is_truetype = self.sort == Sort::TrueType || (self.sort != Sort::Type1 && matches!(subtype.as_deref(), Some("TrueType")));
                let symbolic = self.is_symbolic();
                let id = format!("OpenType {} {} {symbolic} {} {subset}", map(), !is_truetype && !is_type2, place(&encoding));
                let is_keyed = is_type2 && self.sort != Sort::Type1 && self.sort != Sort::TrueType;
                let make = move |f: &Obj| {
                    let inside = if is_keyed {
                        Inside::Keyed(self.file.clone(), glyphs)
                    } else if is_truetype {
                        Inside::TrueType(symbolic, encoding)
                    } else {
                        Inside::Cff(self.file.clone(), subset)
                    };
                    Program::Open(OpenType::new(source(f), inside))
                };
                (file, id, Box::new(make))
            } else {
                return None;
            }
        };
        let id = file.object_key().map(|k| format!("{k:?} {id}"));
        if let Some(found) = id.as_ref().and_then(|id| cx.fonts.programs.borrow().get(id).cloned()) {
            return Some(found);
        }
        let made = Rc::new(RefCell::new(make(&file)));
        if let Some(id) = id {
            cx.fonts.programs.borrow_mut().insert(id, made.clone());
        }
        Some(made)
    }

    /// Reads the program for a node of this font, and tells whether that went well.
    fn parse(&self, cx: &Rc<Ctx>) -> bool {
        let Some(p) = self.program(cx) else { return self.parsed.get() && self.sort == Sort::Type3 };
        let mut p = p.borrow_mut();
        let read = if p.attempted() { Ok(()) } else { p.parse() };
        let ok = sure(read.map(|()| p.ok()), false, cx);
        self.parsed.set(ok);
        ok
    }

    /// `getProgramSubtype`.
    fn file_subtype(&self) -> Option<String> {
        let files = ["FontFile", "FontFile2", "FontFile3"].map(|k| self.descriptor.key(k));
        files.into_iter().find(Obj::is_stream).filter(|_| self.metrics.is_none())?.name_key("Subtype")
    }

    fn cid(&self, code: i32) -> i32 {
        self.file.as_ref().map_or(0, |f| f.borrow().cid(code))
    }

    /// `getDefaultWidth`.
    fn default_width(&self) -> f64 {
        match self.sort {
            Sort::Type0 | Sort::Cid => Some(self.dict.key("DW")).filter(Obj::is_number).and_then(|w| w.real()).unwrap_or(1000.0),
            _ => self.descriptor.key("MissingWidth").real().unwrap_or(0.0),
        }
    }

    /// The width in the font dictionary, 0 where there is none.
    fn width(&self, code: i32, cx: &Rc<Ctx>) -> f64 {
        if matches!(self.sort, Sort::Type0 | Sort::Cid) {
            let w = self.dict.key("W");
            let widths = self.widths.get_or_init(|| w.array().map(|_| Widths::read(&w, cx)));
            return widths.as_ref().and_then(|w| w.get(self.cid(code))).unwrap_or_else(|| self.default_width());
        }
        if ["Widths", "FirstChar", "LastChar"].iter().all(|k| self.dict.known(k)) {
            let (Some(first), Some(last)) = (self.dict.integer_key("FirstChar"), self.dict.integer_key("LastChar")) else {
                cx.fail("NullPointerException");
                return 0.0;
            };
            let widths = self.dict.key("Widths");
            if widths.len() > 0 && (first as i32..=last as i32).contains(&code) {
                return widths.at(code.wrapping_sub(first as i32) as usize).real().unwrap_or(0.0);
            }
        }
        self.default_width()
    }

    fn program_width(&self, code: i32, cx: &Rc<Ctx>) -> f64 {
        let width = match (self.sort, self.program(cx)) {
            (Sort::Type3, _) => type3_width(&self.char_proc(code, cx)).unwrap_or(-1.0),
            (_, None) => -1.0,
            (Sort::Type1, Some(p)) => {
                let p = p.borrow();
                let found = self.encoding().name(code).map_or_else(|| p.width(code), |n| p.width_of(n));
                sure(found, -1.0, cx)
            }
            (Sort::TrueType, Some(p)) => sure(p.borrow().width(code), -1.0, cx),
            (_, Some(p)) => {
                let p = p.borrow();
                let cid = self.cid(code);
                let found = p.named().filter(|_| cid != 0).map_or_else(|| p.width(code), |n| n.width_of_glyph(cid));
                sure(found, -1.0, cx)
            }
        };
        if width == -1.0 { self.default_width() } else { width.into() }
    }

    /// `glyphIsPresent`.
    fn has(&self, code: i32, cx: &Rc<Ctx>) -> bool {
        if self.sort == Sort::Type3 {
            return !self.char_proc(code, cx).is_empty();
        }
        let Some(p) = self.program(cx) else { return false };
        let p = p.borrow();
        let found = match self.sort {
            Sort::Type1 => self.encoding().name(code).map_or_else(|| p.has_code(code), |n| p.has_glyph(n)),
            Sort::TrueType => p.has_code(code),
            _ => {
                let cid = self.cid(code);
                p.named().filter(|_| cid != 0).map_or_else(|| p.has_code(code), |n| Ok(n.has_glyph(cid)))
            }
        };
        sure(found, false, cx)
    }

    fn char_procs(&self, cx: &Rc<Ctx>) -> Obj {
        let procs = self.dict.key("CharProcs");
        if !procs.has_dict() && !matches!(procs.kind(), Kind::Undefined | Kind::Null) {
            cx.fail("ClassCastException: CharProcs is no dictionary");
        }
        procs
    }

    fn char_proc(&self, code: i32, cx: &Rc<Ctx>) -> Obj {
        let procs = self.char_procs(cx);
        self.encoding().name(code).map(|n| procs.key(n)).unwrap_or_default()
    }

    /// `cMapToUnicode`.
    fn mapped(&self, code: i32, cx: &Rc<Ctx>) -> Option<String> {
        let map = self.to_unicode.get_or_init(|| Map::new(self.own.key("ToUnicode")));
        if map.name().is_some_and(|n| n.starts_with("Identity-")) {
            // Half of a surrogate pair is no character, and no test looks for one.
            return Some(char::from_u32(code as u32 & 0xFFFF).unwrap_or('\u{FFFD}').into());
        }
        map.unicode(code, cx)
    }

    fn unicode(&self, code: i32, cx: &Rc<Ctx>) -> Option<String> {
        if let Some(s) = self.mapped(code, cx) {
            return Some(s);
        }
        if matches!(self.sort, Sort::Type0 | Sort::Cid) {
            return self.unicode_by_collection(code, cx);
        }
        let mut name = self.encoding().name(code).map(str::to_string);
        if name.is_none()
            && let Some(p) = self.program(cx)
        {
            name = sure(p.borrow().glyph_name(code), None, cx);
        }
        let name = name?;
        // A blank stands for a glyph whose meaning is not looked into.
        tables().glyphs.get(&*name).cloned().or_else(|| tables().is_symbol(&name).then(|| " ".into()))
    }

    fn unicode_by_collection(&self, code: i32, cx: &Rc<Ctx>) -> Option<String> {
        let map = self.map.as_ref()?;
        let is_identity = matches!(map.name().as_deref(), Some("Identity-H" | "Identity-V"));
        let ucs = self.ucs.get_or_init(|| {
            if is_identity {
                let info = self.dict.key("CIDSystemInfo");
                let ordering = info.string_key("Ordering")?;
                let is_known = matches!(&*ordering, "Japan1" | "CNS1" | "GB1" | "Korea1" | "KR");
                let is_adobe = info.string_key("Registry").as_deref() == Some("Adobe");
                (is_known && is_adobe).then(|| Map::named(&format!("Adobe-{ordering}-UCS2")))
            } else {
                let (registry, ordering, _) = map.system(cx);
                let text = |s: Option<String>| s.unwrap_or_else(|| "null".into());
                let ucs = Map::named(&format!("{}-{}-UCS2", text(registry), text(ordering)));
                ucs.file(cx).is_some().then_some(ucs)
            }
        });
        let ucs = ucs.as_ref()?;
        if is_identity {
            return ucs.unicode(code, cx);
        }
        self.file.as_ref()?;
        let found = ucs.file(cx)?.borrow().unicode(self.cid(code));
        found
    }

    /// The name of a glyph as a rule sees it.
    fn glyph_name(&self, code: i32, cx: &Rc<Ctx>) -> Option<String> {
        let program = self.program(cx);
        if matches!(self.sort, Sort::Type0 | Sort::Cid) {
            return (program.is_some_and(|p| p.borrow().ok()) && !self.has(code, cx)).then(|| NOTDEF.into());
        }
        let is_truetype = self.sort == Sort::TrueType;
        if !(is_truetype && self.is_symbolic())
            && let Some(n) = self.encoding().name(code)
        {
            return Some(n.into());
        }
        if !is_truetype {
            return None;
        }
        let Some(p) = program.map(|p| p.borrow()) else { return (code == 0).then(|| NOTDEF.into()) };
        sure(p.glyph_name(code), None, cx).or_else(|| (!sure(p.has_code(code), true, cx)).then(|| NOTDEF.into()))
    }
}

/// `Type3CharProcParser`: the width that the operators `d0` or `d1` set.
fn type3_width(proc: &Obj) -> Option<f32> {
    let mut lex = crate::cos::Lexer::new(proc.stream()?.data());
    let mut width = -1.0;
    lex.next().ok()?;
    if matches!(lex.token.kind, Tok::Integer | Tok::Real) {
        width = lex.token.real;
    }
    let mut is_word = |skip: usize, word: &str| -> Option<bool> {
        for _ in 0..skip {
            lex.next().ok()?;
        }
        Some(lex.token.kind == Tok::Keyword && lex.token.text() == word)
    };
    (is_word(2, "d0")? || is_word(4, "d1")?).then_some(width as f32)
}

/// `PDFontFactory.getPDFont`.
pub fn get(raw: &Obj, cx: &Rc<Ctx>) -> Option<Rc<Font>> {
    if !raw.is_dict() {
        return None;
    }
    let sort = match raw.name_key("Subtype")?.as_str() {
        "Type1" | "MMType1" => Sort::Type1,
        "TrueType" => Sort::TrueType,
        "Type3" => Sort::Type3,
        "Type0" => Sort::Type0,
        _ => return None,
    };
    if sort != Sort::Type0 {
        return Some(Rc::new(Font::new(sort, raw.clone(), raw.clone())));
    }
    let mut font = Font::new(sort, raw.clone(), descendant(raw).unwrap_or_default());
    let map = raw.key("Encoding");
    if map.is_empty() {
        cx.fail("VeraPDFParserException: There is no Encoding entry in Type0 font dictionary");
        return None;
    }
    let map = Rc::new(Map::new(map));
    font.file = map.file(cx);
    font.map = Some(map);
    Some(Rc::new(font))
}

/// `FontFactory.parseFont`.
pub fn node(font: &Rc<Font>, mode: i32, handler: &Rc<Handler>, state: &State, cx: &Rc<Ctx>) -> NodeRef {
    let id = font.id(cx);
    if font.sort == Sort::Type3 {
        let glyphs = Glyphs { handler: handler.extended(Resources::of(&font.dict)), state: state.clone(), streams: OnceCell::new() };
        return Rc::new(FontNode { font: font.clone(), mode, parsed: true, id, inner: None, glyphs: Some(glyphs) });
    }
    let key = (id.clone(), mode);
    if let Some(n) = cx.fonts.nodes.borrow().get(&key) {
        return n.clone();
    }
    let mut inner = None;
    let parsed = if font.sort == Sort::Type0 {
        inner = descendant(&font.own).map(|d| {
            let mut cid = Font::new(Sort::Cid, d.clone(), d);
            cid.file = font.file.clone();
            if let Some(p) = font.program(cx) {
                cid.program = OnceCell::from(Some(p.clone()));
            }
            let (parsed, id) = (cid.parse(cx), cid.id(cx));
            Rc::new(FontNode { font: Rc::new(cid), mode, parsed, id, inner: None, glyphs: None })
        });
        let parsed = inner.as_ref().is_some_and(|i| i.parsed);
        font.parsed.set(parsed);
        parsed
    } else {
        font.parse(cx)
    };
    let made = Rc::new(FontNode { font: font.clone(), mode, parsed, id, inner, glyphs: None });
    cx.fonts.nodes.borrow_mut().insert(key, made.clone());
    made
}

/// What a Type 3 font draws with.
struct Glyphs {
    handler: Rc<Handler>,
    state: State,
    streams: OnceCell<Vec<(Rc<str>, Rc<Content>)>>,
}

/// `GFPDFont`.
struct FontNode {
    font: Rc<Font>,
    mode: i32,
    /// `fontProgramParsed`.
    parsed: bool,
    id: String,
    inner: Option<Rc<FontNode>>,
    glyphs: Option<Glyphs>,
}

/// As much of a `CIDSet` as Java looks at.
const LARGEST_SET: usize = 16384;

impl FontNode {
    fn has_file(&self, cx: &Rc<Ctx>) -> bool {
        self.parsed && self.font.program(cx).is_some()
    }

    /// `getcharSetListsAllGlyphs`.
    fn lists_glyphs(&self, cx: &Rc<Ctx>) -> bool {
        if !self.parsed {
            return false;
        }
        let mut listed = BTreeSet::new();
        if let Some(text) = self.font.descriptor.string_key("CharSet") {
            let bytes: Vec<u8> = text.encode_utf16().map(|c| u8::try_from(c).unwrap_or(b'?')).collect();
            let mut p = ObjectParser::new(bytes.into(), Weak::new(), false);
            loop {
                match p.next() {
                    Ok(Obj::Empty) => break,
                    Ok(o) => listed.extend(o.name()),
                    Err(e) => {
                        listed.clear();
                        sure::<()>(Err(e), (), cx);
                        break;
                    }
                }
            }
        }
        let Some(p) = self.font.program(cx) else { return false };
        let p = p.borrow();
        let there: BTreeSet<&str> = sure(p.glyphs(), Vec::new(), cx).into_iter().collect();
        let known = |a: &str, b: bool| a == NOTDEF || b;
        (listed.len() == there.len() || listed.len() + 1 == there.len())
            && listed.iter().all(|n| known(n, there.contains(&**n)))
            && there.iter().all(|n| known(n, listed.contains(*n)))
    }

    /// `getcidSetListsAllGlyphs`.
    fn lists_cids(&self, cx: &Rc<Ctx>) -> bool {
        if !self.parsed {
            return false;
        }
        let Some(set) = self.font.descriptor.key("CIDSet").stream() else { return true };
        let data = set.data();
        let set = &data[..data.len().min(LARGEST_SET)];
        let has = |cid: i32| set.get(cid as usize / 8).is_some_and(|b| b & 0x80 >> (cid % 8) != 0);
        let Some(p) = self.font.program(cx) else { return true };
        let p = p.borrow();
        p.cids().into_iter().all(|c| c == 0 || has(c)) && (1..set.len() as i32 * 8).all(|c| !has(c) || p.has_cid(c))
    }

    /// `getdifferencesAreUnicodeCompliant`.
    fn differences_comply(&self, cx: &Rc<Ctx>) -> bool {
        let Some(p) = self.font.program(cx) else { return true };
        if !self.parsed || !p.borrow().truetype().is_some_and(|t| t.base.map(3, 1)) {
            return false;
        }
        let names = self.font.dict.key("Encoding").key("Differences");
        names.array().is_none_or(|a| a.iter().filter_map(Obj::name).all(|n| tables().glyphs.contains_key(&*n)))
    }

    fn streams(&self, cx: &Rc<Ctx>) -> &[(Rc<str>, Rc<Content>)] {
        let Some(g) = &self.glyphs else { return &[] };
        g.streams.get_or_init(|| {
            let procs = self.font.char_procs(cx).entries();
            let hashes: Vec<i32> = procs.iter().map(|(n, _)| string_hash(n)).collect();
            let mut out = Vec::new();
            for i in hash_order_in(&hashes, procs.len()) {
                let (name, proc) = &procs[i];
                if proc.is_empty() {
                    continue;
                }
                let own = proc.known("Resources").then(|| g.handler.extended(Resources::new(proc.key("Resources"))));
                let handler = own.unwrap_or_else(|| g.handler.clone());
                out.push((name.clone(), Content::new(proc.clone(), handler, Some(g.state.clone()), Parents::of(&self.font.dict))));
            }
            out
        })
    }
}

impl Node for FontNode {
    fn kind(&self) -> &'static str {
        match self.font.sort {
            Sort::Type1 => "PDType1Font",
            Sort::TrueType => "PDTrueTypeFont",
            Sort::Type3 => "PDType3Font",
            Sort::Type0 => "PDType0Font",
            Sort::Cid => "PDCIDFont",
        }
    }

    fn id(&self) -> Option<String> {
        Some(self.id.clone())
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let f = &self.font;
        let is_type0 = f.sort == Sort::Type0;
        let is_simple = !is_type0 && f.sort != Sort::Cid;
        let encoding = || f.dict.key("Encoding");
        let info = |key: &str| f.dict.key("CIDSystemInfo").string_key(key);
        let map = || f.map.as_ref().map(|m| m.system(cx)).unwrap_or_default();
        Some(match name {
            "Type" => f.dict.name_key("Type").unwrap_or_default().into(),
            "Subtype" => f.own.name_key("Subtype").into(),
            "fontName" => f.name.clone().into(),
            "isSymbolic" => f.is_symbolic().into(),
            "isItalic" => f.flag(7).into(),
            "renderingMode" => i64::from(self.mode).into(),
            "fontFileSubtype" => f.file_subtype().into(),
            "containsFontFile" => self.has_file(cx).into(),
            "FirstChar" | "LastChar" if is_simple => f.dict.integer_key(name).into(),
            "Widths_size" if is_simple => f.dict.key("Widths").array().map(|a| a.iter().len()).into(),
            "Encoding" if is_simple => match encoding() {
                e if e.kind() == Kind::Name => e.name().into(),
                e => e.key("BaseEncoding").string().into(),
            },
            "containsDifferences" if is_simple => (encoding().is_dict() && encoding().known("Differences")).into(),
            "isStandard" if is_simple => {
                let is_standard = || f.name.as_deref().is_some_and(|n| tables().standard.contains_key(n));
                (f.sort == Sort::Type1 && f.program(cx).is_none() && is_standard()).into()
            }
            "CharSet" if f.sort == Sort::Type1 => f.descriptor.string_key("CharSet").into(),
            "charSetListsAllGlyphs" if f.sort == Sort::Type1 => self.lists_glyphs(cx).into(),
            "differencesAreUnicodeCompliant" if f.sort == Sort::TrueType => self.differences_comply(cx).into(),
            "CIDToGIDMap" if f.sort == Sort::Cid => match f.dict.key("CIDToGIDMap") {
                m if m.is_stream() => "Custom".into(),
                m if m.name().as_deref() == Some("Identity") => "Identity".into(),
                _ => Val::Null,
            },
            "containsCIDSet" if f.sort == Sort::Cid => f.descriptor.key("CIDSet").is_stream().into(),
            "cidSetListsAllGlyphs" if f.sort == Sort::Cid => self.lists_cids(cx).into(),
            "cmapName" if is_type0 => f.map.as_ref().and_then(|m| m.name()).into(),
            "CIDFontRegistry" if is_type0 => info("Registry").into(),
            "CIDFontOrdering" if is_type0 => info("Ordering").into(),
            "CIDFontSupplement" if is_type0 => f.dict.key("CIDSystemInfo").integer_key("Supplement").unwrap_or(0).into(),
            "CMapRegistry" if is_type0 => map().0.into(),
            "CMapOrdering" if is_type0 => map().1.into(),
            "CMapSupplement" if is_type0 => map().2.unwrap_or(0).into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let f = &self.font;
        match name {
            "BaseFont" => f.name.iter().flat_map(|n| name_node("CosUnicodeName", &Obj::name_of(n))).collect(),
            "fontFile" if f.sort == Sort::TrueType && self.has_file(cx) => vec![Rc::new(FileNode(f.clone()))],
            "DescendantFonts" => self.inner.iter().map(|i| i.clone() as NodeRef).collect(),
            "Encoding" => f.map.iter().map(|m| Rc::new(MapNode("PDCMap", m.clone())) as NodeRef).collect(),
            "charStrings" => self.streams(cx).iter().map(|(_, s)| s.clone() as NodeRef).collect(),
            _ => Vec::new(),
        }
    }

    fn glyphs_transparent(&self, codes: &[u8], cx: &Rc<Ctx>) -> bool {
        let streams = self.streams(cx);
        let mut found = false;
        for &code in codes {
            // Java takes the byte as a signed one, and there is no name for a negative code.
            let name = self.font.encoding().name((code as i8).into());
            if let Some((_, s)) = streams.iter().find(|(n, _)| Some(&**n) == name) {
                found |= s.is_transparent(cx);
            }
        }
        found
    }
}

/// `GFTrueTypeFontProgram`.
struct FileNode(Rc<Font>);

impl Node for FileNode {
    fn kind(&self) -> &'static str {
        "TrueTypeFontProgram"
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let p = self.0.program(cx)?.borrow();
        let t = p.truetype()?;
        Some(match name {
            "isSymbolic" => t.symbolic.into(),
            "nrCmaps" => t.base.maps().into(),
            "cmap30Present" => t.base.map(3, 0).into(),
            "cmap31Present" => t.base.map(3, 1).into(),
            "cmap10Present" => t.base.map(1, 0).into(),
            _ => return None,
        })
    }
}

/// `GFPDCmap`.
struct MapNode(&'static str, Rc<Map>);

impl Node for MapNode {
    fn kind(&self) -> &'static str {
        self.0
    }

    fn id(&self) -> Option<String> {
        object_id(&self.1.object, self.0)
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "CMapName" => self.1.name().into(),
            "containsEmbeddedFile" => self.1.object.is_stream().into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        match name {
            "embeddedFile" if self.1.object.is_stream() => vec![Rc::new(MapFile(self.1.object.clone()))],
            "UseCMap" => self.1.used().map(|u| Rc::new(MapNode("PDReferencedCMap", u.clone())) as NodeRef).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

/// `GFCMapFile`.
struct MapFile(Obj);

impl Node for MapFile {
    fn kind(&self) -> &'static str {
        "CMapFile"
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let map = of_stream(&self.0, cx)?;
        let map = map.borrow();
        Some(match name {
            "WMode" => i64::from(map.mode).into(),
            "dictWMode" => i64::from(self.0.integer_key("WMode").unwrap_or(0) as i32).into(),
            "maximalCID" => i64::from(map.greatest_cid()).into(),
            _ => return None,
        })
    }
}

/// `GFGlyph`.
struct Glyph {
    cid: Option<i32>,
    name: Option<String>,
    unicode: Option<String>,
    mode: i32,
    present: Option<bool>,
    /// In the font dictionary and in the program.
    widths: Option<(f64, f64)>,
    marked: Option<Rc<Marked>>,
    parents: Parents,
    id: String,
}

impl Glyph {
    fn new(font: &Font, code: i32, shown: &Shown, id: String, cx: &Rc<Ctx>) -> Glyph {
        let is_type3 = font.sort == Sort::Type3;
        let is_valid = is_type3 || (font.parsed.get() && font.program(cx).is_some());
        let is_composite = font.sort == Sort::Type0;
        Glyph {
            present: is_valid.then(|| (code == 0 && !is_type3) || font.has(code, cx)),
            widths: is_valid.then(|| (font.width(code, cx), font.program_width(code, cx))),
            name: font.glyph_name(code, cx),
            unicode: if cx.flavour == "3b" { None } else { font.unicode(code, cx) },
            cid: is_composite.then(|| font.cid(code)),
            mode: shown.mode,
            marked: shown.marked.clone(),
            parents: shown.parents,
            id,
        }
    }

    fn marked_with(&self, key: &str, cx: &Rc<Ctx>) -> bool {
        self.marked.as_ref().is_some_and(|m| m.contains(key, &self.parents, cx))
    }
}

impl Node for Glyph {
    fn kind(&self) -> &'static str {
        if self.cid.is_some() { "CIDGlyph" } else { "Glyph" }
    }

    fn id(&self) -> Option<String> {
        Some(self.id.clone())
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "name" => self.name.clone().into(),
            "toUnicode" => self.unicode.clone().into(),
            "unicodePUA" => self.unicode.as_deref().is_some_and(private_use).into(),
            "renderingMode" => i64::from(self.mode).into(),
            "isGlyphPresent" => self.present.into(),
            "widthFromDictionary" => self.widths.map(|w| w.0).into(),
            "widthFromFontProgram" => self.widths.map(|w| w.1).into(),
            "actualTextPresent" => self.marked_with("ActualText", cx).into(),
            "altPresent" => self.marked_with("Alt", cx).into(),
            "isRealContent" => true.into(),
            "CID" => self.cid.map(i64::from).into(),
            _ => return None,
        })
    }
}

/// `getUsedGlyphs`.
pub fn glyphs(font: &Rc<Font>, strings: &[Vec<u8>], shown: &Shown, cx: &Rc<Ctx>) -> Nodes {
    let mut out = Vec::new();
    let id = font.id(cx);
    let parents = shown.parents.hash();
    for text in strings {
        let mut pos = 0;
        while pos < text.len() && cx.doc.failure().is_none() {
            let code = if font.sort == Sort::Type0 {
                let Some(map) = &font.file else { break };
                let code = map.borrow().code(text, &mut pos);
                sure(code, 0, cx)
            } else {
                pos += 1;
                text[pos - 1].into()
            };
            let key = (id.clone(), code, shown.mode, shown.marked.as_ref().map(|m| m.id()), parents);
            let known = cx.fonts.glyphs.borrow().get(&key).cloned();
            out.push(known.unwrap_or_else(|| {
                let name = font.name.as_deref().unwrap_or("null");
                let around = key.3.map(|m| m.to_string()).unwrap_or_default();
                let text = format!("{id} {name} {code} {} {around} {parents} false", shown.mode);
                let made: NodeRef = Rc::new(Glyph::new(font, code, shown, text, cx));
                cx.fonts.glyphs.borrow_mut().insert(key, made.clone());
                made
            }));
        }
    }
    out
}
