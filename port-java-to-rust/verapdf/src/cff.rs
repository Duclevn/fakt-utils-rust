//! CFF font programs: `org.verapdf.pd.font.cff`.

use crate::charstring::{Number, type1, type2};
use crate::cmap::Shared;
use crate::cos::{Fault, io};
use crate::source::Source;
use crate::tables::{NOTDEF, tables};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type Res<T> = Result<T, Fault>;

const PLAIN: [f32; 6] = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];

/// `CFFIndex`.
#[derive(Default)]
pub struct Index {
    shift: i64,
    offsets: Vec<i32>,
    data: Vec<u8>,
}

impl Index {
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    pub fn get(&self, n: i32) -> Res<Vec<u8>> {
        let n = usize::try_from(n).ok().filter(|&n| n < self.len());
        let Some((from, to)) = n.map(|n| (self.offsets[n], self.offsets[n + 1])).filter(|&(a, b)| a > 0 && b > 0) else {
            return io("ArrayIndexOutOfBoundsException");
        };
        if from > to {
            return Err(Fault::Fatal("IllegalArgumentException".into()));
        }
        let (from, to) = (from as usize - 1, to as usize - 1);
        let Some(rest) = self.data.get(from..) else { return io("ArrayIndexOutOfBoundsException") };
        let mut out = rest[..rest.len().min(to - from)].to_vec();
        out.resize(to - from, 0);
        Ok(out)
    }

    /// Where an object begins, counted from where the index does.
    fn at(&self, n: usize) -> i64 {
        i64::from(self.offsets[n]) - 1 + self.shift
    }
}

fn index(s: &mut Source) -> Res<Index> {
    let count = s.short()?;
    if count == 0 {
        return Ok(Index::default());
    }
    let size = s.byte()?;
    if !(1..=4).contains(&size) {
        return io("Bad offset size");
    }
    let mut offsets = Vec::new();
    for _ in 0..=count {
        let mut offset = 0;
        for _ in 0..size {
            offset = offset << 8 | i64::from(s.byte()?);
        }
        offsets.push(offset as i32);
    }
    let last = offsets[count as usize];
    if last < 1 || last - 1 > 100_000_000 || last as usize - 1 > s.left() {
        return io("Wrong index data offset");
    }
    let data = s.take(last as usize - 1);
    Ok(Index { shift: i64::from(3 + size * (count + 1)), offsets, data })
}

/// `CFFFontBaseParser`: the dictionaries of a font.
struct Dicts {
    s: Source,
    names: Rc<Index>,
    stack: Vec<Number>,
    private: (i64, i64),
    matrix: Option<[f32; 6]>,
    strings_at: i64,
    charset_at: i64,
    encoding_at: i64,
    fonts_at: i64,
    select_at: i64,
    string_type: i32,
    default: i32,
    nominal: i32,
    subroutines_at: i64,
    keyed: bool,
}

impl Dicts {
    fn new(s: Source, names: Rc<Index>) -> Dicts {
        Dicts {
            s,
            names,
            stack: Vec::new(),
            private: (0, 0),
            matrix: None,
            strings_at: 0,
            charset_at: 0,
            encoding_at: 0,
            fonts_at: 0,
            select_at: 0,
            string_type: 2,
            default: 0,
            nominal: 0,
            subroutines_at: -1,
            keyed: false,
        }
    }

    fn name(&self, id: i32) -> Res<String> {
        let standard = tables().list("c.STANDARD_STRINGS");
        match standard.get(id as usize) {
            Some(s) => Ok(s.to_string()),
            None => Ok(self.names.get(id - standard.len() as i32)?.into_iter().map(char::from).collect()),
        }
    }

    fn number(&mut self) -> Res<Number> {
        let s = &mut self.s;
        let first = s.byte()?;
        Ok(match first {
            30 => return self.real(),
            32..=246 => Number::Int(first - 139),
            247..=250 => Number::Int((first - 247 << 8) + s.byte()? + 108),
            251..=254 => Number::Int(-(first - 251 << 8) - s.byte()? - 108),
            28 => Number::Int(s.short()?),
            29 => Number::Int(s.short()? << 16 | s.short()?),
            _ => return io("Can't read integer"),
        })
    }

    fn real(&mut self) -> Res<Number> {
        let mut text = String::new();
        'all: loop {
            let b = self.s.byte()?;
            for half in [b >> 4, b & 15] {
                match half {
                    0..=9 => text.push(char::from(b'0' + half as u8)),
                    10 => text.push('.'),
                    11 => text.push('E'),
                    12 => text.push_str("E-"),
                    14 => text.push('-'),
                    _ => break 'all,
                }
            }
        }
        text.parse().map(Number::Real).or_else(|_| io("Invalid number format"))
    }

    fn is_number(&self) -> bool {
        matches!(self.s.peek(), 28..=30 | 32..=254)
    }

    fn from_end(&self, n: usize) -> Res<Number> {
        match self.stack.len().checked_sub(n) {
            Some(i) => Ok(self.stack[i]),
            None => io("Error with stack in processing Top DICT in CFF file"),
        }
    }

    fn top(&mut self, from: i64, to: i64) -> Res<()> {
        self.s.seek(from)?;
        while (self.s.pos as i64) < to {
            if self.is_number() {
                let n = self.number()?;
                self.stack.push(n);
                continue;
            }
            match self.s.byte()? {
                4 => {
                    let id = self.from_end(1)?.integer() as i32;
                    if id < 0 {
                        return io("Can't get string with given SID");
                    }
                    self.name(id)?;
                }
                15 => self.charset_at = self.from_end(1)?.integer(),
                16 => self.encoding_at = self.from_end(1)?.integer(),
                17 => self.strings_at = self.from_end(1)?.integer(),
                18 => self.private = (self.from_end(1)?.integer(), self.from_end(2)?.integer()),
                12 => match self.s.byte()? {
                    7 => {
                        let mut matrix = [0.0; 6];
                        for (i, m) in matrix.iter_mut().enumerate() {
                            *m = self.from_end(6 - i)?.real();
                        }
                        self.matrix = Some(matrix);
                    }
                    6 => self.string_type = self.from_end(1)?.integer() as i32,
                    30 => self.keyed = true,
                    36 => self.fonts_at = self.from_end(1)?.integer(),
                    37 => self.select_at = self.from_end(1)?.integer(),
                    _ => {}
                },
                0..=21 => {}
                _ => continue,
            }
            self.stack.clear();
        }
        Ok(())
    }

    fn private(&mut self) -> Res<()> {
        let (at, size) = self.private;
        self.s.seek(at)?;
        while (self.s.pos as i64) < at + size {
            if self.is_number() {
                let n = self.number()?;
                self.stack.push(n);
                continue;
            }
            let last = self.stack.last().map(Number::integer);
            match (self.s.byte()?, last) {
                (20, Some(n)) => self.default = n as i32,
                (21, Some(n)) => self.nominal = n as i32,
                (19, Some(n)) => self.subroutines_at = n + at,
                (0..=21, _) => {}
                _ => continue,
            }
            self.stack.clear();
        }
        Ok(())
    }

    /// `readLocalSubrsAndBias`.
    fn subroutines(&mut self) -> Res<(Option<Index>, i32)> {
        if self.subroutines_at == -1 {
            return Ok((None, 0));
        }
        self.s.seek(self.subroutines_at)?;
        let i = index(&mut self.s)?;
        let bias = if self.string_type == 1 { 0 } else { bias(i.len()) };
        Ok((Some(i), bias))
    }

    fn strings(&mut self) -> Res<Rc<Index>> {
        self.s.seek(self.strings_at)?;
        Ok(Rc::new(index(&mut self.s)?))
    }
}

fn bias(n: usize) -> i32 {
    match n {
        0..1240 => 107,
        1240..33900 => 1131,
        _ => 32768,
    }
}

/// What a font dictionary within a font says about its glyphs.
struct Part {
    subroutines: Option<Index>,
    bias: i32,
    default: i32,
    nominal: i32,
    matrix: [f32; 6],
}

/// `CharStringsWidths`.
struct Widths {
    strings: Rc<Index>,
    string_type: i32,
    globals: Rc<Index>,
    parts: Vec<Part>,
    /// The part of each glyph. Without it there is one.
    select: Option<Vec<i32>>,
    /// All of them for the subset of a font, and otherwise those already asked for.
    all: Option<Vec<f32>>,
    some: RefCell<HashMap<i32, f32>>,
}

impl Widths {
    fn new(subset: bool, mut w: Widths) -> Res<Widths> {
        if subset {
            w.all = Some((0..w.strings.len() as i32).map(|g| w.read(g)).collect::<Res<_>>()?);
        }
        Ok(w)
    }

    fn part(&self, glyph: i32) -> Option<&Part> {
        match &self.select {
            None => self.parts.first(),
            Some(s) => self.parts.get(usize::try_from(*s.get(usize::try_from(glyph).ok()?)?).ok()?),
        }
    }

    fn get(&self, glyph: i32) -> Res<f32> {
        if let Some(all) = &self.all {
            return Ok(usize::try_from(glyph).ok().and_then(|g| all.get(g).copied()).unwrap_or(-1.0));
        }
        if let Some(&w) = self.some.borrow().get(&glyph) {
            return Ok(w);
        }
        let w = self.read(glyph)?;
        self.some.borrow_mut().insert(glyph, w);
        Ok(w)
    }

    fn string(&self, glyph: i32) -> Res<Option<Number>> {
        let is_there = usize::try_from(glyph).is_ok_and(|g| g < self.strings.len());
        let string = if is_there { self.strings.get(glyph)? } else { Vec::new() };
        match (self.string_type, self.part(glyph)) {
            (1, _) => Ok(type1(string, None)),
            (2, Some(p)) => type2(string, p.subroutines.as_ref(), p.bias, &self.globals, bias(self.globals.len())),
            _ => io("Can't process CharString"),
        }
    }

    fn read(&self, glyph: i32) -> Res<f32> {
        let width = match self.string(glyph) {
            Err(Fault::Io(_)) => Some(Number::Real(-1.0)),
            other => other?,
        };
        let Some(part) = self.part(glyph) else { return Ok(-1.0) };
        let mut w = match width {
            None => part.default as f32,
            Some(Number::Int(i)) => i as f32 + part.nominal as f32,
            Some(Number::Real(r)) => r + part.nominal as f32,
        };
        if part.matrix.map(f32::to_bits) != PLAIN.map(f32::to_bits) {
            w *= part.matrix[0] * 1000.0;
        }
        Ok(w)
    }
}

/// `CFFType1FontProgram`: glyphs by name.
pub struct Named {
    dicts: Dicts,
    globals: Rc<Index>,
    at: (i64, i64),
    subset: bool,
    map: Option<Shared>,
    attempted: bool,
    pub ok: bool,
    /// The glyph before that of each code.
    encoding: [i32; 256],
    /// One of the two that are built in, once it is known.
    built_in: Option<&'static [usize]>,
    pub glyphs: Option<HashMap<String, i32>>,
    names: Option<HashMap<i32, String>>,
    widths: Option<Widths>,
}

impl Named {
    fn parse(&mut self) -> Res<()> {
        if self.attempted {
            return Ok(());
        }
        self.attempted = true;
        self.dicts.matrix = Some(PLAIN);
        self.dicts.top(self.at.0, self.at.1)?;
        self.dicts.stack.clear();
        self.dicts.private()?;
        let (subroutines, bias) = self.dicts.subroutines()?;
        let strings = self.dicts.strings()?;
        self.encoding()?;
        self.charset(strings.len())?;
        let d = &self.dicts;
        let part = Part { subroutines, bias, default: d.default, nominal: d.nominal, matrix: d.matrix.unwrap_or(PLAIN) };
        self.widths = Some(Widths::new(
            self.subset,
            Widths {
                strings,
                string_type: d.string_type,
                globals: self.globals.clone(),
                parts: vec![part],
                select: None,
                all: None,
                some: RefCell::default(),
            },
        )?);
        self.ok = true;
        Ok(())
    }

    fn encoding(&mut self) -> Res<()> {
        let s = &mut self.dicts.s;
        s.seek(self.dicts.encoding_at)?;
        match self.dicts.encoding_at {
            0 => self.built_in = Some(&tables().cff_standard),
            1 => self.built_in = Some(&tables().cff_expert),
            _ => {
                let format = s.byte()?;
                match format {
                    0 | 128 => {
                        for i in 0..s.byte()? {
                            self.encoding[s.byte()? as usize] = i;
                        }
                    }
                    1 | 129 => {
                        let mut glyph = 0;
                        for _ in 0..s.byte()? {
                            let first = s.byte()?;
                            for code in first..=first + s.byte()? {
                                if code < 256 {
                                    self.encoding[code as usize] = glyph;
                                    glyph += 1;
                                }
                            }
                        }
                    }
                    _ => return Ok(()),
                }
                if format >= 128 {
                    for _ in 0..s.byte()? {
                        let code = s.byte()?;
                        self.encoding[code as usize] = s.short()?;
                    }
                }
            }
        }
        Ok(())
    }

    fn charset(&mut self, count: usize) -> Res<()> {
        let at = self.dicts.charset_at;
        self.dicts.s.seek(at)?;
        let glyphs = self.glyphs.insert(HashMap::from([(NOTDEF.to_string(), 0)]));
        let names = self.names.insert(HashMap::from([(0, NOTDEF.to_string())]));
        let mut put = |name: String, glyph: i32| {
            glyphs.insert(name.clone(), glyph);
            names.insert(glyph, name);
        };
        let built_in = match at {
            0 => "c.ISO_ADOBE_CHARSET",
            1 => "c.EXPERT_CHARSET",
            2 => "c.EXPERT_SUBSET_CHARSET",
            _ => {
                let format = self.dicts.s.byte()?;
                let count = count as i32;
                match format {
                    0 => {
                        for i in 1..count {
                            let id = self.dicts.s.short()?;
                            put(self.dicts.name(id)?, i);
                        }
                    }
                    1 | 2 => {
                        let mut glyph = 1;
                        while glyph < count {
                            let first = self.dicts.s.short()?;
                            let left = if format == 1 { self.dicts.s.byte()? } else { self.dicts.s.short()? };
                            for id in first..=first + left {
                                put(self.dicts.name(id)?, glyph);
                                glyph += 1;
                            }
                        }
                    }
                    _ => return io("Can't process format of CharSet in CFF file"),
                }
                return Ok(());
            }
        };
        let list = tables().list(built_in);
        if count > list.len() {
            return Err(Fault::Fatal("ArrayIndexOutOfBoundsException".into()));
        }
        list[..count].iter().zip(0..).for_each(|(n, i)| put(n.to_string(), i));
        Ok(())
    }

    fn glyph(&self, code: i32) -> Option<i32> {
        usize::try_from(code).ok().and_then(|c| self.encoding.get(c)).map(|g| g + 1)
    }

    fn glyph_name(&self, code: i32) -> Res<Option<String>> {
        if let Some(e) = self.built_in {
            let id = usize::try_from(code).ok().and_then(|c| e.get(c));
            return Ok(Some(id.map_or(NOTDEF, |&id| tables().list("c.STANDARD_STRINGS")[id]).into()));
        }
        if let Some(glyph) = self.glyph(code) {
            let Some(names) = &self.names else { return Err(Fault::Fatal("NullPointerException".into())) };
            if (glyph as i64) < names.len() as i64 {
                return Ok(names.get(&glyph).cloned());
            }
        }
        Ok(Some(NOTDEF.into()))
    }

    pub fn width_of_glyph(&self, glyph: i32) -> Res<f32> {
        self.widths.as_ref().map_or(Ok(-1.0), |w| w.get(glyph))
    }

    pub fn has_glyph(&self, glyph: i32) -> bool {
        glyph >= 0 && self.widths.as_ref().is_some_and(|w| w.strings.len() > glyph as usize)
    }

    fn width_or_first(&self, glyph: Option<i32>) -> Res<f32> {
        self.width_of_glyph(glyph.filter(|&g| self.has_glyph(g)).unwrap_or(0))
    }

    fn width_of(&self, name: Option<&str>) -> Res<f32> {
        self.width_or_first(name.and_then(|n| self.glyphs.as_ref()?.get(n).copied()))
    }

    fn width(&self, code: i32) -> Res<f32> {
        if let Some(m) = &self.map {
            let width = self.width_of_glyph(m.borrow().cid(code))?;
            return if width != -1.0 { Ok(width) } else { self.width_of_glyph(0) };
        }
        if self.built_in.is_none()
            && let Some(glyph) = self.glyph(code)
        {
            return self.width_or_first(Some(glyph));
        }
        self.width_of(self.glyph_name(code)?.as_deref())
    }
}

/// `CFFCIDFontProgram`: glyphs by character identifier.
pub struct Keyed {
    dicts: Dicts,
    globals: Rc<Index>,
    at: (i64, i64),
    subset: bool,
    map: Option<Shared>,
    attempted: bool,
    ok: bool,
    /// Where the glyphs are not listed, each character is its own.
    listed: bool,
    glyphs: HashMap<i32, i32>,
    widths: Option<Widths>,
}

impl Keyed {
    fn parse(&mut self) -> Res<()> {
        if self.attempted {
            return Ok(());
        }
        self.attempted = true;
        let d = &mut self.dicts;
        d.top(self.at.0, self.at.1)?;
        d.stack.clear();
        let strings = d.strings()?;
        let count = strings.len() as i32;
        d.s.seek(d.charset_at)?;
        self.glyphs.insert(0, 0);
        let format = d.s.byte()?;
        match format {
            0 => {
                for i in 1..count {
                    self.glyphs.insert(d.s.short()?, i);
                }
            }
            1 | 2 => {
                let mut glyph = 1;
                while glyph < count {
                    let first = d.s.short()?;
                    let left = if format == 1 { d.s.byte()? } else { d.s.short()? };
                    for i in 0..=left.min(count - glyph - 1) {
                        self.glyphs.insert(first + i, glyph);
                        glyph += 1;
                    }
                }
            }
            _ => self.listed = false,
        }
        let select = select(d, count as usize)?;
        d.s.seek(d.fonts_at)?;
        let fonts = index(&mut d.s)?;
        let outer = d.matrix;
        let mut parts = Vec::new();
        for i in 0..fonts.len() {
            d.matrix = None;
            d.stack.clear();
            d.top(fonts.at(i) + d.fonts_at, fonts.at(i + 1) + d.fonts_at)?;
            d.stack.clear();
            d.nominal = 0;
            d.default = 0;
            d.private()?;
            let (subroutines, bias) = d.subroutines()?;
            let matrix = match (outer, d.matrix) {
                (Some(a), Some(b)) => product(a, b),
                (a, b) => a.or(b).unwrap_or(PLAIN),
            };
            parts.push(Part { subroutines, bias, default: d.default, nominal: d.nominal, matrix });
        }
        let (string_type, globals) = (d.string_type, self.globals.clone());
        let widths = Widths { strings, string_type, globals, parts, select: Some(select), all: None, some: RefCell::default() };
        self.widths = Some(Widths::new(self.subset, widths)?);
        self.ok = true;
        Ok(())
    }

    fn cid(&self, code: i32) -> Res<i32> {
        self.map.as_ref().map_or_else(|| Err(Fault::Fatal("NullPointerException".into())), |m| Ok(m.borrow().cid(code)))
    }

    fn width(&self, code: i32) -> Res<f32> {
        let cid = self.cid(code)?;
        let glyph = if self.listed { self.glyphs.get(&cid).copied() } else { Some(cid) };
        match (glyph, &self.widths) {
            (Some(g), Some(w)) => w.get(g),
            _ => Ok(-1.0),
        }
    }

    fn has_code(&self, code: i32) -> Res<bool> {
        let cid = self.cid(code)?;
        Ok(self.map.as_ref().is_some_and(|m| m.borrow().contains(code)) && self.has_cid(cid))
    }

    fn has_cid(&self, cid: i32) -> bool {
        self.glyphs.get(&cid).is_some_and(|&g| g != 0)
    }
}

fn select(d: &mut Dicts, count: usize) -> Res<Vec<i32>> {
    d.s.seek(d.select_at)?;
    let mut out = vec![0; count];
    match d.s.byte()? {
        0 => {
            for o in &mut out {
                *o = d.s.byte()?;
            }
        }
        3 => {
            let ranges = d.s.short()?;
            let mut first = d.s.short()?;
            for _ in 0..ranges {
                let font = d.s.byte()?;
                let after = d.s.short()?;
                for i in first..after.min(count as i32) {
                    out[i as usize] = font;
                }
                first = after;
            }
        }
        _ => return io("Can't parse format of FDSelect in CFF file"),
    }
    Ok(out)
}

fn product(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

pub enum Font {
    Named(Box<Named>),
    Keyed(Box<Keyed>),
}

/// `CFFFontProgram`.
pub struct Cff {
    source: Source,
    map: Option<Shared>,
    subset: bool,
    parsed: bool,
    pub font: Option<Font>,
}

fn missing<T>() -> Res<T> {
    Err(Fault::Fatal("NullPointerException".into()))
}

impl Cff {
    pub fn new(source: Source, map: Option<Shared>, subset: bool) -> Cff {
        Cff { source, map, subset, parsed: false, font: None }
    }

    pub fn parse(&mut self) -> Res<()> {
        if self.parsed {
            return Ok(());
        }
        self.parsed = true;
        let s = &mut self.source;
        s.short()?;
        let header = s.byte()?;
        s.seek(header.into())?;
        index(s)?;
        let start = s.pos as i64;
        let top = index(s)?;
        if top.len() == 0 {
            return io("Error in cff font program parsing: top DICT INDEX is empty.");
        }
        let names = Rc::new(index(s)?);
        let globals = Rc::new(index(s)?);
        let at = (start + top.at(0), start + top.at(1));
        let first = match top.get(0) {
            Err(Fault::Io(_)) => Vec::new(),
            other => other?,
        };
        let operator = match first.get(4) {
            Some(32..=246) => 5,
            Some(247..=254) => 6,
            Some(28) => 7,
            Some(29) => 9,
            _ => usize::MAX - 1,
        };
        let mut dicts = Dicts::new(self.source.clone(), names.clone());
        let is_keyed =
            (first.get(operator), first.get(operator + 1)) == (Some(&12), Some(&30)) || (dicts.top(at.0, at.1).is_ok() && dicts.keyed);
        dicts = Dicts::new(self.source.clone(), names);
        let (subset, map) = (self.subset, self.map.clone());
        let font = self.font.insert(if is_keyed {
            Font::Keyed(Box::new(Keyed {
                dicts,
                globals,
                at,
                subset,
                map,
                attempted: false,
                ok: false,
                listed: true,
                glyphs: HashMap::new(),
                widths: None,
            }))
        } else {
            Font::Named(Box::new(Named {
                dicts,
                globals,
                at,
                subset,
                map,
                attempted: false,
                ok: false,
                encoding: [0; 256],
                built_in: None,
                glyphs: None,
                names: None,
                widths: None,
            }))
        });
        match font {
            Font::Named(f) => f.parse(),
            Font::Keyed(f) => f.parse(),
        }
    }

    pub fn attempted(&self) -> bool {
        self.font.is_some()
    }

    pub fn ok(&self) -> bool {
        match &self.font {
            Some(Font::Named(f)) => f.ok,
            Some(Font::Keyed(f)) => f.ok,
            None => false,
        }
    }

    pub fn width(&self, code: i32) -> Res<f32> {
        match &self.font {
            Some(Font::Named(f)) => f.width(code),
            Some(Font::Keyed(f)) => f.width(code),
            None => missing(),
        }
    }

    pub fn width_of(&self, name: &str) -> Res<f32> {
        match &self.font {
            Some(Font::Named(f)) => f.width_of(Some(name)),
            Some(Font::Keyed(_)) => Ok(0.0),
            None => missing(),
        }
    }

    pub fn glyph_name(&self, code: i32) -> Res<Option<String>> {
        if let Some(Font::Named(f)) = &self.font { f.glyph_name(code) } else { Ok(None) }
    }

    pub fn has_code(&self, code: i32) -> Res<bool> {
        match &self.font {
            Some(Font::Named(f)) => Ok(f.glyph_name(code)?.is_some_and(|n| f.glyphs.as_ref().is_some_and(|g| g.contains_key(&n)))),
            Some(Font::Keyed(f)) => f.has_code(code),
            None => missing(),
        }
    }

    pub fn has_glyph(&self, name: &str) -> bool {
        if let Some(Font::Named(f)) = &self.font { f.glyphs.as_ref().is_some_and(|g| g.contains_key(name)) } else { false }
    }

    pub fn has_cid(&self, cid: i32) -> bool {
        if let Some(Font::Keyed(f)) = &self.font { f.has_cid(cid) } else { false }
    }

    pub fn cids(&self) -> Vec<i32> {
        if let Some(Font::Keyed(f)) = &self.font { f.glyphs.keys().copied().collect() } else { Vec::new() }
    }

    /// `getCFFType1`.
    pub fn named(&self) -> Option<&Named> {
        if let Some(Font::Named(f)) = &self.font { Some(f) } else { None }
    }
}
