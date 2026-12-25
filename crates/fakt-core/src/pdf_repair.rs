//! `FacturxPdfRepairSupport.sanitizePdfForReembedding`: before a PDF is saved again without its
//! container metadata, the Factur-X attachment references and an empty AcroForm go, and
//! unembedded Helvetica and Times fonts are replaced by an installed TrueType font, embedded, when
//! every character code the pages send to them keeps its glyph.

use std::collections::{HashMap, HashSet};

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::encodings::{self, Table};

/// A font of the resources, by its object: [`number_fonts`] gives one to each.
type FontKey = ObjectId;

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        o => o,
    }
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match resolve(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o))
}

/// The resources of a page, inherited from its parents as PDFBox reads them.
fn page_resources(doc: &Document, page: ObjectId) -> Option<&Dictionary> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..32 {
        if let Ok(r) = node.get(b"Resources") {
            return dict(doc, r);
        }
        node = dict(doc, node.get(b"Parent").ok()?)?;
    }
    None
}

/// The node that holds a page's resources (the page or one of its parents).
fn resources_owner(doc: &Document, page: ObjectId) -> Option<ObjectId> {
    let mut id = page;
    for _ in 0..32 {
        let node = doc.get_dictionary(id).ok()?;
        if node.get(b"Resources").is_ok() {
            return Some(id);
        }
        id = node.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn form_resources(doc: &Document, form: ObjectId) -> Option<&Dictionary> {
    let s = doc.get_object(form).ok()?.as_stream().ok()?;
    dict(doc, s.dict.get(b"Resources").ok()?)
}

fn font_ref(doc: &Document, resources: Option<&Dictionary>, name: &[u8]) -> Result<Option<FontKey>, ()> {
    let Some(r) = resources else { return Err(()) };
    let Some(fonts) = get(doc, r, b"Font").and_then(|o| dict(doc, o)) else { return Ok(None) };
    match fonts.get(name) {
        Ok(Object::Reference(id)) if dict(doc, &Object::Reference(*id)).is_some() => Ok(Some(*id)),
        _ => Ok(None),
    }
}

fn is_simple(doc: &Document, font: FontKey) -> bool {
    doc.get_dictionary(font).ok().and_then(|d| d.get(b"Subtype").ok()).and_then(|s| s.as_name().ok()).is_some_and(|s| {
        matches!(s, b"Type1" | b"MMType1" | b"TrueType" | b"Type3")
    })
}

struct Scan<'a> {
    doc: &'a Document,
    used: HashMap<FontKey, HashSet<u8>>,
    active: HashSet<(ObjectId, Option<FontKey>)>,
    completed: HashSet<(ObjectId, Option<FontKey>)>,
}

impl Scan<'_> {
    fn text_codes(&mut self, text: &Object, font: Option<FontKey>) -> bool {
        let Some(font) = font else { return false };
        let text = resolve(self.doc, text);
        if !is_simple(self.doc, font) {
            return matches!(text, Object::String(..) | Object::Array(_));
        }
        let codes = self.used.entry(font).or_default();
        match text {
            Object::String(b, _) => {
                codes.extend(b.iter().copied());
                true
            }
            Object::Array(items) => {
                for i in items {
                    match resolve(self.doc, i) {
                        Object::String(b, _) => codes.extend(b.iter().copied()),
                        Object::Integer(_) | Object::Real(_) => {}
                        _ => return false,
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// `collectUsedFontCodes` of one content stream: false when the scan cannot prove which codes
    /// each font gets.
    fn content(&mut self, bytes: &[u8], resources: Option<&Dictionary>, inherited: Option<FontKey>) -> bool {
        let Ok(content) = Content::decode(bytes) else { return false };
        let doc = self.doc;
        let mut font = inherited;
        let mut stack: Vec<Option<FontKey>> = Vec::new();
        let mut complete = true;
        for op in &content.operations {
            let last = op.operands.last();
            match op.operator.as_str() {
                "Tf" => {
                    font = None;
                    if op.operands.len() < 2 || resources.is_none() {
                        complete = false;
                    } else {
                        match op.operands[op.operands.len() - 2].as_name() {
                            Ok(name) => match font_ref(doc, resources, name) {
                                Ok(f) => font = f,
                                Err(()) => complete = false,
                            },
                            Err(_) => complete = false,
                        }
                    }
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if !last.is_some_and(|t| self.text_codes(t, font)) {
                        complete = false;
                    }
                }
                "q" => stack.push(font),
                "Q" => match stack.pop() {
                    Some(f) => font = f,
                    None => complete = false,
                },
                "gs" => {
                    let state = resources
                        .zip(last.and_then(|n| n.as_name().ok()))
                        .and_then(|(r, n)| get(doc, r, b"ExtGState").and_then(|o| dict(doc, o)).and_then(|g| g.get(n).ok()))
                        .and_then(|o| dict(doc, o));
                    match state {
                        None => complete = false,
                        Some(gs) => match gs.get(b"Font") {
                            Ok(setting) => match resolve(doc, setting).as_array().ok().and_then(|a| a.first()) {
                                Some(Object::Reference(id)) if dict(doc, &Object::Reference(*id)).is_some() => font = Some(*id),
                                _ => complete = false,
                            },
                            Err(_) => {}
                        },
                    }
                }
                "Do" => {
                    let xobject = resources
                        .zip(last.and_then(|n| n.as_name().ok()))
                        .and_then(|(r, n)| get(doc, r, b"XObject").and_then(|o| dict(doc, o)).and_then(|x| x.get(n).ok().cloned()));
                    match xobject {
                        Some(Object::Reference(id)) => {
                            let form = doc.get_object(id).ok().and_then(|o| o.as_stream().ok());
                            match form {
                                Some(s) if s.dict.get(b"Subtype").and_then(|t| t.as_name()).ok() == Some(b"Form".as_slice()) => {
                                    if !self.form(id, font) {
                                        complete = false;
                                    }
                                }
                                Some(_) => {}
                                None => complete = false,
                            }
                        }
                        _ => complete = false,
                    }
                }
                _ => {}
            }
        }
        complete && stack.is_empty()
    }

    fn form(&mut self, form: ObjectId, inherited: Option<FontKey>) -> bool {
        let key = (form, inherited);
        if self.completed.contains(&key) {
            return true;
        }
        if self.active.contains(&key) {
            return false;
        }
        self.active.insert(key);
        let doc = self.doc;
        let complete = match doc.get_object(form).ok().and_then(|o| o.as_stream().ok()) {
            Some(s) => {
                let bytes = helger_kaltblut::pdf::decoded(s).unwrap_or_else(|_| s.content.clone());
                self.content(&bytes, form_resources(doc, form), inherited)
            }
            None => false,
        };
        self.active.remove(&key);
        if complete {
            self.completed.insert(key);
        }
        complete
    }
}

/// `collectUsedFontCodes`: the codes each simple font gets, and whether the scan is complete.
fn used_font_codes(doc: &Document) -> (HashMap<FontKey, HashSet<u8>>, bool) {
    let mut scan = Scan { doc, used: HashMap::new(), active: HashSet::new(), completed: HashSet::new() };
    let mut complete = true;
    for (_, page) in doc.get_pages() {
        complete &= match doc.get_page_content_with_limit(page, helger_kaltblut::pdf::MAX_DECODED) {
            Ok(bytes) => scan.content(&bytes, page_resources(doc, page), None),
            Err(_) => false,
        };
    }
    (scan.used, complete)
}

const SUPPORTED: [&str; 8] =
    ["Helvetica", "Helvetica-Bold", "Helvetica-Oblique", "Helvetica-BoldOblique", "Times-Roman", "Times-Bold", "Times-Italic", "Times-BoldItalic"];

fn normalize_font_name(name: &str) -> &str {
    match name.find('+') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i + 1..],
        _ => name,
    }
}

/// A simple font's encoding: a table and whether it is the plain WinAnsi or MacRoman encoding.
struct Encoding {
    names: [Option<String>; 256],
    plain_pdfa: bool,
}

impl Encoding {
    fn from(table: &Table, plain_pdfa: bool) -> Encoding {
        Encoding { names: std::array::from_fn(|i| table[i].map(str::to_string)), plain_pdfa }
    }
    fn name(&self, code: u8) -> &str {
        self.names[code as usize].as_deref().unwrap_or(".notdef")
    }
}

fn named_encoding(name: &[u8]) -> Option<(&'static Table, bool)> {
    match name {
        b"StandardEncoding" => Some((&encodings::STANDARD, false)),
        b"WinAnsiEncoding" => Some((&encodings::WIN_ANSI, true)),
        b"MacRomanEncoding" => Some((&encodings::MAC_ROMAN, true)),
        _ => None,
    }
}

/// `PDSimpleFont.readEncoding` for an unembedded Helvetica or Times: its built-in encoding is
/// StandardEncoding.
fn font_encoding(doc: &Document, font: &Dictionary) -> Option<Encoding> {
    match font.get(b"Encoding").ok().map(|o| resolve(doc, o)) {
        Some(Object::Name(n)) => Some(match named_encoding(n) {
            Some((t, plain)) => Encoding::from(t, plain),
            None => Encoding::from(&encodings::STANDARD, false),
        }),
        Some(Object::Dictionary(d)) => {
            let base = d.get(b"BaseEncoding").ok().and_then(|b| b.as_name().ok()).and_then(named_encoding).map(|(t, _)| t);
            // A nonsymbolic font without a valid base encoding starts from StandardEncoding.
            let mut e = Encoding::from(base.unwrap_or(&encodings::STANDARD), false);
            if let Some(diffs) = d.get(b"Differences").ok().and_then(|o| resolve(doc, o).as_array().ok()) {
                let mut index: i64 = -1;
                for o in diffs {
                    match resolve(doc, o) {
                        Object::Integer(i) => index = *i,
                        Object::Real(r) => index = *r as i64,
                        Object::Name(n) => {
                            if (0..256).contains(&index) {
                                e.names[index as usize] = Some(String::from_utf8_lossy(n).into_owned());
                            }
                            index += 1;
                        }
                        _ => {}
                    }
                }
            }
            Some(e)
        }
        _ => Some(Encoding::from(&encodings::STANDARD, false)),
    }
}

// --- The installed TrueType font that replaces one

fn be16(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]])).unwrap_or(0)
}
fn bei16(d: &[u8], o: usize) -> i16 {
    be16(d, o) as i16
}
fn be32(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

struct Ttf {
    data: Vec<u8>,
    name: String,
    tables: HashMap<[u8; 4], (usize, usize)>,
}

impl Ttf {
    fn table(&self, tag: &[u8; 4]) -> Option<usize> {
        self.tables.get(tag).map(|t| t.0)
    }

    fn units_per_em(&self) -> f32 {
        self.table(b"head").map(|h| be16(&self.data, h + 18)).filter(|&u| u > 0).unwrap_or(1000) as f32
    }

    /// The advance width of a glyph, in font units.
    fn advance(&self, gid: u16) -> u16 {
        let (Some(hhea), Some(hmtx)) = (self.table(b"hhea"), self.table(b"hmtx")) else { return 0 };
        let n = be16(&self.data, hhea + 34);
        let i = gid.min(n.saturating_sub(1)) as usize;
        be16(&self.data, hmtx + i * 4)
    }

    /// `getUnicodeCmapLookup().getGlyphId`.
    fn glyph(&self, cp: u32) -> u16 {
        let Some(cmap) = self.table(b"cmap") else { return 0 };
        let d = &self.data;
        let n = be16(d, cmap + 2) as usize;
        let subtables: Vec<(u16, u16, usize)> =
            (0..n).map(|i| (be16(d, cmap + 4 + i * 8), be16(d, cmap + 6 + i * 8), cmap + be32(d, cmap + 8 + i * 8) as usize)).collect();
        for (p, e) in [(3, 10), (0, 4), (3, 1), (0, 3), (0, 2), (0, 1), (0, 0)] {
            if let Some(&(_, _, off)) = subtables.iter().find(|s| s.0 == p && s.1 == e) {
                return cmap_lookup(d, off, cp);
            }
        }
        0
    }
}

fn cmap_lookup(d: &[u8], off: usize, cp: u32) -> u16 {
    match be16(d, off) {
        4 => {
            if cp > 0xFFFF {
                return 0;
            }
            let segs = be16(d, off + 6) as usize / 2;
            let ends = off + 14;
            let starts = ends + segs * 2 + 2;
            let deltas = starts + segs * 2;
            let ranges = deltas + segs * 2;
            for s in 0..segs {
                let end = be16(d, ends + s * 2) as u32;
                if cp > end {
                    continue;
                }
                let start = be16(d, starts + s * 2) as u32;
                if cp < start {
                    return 0;
                }
                let delta = be16(d, deltas + s * 2);
                let ro = be16(d, ranges + s * 2) as usize;
                if ro == 0 {
                    return (cp as u16).wrapping_add(delta);
                }
                let g = be16(d, ranges + s * 2 + ro + (cp - start) as usize * 2);
                return if g == 0 { 0 } else { g.wrapping_add(delta) };
            }
            0
        }
        12 => {
            let groups = be32(d, off + 12) as usize;
            for g in 0..groups {
                let r = off + 16 + g * 12;
                let (start, end, gid) = (be32(d, r), be32(d, r + 4), be32(d, r + 8));
                if (start..=end).contains(&cp) {
                    return (gid + cp - start) as u16;
                }
            }
            0
        }
        _ => 0,
    }
}

fn load_ttf(name: &str, descriptor: Option<(&str, bool, bool, bool)>) -> Option<Ttf> {
    let file = crate::sysfonts::find(name).or_else(|| crate::sysfonts::find(&crate::sysfonts::fallback_name(descriptor)))?;
    // Full embedding of a TrueType collection is not supported.
    if file.collection {
        return None;
    }
    let data = std::fs::read(&file.path).ok()?;
    let name = crate::sysfonts::postscript_name(&data, 0)?;
    let tables = crate::sysfonts::tables(&data, 0)?;
    let ttf = Ttf { data, name, tables };
    // `isEmbeddingPermitted`; the descriptor needs OS/2 and post.
    let os2 = ttf.table(b"OS/2")?;
    ttf.table(b"post")?;
    let fs_type = be16(&ttf.data, os2 + 8);
    if fs_type & 0x000F == 0x0002 || fs_type & 0x0200 == 0x0200 {
        return None;
    }
    Some(ttf)
}

fn real(v: f32) -> Object {
    Object::Real(format!("{v}").parse().unwrap_or(v as f64))
}

/// `PDTrueTypeFont.load` with `encoding`: the font dictionary of `ttf`, fully embedded.
fn embed(doc: &mut Document, ttf: &Ttf, encoding: &Table, encoding_name: &[u8]) -> Dictionary {
    let d = &ttf.data;
    let scaling = 1000f32 / ttf.units_per_em();
    let os2 = ttf.table(b"OS/2").unwrap_or(0);
    let post = ttf.table(b"post").unwrap_or(0);
    let hhea = ttf.table(b"hhea").unwrap_or(0);
    let head = ttf.table(b"head").unwrap_or(0);
    let mut flags = 0i64;
    if be32(d, post + 12) > 0 || be16(d, hhea + 34) == 1 {
        flags |= 1;
    }
    let fs_selection = be16(d, os2 + 62);
    if fs_selection & (1 | 512) != 0 {
        flags |= 64;
    }
    match bei16(d, os2 + 30) {
        1 | 3 | 4 | 5 | 7 => flags |= 2,
        10 => flags |= 8,
        _ => {}
    }
    flags |= 32; // nonsymbolic
    let italic_angle = be32(d, post + 4) as i32 as f32 / 65536f32;
    let bbox = [bei16(d, head + 36), bei16(d, head + 38), bei16(d, head + 40), bei16(d, head + 42)].map(|v| v as f32 * scaling);
    let version = be16(d, os2);
    let (cap, x) = if version >= 2 {
        (bei16(d, os2 + 88) as f32 * scaling, bei16(d, os2 + 86) as f32 * scaling)
    } else {
        let typo_asc = bei16(d, os2 + 68) as f32;
        let typo_desc = bei16(d, os2 + 70) as f32;
        ((typo_asc + typo_desc) * scaling, typo_asc / 2.0 * scaling)
    };
    let mut fd = Dictionary::new();
    fd.set("Type", Object::Name(b"FontDescriptor".to_vec()));
    fd.set("FontName", Object::Name(ttf.name.as_bytes().to_vec()));
    fd.set("Flags", Object::Integer(flags));
    fd.set("FontWeight", real(be16(d, os2 + 4) as f32));
    fd.set("ItalicAngle", real(italic_angle));
    fd.set("FontBBox", Object::Array(bbox.iter().map(|&v| real(v)).collect()));
    fd.set("Ascent", real(bei16(d, hhea + 4) as f32 * scaling));
    fd.set("Descent", real(bei16(d, hhea + 6) as f32 * scaling));
    fd.set("CapHeight", real(cap));
    fd.set("XHeight", real(x));
    fd.set("StemV", real((bbox[2] - bbox[0]) * 0.13));
    let mut file = Stream::new(Dictionary::new(), d.clone());
    let _ = file.compress();
    file.dict.set("Length1", Object::Integer(d.len() as i64));
    let file_id = doc.add_object(Object::Stream(file));
    fd.set("FontFile2", Object::Reference(file_id));
    let fd_id = doc.add_object(Object::Dictionary(fd));

    let codes: Vec<usize> = (0..256).filter(|&c| encoding[c].is_some()).collect();
    let (first, last) = (codes[0], *codes.last().unwrap());
    let widths: Vec<Object> = (first..=last)
        .map(|c| {
            let gid = encoding[c].and_then(encodings::unicode_of).map(|u| ttf.glyph(u)).unwrap_or(0);
            Object::Integer((ttf.advance(gid) as f32 * scaling + 0.5).floor() as i64)
        })
        .collect();
    let mut font = Dictionary::new();
    font.set("Type", Object::Name(b"Font".to_vec()));
    font.set("BaseFont", Object::Name(ttf.name.as_bytes().to_vec()));
    font.set("Subtype", Object::Name(b"TrueType".to_vec()));
    font.set("Encoding", Object::Name(encoding_name.to_vec()));
    font.set("FontDescriptor", Object::Reference(fd_id));
    font.set("FirstChar", Object::Integer(first as i64));
    font.set("LastChar", Object::Integer(last as i64));
    font.set("Widths", Object::Array(widths));
    font
}

/// `embeddedStandard14Replacement`: the new font object for `font`, or `None` to keep it.
fn replacement(doc: &mut Document, font: FontKey, used: Option<&HashSet<u8>>, complete: bool) -> Option<ObjectId> {
    let used = used.filter(|u| !u.is_empty())?;
    if !complete || !is_simple(doc, font) {
        return None;
    }
    let original = doc.get_dictionary(font).ok()?.clone();
    let descriptor = get(doc, &original, b"FontDescriptor").and_then(|o| dict(doc, o)).cloned();
    if let Some(fd) = &descriptor
        && (fd.get(b"FontFile").is_ok() || fd.get(b"FontFile2").is_ok() || fd.get(b"FontFile3").is_ok())
    {
        return None;
    }
    let flags = descriptor.as_ref().and_then(|fd| fd.get(b"Flags").ok()).and_then(|f| f.as_i64().ok()).unwrap_or(0);
    let base = original.get(b"BaseFont").ok().and_then(|n| n.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    let symbolic = match &descriptor {
        Some(_) => flags & 4 != 0,
        None => matches!(base.as_str(), "Symbol" | "ZapfDingbats"),
    };
    if symbolic {
        return None;
    }
    let descriptor_name =
        descriptor.as_ref().and_then(|fd| fd.get(b"FontName").ok()).and_then(|n| n.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned());
    let family = [Some(base.as_str()), descriptor_name.as_deref()]
        .into_iter()
        .flatten()
        .map(normalize_font_name)
        .find(|n| SUPPORTED.contains(n))?
        .to_string();
    let hints = descriptor_name.as_deref().map(|n| (n, flags & 1 != 0, flags & 2 != 0, flags & 64 != 0));
    let ttf = load_ttf(&family, if descriptor.is_some() { Some(hints.unwrap_or(("", flags & 1 != 0, flags & 2 != 0, flags & 64 != 0))) } else { None })?;
    let encoding = font_encoding(doc, &original)?;
    let (table, name): (&Table, &[u8]) = if encoding.plain_pdfa {
        match original.get(b"Encoding").ok().map(|o| resolve(doc, o)) {
            Some(Object::Name(n)) if n == b"MacRomanEncoding" => (&encodings::MAC_ROMAN, b"MacRomanEncoding"),
            _ => (&encodings::WIN_ANSI, b"WinAnsiEncoding"),
        }
    } else {
        let win = Encoding::from(&encodings::WIN_ANSI, true);
        if used.iter().any(|&c| encoding.name(c) != win.name(c)) {
            return None;
        }
        (&encodings::WIN_ANSI, b"WinAnsiEncoding")
    };
    let mut font_dict = embed(doc, &ttf, table, name);
    for key in [b"FirstChar".as_slice(), b"LastChar", b"Widths", b"ToUnicode"] {
        if let Ok(v) = original.get(key) {
            font_dict.set(key.to_vec(), v.clone());
        }
    }
    Some(doc.add_object(Object::Dictionary(font_dict)))
}

/// Where a resources dictionary is: in `owner` under /Resources (inline or referenced).
fn with_fonts_of(doc: &mut Document, owner: ObjectId, f: impl FnOnce(&mut Dictionary)) {
    let resources = match doc.get_object(owner) {
        Ok(Object::Dictionary(d)) => d.get(b"Resources").ok().cloned(),
        Ok(Object::Stream(s)) => s.dict.get(b"Resources").ok().cloned(),
        _ => None,
    };
    let fonts_at = |doc: &Document, r: &Dictionary| r.get(b"Font").ok().and_then(|o| o.as_reference().ok()).filter(|id| doc.get_dictionary(*id).is_ok());
    match resources {
        Some(Object::Reference(rid)) => {
            let font_id = doc.get_dictionary(rid).ok().and_then(|r| fonts_at(doc, r));
            if let Some(fid) = font_id {
                if let Ok(d) = doc.get_dictionary_mut(fid) {
                    f(d);
                }
            } else if let Ok(r) = doc.get_dictionary_mut(rid)
                && let Ok(Object::Dictionary(fonts)) = r.get_mut(b"Font")
            {
                f(fonts);
            }
        }
        Some(Object::Dictionary(r)) => {
            if let Some(fid) = fonts_at(doc, &r) {
                if let Ok(d) = doc.get_dictionary_mut(fid) {
                    f(d);
                }
                return;
            }
            let owner_dict = match doc.get_object_mut(owner) {
                Ok(Object::Dictionary(d)) => Some(d),
                Ok(Object::Stream(s)) => Some(&mut s.dict),
                _ => None,
            };
            if let Some(Ok(Object::Dictionary(res))) = owner_dict.map(|d| d.get_mut(b"Resources"))
                && let Ok(Object::Dictionary(fonts)) = res.get_mut(b"Font")
            {
                f(fonts);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn repair_resources(
    doc: &mut Document,
    owner: ObjectId,
    resources: Option<Dictionary>,
    replacements: &mut HashMap<FontKey, Option<ObjectId>>,
    visited: &mut HashSet<ObjectId>,
    used: &HashMap<FontKey, HashSet<u8>>,
    complete: bool,
) {
    let Some(resources) = resources else { return };
    let fonts: Vec<(Vec<u8>, ObjectId)> = get(doc, &resources, b"Font")
        .and_then(|o| dict(doc, o))
        .map(|d| d.iter().filter_map(|(k, v)| v.as_reference().ok().map(|id| (k.clone(), id))).collect())
        .unwrap_or_default();
    let mut put: Vec<(Vec<u8>, ObjectId)> = Vec::new();
    for (name, id) in fonts {
        if doc.get_dictionary(id).is_err() {
            continue;
        }
        let r = match replacements.get(&id) {
            Some(r) => *r,
            None => {
                let r = replacement(doc, id, used.get(&id), complete);
                replacements.insert(id, r);
                r
            }
        };
        if let Some(new) = r {
            put.push((name, new));
        }
    }
    if !put.is_empty() {
        with_fonts_of(doc, owner, |fonts| {
            for (name, new) in put {
                fonts.set(name, Object::Reference(new));
            }
        });
    }
    let forms: Vec<ObjectId> = get(doc, &resources, b"XObject")
        .and_then(|o| dict(doc, o))
        .map(|d| d.iter().filter_map(|(_, v)| v.as_reference().ok()).collect())
        .unwrap_or_default();
    for id in forms {
        let is_form = doc
            .get_object(id)
            .ok()
            .and_then(|o| o.as_stream().ok())
            .is_some_and(|s| s.dict.get(b"Subtype").and_then(|t| t.as_name()).ok() == Some(b"Form".as_slice()));
        if is_form && visited.insert(id) {
            let r = form_resources(doc, id).cloned();
            repair_resources(doc, id, r, replacements, visited, used, complete);
        }
    }
}

/// Makes objects of the fonts that are written into the resources, for the rest here to tell them apart by.
fn number_fonts(doc: &mut Document) {
    fn take(fonts: &mut Dictionary, next: &mut u32, out: &mut Vec<(ObjectId, Object)>) {
        for (_, font) in fonts.iter_mut() {
            if matches!(font, Object::Dictionary(_)) {
                *next += 1;
                let id = (*next, 0);
                out.push((id, std::mem::replace(font, Object::Reference(id))));
            }
        }
    }
    let (mut next, mut out, mut referenced) = (doc.max_id, Vec::new(), HashSet::new());
    let mut waiting: Vec<&mut Object> = doc.objects.values_mut().collect();
    while let Some(object) = waiting.pop() {
        let dictionary = match object {
            Object::Array(items) => {
                waiting.extend(items.iter_mut());
                continue;
            }
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        for (key, value) in dictionary.iter_mut() {
            match value {
                Object::Dictionary(fonts) if key == b"Font" => take(fonts, &mut next, &mut out),
                Object::Reference(id) if key == b"Font" => {
                    referenced.insert(*id);
                }
                value => waiting.push(value),
            }
        }
    }
    for id in referenced {
        // Where a structure element or an annotation has the key, it is no dictionary of fonts.
        if let Ok(fonts) = doc.get_dictionary_mut(id)
            && fonts.get(b"Type").is_err()
        {
            take(fonts, &mut next, &mut out);
        }
    }
    doc.max_id = next;
    doc.objects.extend(out);
}

/// `FacturxPdfRepairSupport.sanitizePdfForReembedding`.
pub fn sanitize_pdf_for_reembedding(doc: &mut Document) -> crate::Result<()> {
    let root = doc.trailer.get(b"Root").and_then(|r| r.as_reference()).map_err(|e| crate::FaktError::Facturx(e.to_string().into()))?;
    crate::pdf_save::remove_facturx_attachment_references(doc, root)?;
    crate::pdf_save::remove_empty_acro_form(doc, root)?;
    number_fonts(doc);
    let (used, complete) = used_font_codes(doc);
    let mut replacements = HashMap::new();
    let mut visited = HashSet::new();
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let Some(owner) = resources_owner(doc, page) else { continue };
        let r = page_resources(doc, page).cloned();
        repair_resources(doc, owner, r, &mut replacements, &mut visited, &used, complete);
    }
    Ok(())
}
