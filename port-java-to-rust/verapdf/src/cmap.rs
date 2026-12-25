//! Character maps: `org.verapdf.pd.font.cmap`.

use crate::cos::{Fault, Key, Obj, Tok, io};
use crate::ctx::Ctx;
use crate::postscript::{Item, Machine, Parser};
use crate::tables::tables;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::io::Read;
use std::rc::Rc;

type Res<T> = Result<T, Fault>;

struct Codes {
    from: Vec<u8>,
    to: Vec<u8>,
}

struct Span {
    from: i32,
    to: i32,
    cid: i32,
    /// Every code of it stands for the same one.
    fixed: bool,
}

impl Span {
    fn cid(&self, code: i32) -> i32 {
        match code {
            c if c < self.from || c > self.to => -1,
            _ if self.fixed => self.cid,
            c => self.cid.wrapping_add(c).wrapping_sub(self.from),
        }
    }
}

struct Texts {
    from: i64,
    to: i64,
    length: usize,
    first: i64,
}

pub struct CMap {
    pub mode: i32,
    codes: Vec<Codes>,
    shortest: i32,
    /// Looked through from the end.
    cids: Vec<Rc<Span>>,
    notdef: Vec<Rc<Span>>,
    unicode: HashMap<i32, String>,
    ranges: Vec<Texts>,
}

impl Default for CMap {
    fn default() -> CMap {
        CMap { mode: 0, codes: Vec::new(), shortest: i32::MAX, cids: Vec::new(), notdef: Vec::new(), unicode: HashMap::new(), ranges: Vec::new() }
    }
}

pub type Shared = Rc<RefCell<CMap>>;

impl Codes {
    fn new(from: Vec<u8>, to: Vec<u8>) -> Codes {
        if from.len() != to.len() || from.iter().zip(&to).any(|(a, b)| a > b) {
            return Codes { from: Vec::new(), to: Vec::new() };
        }
        Codes { from, to }
    }

    fn fits(&self, code: &[u8]) -> bool {
        code.iter().enumerate().all(|(i, c)| (self.from[i]..=self.to[i]).contains(c))
    }

    fn overlaps(&self, other: &Codes) -> bool {
        let n = self.from.len().min(other.from.len());
        (0..n).all(|i| other.from[i] <= self.to[i] && other.to[i] >= self.from[i])
    }
}

fn number(bytes: &[u8]) -> i64 {
    let n = bytes.len();
    let place = |i: usize| ((n - i - 1) * 8) as u32;
    bytes.iter().enumerate().fold(0, |r, (i, &b)| i64::wrapping_add(r, i64::from(b).wrapping_shl(place(i))))
}

fn utf16(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect();
    if bytes.len() % 2 == 1 {
        units.push(0xFFFD);
    }
    String::from_utf16_lossy(&units)
}

impl Texts {
    fn text(&self, code: i32) -> String {
        let n = (i64::from(code) - self.from).wrapping_add(self.first);
        let bytes: Vec<u8> = (0..self.length).rev().map(|i| (n >> (8 * i).min(63)) as u8).collect();
        if bytes.windows(2).any(|w| matches!(w, [0xFF, 0xFE] | [0xFE, 0xFF])) {
            return "\u{FFFE}".into();
        }
        if bytes[0] == 0 { char::from(bytes[self.length - 1]).into() } else { utf16(&bytes) }
    }
}

impl CMap {
    fn find(&self, code: i32) -> Option<i32> {
        self.cids.iter().rev().chain(&self.notdef).map(|s| s.cid(code)).find(|&c| c != -1)
    }

    pub fn cid(&self, code: i32) -> i32 {
        self.find(code).unwrap_or(0)
    }

    pub fn contains(&self, code: i32) -> bool {
        self.find(code).is_some()
    }

    pub fn unicode(&self, code: i32) -> Option<String> {
        let wide = i64::from(code);
        self.unicode.get(&code).cloned().or_else(|| self.ranges.iter().find(|r| wide >= r.from && wide <= r.to).map(|r| r.text(code)))
    }

    pub fn greatest_cid(&self) -> i32 {
        let last = |s: &Rc<Span>| s.cid.wrapping_add(s.to).wrapping_sub(s.from);
        self.cids.iter().map(last).fold(0, i32::max)
    }

    /// `getCodeFromStream`.
    pub fn code(&self, text: &[u8], pos: &mut usize) -> Res<i32> {
        let mut code = Vec::new();
        let mut before = self.shortest;
        for i in 0..5 {
            code.push(text.get(*pos).copied().unwrap_or(0xFF));
            *pos = text.len().min(*pos + 1);
            if self.codes.iter().any(|c| c.from.len() == code.len() && c.fits(&code)) {
                let n = number(&code) as i32;
                if n != -1 {
                    return Ok(n);
                }
            }
            let mut shortest = i32::MAX;
            for c in &self.codes {
                let length = c.from.len();
                if c.fits(&code[..length.min(code.len())]) {
                    if length < code.len() {
                        // `isPartialMatch` throws here, and the others are not looked at.
                        break;
                    }
                    shortest = shortest.min(length as i32);
                }
            }
            if shortest == i32::MAX && !self.codes.is_empty() {
                let skip = i64::from(before) - i - 1;
                if skip < 0 || skip > i64::from(i32::MAX) - 8 {
                    return Err(Fault::Fatal("NegativeArraySizeException".into()));
                }
                *pos = text.len().min(*pos + skip as usize);
                return Ok(0);
            }
            before = shortest;
        }
        Ok(0)
    }

    /// `useCMap`.
    fn take(&mut self, other: &CMap) {
        self.cids.splice(0..0, other.cids.iter().cloned());
        self.notdef.extend(other.notdef.iter().cloned());
        self.codes.extend(other.codes.iter().map(|c| Codes { from: c.from.clone(), to: c.to.clone() }));
        self.unicode.extend(other.unicode.iter().map(|(c, t)| (*c, t.clone())));
    }
}

/// `CMapParser`.
struct Reader<'a> {
    p: Parser,
    machine: Machine,
    map: CMap,
    last: Option<String>,
    cx: &'a Rc<Ctx>,
}

impl Reader<'_> {
    fn read(mut self) -> Res<CMap> {
        self.p.lex.form_feeds = true;
        self.p.lex.skip_spaces(true);
        let mut next = self.p.next()?;
        while self.p.lex.token.kind != Tok::Eof {
            self.object(&next)?;
            next = self.p.next()?;
        }
        self.map.mode = self.machine.dict.get("WMode").and_then(Item::integer).unwrap_or(0) as i32;
        Ok(self.map)
    }

    fn object(&mut self, object: &Item) -> Res<()> {
        match object {
            Item::Int(_) => {
                let count = self.p.lex.token.integer as i32;
                let next = self.p.next()?;
                if self.p.lex.token.kind != Tok::Keyword || !self.list(count)? {
                    self.machine.execute(object)?;
                    self.machine.execute(&next)?;
                }
                Ok(())
            }
            Item::Name(_) | Item::Operator(_) if self.p.lex.token.value == b"usecmap" => {
                let used = self.last.as_ref().and_then(|n| predefined(n, self.cx));
                if let Some(used) = used {
                    self.map.take(&used.borrow());
                }
                Ok(())
            }
            Item::Name(n) | Item::Operator(n) => {
                self.machine.execute(object)?;
                self.last = Some(n.to_string());
                Ok(())
            }
            _ => self.machine.execute(object),
        }
    }

    fn list(&mut self, count: i32) -> Res<bool> {
        let word = self.p.lex.token.text();
        let Some(kind) = word.strip_prefix("begin") else { return Ok(false) };
        for _ in 0..count {
            match kind {
                "codespacerange" => {
                    let codes = Codes::new(self.hex()?, self.hex()?);
                    if !self.map.codes.iter().any(|c| c.overlaps(&codes)) {
                        self.map.shortest = self.map.shortest.min(codes.from.len() as i32);
                        self.map.codes.push(codes);
                    }
                }
                "cidrange" | "notdefrange" => {
                    let (from, to) = (number(&self.hex()?) as i32, number(&self.hex()?) as i32);
                    let span = Rc::new(Span { from, to, cid: self.integer()?, fixed: kind == "notdefrange" });
                    if kind == "cidrange" { &mut self.map.cids } else { &mut self.map.notdef }.push(span);
                }
                "cidchar" | "notdefchar" => {
                    let code = number(&self.hex()?) as i32;
                    let span = Rc::new(Span { from: code, to: code, cid: self.integer()?, fixed: true });
                    if kind == "cidchar" { &mut self.map.cids } else { &mut self.map.notdef }.push(span);
                }
                "bfchar" => {
                    let code = number(&self.hex()?) as i32;
                    let text = self.text()?;
                    self.map.unicode.insert(code, text);
                }
                "bfrange" => self.range()?,
                _ => return Ok(false),
            }
        }
        self.p.lex.next()?;
        Ok(true)
    }

    fn hex(&mut self) -> Res<Vec<u8>> {
        self.p.lex.next()?;
        if self.p.lex.token.kind == Tok::Hex { Ok(self.p.lex.token.value.clone()) } else { io("CMap contains invalid entry") }
    }

    fn integer(&mut self) -> Res<i32> {
        self.p.lex.next()?;
        if self.p.lex.token.kind == Tok::Integer { Ok(self.p.lex.token.integer as i32) } else { io("CMap contains invalid entry") }
    }

    fn text(&mut self) -> Res<String> {
        self.p.lex.next()?;
        let t = &self.p.lex.token;
        match (t.kind, &t.value[..]) {
            (Tok::Name, _) => Ok(t.text()),
            (Tok::Hex, [one]) => Ok(char::from(*one).into()),
            (Tok::Hex, [0xFF, 0xFE]) => Ok("\u{FFFE}".into()),
            (Tok::Hex, all) => Ok(utf16(all)),
            _ => io("CMap contains invalid entry in bfchar"),
        }
    }

    fn range(&mut self) -> Res<()> {
        let from = self.hex()?;
        let to = range_end(&self.hex()?, &from);
        let from = number(&from);
        self.p.lex.next()?;
        if self.p.lex.token.kind == Tok::OpenArray {
            for i in from..=to {
                let text = self.text()?;
                self.map.unicode.insert(i as i32, text);
            }
            return self.p.lex.next();
        }
        let first = &self.p.lex.token.value;
        if !first.is_empty() {
            self.map.ranges.push(Texts { from, to, length: first.len(), first: number(first) });
        }
        Ok(())
    }
}

/// `getBfrangeEndFromBytes`: only the last byte may be another one.
fn range_end(to: &[u8], from: &[u8]) -> i64 {
    let n = to.len().max(from.len());
    let at = |b: &[u8], i: usize| (i + b.len()).checked_sub(n).map_or(0, |i| i32::from(b[i]));
    if n == 0 {
        return 0;
    }
    (0..n).fold(0i64, |r, i| {
        let b = if i + 1 < n { at(from, i) } else { at(to, i) };
        r.wrapping_add(i64::from(b.wrapping_shl(((n - i - 1) * 8) as u32)))
    })
}

/// `CMapFactory.getCMap`: a map that cannot be read is empty.
fn read(name: String, data: Rc<[u8]>, cx: &Rc<Ctx>) -> Shared {
    if let Some(m) = cx.fonts.maps.borrow().get(&name) {
        return m.clone();
    }
    let reader = Reader { p: Parser::new(data), machine: Machine::default(), map: CMap::default(), last: None, cx };
    let map = reader.read().unwrap_or_else(|e| {
        if let Fault::Fatal(why) = e {
            cx.fail(&why);
        }
        CMap::default()
    });
    let map = Rc::new(RefCell::new(map));
    cx.fonts.maps.borrow_mut().insert(name, map.clone());
    map
}

fn predefined(name: &str, cx: &Rc<Ctx>) -> Option<Shared> {
    if let Some(m) = cx.fonts.maps.borrow().get(name) {
        return Some(m.clone());
    }
    let mut rest: &[u8] = include_bytes!("../data/cmaps.bin");
    loop {
        let (length, tail) = rest.split_at_checked(2)?;
        let (this, tail) = tail.split_at_checked(usize::from(u16::from_be_bytes([length[0], length[1]])))?;
        let (length, tail) = tail.split_at_checked(4)?;
        let (packed, tail) = tail.split_at_checked(u32::from_be_bytes(length.try_into().ok()?) as usize)?;
        if this == name.as_bytes() {
            let mut data = Vec::new();
            flate2::read::ZlibDecoder::new(packed).read_to_end(&mut data).ok()?;
            return Some(read(name.to_string(), data.into(), cx));
        }
        rest = tail;
    }
}

/// `PDCMap`.
pub struct Map {
    pub object: Obj,
    file: OnceCell<Option<Shared>>,
    used: OnceCell<Option<Rc<Map>>>,
}

impl Map {
    pub fn new(object: Obj) -> Map {
        Map { object, file: OnceCell::new(), used: OnceCell::new() }
    }

    pub fn named(name: &str) -> Map {
        Map::new(Obj::name_of(name))
    }

    pub fn name(&self) -> Option<String> {
        if let Some(n) = self.object.name() {
            return Some(n);
        }
        let name = if self.object.is_stream() { self.object.key("CMapName") } else { Obj::Empty };
        if name.is_empty() { Some(String::new()) } else { name.string() }
    }

    pub fn used(&self) -> Option<&Rc<Map>> {
        let used = || Some(self.object.key("UseCMap")).filter(|u| !u.is_empty()).map(|u| Rc::new(Map::new(u)));
        self.used.get_or_init(used).as_ref()
    }

    pub fn file(&self, cx: &Rc<Ctx>) -> Option<Shared> {
        self.read(&mut Vec::new(), cx)
    }

    fn read(&self, met: &mut Vec<Key>, cx: &Rc<Ctx>) -> Option<Shared> {
        if let Some(f) = self.file.get() {
            return f.clone();
        }
        let file = match (self.object.stream(), self.object.name()) {
            (Some(s), _) => Some(read(stream_name(&self.object), s.data(), cx)),
            (_, Some(name)) => predefined(&name, cx),
            _ => None,
        };
        let _ = self.file.set(file.clone());
        if let (Some(file), Some(used)) = (&file, self.used()) {
            if let Some(key) = self.object.ref_key() {
                if met.contains(&key) {
                    cx.fail("LoopedException: Loop inside CMap");
                    return None;
                }
                met.push(key);
            }
            if let Some(other) = used.read(met, cx).filter(|o| !Rc::ptr_eq(o, file)) {
                file.borrow_mut().take(&other.borrow());
            }
        }
        file
    }

    pub fn unicode(&self, code: i32, cx: &Rc<Ctx>) -> Option<String> {
        let found = self.file(cx)?.borrow().unicode(code);
        found.or_else(|| cx.deeper(|| self.used()?.unicode(code, cx)))
    }

    /// Registry, ordering and supplement.
    pub fn system(&self, cx: &Rc<Ctx>) -> (Option<String>, Option<String>, Option<i64>) {
        if let Some(name) = self.object.name() {
            let c = tables().collection(&name, cx.flavour);
            return (c.map(|c| c.0.into()), c.map(|c| c.1.into()), c.map(|c| c.2));
        }
        let mut info = self.object.key("CIDSystemInfo");
        if info.array().is_some() {
            info = info.at(0);
        }
        if !info.is_dict() {
            return (None, None, None);
        }
        (info.string_key("Registry"), info.string_key("Ordering"), info.integer_key("Supplement"))
    }
}

/// `getCMapID` of a stream.
pub fn stream_name(stream: &Obj) -> String {
    format!("CMap {:?}", stream.direct().object_key())
}

/// `CMapFile`, as the font node asks for it.
pub fn of_stream(stream: &Obj, cx: &Rc<Ctx>) -> Option<Shared> {
    stream.stream().map(|s| read(stream_name(stream), s.data(), cx))
}
