//! TrueType font programs: `org.verapdf.pd.font.truetype`.

use crate::cmap::Shared;
use crate::cos::{Fault, Obj, io};
use crate::font::differences;
use crate::source::Source;
use crate::tables::{NOTDEF, tables};
use std::collections::HashMap;

type Res<T> = Result<T, Fault>;

struct Subtable {
    platform: i32,
    encoding: i32,
    offset: i64,
    glyphs: HashMap<i32, i32>,
    /// The first code put in.
    sample: i32,
}

impl Subtable {
    fn put(&mut self, code: i32, glyph: i32) {
        if self.sample == -1 {
            self.sample = code;
        }
        self.glyphs.insert(code, glyph);
    }

    fn glyph(&self, code: i32) -> i32 {
        self.glyphs.get(&code).copied().unwrap_or(0)
    }

    /// What is added to a code in a table for symbols.
    fn high_byte(&self) -> Option<i32> {
        Some(self.sample & 0xFF00).filter(|h| matches!(h, 0 | 0xF000 | 0xF100 | 0xF200))
    }
}

/// `BaseTrueTypeProgram` with its `TrueTypeFontParser`.
pub struct TrueType {
    source: Source,
    pub attempted: bool,
    pub ok: bool,
    widths: Vec<f32>,
    /// Nothing where the font has no `cmap` table.
    maps: Option<Vec<Subtable>>,
    post: Option<HashMap<String, i32>>,
    glyphs: i32,
}

impl TrueType {
    fn new(source: Source) -> TrueType {
        TrueType { source, attempted: false, ok: false, widths: Vec::new(), maps: None, post: None, glyphs: 0 }
    }

    fn parse(&mut self) -> Res<()> {
        if self.attempted {
            return Ok(());
        }
        self.attempted = true;
        let s = &mut self.source;
        s.skip(4);
        let tables = s.short()?;
        s.skip(6);
        let mut at: HashMap<[u8; 4], (i64, i64)> = HashMap::new();
        for _ in 0..tables {
            let name = (s.long()? as u32).to_be_bytes();
            s.long()?;
            at.insert(name, (s.long()?, s.long()?));
        }
        let mut units = 2048;
        if let Some(&(head, _)) = at.get(b"head") {
            s.seek(head)?;
            s.skip(18);
            units = s.short()?;
        }
        let Some(&(hhea, _)) = at.get(b"hhea") else { return io("True type font doesn't contain hhea table.") };
        s.seek(hhea)?;
        s.skip(4);
        s.long()?;
        s.skip(26);
        let metrics = s.short()?;
        let Some(&(hmtx, _)) = at.get(b"hmtx") else { return io("True type font doesn't contain hmtx table.") };
        s.seek(hmtx)?;
        let mut widths = Vec::new();
        for _ in 0..metrics {
            widths.push(s.short()?);
            s.skip(2);
        }
        if let Some(&(cmap, _)) = at.get(b"cmap") {
            self.maps = Some(read_maps(s, cmap)?);
        }
        self.glyphs = widths.len() as i32;
        if let Some(&(maxp, _)) = at.get(b"maxp") {
            s.seek(maxp)?;
            s.skip(4);
            self.glyphs = s.short()?;
        }
        if let Some(&(post, length)) = at.get(b"post") {
            self.post = Some(read_post(s, post, length, self.glyphs)?);
        }
        let quotient = 1000f32 / units as f32;
        self.widths = widths.into_iter().map(|w| w as f32 * quotient).collect();
        self.ok = true;
        Ok(())
    }

    pub fn map(&self, platform: i32, encoding: i32) -> bool {
        self.table(platform, encoding).is_some()
    }

    fn table(&self, platform: i32, encoding: i32) -> Option<&Subtable> {
        self.maps.iter().flatten().find(|t| t.platform == platform && t.encoding == encoding)
    }

    pub fn maps(&self) -> usize {
        self.maps.as_ref().map_or(0, Vec::len)
    }

    fn width(&self, glyph: i32) -> Res<f32> {
        let Ok(at) = usize::try_from(glyph) else { return Err(Fault::Fatal("ArrayIndexOutOfBoundsException".into())) };
        Ok(match self.widths.get(at) {
            Some(&w) => w,
            None if self.widths.is_empty() => 0.0,
            None if glyph < self.glyphs => self.widths[self.widths.len() - 1],
            None => self.widths[0],
        })
    }

    /// `TrueTypeCmapTable.getGID`: from the first table that has the code.
    fn any_glyph(&self, code: i32) -> i32 {
        self.maps.iter().flatten().find_map(|t| t.glyphs.get(&code).copied()).unwrap_or(0)
    }
}

fn read_maps(s: &mut Source, start: i64) -> Res<Vec<Subtable>> {
    s.seek(start)?;
    s.skip(2);
    let mut maps = Vec::new();
    for _ in 0..s.short()? {
        maps.push(Subtable { platform: s.short()?, encoding: s.short()?, offset: s.long()?, glyphs: HashMap::new(), sample: -1 });
    }
    for map in &mut maps {
        s.seek(map.offset + start)?;
        match s.short()? {
            0 => {
                s.skip(4);
                for i in 0..256 {
                    map.put(i, s.byte()?);
                }
            }
            4 => read_segments(s, map)?,
            6 => {
                s.skip(4);
                let first = s.short()?;
                for i in 0..s.short()? {
                    map.put(first + i, s.short()?);
                }
            }
            _ => {}
        }
    }
    Ok(maps)
}

fn read_segments(s: &mut Source, map: &mut Subtable) -> Res<()> {
    s.skip(4);
    let count = s.short()? / 2;
    s.skip(6);
    let list = |s: &mut Source| (0..count).map(|_| s.short()).collect::<Res<Vec<i32>>>();
    let end = list(s)?;
    s.skip(2);
    let (start, delta, range) = (list(s)?, list(s)?, list(s)?);
    let glyphs = s.pos as i64;
    for i in 0..count as usize {
        if range[i] == 0 {
            for code in start[i]..=end[i] {
                map.put(code, (delta[i] + code) % 65536);
            }
        } else if start[i] != 65535 && end[i] != 65535 {
            for j in 0..=end[i] - start[i] {
                s.seek(glyphs + i64::from(range[i] / 2 + j + i as i32 - count) * 2)?;
                let mut glyph = s.short()?;
                if glyph != 0 {
                    glyph = (glyph + delta[i]) % 65536;
                }
                map.put(j + start[i], glyph);
            }
        }
    }
    Ok(())
}

fn read_post(s: &mut Source, start: i64, length: i64, mut glyphs: i32) -> Res<HashMap<String, i32>> {
    let names = tables().list("t.MAC_INDEX_TO_GLYPH_NAME");
    let mut out = HashMap::new();
    s.seek(start)?;
    let format = i32::from_be_bytes(s.take(4).try_into().unwrap_or_default()) as f32 / 65536.0;
    s.skip(28);
    if format == 2.0 {
        glyphs = s.short()?;
        let index = (0..glyphs).map(|_| s.short()).collect::<Res<Vec<i32>>>()?;
        let mut strings = Vec::new();
        while (s.pos as i64) < start + length {
            let n = s.byte()? as usize;
            strings.push(s.take(n).into_iter().map(char::from).collect::<String>());
        }
        for (glyph, at) in index.into_iter().enumerate() {
            let at = at as usize;
            let name = names.get(at).map(|n| n.to_string()).or_else(|| strings.get(at - names.len()).cloned());
            if let Some(name) = name {
                out.insert(name, glyph as i32);
            }
        }
    } else if format == 2.5 {
        for glyph in 0..glyphs {
            let at = i32::from(s.byte()? as i8) + glyph;
            match usize::try_from(at).ok().and_then(|at| names.get(at)) {
                Some(name) => out.insert(name.to_string(), glyph),
                None => return io("Error in reading post table"),
            };
        }
    }
    Ok(out)
}

/// `TrueTypeFontProgram`: the program of a simple font.
pub struct Simple {
    pub base: TrueType,
    pub symbolic: bool,
    encoding: Obj,
    /// The glyph names of the codes, once made out. Those that could not be are missing.
    names: Option<Vec<Option<String>>>,
}

impl Simple {
    pub fn new(source: Source, symbolic: bool, encoding: Obj) -> Simple {
        Simple { base: TrueType::new(source), symbolic, encoding: encoding.direct(), names: None }
    }

    fn by_name(&self) -> bool {
        !self.symbolic && !self.encoding.is_empty()
    }

    pub fn parse(&mut self) -> Res<()> {
        self.base.parse()?;
        if self.by_name() && self.names.is_none() {
            self.names = Some(vec![None; 256]);
            let t = tables();
            let mut names: Vec<Option<String>> = match self.encoding.name().as_deref() {
                Some(n @ ("MacRomanEncoding" | "WinAnsiEncoding")) => t.encoding(n).iter().map(|n| Some(n.to_string())).collect(),
                None if self.encoding.is_dict() => {
                    let base = t.encoding(&self.encoding.name_key("BaseEncoding").unwrap_or_default());
                    let standard = t.list("t.STANDARD_ENCODING");
                    let base = if base.is_empty() { standard } else { base };
                    let mut names: Vec<String> = base.iter().map(|n| n.to_string()).collect();
                    for (code, name) in differences(&self.encoding) {
                        match usize::try_from(code) {
                            Ok(code) if code < 256 => names[code] = name,
                            Ok(_) => {}
                            Err(_) => return Err(Fault::Fatal("ArrayIndexOutOfBoundsException".into())),
                        }
                    }
                    names.into_iter().zip(standard).map(|(n, s)| Some(if n == NOTDEF { s.to_string() } else { n })).collect()
                }
                _ => return io("Error in reading /Encoding entry in font dictionary"),
            };
            names.truncate(256);
            self.names = Some(names);
        }
        Ok(())
    }

    /// The name of a code. The outer nothing is a code past the end of the table.
    fn name(&self, code: i32) -> Option<&Option<String>> {
        self.names.as_ref()?.get(usize::try_from(code).ok()?)
    }

    pub fn glyph_name(&self, code: i32) -> Option<String> {
        if self.by_name() { self.name(code).cloned().flatten() } else { Some(" ".into()) }
    }

    fn glyph_of(&self, name: Option<&str>) -> i32 {
        let t = tables();
        let from_map = || {
            let code = name.and_then(|n| t.glyphs.get(n)).and_then(|s| s.chars().next()).map_or(-1, |c| c as i32);
            let glyph = self.base.table(3, 1).map_or(0, |m| m.glyph(code));
            if glyph != 0 {
                return glyph;
            }
            match (self.base.table(1, 0), name.and_then(|n| t.mac_codes.get(n))) {
                (Some(m), Some(&code)) => m.glyph(code),
                _ => 0,
            }
        };
        match from_map() {
            0 => name.and_then(|n| self.base.post.as_ref()?.get(n).copied()).unwrap_or(0),
            glyph => glyph,
        }
    }

    pub fn has_code(&self, code: i32) -> bool {
        let base = &self.base;
        if self.by_name() {
            let name = match self.name(code) {
                None => return false,
                Some(n) => n.as_deref(),
            };
            return name != Some(NOTDEF) && (1..base.glyphs).contains(&self.glyph_of(name));
        }
        if let Some(m) = base.table(3, 0) {
            return m.high_byte().is_some_and(|h| m.glyph(h + code) != 0);
        }
        base.table(1, 0).is_some_and(|m| m.glyph(code) != 0)
    }

    pub fn width(&self, code: i32) -> Res<f32> {
        let base = &self.base;
        if !self.by_name() {
            let glyph = base.table(3, 0).and_then(|m| Some(m.glyph(m.high_byte()? + code))).unwrap_or(0);
            if glyph != 0 {
                return base.width(glyph);
            }
            return match (base.table(1, 0), &base.maps) {
                (Some(m), _) => base.width(m.glyph(code)),
                (None, None) => Ok(0.0),
                _ => base.width(base.any_glyph(code)),
            };
        }
        let name = self.name(code).cloned().unwrap_or_else(|| Some(NOTDEF.into()));
        let width = self.width_of(name.as_deref())?;
        if width != -1.0 {
            return Ok(width);
        }
        if base.maps.is_none() { Ok(0.0) } else { base.width(base.any_glyph(code)) }
    }

    pub fn width_of(&self, name: Option<&str>) -> Res<f32> {
        let known = self.base.maps() != 0 || self.base.post.as_ref().is_some_and(|p| name.is_some_and(|n| p.contains_key(n)));
        if !self.by_name() || !known {
            return Ok(-1.0);
        }
        self.base.width(self.glyph_of(name))
    }
}

/// `CIDFontType2Program`.
pub struct Keyed {
    pub base: TrueType,
    map: Option<Shared>,
    /// `CIDToGIDMapping`: nothing where a character is its own glyph.
    glyphs: Option<Vec<i32>>,
}

impl Keyed {
    pub fn new(source: Source, map: Option<Shared>, glyphs: &Obj) -> Keyed {
        let glyphs = glyphs.stream().map(|s| {
            let pair = |p: &[u8]| i32::from(p[0]) << 8 | p.get(1).map_or(0, |&b| i32::from(b));
            s.data().chunks(2).map(pair).collect()
        });
        Keyed { base: TrueType::new(source), map, glyphs }
    }

    pub fn parse(&mut self) -> Res<()> {
        self.base.parse()
    }

    fn glyph(&self, cid: i32) -> i32 {
        match &self.glyphs {
            None => cid,
            Some(g) => usize::try_from(cid).ok().and_then(|c| g.get(c).copied()).unwrap_or(0),
        }
    }

    pub fn width(&self, code: i32) -> Res<f32> {
        let cid = self.map.as_ref().map_or(0, |m| m.borrow().cid(code));
        self.base.width(self.glyph(cid))
    }

    pub fn has_code(&self, code: i32) -> bool {
        self.map.as_ref().is_some_and(|m| {
            let m = m.borrow();
            m.contains(code) && self.has_cid(m.cid(code))
        })
    }

    pub fn has_cid(&self, cid: i32) -> bool {
        let is_mapped = self.glyphs.as_ref().is_none_or(|g| cid >= 0 && (cid as usize) < g.len());
        is_mapped && cid != 0 && self.glyph(cid) < self.base.glyphs
    }

    pub fn cids(&self) -> Vec<i32> {
        match &self.glyphs {
            None => (0..self.base.widths.len() as i32).collect(),
            Some(g) => (0..g.len() as i32).filter(|&c| self.has_cid(c)).collect(),
        }
    }
}
