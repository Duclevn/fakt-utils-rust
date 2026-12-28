//! Type 1 font programs: `org.verapdf.pd.font.type1`.

use crate::charstring::{Number, type1};
use crate::cos::{Fault, Lexer, Tok, io, is_space};
use crate::postscript::{Item, Machine, Parser};
use crate::source::IN_FILE;
use crate::tables::{NOTDEF, tables};
use std::collections::HashMap;
use std::rc::Rc;

type Res<T> = Result<T, Fault>;

const PLAIN: [f64; 6] = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
const END: &[u8] = b"cleartomark";

/// The operators a font program may use. Any other word is looked up in the dictionary.
const OPERATORS: [&str; 33] = [
    "abs",
    "floor",
    "mod",
    "add",
    "idiv",
    "mul",
    "div",
    "neg",
    "sub",
    "ceiling",
    "round",
    "copy",
    "exch",
    "pop",
    "dup",
    "index",
    "roll",
    "clear",
    "count",
    "mark",
    "cleartomark",
    "counttomark",
    "dict",
    "begin",
    "length",
    "def",
    "load",
    "array",
    "put",
    "for",
    "StandardEncoding",
    "<<",
    ">>",
];

/// `EexecFilterDecode`.
fn decrypt(data: &[u8], mut key: u32, skip: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    if skip < 0 {
        out.resize(skip.unsigned_abs().min(4096) as usize, 0);
    }
    for (i, &b) in data.iter().enumerate() {
        let b = u32::from(b);
        if i as i64 >= i64::from(skip) {
            out.push((b ^ key >> 8) as u8);
        }
        key = (b + key).wrapping_mul(52845).wrapping_add(22719) & 0xFFFF;
    }
    if data.is_empty() { Vec::new() } else { out }
}

pub struct Type1 {
    data: Rc<[u8]>,
    pub attempted: bool,
    pub ok: bool,
    encoding: Vec<Option<String>>,
    pub widths: Option<HashMap<String, i32>>,
}

impl Type1 {
    pub fn new(data: Rc<[u8]>) -> Type1 {
        Type1 { data, attempted: false, ok: false, encoding: vec![None; 256], widths: None }
    }

    pub fn parse(&mut self) -> Res<()> {
        if self.attempted {
            return Ok(());
        }
        self.attempted = true;
        let mut p = Parser::new(self.data.clone());
        let mut m = Machine::default();
        p.lex.skip_spaces(true);
        let mut next = p.next()?;
        while p.lex.token.kind != Tok::Eof {
            if matches!(&next, Item::Name(n) | Item::Operator(n) if &**n == "eexec") {
                self.private(&mut p.lex, &m)?;
            } else {
                execute(&mut m, &next)?;
            }
            next = p.next()?;
        }
        match m.dict.get("Encoding") {
            Some(Item::Name(n)) if &**n == "StandardEncoding" => {
                self.encoding = tables().list("t.STANDARD_ENCODING").iter().map(|n| Some(n.to_string())).collect();
            }
            Some(e) => {
                for (slot, item) in self.encoding.iter_mut().zip(e.items().unwrap_or_default()) {
                    *slot = Some(item.text().unwrap_or_default());
                }
            }
            None => {}
        }
        if self.widths.is_none() {
            return io("Type 1 font doesn't contain charstrings.");
        }
        self.ok = true;
        Ok(())
    }

    /// The encrypted part, up to `cleartomark`.
    fn private(&mut self, lex: &mut Lexer, m: &Machine) -> Res<()> {
        while !lex.eof() && lex.peek() != 0 && is_space(lex.peek()) {
            lex.pos += 1;
        }
        let src = lex.src.clone();
        if src.len() - lex.pos < END.len() {
            return io("Stream is shorter than finishing token");
        }
        let start = lex.pos;
        lex.pos += END.len();
        let mut end = lex.pos;
        lex.byte();
        while !lex.eof() && src[end - END.len()..end] != *END {
            end += 1;
            lex.byte();
        }
        let mut data = src[start..end].to_vec();
        // Java hands its whole buffer on, with the zeros after the end.
        let mut size = 10240;
        while size <= data.len() {
            size *= 2;
        }
        data.resize(size, 0);
        let mut matrix = PLAIN;
        if let Some(items) = m.dict.get("FontMatrix").and_then(Item::items) {
            matrix = [0.0; 6];
            for (i, n) in items.iter().filter(|n| n.is_number()).enumerate() {
                match matrix.get_mut(i) {
                    Some(slot) => *slot = n.real(),
                    None => return Err(Fault::Fatal("ArrayIndexOutOfBoundsException".into())),
                }
            }
        }
        self.widths = Private::new(decrypt(&data, 55665, 4), matrix).parse()?;
        Ok(())
    }

    pub fn glyph_name(&self, code: i32) -> Option<String> {
        usize::try_from(code).ok().and_then(|c| self.encoding.get(c)).cloned().flatten()
    }

    pub fn width(&self, code: i32) -> f32 {
        let name = if (code as usize) < self.encoding.len() { self.glyph_name(code) } else { Some(NOTDEF.into()) };
        name.map_or(-1.0, |n| self.width_of(&n))
    }

    pub fn width_of(&self, name: &str) -> f32 {
        self.widths.as_ref().and_then(|w| w.get(name)).map_or(-1.0, |&w| w as f32)
    }

    pub fn has_code(&self, code: i32) -> bool {
        self.glyph_name(code).is_some_and(|n| self.has_glyph(&n))
    }

    pub fn has_glyph(&self, name: &str) -> bool {
        name != NOTDEF && self.widths.as_ref().is_some_and(|w| w.contains_key(name))
    }
}

/// `toExecute`. An entry of the dictionary is never an operator, so that it only goes onto the stack.
fn execute(m: &mut Machine, item: &Item) -> Res<()> {
    match item {
        Item::Operator(o) if !OPERATORS.contains(&&**o) => {
            m.stack.extend(m.dict.get(&**o).cloned());
            Ok(())
        }
        other => m.execute(other),
    }
}

/// `Type1PrivateParser`.
struct Private {
    lex: Lexer,
    matrix: [f64; 6],
    /// `lenIV`: how many bytes before a glyph's program are there for nothing.
    skip: i32,
    glyphs: Option<HashMap<String, i32>>,
    found: bool,
    subroutines: Option<HashMap<i32, Number>>,
}

impl Private {
    fn new(data: Vec<u8>, matrix: [f64; 6]) -> Private {
        let mut lex = Lexer::new(data.into());
        lex.plain_names = true;
        lex.strict = true;
        Private { lex, matrix, skip: 4, glyphs: None, found: false, subroutines: None }
    }

    fn parse(mut self) -> Res<Option<HashMap<String, i32>>> {
        self.lex.skip_spaces(true);
        while self.lex.token.kind != Tok::Eof && !(self.found && self.lex.token.value.starts_with(b"closefile")) {
            self.lex.next()?;
            if self.lex.token.kind != Tok::Name {
                continue;
            }
            match &self.lex.token.value[..] {
                b"CharStrings" => {
                    self.found = true;
                    self.lex.next()?;
                    if self.lex.token.kind != Tok::Integer {
                        continue;
                    }
                    let count = self.lex.token.integer as i32;
                    for _ in 0..3 {
                        self.lex.next()?;
                    }
                    for _ in 0..count {
                        if !self.glyph()? {
                            break;
                        }
                    }
                }
                b"lenIV" => {
                    self.lex.next()?;
                    if self.lex.token.kind == Tok::Integer {
                        self.skip = self.lex.token.integer as i32;
                    }
                }
                b"Subrs" => self.subroutines()?,
                _ => {}
            }
        }
        Ok(self.glyphs)
    }

    fn subroutines(&mut self) -> Res<()> {
        self.lex.next()?;
        self.subroutines.get_or_insert_default();
        let count = self.lex.token.integer as i32;
        self.lex.next()?;
        for _ in 0..count {
            self.lex.next()?;
            if self.lex.token.value != b"dup" {
                break;
            }
            self.lex.next()?;
            let number = self.lex.token.integer as i32;
            self.lex.next()?;
            let length = self.lex.token.integer;
            self.start()?;
            self.lex.skip_spaces(false);
            let string = self.string(length)?;
            if let (Some(width), Some(all)) = (type1(string, self.subroutines.as_ref()), &mut self.subroutines) {
                all.insert(number, width);
            }
            self.lex.next()?;
            if self.lex.token.value == b"noaccess" {
                self.lex.next()?;
            }
        }
        Ok(())
    }

    /// `decodeCharString`: false at the end of the list.
    fn glyph(&mut self) -> Res<bool> {
        self.glyphs.get_or_insert_default();
        self.lex.next()?;
        if self.lex.token.kind != Tok::Name {
            // A word Java knows is a keyword, and any other one too.
            let is_end = self.lex.token.kind == Tok::Keyword && self.lex.token.value == b"end";
            return if is_end { Ok(false) } else { io("Error in parsing Private dictionary of font 1 file") };
        }
        let name = self.lex.token.text();
        self.lex.next()?;
        if self.lex.token.kind != Tok::Integer {
            return io("Error in parsing Private dictionary of font 1 file");
        }
        let length = i64::from(self.lex.token.integer as i32);
        self.start()?;
        if is_space(self.lex.peek()) {
            self.lex.pos += 1;
        }
        let string = self.string(length)?;
        if let Some(width) = type1(string, self.subroutines.as_ref()) {
            let plain = self.matrix.map(f64::to_bits) == PLAIN.map(f64::to_bits);
            let width = if plain { width.integer() as i32 } else { (f64::from(width.real()) * (self.matrix[0] * 1000.0)) as i32 };
            self.glyphs.get_or_insert_default().insert(name, width);
        }
        self.lex.next()?;
        Ok(true)
    }

    /// `skipRD`: over `-|` or `RD`.
    fn start(&mut self) -> Res<()> {
        self.lex.skip_spaces(false);
        if self.lex.read() == 45 {
            self.lex.read();
            return Ok(());
        }
        self.lex.unread(1)?;
        self.lex.next()
    }

    fn string(&mut self, length: i64) -> Res<Vec<u8>> {
        let size = self.lex.src.len();
        let from = self.lex.pos;
        let to = from as i64 + length;
        self.lex.pos = to.clamp(0, size as i64) as usize;
        let bad = if size >= IN_FILE { from > size } else { from == 0 || from >= size || to > size as i64 };
        if bad {
            return io("no such part of the stream");
        }
        let to = if length < 0 { size } else { size.min(to as usize) };
        Ok(decrypt(&self.lex.src[from..to], 4330, self.skip))
    }
}
