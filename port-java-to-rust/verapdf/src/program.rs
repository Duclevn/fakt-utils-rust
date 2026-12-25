//! `FontProgram`: the kinds of embedded fonts behind one face.

use crate::cff::{Cff, Named};
use crate::cmap::Shared;
use crate::cos::{Fault, Obj, io};
use crate::source::Source;
use crate::truetype::{Keyed, Simple};
use crate::type1::Type1;

type Res<T> = Result<T, Fault>;

pub enum Program {
    Type1(Type1),
    Cff(Cff),
    TrueType(Simple),
    /// A TrueType program of a font whose glyphs go by character identifier.
    Keyed(Keyed),
    Open(OpenType),
}

/// What an OpenType font holds, and what is needed to read it.
pub enum Inside {
    Keyed(Option<Shared>, Obj),
    Cff(Option<Shared>, bool),
    TrueType(bool, Obj),
}

pub struct OpenType {
    source: Source,
    inside: Inside,
    attempted: bool,
    ok: bool,
    font: Option<Box<Program>>,
}

impl OpenType {
    pub fn new(source: Source, inside: Inside) -> OpenType {
        OpenType { source, inside, attempted: false, ok: false, font: None }
    }

    fn parse(&mut self) -> Res<()> {
        if self.attempted {
            return Ok(());
        }
        self.attempted = true;
        let source = self.source.clone();
        let font = match &self.inside {
            Inside::Keyed(map, glyphs) => Program::Keyed(Keyed::new(source, map.clone(), glyphs)),
            Inside::Cff(map, subset) => Program::Cff(Cff::new(cff_table(source)?, map.clone(), *subset)),
            Inside::TrueType(symbolic, encoding) => Program::TrueType(Simple::new(source, *symbolic, encoding.clone())),
        };
        self.font.insert(Box::new(font)).parse()?;
        self.ok = true;
        Ok(())
    }

    fn font(&self) -> Res<&Program> {
        self.font.as_deref().ok_or_else(|| Fault::Fatal("NullPointerException".into()))
    }
}

fn cff_table(mut s: Source) -> Res<Source> {
    s.skip(4);
    let tables = s.short()?;
    s.skip(6);
    for _ in 0..tables {
        let name = s.long()?;
        s.long()?;
        let (offset, length) = (s.long()?, s.long()?);
        if name as u32 == u32::from_be_bytes(*b"CFF ") {
            return s.part(offset, length);
        }
    }
    io("Can't locate \"CFF \" table in CFF OpenType font program.")
}

impl Program {
    pub fn parse(&mut self) -> Res<()> {
        match self {
            Program::Type1(p) => p.parse(),
            Program::Cff(p) => p.parse(),
            Program::TrueType(p) => p.parse(),
            Program::Keyed(p) => p.parse(),
            Program::Open(p) => p.parse(),
        }
    }

    pub fn attempted(&self) -> bool {
        match self {
            Program::Type1(p) => p.attempted,
            Program::Cff(p) => p.attempted(),
            Program::TrueType(p) => p.base.attempted,
            Program::Keyed(p) => p.base.attempted,
            Program::Open(p) => p.attempted,
        }
    }

    pub fn ok(&self) -> bool {
        match self {
            Program::Type1(p) => p.ok,
            Program::Cff(p) => p.ok(),
            Program::TrueType(p) => p.base.ok,
            Program::Keyed(p) => p.base.ok,
            Program::Open(p) => p.ok,
        }
    }

    pub fn width(&self, code: i32) -> Res<f32> {
        match self {
            Program::Type1(p) => Ok(p.width(code)),
            Program::Cff(p) => p.width(code),
            Program::TrueType(p) => p.width(code),
            Program::Keyed(p) => p.width(code),
            Program::Open(p) => p.font()?.width(code),
        }
    }

    pub fn width_of(&self, name: &str) -> Res<f32> {
        match self {
            Program::Type1(p) => Ok(p.width_of(name)),
            Program::Cff(p) => p.width_of(name),
            Program::TrueType(p) => p.width_of(Some(name)),
            Program::Keyed(_) => Ok(0.0),
            Program::Open(p) => p.font()?.width_of(name),
        }
    }

    pub fn has_code(&self, code: i32) -> Res<bool> {
        match self {
            Program::Type1(p) => Ok(p.has_code(code)),
            Program::Cff(p) => p.has_code(code),
            Program::TrueType(p) => Ok(p.has_code(code)),
            Program::Keyed(p) => Ok(p.has_code(code)),
            Program::Open(p) => p.font()?.has_code(code),
        }
    }

    /// `containsGlyph`, which only a Type 1 font asks.
    pub fn has_glyph(&self, name: &str) -> Res<bool> {
        match self {
            Program::Type1(p) => Ok(p.has_glyph(name)),
            Program::Cff(p) => Ok(p.has_glyph(name)),
            Program::TrueType(_) | Program::Keyed(_) => Ok(false),
            Program::Open(p) => p.font()?.has_glyph(name),
        }
    }

    pub fn glyph_name(&self, code: i32) -> Res<Option<String>> {
        match self {
            Program::Type1(p) => Ok(p.glyph_name(code)),
            Program::Cff(p) => p.glyph_name(code),
            Program::TrueType(p) => Ok(p.glyph_name(code)),
            Program::Keyed(_) => Ok(None),
            Program::Open(p) => p.font()?.glyph_name(code),
        }
    }

    pub fn has_cid(&self, cid: i32) -> bool {
        match self {
            Program::Cff(p) => p.has_cid(cid),
            Program::Keyed(p) => p.has_cid(cid),
            Program::Open(p) => p.font.as_ref().is_some_and(|f| f.has_cid(cid)),
            _ => false,
        }
    }

    pub fn cids(&self) -> Vec<i32> {
        match self {
            Program::Cff(p) => p.cids(),
            Program::Keyed(p) => p.cids(),
            Program::Open(p) => p.font.as_ref().map(|f| f.cids()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// `CFFType1FontProgram.getCFFType1`.
    pub fn named(&self) -> Option<&Named> {
        match self {
            Program::Cff(p) => p.named(),
            Program::Open(p) => p.font.as_ref()?.named(),
            _ => None,
        }
    }

    pub fn truetype(&self) -> Option<&Simple> {
        match self {
            Program::TrueType(p) => Some(p),
            Program::Open(p) => p.font.as_ref()?.truetype(),
            _ => None,
        }
    }

    /// `getCharSet`: the names of the glyphs.
    pub fn glyphs(&self) -> Res<Vec<&str>> {
        match self {
            Program::Type1(p) => Ok(p.widths.iter().flatten().map(|(n, _)| &**n).collect()),
            Program::Open(p) => p.font()?.glyphs(),
            other => match other.named() {
                Some(n) => Ok(n.glyphs.iter().flatten().map(|(n, _)| &**n).collect()),
                None => Err(Fault::Fatal("ClassCastException: a font by character identifier in a Type 1 font".into())),
            },
        }
    }
}
