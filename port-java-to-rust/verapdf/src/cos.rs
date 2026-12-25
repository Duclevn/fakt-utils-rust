//! The objects of a PDF file as veraPDF reads them: `org.verapdf.cos` and `org.verapdf.parser`.
//!
//! The parser is its own, and not the one the rest of the program reads PDF files with, for a good part of PDF/A is
//! about how the file is written: the line ends around `stream`, one space in an object's header, an odd number of
//! hexadecimal digits.

use crate::hash_order::{hash_order, string_hash};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::{Rc, Weak};

/// An object's number and generation: `COSKey`.
pub type Key = (i32, i32);

/// `COSObject` with what it holds. A reference finds its object when asked, as the Java one does.
#[derive(Clone, Default)]
pub enum Obj {
    #[default]
    Empty,
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Rc<Text>),
    /// The name's bytes, each as the character of that number.
    Name(Rc<str>),
    Array(Rc<Array>),
    Dict(Rc<Dict>),
    Stream(Rc<Stream>),
    Ref(Key, Weak<Inner>),
}

/// `COSString`.
pub struct Text {
    pub bytes: Vec<u8>,
    pub hex: bool,
    pub hex_count: i64,
    pub only_hex: bool,
}

#[derive(Default)]
pub struct Array {
    pub items: Vec<Obj>,
    key: Cell<Option<Key>>,
}

#[derive(Default)]
pub struct Dict {
    entries: Vec<(Rc<str>, Obj)>,
    copied: bool,
    key: Cell<Option<Key>>,
}

pub struct Stream {
    pub dict: Dict,
    source: Rc<[u8]>,
    range: std::ops::Range<usize>,
    pub real_size: i64,
    pub stream_eol: bool,
    pub endstream_eol: bool,
    decoded: OnceCell<Rc<[u8]>>,
}

/// `COSObjType`, as far as the model asks for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Undefined,
    Null,
    Bool,
    Int,
    Real,
    Str,
    Name,
    Array,
    Dict,
    Stream,
}

impl Dict {
    pub fn get(&self, key: &str) -> Obj {
        self.entries.iter().find(|(k, _)| &**k == key).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    pub fn known(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| &**k == key)
    }

    /// `setKey`: nothing and `null` take the entry away.
    pub fn set(&mut self, key: &str, value: Obj) {
        if matches!(value, Obj::Empty | Obj::Null) {
            self.entries.retain(|(k, _)| &**k != key);
            return;
        }
        match self.entries.iter_mut().find(|(k, _)| &**k == key) {
            Some(e) => e.1 = value,
            None => self.entries.push((key.into(), value)),
        }
    }


    /// The entries in the order the Java `HashMap` gives them.
    pub fn ordered(&self) -> Vec<(Rc<str>, Obj)> {
        let hashes: Vec<i32> = self.entries.iter().map(|(k, _)| string_hash(k)).collect();
        hash_order(&hashes, self.copied).into_iter().map(|i| self.entries[i].clone()).collect()
    }
}

impl Stream {
    pub fn key(&self, key: &str) -> Obj {
        self.dict.get(key)
    }

    /// A stream that is not in the file.
    pub fn of(dict: Dict, data: Vec<u8>) -> Stream {
        let range = 0..data.len();
        Stream { dict, source: data.into(), range, real_size: 0, stream_eol: true, endstream_eol: true, decoded: OnceCell::new() }
    }

    pub fn raw(&self) -> &[u8] {
        &self.source[self.range.clone()]
    }

    /// `getData(DECODE)`, kept for the next reader.
    pub fn data(&self) -> Rc<[u8]> {
        self.decoded.get_or_init(|| crate::filters::decode(self).into()).clone()
    }
}

impl Obj {
    pub fn name_of(s: &str) -> Obj {
        Obj::Name(s.into())
    }

    pub fn array_of(items: Vec<Obj>) -> Obj {
        Obj::Array(Rc::new(Array { items, key: Cell::new(None) }))
    }

    pub fn dict_of(dict: Dict) -> Obj {
        Obj::Dict(Rc::new(dict))
    }

    /// `getDirect`: the object behind a reference, or the object.
    pub fn direct(&self) -> Obj {
        match self {
            Obj::Ref(key, doc) => match doc.upgrade() {
                // A reference to a reference is followed as Java's delegating calls do.
                Some(doc) => match Inner::object(&doc, *key) {
                    r @ Obj::Ref(k, _) if k != *key => doc.nested(|| r.direct()).unwrap_or_default(),
                    Obj::Ref(..) => Obj::Empty,
                    o => o,
                },
                None => Obj::Empty,
            },
            o => o.clone(),
        }
    }

    pub fn is_ref(&self) -> bool {
        matches!(self, Obj::Ref(..))
    }

    /// `COSObject.getKey()`: the key of a reference only.
    pub fn ref_key(&self) -> Option<Key> {
        if let Obj::Ref(k, _) = self { Some(*k) } else { None }
    }

    /// `getObjectKey()`: the key of a reference, or of the numbered object this is.
    pub fn object_key(&self) -> Option<Key> {
        match self {
            Obj::Ref(k, _) => Some(*k),
            Obj::Array(a) => a.key.get(),
            Obj::Dict(d) => d.key.get(),
            Obj::Stream(s) => s.dict.key.get(),
            _ => None,
        }
    }

    pub fn kind(&self) -> Kind {
        match self.direct() {
            Obj::Empty | Obj::Ref(..) => Kind::Undefined,
            Obj::Null => Kind::Null,
            Obj::Bool(_) => Kind::Bool,
            Obj::Int(_) => Kind::Int,
            Obj::Real(_) => Kind::Real,
            Obj::Str(_) => Kind::Str,
            Obj::Name(_) => Kind::Name,
            Obj::Array(_) => Kind::Array,
            Obj::Dict(_) => Kind::Dict,
            Obj::Stream(_) => Kind::Stream,
        }
    }

    /// `empty()`: nothing at all. A reference is not empty, whatever it leads to.
    pub fn is_empty(&self) -> bool {
        matches!(self, Obj::Empty)
    }

    pub fn is_null(&self) -> bool {
        self.kind() == Kind::Null
    }

    pub fn is_dict(&self) -> bool {
        self.kind() == Kind::Dict
    }

    pub fn is_stream(&self) -> bool {
        self.kind() == Kind::Stream
    }

    /// `isDictionaryBased`.
    pub fn has_dict(&self) -> bool {
        matches!(self.kind(), Kind::Dict | Kind::Stream)
    }

    pub fn is_number(&self) -> bool {
        matches!(self.kind(), Kind::Int | Kind::Real)
    }

    pub fn key(&self, key: &str) -> Obj {
        match self.direct() {
            Obj::Dict(d) => d.get(key),
            Obj::Stream(s) => s.dict.get(key),
            _ => Obj::Empty,
        }
    }

    pub fn known(&self, key: &str) -> bool {
        match self.direct() {
            Obj::Dict(d) => d.known(key),
            Obj::Stream(s) => s.dict.known(key),
            _ => false,
        }
    }

    pub fn entries(&self) -> Vec<(Rc<str>, Obj)> {
        match self.direct() {
            Obj::Dict(d) => d.ordered(),
            Obj::Stream(s) => s.dict.ordered(),
            _ => Vec::new(),
        }
    }

    pub fn array(&self) -> Option<Rc<Array>> {
        if let Obj::Array(a) = self.direct() { Some(a) } else { None }
    }

    pub fn stream(&self) -> Option<Rc<Stream>> {
        if let Obj::Stream(s) = self.direct() { Some(s) } else { None }
    }

    pub fn text(&self) -> Option<Rc<Text>> {
        if let Obj::Str(s) = self.direct() { Some(s) } else { None }
    }

    /// `at`: the item, or nothing.
    pub fn at(&self, i: usize) -> Obj {
        self.array().and_then(|a| a.items.get(i).cloned()).unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.array().map_or(0, |a| a.items.len())
    }

    pub fn boolean(&self) -> Option<bool> {
        if let Obj::Bool(b) = self.direct() { Some(b) } else { None }
    }

    /// `getInteger`. A string answers with its length.
    pub fn integer(&self) -> Option<i64> {
        match self.direct() {
            Obj::Int(i) => Some(i),
            Obj::Real(r) => Some(r as i64),
            Obj::Str(s) => Some(s.bytes.len() as i64),
            _ => None,
        }
    }

    /// `getReal`. A string answers with its length.
    pub fn real(&self) -> Option<f64> {
        match self.direct() {
            Obj::Int(i) => Some(i as f64),
            Obj::Real(r) => Some(r),
            Obj::Str(s) => Some(s.bytes.len() as f64),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<String> {
        if let Obj::Name(n) = self.direct() { Some(n.to_string()) } else { None }
    }

    /// `getString`: of a string, or of a name.
    pub fn string(&self) -> Option<String> {
        match self.direct() {
            Obj::Str(s) => Some(s.string()),
            Obj::Name(n) => Some(n.to_string()),
            _ => None,
        }
    }

    /// `getStringKey`: a name does not count.
    pub fn string_key(&self, key: &str) -> Option<String> {
        self.key(key).text().map(|t| t.string())
    }

    pub fn name_key(&self, key: &str) -> Option<String> {
        self.key(key).name()
    }

    pub fn integer_key(&self, key: &str) -> Option<i64> {
        self.key(key).integer()
    }
}

/// `COSObject.equals`: a reference is only equal to a reference, and what they lead to is compared by its content.
pub fn same(a: &Obj, b: &Obj) -> bool {
    match (a.is_ref(), b.is_ref()) {
        (true, true) => alike(&a.direct(), &b.direct(), &mut Vec::new()),
        (false, false) => alike(a, b, &mut Vec::new()),
        _ => false,
    }
}

fn alike(a: &Obj, b: &Obj, met: &mut Vec<(usize, usize)>) -> bool {
    let address = |o: &Obj| match o {
        Obj::Array(a) => Rc::as_ptr(a) as usize,
        Obj::Dict(d) => Rc::as_ptr(d) as usize,
        Obj::Stream(s) => Rc::as_ptr(s) as usize,
        _ => 0,
    };
    let pair = (address(a), address(b));
    if pair.0 != 0 && (pair.0 == pair.1 || met.contains(&pair)) {
        return true;
    }
    met.push(pair);
    let values = |a: &Dict, b: &Dict, met: &mut Vec<_>, stream: bool| {
        a.entries.iter().filter(|(k, _)| !stream || !matches!(&**k, "Filter" | "DecodeParms" | "Length")).all(|(k, x)| {
            let y = b.get(k);
            x.is_ref() == y.is_ref() && alike(&x.direct(), &y.direct(), met)
        })
    };
    match (a, b) {
        (Obj::Empty, Obj::Empty) | (Obj::Null, Obj::Null) => true,
        (Obj::Bool(a), Obj::Bool(b)) => a == b,
        (Obj::Int(a), Obj::Int(b)) => a == b,
        (Obj::Real(a), Obj::Real(b)) => a.to_bits() == b.to_bits(),
        (Obj::Name(a), Obj::Name(b)) => a == b,
        (Obj::Str(a), Obj::Str(b)) => a.bytes == b.bytes && a.hex == b.hex && a.only_hex == b.only_hex && a.hex_count == b.hex_count,
        (Obj::Array(a), Obj::Array(b)) => {
            a.items.len() == b.items.len() && a.items.iter().zip(&b.items).all(|(x, y)| alike(&x.direct(), &y.direct(), met))
        }
        (Obj::Dict(a), Obj::Dict(b)) => a.entries.len() == b.entries.len() && values(a, b, met, false),
        (Obj::Stream(a), Obj::Stream(b)) => {
            values(&a.dict, &b.dict, met, true) && values(&b.dict, &a.dict, met, true) && a.raw() == b.raw()
        }
        _ => false,
    }
}

impl Array {
    pub fn iter(&self) -> std::slice::Iter<'_, Obj> {
        self.items.iter()
    }
}

/// `COSName.getUnicodeValue`: the bytes of the name read as UTF-8.
pub fn unicode_name(name: &str) -> String {
    let bytes: Vec<u8> = name.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

const PDF_DOC_18: [char; 8] = ['\u{2D8}', '\u{2C7}', '\u{2C6}', '\u{2D9}', '\u{2DD}', '\u{2DB}', '\u{2DA}', '\u{2DC}'];
const PDF_DOC_7F: [char; 34] = [
    '\u{FFFD}', '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{192}', '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}',
    '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{141}', '\u{152}', '\u{160}', '\u{178}',
    '\u{17D}', '\u{131}', '\u{142}', '\u{153}', '\u{161}', '\u{17E}', '\u{FFFD}', '\u{20AC}',
];

impl Text {
    pub fn new(bytes: Vec<u8>) -> Text {
        Text { bytes, hex: false, hex_count: 0, only_hex: true }
    }

    pub fn string(&self) -> String {
        match self.bytes.as_slice() {
            [0xFE, 0xFF, rest @ ..] => {
                let mut units: Vec<u16> = rest.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect();
                if rest.len() % 2 == 1 {
                    units.push(0xFFFD);
                }
                String::from_utf16_lossy(&units)
            }
            [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
            all => all
                .iter()
                .map(|&b| match b {
                    0x18..=0x1F => PDF_DOC_18[usize::from(b) - 0x18],
                    0x7F..=0xA0 => PDF_DOC_7F[usize::from(b) - 0x7F],
                    b => char::from(b),
                })
                .collect(),
        }
    }
}

pub fn is_space(c: i32) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(c: i32) -> bool {
    matches!(c, 37 | 40 | 41 | 47 | 60 | 62 | 91 | 93 | 123 | 125)
}

/// `CharTable.isTokenDelimiter`: white space or a delimiter.
pub fn ends_token(c: i32) -> bool {
    is_space(c) || is_delimiter(c)
}

fn is_digit(c: i32) -> bool {
    (48..58).contains(&c)
}

/// What the parser gives up with. `Io` is what the callers catch, `Fatal` a runtime exception nobody does.
#[derive(Debug, Clone)]
pub enum Fault {
    Io(String),
    Fatal(String),
}

type Res<T> = Result<T, Fault>;

pub fn io<T>(why: &str) -> Res<T> {
    Err(Fault::Io(why.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    None,
    Keyword,
    Integer,
    Real,
    Literal,
    Hex,
    Name,
    OpenArray,
    CloseArray,
    OpenDict,
    CloseDict,
    Eof,
    StartProc,
    EndProc,
}

/// `Token`: one, written over by the next, so that parts of the one before stay, as in Java.
pub struct Token {
    pub kind: Tok,
    pub keyword: &'static str,
    pub integer: i64,
    pub real: f64,
    pub value: Vec<u8>,
    pub only_hex: bool,
    pub hex_count: i64,
}

impl Token {
    pub fn text(&self) -> String {
        self.value.iter().map(|&b| char::from(b)).collect()
    }
}

const KEYWORDS: [&str; 13] = ["null", "true", "false", "stream", "endstream", "obj", "endobj", "R", "n", "f", "xref", "startxref", "trailer"];

/// `Math.round(double)`.
fn round(d: f64) -> i64 {
    (d + 0.5).floor() as i64
}

/// `BaseParser` over a whole piece of bytes. `read` past the end answers -1 and stays where it is.
pub struct Lexer {
    pub src: Rc<[u8]>,
    pub pos: usize,
    pub token: Token,
    /// PostScript, as in a calculator function or a character map.
    pub ps: bool,
    /// `#` in a name stands for itself.
    pub plain_names: bool,
    /// A form feed ends a comment.
    pub form_feeds: bool,
    /// `SeekableInputStream`: it is an error to read past the end.
    pub strict: bool,
    past_end: bool,
}

impl Lexer {
    pub fn new(src: Rc<[u8]>) -> Lexer {
        let token = Token { kind: Tok::None, keyword: "", integer: 0, real: 0.0, value: Vec::new(), only_hex: true, hex_count: 0 };
        Lexer { src, pos: 0, token, ps: false, plain_names: false, form_feeds: false, strict: false, past_end: false }
    }

    pub fn eof(&self) -> bool {
        self.pos == self.src.len()
    }

    pub fn peek(&self) -> i32 {
        self.src.get(self.pos).map_or(-1, |&b| i32::from(b))
    }

    /// `readByte`, with the byte as Java's signed one: -1 is the end, or the byte 255.
    pub fn byte(&mut self) -> i32 {
        let Some(&b) = self.src.get(self.pos) else {
            self.past_end = true;
            return -1;
        };
        self.pos += 1;
        i32::from(b as i8)
    }

    pub fn read(&mut self) -> i32 {
        let c = self.peek();
        self.pos += usize::from(c != -1);
        c
    }

    pub fn unread(&mut self, n: usize) -> Res<()> {
        self.pos = self.pos.checked_sub(n).ok_or_else(|| Fault::Io("Can't seek for a negative offset".into()))?;
        Ok(())
    }

    pub fn seek(&mut self, to: i64) -> Res<()> {
        match usize::try_from(to) {
            Err(_) => io("Can't seek for a negative offset"),
            Ok(to) if to > self.src.len() => Err(Fault::Fatal("IllegalArgumentException: Destination offset is greater than stream length".into())),
            Ok(to) => {
                self.pos = to;
                Ok(())
            }
        }
    }

    fn eol_next(&self) -> bool {
        matches!(self.peek(), 10 | 13)
    }

    /// `skipSpaces`, over comments too where asked.
    pub fn skip_spaces(&mut self, comments: bool) {
        while !self.eof() {
            let c = self.byte();
            if is_space(c) {
                continue;
            }
            if c == 37 && comments {
                while !self.eof() {
                    let c = self.byte();
                    if c == 10 {
                        break;
                    }
                    if c == 13 || (c == 12 && self.form_feeds) {
                        if self.peek() == 10 {
                            self.pos += 1;
                        } else if self.eof() {
                            // `readByte` stays at the end and `unread` steps back over the line end.
                            self.pos -= 1;
                            self.byte();
                        }
                        break;
                    }
                }
                continue;
            }
            self.pos -= 1;
            return;
        }
    }

    pub fn until_delimiter(&mut self) -> String {
        self.token.value.clear();
        let mut c = self.byte();
        while !ends_token(c) {
            self.token.value.push(c as u8);
            if self.eof() {
                break;
            }
            c = self.byte();
        }
        if ends_token(c) {
            self.pos -= 1;
        }
        self.token.text()
    }

    pub fn next(&mut self) -> Res<()> {
        self.past_end = false;
        self.token()?;
        if self.strict && self.past_end { io("End of file is reached") } else { Ok(()) }
    }

    fn token(&mut self) -> Res<()> {
        self.skip_spaces(true);
        if self.eof() {
            self.token.kind = Tok::Eof;
            return Ok(());
        }
        self.token.kind = Tok::None;
        let c = self.byte();
        match u8::try_from(c).unwrap_or(0) {
            b'(' => {
                self.token.kind = Tok::Literal;
                self.literal();
            }
            b')' => {}
            b'<' => match self.byte() {
                60 => self.token.kind = Tok::OpenDict,
                126 => {
                    self.token.kind = Tok::Hex;
                    self.ascii85();
                }
                _ => {
                    self.unread(1)?;
                    self.token.kind = Tok::Hex;
                    self.hex();
                }
            },
            b'>' => {
                if self.byte() != 62 {
                    return io("Unknown symbol after '>'");
                }
                self.token.kind = Tok::CloseDict;
            }
            b'[' => self.token.kind = Tok::OpenArray,
            b']' => self.token.kind = Tok::CloseArray,
            b'{' if self.ps => self.token.kind = Tok::StartProc,
            b'}' if self.ps => self.token.kind = Tok::EndProc,
            b'{' | b'}' => {}
            b'/' => {
                self.token.kind = Tok::Name;
                self.name()?;
            }
            b'0'..=b'9' | b'.' => {
                self.pos -= 1;
                self.number();
            }
            b'+' => self.number(),
            b'-' => {
                self.number();
                self.token.integer = self.token.integer.wrapping_neg();
                self.token.real = -self.token.real;
            }
            _ => {
                self.pos -= 1;
                self.token.value.clear();
                while !self.eof() {
                    let c = self.byte();
                    if ends_token(c) {
                        self.pos -= 1;
                        break;
                    }
                    self.token.value.push(c as u8);
                }
                self.token.kind = Tok::Keyword;
                self.token.keyword = KEYWORDS.iter().find(|k| k.as_bytes() == self.token.value).copied().unwrap_or("");
            }
        }
        Ok(())
    }

    /// `getLine`: up to a line end, which is read too. The last byte of the file is not part of a line.
    fn line(&mut self) {
        self.token.value.clear();
        let mut c = self.byte();
        while !self.eof() {
            if c == 10 || c == 13 {
                break;
            }
            self.token.value.push(c as u8);
            c = self.byte();
        }
    }

    fn hex(&mut self) {
        self.token.value.clear();
        let (mut only, mut count, mut half) = (true, 0, None);
        while !self.eof() {
            let c = self.byte();
            if c == 62 {
                if let Some(h) = half {
                    self.token.value.push(h << 4);
                }
                break;
            }
            if is_space(c) {
                continue;
            }
            count += 1;
            match u8::try_from(c).ok().and_then(|c| char::from(c).to_digit(16)) {
                None => only = false,
                Some(d) => match half.take() {
                    None => half = Some(d as u8),
                    Some(h) => self.token.value.push(h << 4 | d as u8),
                },
            }
        }
        self.token.only_hex = only;
        self.token.hex_count = count;
    }

    fn ascii85(&mut self) {
        let start = self.pos;
        let mut end = self.src.len();
        let mut b = self.byte();
        while !self.eof() {
            if b == 126 && self.peek() == 62 {
                end = self.pos - 1;
                self.byte();
                break;
            }
            b = self.byte();
        }
        self.token.only_hex = false;
        self.token.hex_count = 0;
        self.token.value = crate::filters::ascii85(&self.src[start..end.max(start)]).unwrap_or_default();
    }

    /// `readNumber`. What is no number is the greatest one there is.
    pub fn number(&mut self) {
        self.token.value.clear();
        self.token.kind = Tok::Integer;
        let mut radix = Ok(10);
        while !self.eof() {
            let c = self.byte();
            if is_digit(c) {
                self.token.value.push(c as u8);
            } else if c == 46 {
                self.token.kind = Tok::Real;
                self.token.value.push(46);
            } else if c == 35 && self.ps {
                if self.token.kind == Tok::Integer {
                    radix = self.token.text().parse::<u32>().map_err(|_| ());
                }
                self.token.value.clear();
            } else {
                self.pos -= 1;
                break;
            }
        }
        let text = self.token.text();
        let value = match (self.token.kind, radix) {
            (_, Err(())) => None,
            (Tok::Integer, Ok(r)) if (2..=36).contains(&r) => i64::from_str_radix(&text, r).ok().map(|i| (i, i as f64)),
            (Tok::Integer, _) => None,
            _ => text.parse::<f64>().ok().map(|d| (round(d), d)),
        };
        (self.token.integer, self.token.real) = value.unwrap_or((i64::MAX, f64::MAX));
    }

    fn literal(&mut self) {
        self.token.value.clear();
        let mut depth = 0;
        let mut append = true;
        let mut c = self.byte();
        while !self.eof() {
            let mut out = Some(c as u8);
            match c {
                40 => depth += 1,
                41 => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                92 => {
                    c = self.byte();
                    out = match u8::try_from(c).unwrap_or(0) {
                        b'n' => Some(10),
                        b'r' => Some(13),
                        b't' => Some(9),
                        b'b' => Some(8),
                        b'f' => Some(12),
                        d @ b'0'..=b'7' if !self.ps => {
                            let mut v = u32::from(d - b'0');
                            for _ in 1..3 {
                                c = self.byte();
                                if !(48..56).contains(&c) {
                                    self.pos -= 1;
                                    break;
                                }
                                v = (v << 3) + (c - 48) as u32;
                            }
                            Some(v as u8)
                        }
                        b'0'..=b'7' if c > 0 => None,
                        10 => None,
                        13 => {
                            if self.byte() != 10 {
                                self.pos -= 1;
                            }
                            None
                        }
                        _ => Some(c as u8),
                    };
                }
                _ => {}
            }
            if append && let Some(b) = out {
                self.token.value.push(b);
            }
            c = self.byte();
            append &= self.token.value.len() <= 65535;
        }
    }

    fn name(&mut self) -> Res<()> {
        let digit = |c: i32| u8::try_from(c).ok().and_then(|c| char::from(c).to_digit(16)).or(if is_space(c) { Some(17) } else { None });
        self.token.value.clear();
        while !self.eof() {
            let c = self.byte();
            if ends_token(c) {
                self.pos -= 1;
                break;
            }
            if c != 35 || self.ps || self.plain_names {
                self.token.value.push(c as u8);
                continue;
            }
            let c1 = self.byte();
            match digit(c1) {
                Some(high) if !self.eof() => {
                    let c2 = self.byte();
                    match digit(c2) {
                        Some(low) if !self.eof() => self.token.value.push(((high << 4) + low) as u8),
                        _ => {
                            self.token.value.extend([c as u8, c1 as u8]);
                            self.unread(1)?;
                        }
                    }
                }
                _ => {
                    self.token.value.push(c as u8);
                    self.unread(1)?;
                }
            }
        }
        Ok(())
    }
}

/// `COSParser` and `SeekableCOSParser`: objects out of tokens. One token may be read ahead (`fresh` is false then).
pub struct ObjectParser {
    pub lex: Lexer,
    doc: Weak<Inner>,
    fresh: bool,
    ready: std::collections::VecDeque<Obj>,
    integers: std::collections::VecDeque<i64>,
    /// Content streams have dictionaries, but no streams in them.
    streams: bool,
    depth: usize,
}

/// How deep arrays and dictionaries may lie in each other. Java ends somewhat later, with a stack overflow.
const DEEPEST: usize = 256;

impl ObjectParser {
    pub fn new(src: Rc<[u8]>, doc: Weak<Inner>, streams: bool) -> ObjectParser {
        ObjectParser { lex: Lexer::new(src), doc, fresh: true, ready: Default::default(), integers: Default::default(), streams, depth: 0 }
    }

    /// Forgets what was read ahead.
    pub fn reset(&mut self) {
        self.ready.clear();
        self.integers.clear();
        self.fresh = true;
    }

    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        if self.depth == DEEPEST {
            return Err(Fault::Fatal("StackOverflowError".into()));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    pub fn next(&mut self) -> Res<Obj> {
        loop {
            if let Some(o) = self.ready.pop_front() {
                return Ok(o);
            }
            if self.fresh {
                self.lex.next()?;
            }
            self.fresh = true;
            let t = &self.lex.token;
            if t.kind == Tok::Integer {
                self.integers.push_back(t.integer);
                if self.integers.len() == 3 {
                    return Ok(Obj::Int(self.integers.pop_front().unwrap()));
                }
                continue;
            }
            if t.kind == Tok::Keyword && t.keyword == "R" && self.integers.len() == 2 {
                let number = self.integers.pop_front().unwrap() as i32;
                let generation = self.integers.pop_front().unwrap() as i32;
                return Ok(Obj::Ref((number, generation), self.doc.clone()));
            }
            if let Some(first) = self.integers.pop_front() {
                self.ready.extend(self.integers.drain(..).map(Obj::Int));
                self.fresh = false;
                return Ok(Obj::Int(first));
            }
            break;
        }
        let t = &self.lex.token;
        Ok(match t.kind {
            Tok::Keyword if t.keyword.is_empty() && self.lex.ps => Obj::Name(t.text().into()),
            Tok::Keyword => match t.keyword {
                "null" => Obj::Null,
                "true" => Obj::Bool(true),
                "false" => Obj::Bool(false),
                _ => Obj::Empty,
            },
            Tok::Real => Obj::Real(t.real),
            Tok::Literal => Obj::Str(Rc::new(Text::new(t.value.clone()))),
            Tok::Hex => Obj::Str(Rc::new(Text { bytes: t.value.clone(), hex: true, hex_count: t.hex_count, only_hex: t.only_hex })),
            Tok::Name => Obj::Name(t.text().into()),
            Tok::OpenArray | Tok::StartProc => {
                self.fresh = false;
                self.deeper(Self::array)?
            }
            Tok::OpenDict => {
                self.fresh = false;
                self.deeper(Self::dictionary)?
            }
            _ => Obj::Empty,
        })
    }

    pub fn array(&mut self) -> Res<Obj> {
        if self.fresh {
            self.lex.next()?;
        }
        self.fresh = true;
        if self.lex.token.kind != Tok::OpenArray && self.lex.token.kind != Tok::StartProc {
            return Ok(Obj::Empty);
        }
        let mut items = Vec::new();
        loop {
            match self.next()? {
                Obj::Empty => break,
                o => items.push(o),
            }
        }
        if self.lex.token.kind != Tok::CloseArray && self.lex.token.kind != Tok::EndProc {
            return io("PDFParser::GetArray(...): invalid pdf array syntax");
        }
        Ok(Obj::array_of(items))
    }

    pub fn name(&mut self) -> Res<Obj> {
        if self.fresh {
            self.lex.next()?;
        }
        self.fresh = true;
        Ok(if self.lex.token.kind == Tok::Name { Obj::Name(self.lex.token.text().into()) } else { Obj::Empty })
    }

    pub fn dictionary(&mut self) -> Res<Obj> {
        let mut dict = match self.plain_dictionary()? {
            Some(d) => d,
            None => return Ok(Obj::Empty),
        };
        if !self.streams {
            return Ok(Obj::dict_of(dict));
        }
        let back = self.lex.pos;
        if self.fresh {
            self.lex.next()?;
        }
        if self.lex.token.kind == Tok::Keyword && self.lex.token.keyword == "stream" {
            self.fresh = true;
            dict.copied = true;
            return self.stream(dict);
        }
        self.lex.pos = back;
        self.fresh = true;
        Ok(Obj::dict_of(dict))
    }

    fn plain_dictionary(&mut self) -> Res<Option<Dict>> {
        if self.fresh {
            self.lex.next()?;
        }
        self.fresh = true;
        if self.lex.token.kind != Tok::OpenDict {
            return Ok(None);
        }
        let mut dict = Dict::default();
        while let Obj::Name(key) = self.name()? {
            let value = self.next()?;
            dict.set(&key, value);
        }
        if self.lex.token.kind != Tok::CloseDict {
            return io("PDFParser::GetDictionary(...): invalid pdf dictionary syntax");
        }
        Ok(Some(dict))
    }

    fn keyword_at(&mut self, pos: usize, keyword: &str) -> Res<bool> {
        self.lex.pos = pos;
        self.lex.next()?;
        Ok(self.lex.token.kind == Tok::Keyword && self.lex.token.keyword == keyword)
    }

    fn stream(&mut self, dict: Dict) -> Res<Obj> {
        let mut stream_eol = true;
        match self.lex.byte() {
            13 => {
                if self.lex.byte() != 10 {
                    stream_eol = false;
                    self.lex.unread(1)?;
                }
            }
            10 => {}
            _ => {
                stream_eol = false;
                self.lex.unread(1)?;
            }
        }
        let start = self.lex.pos;
        let size = match self.doc.upgrade() {
            Some(doc) => doc.stream_length(start, &dict)?,
            None => dict.get("Length").integer(),
        };
        let stated = size.and_then(|s| usize::try_from(s).ok()).and_then(|s| start.checked_add(s)).filter(|end| *end <= self.lex.src.len());
        // Java seeks to where a negative length leads, which is no place in the file only for a great one.
        if size.is_some_and(|s| s < 0 && s + (start as i64) < 0) {
            return io("Can't seek for a negative offset");
        }
        let mut end = None;
        if let Some(e) = stated
            && self.keyword_at(e, "endstream")?
        {
            end = Some(e);
        }
        let end = match end {
            Some(e) => e,
            None => self.find_endstream(start)?,
        };
        self.lex.pos = end;
        self.lex.skip_spaces(false);
        let near = self.lex.pos - start;
        self.lex.unread(2)?;
        let (first, second) = (self.lex.byte(), self.lex.byte());
        let mut endstream_eol = true;
        let eol = match (first, second) {
            (13, 10) if near as i64 - size.unwrap_or(0) > 1 => 2,
            (_, 10 | 13) => 1,
            _ => {
                endstream_eol = false;
                0
            }
        };
        self.lex.next()?;
        Ok(Obj::Stream(Rc::new(Stream {
            dict,
            source: self.lex.src.clone(),
            range: start..end,
            real_size: near as i64 - eol,
            stream_eol,
            endstream_eol,
            decoded: OnceCell::new(),
        })))
    }

    /// Where the data ends when `Length` does not lead to `endstream`: at the line end before the first one.
    fn find_endstream(&mut self, start: usize) -> Res<usize> {
        let mut line_end = 0;
        let mut after_cr = false;
        let mut at = start;
        while at < self.lex.src.len() {
            let b = self.lex.src[at];
            // The keyword starts here, so that nothing but looking is needed to refuse most places.
            if b == b'e' && self.lex.src[at..].starts_with(b"endstream") && self.keyword_at(at - line_end, "endstream")? {
                return Ok(at - line_end);
            }
            match b {
                13 => (line_end, after_cr) = (1, true),
                10 => (line_end, after_cr) = (if after_cr { 2 } else { 1 }, false),
                _ => (line_end, after_cr) = (0, false),
            }
            at += 1;
        }
        io("End of stream is not found")
    }
}

/// `COSHeader`.
#[derive(Default, Clone)]
pub struct Header {
    pub offset: i64,
    pub text: String,
    pub version: f32,
    pub comment: [u8; 4],
}

/// How the numbered objects are written: `isHeaderOfObjectComplyPDFA` and its two sisters in one.
struct Numbered {
    object: Obj,
    spacing: bool,
}

#[derive(Clone)]
struct Section {
    start: i64,
    /// Number to offset, generation, and whether it is in use.
    entries: BTreeMap<i32, (i64, i32, bool)>,
    trailer: Rc<Dict>,
}

impl Section {
    fn new(start: i64) -> Section {
        Section { start, entries: BTreeMap::from([(0, (0, 65535, false))]), trailer: Rc::default() }
    }
}

/// `COSDocument` with its `Reader`.
pub struct Inner {
    src: Rc<[u8]>,
    pub header: Header,
    pub trailer: Obj,
    pub first_trailer: Obj,
    pub last_trailer: Obj,
    /// The trailer in use is the last one in the file.
    pub trailer_is_last: bool,
    pub linearized: Cell<bool>,
    pub post_eof: i8,
    pub xref_eol: bool,
    pub xref_spaces: bool,
    pub encrypted: bool,
    /// The keys, in the order `HashMap` gives them.
    pub keys: Vec<Key>,
    offsets: HashMap<Key, i64>,
    /// Where the cross-reference sections begin.
    pub sections: Vec<i64>,
    body: RefCell<HashMap<Key, Rc<Numbered>>>,
    object_streams: RefCell<HashMap<i64, Rc<ObjectStream>>>,
    fatal: RefCell<Option<String>>,
    nesting: Cell<usize>,
    stream_starts: RefCell<Vec<usize>>,
}

struct ObjectStream {
    data: Rc<[u8]>,
    offsets: HashMap<i32, i64>,
}

pub struct Document(pub Rc<Inner>);

impl std::ops::Deref for Document {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

struct FileParser {
    p: ObjectParser,
    shift: i64,
    sections: Vec<Section>,
    encrypted: bool,
    xref_eol: bool,
    xref_spaces: bool,
}

impl Document {
    /// `new PDDocument(stream)`, up to the pages.
    pub fn open(src: Rc<[u8]>) -> Res<Document> {
        let mut f = FileParser {
            p: ObjectParser::new(src.clone(), Weak::new(), true),
            shift: 0,
            sections: Vec::new(),
            encrypted: false,
            xref_eol: true,
            xref_spaces: true,
        };
        let header = f.header()?;
        let post_eof = post_eof(&src);
        f.cross_references()?;
        let mut offsets: HashMap<Key, i64> = HashMap::new();
        let mut order: Vec<Key> = Vec::new();
        for s in &f.sections {
            for (&number, &(offset, generation, used)) in &s.entries {
                if used {
                    if offsets.insert((number, generation), offset).is_none() {
                        order.push((number, generation));
                    }
                } else if offsets.remove(&(number, generation.wrapping_sub(1))).is_some() {
                    order.retain(|k| *k != (number, generation.wrapping_sub(1)));
                }
            }
        }
        // `new HashMap` of the reader, and the list of its keys.
        let hashes: Vec<i32> = order.iter().map(|k| k.0.wrapping_mul(31).wrapping_add(k.1)).collect();
        let keys = hash_order(&hashes, false).into_iter().map(|i| order[i]).collect();
        let current = f.sections.last().cloned().unwrap_or(Section::new(0));
        let by_start = |s: &&Section| s.start;
        // A `Map` by offset: the later of two at one place stays.
        let first = f.sections.iter().rev().min_by_key(by_start).cloned().unwrap_or(current.clone());
        let last = f.sections.iter().max_by_key(by_start).cloned().unwrap_or(current.clone());
        let bind = |d: &Rc<Dict>, w: &Weak<Inner>| Obj::Dict(Rc::new(rebind_dict(d, w)));
        let doc = Rc::new_cyclic(|w: &Weak<Inner>| Inner {
            header,
            trailer: bind(&current.trailer, w),
            first_trailer: bind(&first.trailer, w),
            last_trailer: bind(&last.trailer, w),
            trailer_is_last: Rc::ptr_eq(&current.trailer, &last.trailer),
            linearized: Cell::new(false),
            post_eof,
            xref_eol: f.xref_eol,
            xref_spaces: f.xref_spaces,
            encrypted: f.encrypted,
            keys,
            offsets,
            sections: f.sections.iter().map(|s| s.start).collect(),
            src,
            body: RefCell::default(),
            object_streams: RefCell::default(),
            fatal: RefCell::default(),
            nesting: Cell::new(0),
            stream_starts: RefCell::default(),
        });
        doc.linearized.set(doc.is_linearized());
        Ok(Document(doc))
    }
}

/// The objects of a trailer were read before there was a document for their references.
fn rebind(o: &Obj, w: &Weak<Inner>) -> Obj {
    match o {
        Obj::Ref(k, _) => Obj::Ref(*k, w.clone()),
        Obj::Array(a) => Obj::array_of(a.items.iter().map(|o| rebind(o, w)).collect()),
        Obj::Dict(d) => Obj::Dict(Rc::new(rebind_dict(d, w))),
        o => o.clone(),
    }
}

fn rebind_dict(d: &Dict, w: &Weak<Inner>) -> Dict {
    Dict { entries: d.entries.iter().map(|(k, v)| (k.clone(), rebind(v, w))).collect(), copied: d.copied, key: d.key.clone() }
}

impl Inner {
    pub fn source(&self) -> &Rc<[u8]> {
        &self.src
    }

    /// Where an object is written: 0 for none, and below 0 for one in an object stream.
    pub fn offset(&self, key: Key) -> i64 {
        self.offsets.get(&key).copied().unwrap_or(0)
    }

    /// Notes a runtime exception. The first one is what the caller hears of in the end.
    pub fn fail(&self, why: String) {
        self.fatal.borrow_mut().get_or_insert(why);
    }

    pub fn failure(&self) -> Option<String> {
        self.fatal.borrow().clone()
    }

    fn nested<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        if self.nesting.get() > 64 {
            self.fail("StackOverflowError".into());
            return None;
        }
        self.nesting.set(self.nesting.get() + 1);
        let r = f();
        self.nesting.set(self.nesting.get() - 1);
        Some(r)
    }

    /// `getObject(COSKey)`.
    pub fn object(self: &Rc<Inner>, key: Key) -> Obj {
        self.numbered(key).map(|n| n.object.clone()).unwrap_or_default()
    }

    /// Whether the object is spaced as PDF/A wants it. One that is not there is.
    pub fn spacing(self: &Rc<Inner>, key: Key) -> bool {
        self.numbered(key).is_none_or(|n| n.spacing)
    }

    fn numbered(self: &Rc<Inner>, key: Key) -> Option<Rc<Numbered>> {
        if let Some(n) = self.body.borrow().get(&key) {
            return Some(n.clone());
        }
        match self.nested(|| self.read(key))? {
            Ok(n) => {
                let n = Rc::new(n);
                if !n.object.is_empty() {
                    self.body.borrow_mut().insert(key, n.clone());
                }
                Some(n)
            }
            Err(Fault::Io(why)) | Err(Fault::Fatal(why)) => {
                self.fail(format!("VeraPDFParserException: Error while parsing object : {} {}: {why}", key.0, key.1));
                None
            }
        }
    }

    /// `getObjectsMap`: every object that can be read, and whether it is spaced as PDF/A wants it. One that cannot be
    /// read is left out without a word, unless it takes the reader down.
    pub fn objects(self: &Rc<Inner>) -> Vec<(Key, Obj, bool)> {
        let mut out = Vec::with_capacity(self.keys.len());
        for &key in &self.keys {
            if let Some(n) = self.body.borrow().get(&key).cloned() {
                out.push((key, n.object.clone(), n.spacing));
                continue;
            }
            match self.nested(|| self.read(key)) {
                Some(Ok(n)) => {
                    let n = Rc::new(n);
                    if !n.object.is_empty() {
                        self.body.borrow_mut().insert(key, n.clone());
                    }
                    out.push((key, n.object.clone(), n.spacing));
                }
                Some(Err(Fault::Fatal(why))) => self.fail(why),
                Some(Err(Fault::Io(_))) | None => {}
            }
        }
        out
    }

    fn read(self: &Rc<Inner>, key: Key) -> Res<Numbered> {
        let nothing = Numbered { object: Obj::Empty, spacing: true };
        let Some(&offset) = self.offsets.get(&key) else { return Ok(nothing) };
        if offset == 0 {
            return Ok(nothing);
        }
        if offset > 0 {
            let n = self.object_at(offset + self.header.offset.max(0))?.0;
            set_key(&n.object, key);
            return Ok(n);
        }
        let known = self.object_streams.borrow().get(&offset).cloned();
        let stream = match known {
            Some(s) => s,
            None => {
                let holder = (offset.wrapping_neg() as i32, 0);
                let object = if holder == key { Obj::Empty } else { self.read(holder)?.object };
                let Obj::Stream(s) = object else { return io("Object number should be object stream") };
                let parsed = Rc::new(ObjectStream::read(&s)?);
                self.object_streams.borrow_mut().insert(offset, parsed.clone());
                parsed
            }
        };
        let Some(&at) = stream.offsets.get(&key.0) else { return Ok(nothing) };
        let mut p = ObjectParser::new(stream.data.clone(), Rc::downgrade(self), true);
        p.lex.seek(at)?;
        let object = p.next()?;
        set_key(&object, key);
        Ok(Numbered { object, spacing: true })
    }

    /// `PDFParser.getObject(long)`, with the place it leaves the reader at.
    fn object_at(self: &Rc<Inner>, offset: i64) -> Res<(Numbered, usize)> {
        let nothing = || Ok((Numbered { object: Obj::Empty, spacing: true }, 0));
        let mut p = ObjectParser::new(self.src.clone(), Rc::downgrade(self), true);
        p.lex.seek(offset)?;
        p.lex.skip_spaces(false);
        p.lex.unread(1)?;
        let mut spacing = p.lex.eol_next();
        p.lex.pos += 1;
        p.lex.next()?;
        if p.lex.token.kind != Tok::Integer {
            return nothing();
        }
        let number = p.lex.token.integer;
        spacing &= is_space(p.lex.read()) && !is_space(p.lex.peek());
        p.lex.next()?;
        if p.lex.token.kind != Tok::Integer {
            return nothing();
        }
        let generation = p.lex.token.integer;
        spacing &= is_space(p.lex.read()) && !is_space(p.lex.peek());
        p.lex.next()?;
        if p.lex.token.kind != Tok::Keyword && p.lex.token.keyword != "obj" {
            return nothing();
        }
        if self.offsets.get(&(number as i32, generation as i32)).is_none_or(|o| *o == 0) {
            return nothing();
        }
        spacing &= p.lex.eol_next();
        let object = p.next()?;
        let before = p.lex.pos;
        p.lex.skip_spaces(false);
        if p.lex.pos != before {
            p.lex.pos -= 1;
        }
        spacing &= p.lex.eol_next();
        let before_end = p.lex.pos;
        if p.fresh {
            p.lex.next()?;
        }
        if p.lex.token.kind != Tok::Keyword && p.lex.token.keyword != "endobj" {
            p.lex.pos = before_end;
        }
        spacing &= p.lex.eol_next();
        // Java sets the marks on the object it has, and on nothing where there is none.
        Ok((Numbered { object, spacing }, p.lex.pos))
    }

    /// `Length`, with the loops and the failures Java catches here.
    fn stream_length(&self, start: usize, dict: &Dict) -> Res<Option<i64>> {
        if self.stream_starts.borrow().contains(&start) {
            return Err(Fault::Fatal("VeraPDFParserException: Incorrect type of Length value in stream dictionary".into()));
        }
        self.stream_starts.borrow_mut().push(start);
        let before = self.fatal.borrow().clone();
        let size = dict.get("Length").integer();
        *self.fatal.borrow_mut() = before;
        self.stream_starts.borrow_mut().pop();
        Ok(size)
    }

    fn is_linearized(self: &Rc<Inner>) -> bool {
        let mut lex = Lexer::new(self.src.clone());
        let limit = lex.src.len().min(1024);
        loop {
            if lex.next().is_err() || lex.token.kind == Tok::Eof {
                return false;
            }
            if lex.token.kind == Tok::Keyword && lex.token.keyword == "obj" {
                break;
            }
            if lex.pos >= limit {
                return false;
            }
        }
        if lex.unread(8).is_err() {
            return false;
        }
        while !is_space(lex.read()) {
            if lex.unread(2).is_err() {
                return false;
            }
        }
        let Some(Ok((object, end))) = self.nested(|| self.object_at(lex.pos as i64)) else { return false };
        let object = object.object;
        object.is_dict() && object.known("Linearized") && object.integer_key("L").is_some_and(|l| l != 0 && l == self.src.len() as i64) && end < 1024
    }
}

fn set_key(o: &Obj, key: Key) {
    match o {
        Obj::Array(a) => a.key.set(Some(key)),
        Obj::Dict(d) => d.key.set(Some(key)),
        Obj::Stream(s) => s.dict.key.set(Some(key)),
        _ => {}
    }
}

impl ObjectStream {
    fn read(s: &Stream) -> Res<ObjectStream> {
        let (Some(n), Some(first)) = (s.key("N").integer(), s.key("First").integer()) else { return io("Object stream has invalid N or First entry") };
        let data: Rc<[u8]> = crate::filters::decode_checked(s).map_err(Fault::Io)?.into();
        let mut lex = Lexer::new(data.clone());
        let mut offsets = HashMap::new();
        for _ in 0..n.min(data.len() as i64) {
            lex.skip_spaces(false);
            lex.number();
            let number = lex.token.integer;
            lex.skip_spaces(false);
            lex.number();
            offsets.insert(number as i32, lex.token.integer.wrapping_add(first));
        }
        Ok(ObjectStream { data, offsets })
    }
}

/// `calculatePostEOFDataSize`: the bytes after the last `%%EOF` and its line end, in Java's byte.
fn post_eof(src: &[u8]) -> i8 {
    let tail = &src[src.len().saturating_sub(1024)..];
    let Some(at) = tail.windows(5).rposition(|w| w == b"%%EOF") else { return -1 };
    let after = &tail[at + 5..];
    let size = ((tail.len() - at) as i8).wrapping_sub(5);
    if size <= 0 {
        return size;
    }
    match after {
        [13, 10, ..] => size.wrapping_sub(2),
        [13 | 10, ..] => size.wrapping_sub(1),
        _ => size,
    }
}

impl FileParser {
    fn header(&mut self) -> Res<Header> {
        const MARK: &str = "%PDF-";
        let lex = &mut self.p.lex;
        lex.line();
        let mut text = lex.token.text();
        if !text.contains(MARK) {
            loop {
                if lex.eof() {
                    // Java goes on for ever over an empty line at the end of the file.
                    return io("No PDF header");
                }
                lex.line();
                text = lex.token.text();
                if text.contains(MARK) || text.contains(&MARK[1..]) || text.starts_with(|c: char| c.is_ascii_digit()) {
                    break;
                }
            }
        }
        loop {
            lex.unread(1)?;
            if !lex.eol_next() {
                break;
            }
        }
        lex.byte();
        let start = text.find(MARK).map_or(-1, |i| text[..i].chars().count() as i64);
        let offset = lex.pos as i64 - text.chars().count() as i64 + start;
        self.shift = offset;
        let mut header = Header { offset, text: text.clone(), version: 1.4, comment: [0; 4] };
        // `skipSingleEol`.
        let mut c = lex.byte();
        if c == 13 {
            c = lex.byte();
        }
        if c != 10 {
            lex.unread(1)?;
        }
        let mut short: String = text.chars().skip(start.max(0) as usize).collect();
        let fine = |t: &str| t.len() == 8 && t.as_bytes()[5].is_ascii_digit() && t.as_bytes()[7].is_ascii_digit();
        if short.starts_with(MARK) && !fine(&short) {
            short = if short.chars().count() < 8 { format!("{MARK}1.4") } else { short.chars().take(8).collect() };
        }
        let parts: Vec<&str> = short.trim_end_matches('-').split('-').collect();
        if let [_, version] = parts[..]
            && let Ok(v) = version.trim().parse::<f32>()
        {
            header.version = v;
        }
        lex.line();
        let comment = &lex.token.value;
        if comment.len() >= 5 && comment[0] == b'%' {
            header.comment.copy_from_slice(&comment[1..5]);
        }
        lex.pos = 0;
        Ok(header)
    }

    fn cross_references(&mut self) -> Res<()> {
        let size = self.p.lex.src.len();
        let tail = size.saturating_sub(1023);
        let at = self.p.lex.src[tail..].windows(9).rposition(|w| w == b"startxref");
        let Some(at) = at else { return io("Document doesn't contain startxref keyword") };
        self.p.lex.pos = tail + at + 9;
        self.p.lex.next()?;
        let mut offset = Some(self.p.lex.token.integer);
        let mut done: HashSet<i64> = HashSet::new();
        let mut previous: Vec<i64> = Vec::new();
        while offset.is_some() || !previous.is_empty() {
            let mut at = match offset {
                Some(o) if done.contains(&o) => {
                    offset = None;
                    continue;
                }
                Some(o) => o,
                None => {
                    let o = previous.pop().unwrap();
                    if done.contains(&o) {
                        return Err(Fault::Fatal("LoopedException: XRef loop".into()));
                    }
                    o
                }
            };
            done.insert(at);
            self.p.reset();
            if self.shift > 0 {
                at += self.shift;
            }
            let start = self.actual_offset(at)?;
            let mut section = Section::new(start);
            if self.p.lex.token.kind != Tok::Integer {
                self.table(&mut section)?;
                self.trailer(&mut section)?;
            } else {
                self.stream(&mut section)?;
            }
            self.encrypted |= section.trailer.known("Encrypt");
            let prev = section.trailer.get("Prev");
            if prev.is_ref() {
                return Err(Fault::Fatal("VeraPDFParserException: Entry Prev in trailer is indirect".into()));
            }
            previous.extend(prev.integer());
            offset = section.trailer.get("XRefStm").integer();
            self.sections.insert(0, section);
        }
        Ok(())
    }

    fn actual_offset(&mut self, offset: i64) -> Res<i64> {
        let offset = offset.max(0);
        for at in [offset, offset - 1] {
            if at < 0 {
                break;
            }
            self.p.lex.seek(at)?;
            self.p.lex.next()?;
            let t = &self.p.lex.token;
            if t.kind == Tok::Integer || t.kind == Tok::Keyword && t.keyword == "xref" {
                return Ok(at);
            }
        }
        io("PDFParser::GetXRefSection(...): can not locate xref table")
    }

    fn table(&mut self, section: &mut Section) -> Res<()> {
        let lex = &mut self.p.lex;
        let mut c = lex.byte();
        if c == 13 && lex.peek() == 10 {
            lex.byte();
            c = 10;
        }
        if !matches!(c, 10 | 13) || !is_digit(lex.peek()) {
            self.xref_eol = false;
        }
        lex.next()?;
        while lex.token.kind == Tok::Integer {
            if lex.byte() != 32 || !is_digit(lex.peek()) {
                self.xref_spaces = false;
            }
            let mut number = lex.token.integer as i32;
            lex.next()?;
            let count = lex.token.integer as i32;
            for i in 0..count {
                lex.next()?;
                let offset = lex.token.integer;
                lex.next()?;
                let generation = lex.token.integer as i32;
                lex.next()?;
                let Some(&mark) = lex.token.value.first() else { return io("Failed to parse xref table") };
                if i == 0 && (offset, generation, mark) == (0, 65535, b'f') && number != 0 {
                    number = 0;
                }
                section.entries.insert(number.wrapping_add(i), (offset, generation, mark == b'n'));
                // `checkXrefTableEntryLastBytes`: only what is not a line end is put back.
                let good = match lex.byte() {
                    13 => lex.byte() == 10,
                    32 => matches!(lex.byte(), 10 | 13),
                    _ => false,
                };
                if !good {
                    lex.unread(1)?;
                }
                if lex.eof() {
                    break;
                }
            }
            lex.next()?;
        }
        lex.unread(7)
    }

    fn trailer(&mut self, section: &mut Section) -> Res<()> {
        loop {
            self.p.lex.next()?;
            let t = &self.p.lex.token;
            if t.kind == Tok::Eof {
                return Ok(());
            }
            if t.kind == Tok::Keyword && t.keyword == "trailer" {
                break;
            }
        }
        match self.p.next()? {
            Obj::Dict(d) => section.trailer = d,
            _ => return io("Trailer is empty or has invalid type"),
        }
        Ok(())
    }

    fn stream(&mut self, section: &mut Section) -> Res<()> {
        let missing = || io("PDFParser::GetXRefSection(...): can not locate xref table");
        self.p.lex.next()?;
        if self.p.lex.token.kind != Tok::Integer {
            return missing();
        }
        self.p.lex.next()?;
        if self.p.lex.token.kind != Tok::Keyword || self.p.lex.token.keyword != "obj" {
            return missing();
        }
        let s = match self.p.dictionary() {
            Ok(Obj::Stream(s)) if s.key("Type").name().as_deref() == Some("XRef") => s,
            Ok(_) => return missing(),
            Err(Fault::Io(why) | Fault::Fatal(why)) => return io(&why),
        };
        let index: Vec<i64> = match s.key("Index") {
            Obj::Empty => vec![0, s.key("Size").integer().ok_or_else(|| Fault::Io("Failed to initialize objects ids".into()))?],
            Obj::Array(a) if a.items.len() % 2 == 0 => {
                let all: Option<Vec<i64>> = a.iter().map(Obj::integer).collect();
                all.ok_or_else(|| Fault::Io("Failed to initialize objects ids".into()))?
            }
            _ => return io("Index array in xref stream has odd amount of elements."),
        };
        let widths = s.key("W");
        let w: Option<Vec<usize>> = (0..3).map(|i| widths.at(i).integer().and_then(|w| usize::try_from(w).ok())).collect();
        let Some(w) = w.filter(|_| widths.len() == 3) else { return io("W array in xref shall have 3 elements.") };
        let size: usize = w.iter().sum();
        let data = crate::filters::decode_checked(&s).map_err(Fault::Io)?;
        let ids = index.chunks_exact(2).flat_map(|p| (0..p[1].max(0)).map(move |j| p[0] + j));
        if size > 0 {
            let field = |b: &[u8]| {
                let n = b.len();
                // Java shifts an int, so that only the last four bytes fall in place.
                b.iter().enumerate().fold(0i64, |r, (i, &x)| r.wrapping_add(i64::from(i32::from(x).wrapping_shl(((n - i - 1) * 8) as u32))))
            };
            for (id, row) in ids.zip(data.chunks_exact(size)) {
                let (a, rest) = row.split_at(w[0]);
                let (b, c) = rest.split_at(w[1]);
                match if a.is_empty() { 1 } else { field(a) as i32 } {
                    0 => {}
                    1 => drop(section.entries.insert(id as i32, (field(b), if c.is_empty() { 0 } else { field(c) as i32 }, true))),
                    2 => drop(section.entries.insert(id as i32, (field(b).wrapping_neg(), 0, true))),
                    _ => return io("Error in parsing xref stream"),
                }
            }
        }
        let mut trailer = Dict::default();
        for key in ["Size", "Prev", "Root", "Encrypt", "Info", "ID"] {
            trailer.set(key, s.key(key));
        }
        if trailer.get("Prev").integer() == Some(0) {
            trailer.set("Prev", Obj::Empty);
        }
        section.trailer = Rc::new(trailer);
        Ok(())
    }
}
