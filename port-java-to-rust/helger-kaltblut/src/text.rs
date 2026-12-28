//! Which pages have extractable text, as PDFBox's `PDFTextStripper` would find it: a page has text
//! when a text-showing operator on it (or in a form it draws) produces a character that is not
//! white space.

use std::collections::HashMap;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::pdf::*;

/// Java's `Character.isWhitespace`.
pub fn java_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | '\u{1C}'..='\u{1F}')
        || (c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{2007}' | '\u{202F}') && c != '\u{85}')
}

/// The numbers (from 1) of the pages without extractable text.
pub fn pages_without_text(doc: &Document) -> Vec<usize> {
    let mut out = Vec::new();
    let mut marks = Marks::default();
    for (n, (_, id)) in doc.get_pages().iter().enumerate() {
        if !page_has_text(doc, *id, &mut marks) {
            out.push(n + 1);
        }
    }
    out
}

/// The marked content around the text: an `/ActualText` of it stands for its first character, and nothing for the
/// others. PDFBox keeps it to the end of the document.
#[derive(Default)]
struct Marks {
    /// Whether each mark that is open has an `/ActualText`.
    open: Vec<bool>,
    actual_text: Option<String>,
    is_first: bool,
}

impl Marks {
    fn begin(&mut self, actual_text: Option<String>) {
        self.open.push(actual_text.is_some());
        self.is_first |= actual_text.is_some();
        self.actual_text = actual_text;
    }

    fn end(&mut self) {
        if self.open.pop() == Some(true) {
            self.actual_text = None;
        }
    }
}

fn page_has_text(doc: &Document, page: ObjectId, marks: &mut Marks) -> bool {
    let content = doc.get_page_content_with_limit(page, crate::pdf::MAX_DECODED).unwrap_or_default();
    let resources = page_resources(doc, page);
    let mut fonts = FontCache::default();
    has_text(doc, &content, &resources, &mut fonts, marks, 0)
}

/// The page's resource dictionaries, own first, then inherited ones.
fn page_resources(doc: &Document, page: ObjectId) -> Vec<&Dictionary> {
    let mut out = Vec::new();
    let mut node = doc.get_dictionary(page).ok();
    for _ in 0..64 {
        let Some(d) = node else { break };
        if let Some(r) = dict_get(doc, d, b"Resources").and_then(|o| as_dict(doc, o)) {
            out.push(r);
        }
        node = dict_get(doc, d, b"Parent").and_then(|o| as_dict(doc, o));
    }
    out
}

fn lookup<'a>(doc: &'a Document, resources: &[&'a Dictionary], category: &[u8], name: &[u8]) -> Option<&'a Object> {
    resources.iter().find_map(|r| {
        let cat = dict_get(doc, r, category).and_then(|o| as_dict(doc, o))?;
        cat.get(name).ok().map(|o| resolve(doc, o))
    })
}

#[derive(Default)]
struct FontCache {
    fonts: HashMap<*const Dictionary, FontInfo>,
    /// The forms looked into: one that draws itself, or that many draw, is looked into once.
    forms: std::collections::HashSet<*const lopdf::Stream>,
}

struct FontInfo {
    two_byte: bool,
    to_unicode: Option<HashMap<u32, String>>,
    differences: HashMap<u8, String>,
}

impl FontInfo {
    fn read(doc: &Document, font: &Dictionary) -> FontInfo {
        let subtype = get_name_as_string(doc, font, b"Subtype").unwrap_or_default();
        let to_unicode = dict_get(doc, font, b"ToUnicode").and_then(|o| as_stream(doc, o)).and_then(|s| decoded(s).ok()).map(|b| parse_cmap(&b));
        let mut differences = HashMap::new();
        if let Some(enc) = dict_get(doc, font, b"Encoding").and_then(|o| as_dict(doc, o))
            && let Some(diffs) = dict_get(doc, enc, b"Differences").and_then(|o| as_array(doc, o))
        {
            let mut code: i64 = 0;
            for item in diffs {
                match resolve(doc, item) {
                    Object::Integer(i) => code = *i,
                    Object::Name(n) => {
                        if (0..256).contains(&code) {
                            differences.insert(code as u8, String::from_utf8_lossy(n).into_owned());
                        }
                        code += 1;
                    }
                    _ => {}
                }
            }
        }
        FontInfo { two_byte: subtype == "Type0", to_unicode, differences }
    }

    /// Whether these bytes show a character at all: those of a composite font without a Unicode do not.
    fn shows_anything(&self, bytes: &[u8]) -> bool {
        let codes = |map: &HashMap<u32, String>| bytes.chunks(2).any(|c| map.contains_key(&c.iter().fold(0, |code, &b| code << 8 | u32::from(b))));
        !bytes.is_empty() && (!self.two_byte || self.to_unicode.as_ref().is_some_and(codes))
    }

    /// Whether these bytes show a character that is not white space.
    fn shows_text(&self, bytes: &[u8]) -> bool {
        if self.two_byte {
            let Some(map) = &self.to_unicode else { return false };
            return bytes.chunks(2).any(|c| {
                let code = if c.len() == 2 { u32::from(c[0]) << 8 | u32::from(c[1]) } else { u32::from(c[0]) };
                map.get(&code).is_some_and(|s| s.chars().any(|ch| !java_whitespace(ch)))
            });
        }
        bytes.iter().any(|&b| {
            if let Some(s) = self.to_unicode.as_ref().and_then(|m| m.get(&u32::from(b))) {
                return s.chars().any(|ch| !java_whitespace(ch));
            }
            match self.differences.get(&b) {
                Some(name) => !matches!(name.as_str(), "space" | "nbspace" | "nonbreakingspace" | ".notdef"),
                None => !java_whitespace(b as char),
            }
        })
    }
}

fn has_text(doc: &Document, content: &[u8], resources: &[&Dictionary], fonts: &mut FontCache, marks: &mut Marks, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    let Ok(ops) = Content::decode(content) else { return false };
    let mut font: Option<*const Dictionary> = None;
    let mut found = false;
    for op in &ops.operations {
        match op.operator.as_str() {
            "Tf" => {
                font = op.operands.first().and_then(|o| o.as_name().ok()).and_then(|n| lookup(doc, resources, b"Font", n)).and_then(|o| as_dict(doc, o)).map(
                    |d| {
                        let key = d as *const Dictionary;
                        fonts.fonts.entry(key).or_insert_with(|| FontInfo::read(doc, d));
                        key
                    },
                );
            }
            "Tj" | "'" | "\"" | "TJ" => {
                let Some(info) = font.and_then(|f| fonts.fonts.get(&f)) else { continue };
                let mut strings: Vec<&[u8]> = Vec::new();
                for o in &op.operands {
                    match o {
                        Object::String(b, _) => strings.push(b),
                        Object::Array(a) => strings.extend(a.iter().filter_map(|x| if let Object::String(b, _) = x { Some(b.as_slice()) } else { None })),
                        _ => {}
                    }
                }
                match &marks.actual_text {
                    None => found = found || strings.iter().any(|s| info.shows_text(s)),
                    Some(text) if marks.is_first && strings.iter().any(|s| info.shows_anything(s)) => {
                        marks.is_first = false;
                        found |= text.chars().any(|c| !java_whitespace(c) && c != '\u{ad}');
                    }
                    _ => {}
                }
            }
            "BMC" => marks.begin(None),
            "BDC" => {
                let [Object::Name(_), properties, ..] = &op.operands[..] else { continue };
                let properties = match properties {
                    Object::Name(name) => lookup(doc, resources, b"Properties", name),
                    inline => Some(inline),
                };
                if let Some(properties) = properties.and_then(|o| as_dict(doc, o)) {
                    marks.begin(get_string(doc, properties, b"ActualText"));
                }
            }
            "EMC" => marks.end(),
            "Do" => {
                let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) else { continue };
                let Some(stream) = lookup(doc, resources, b"XObject", name).and_then(|o| as_stream(doc, o)) else { continue };
                if get_name_as_string(doc, &stream.dict, b"Subtype").as_deref() != Some("Form") {
                    continue;
                }
                if !fonts.forms.insert(std::ptr::from_ref(stream)) {
                    continue;
                }
                let Ok(inner) = decoded(stream) else { continue };
                let mut res: Vec<&Dictionary> = Vec::new();
                if let Some(r) = dict_get(doc, &stream.dict, b"Resources").and_then(|o| as_dict(doc, o)) {
                    res.push(r);
                }
                res.extend_from_slice(resources);
                found |= has_text(doc, &inner, &res, fonts, marks, depth + 1);
            }
            _ => {}
        }
    }
    found
}

/// The code to Unicode mappings of a ToUnicode CMap (bfchar and bfrange).
pub(crate) fn parse_cmap(b: &[u8]) -> HashMap<u32, String> {
    let text = String::from_utf8_lossy(b);
    let tokens = cmap_tokens(&text);
    let mut map = HashMap::new();
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "beginbfchar" => {
                i += 1;
                while i + 1 < tokens.len() && tokens[i] != "endbfchar" {
                    if let (Some(src), Some(dst)) = (hex_code(&tokens[i]), hex_utf16(&tokens[i + 1])) {
                        map.insert(src, dst);
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < tokens.len() && tokens[i] != "endbfrange" {
                    let (lo, hi) = (hex_code(&tokens[i]), hex_code(&tokens[i + 1]));
                    if tokens[i + 2] == "[" {
                        let mut j = i + 3;
                        let mut code = lo.unwrap_or(0);
                        while j < tokens.len() && tokens[j] != "]" {
                            if let Some(d) = hex_utf16(&tokens[j]) {
                                map.insert(code, d);
                            }
                            code = code.saturating_add(1);
                            j += 1;
                        }
                        i = j + 1;
                    } else {
                        if let (Some(lo), Some(hi), Some(dst)) = (lo, hi, hex_units(&tokens[i + 2])) {
                            for (k, code) in (lo..=hi.min(lo.saturating_add(0xFFFF))).enumerate() {
                                let mut units = dst.clone();
                                if let Some(last) = units.last_mut() {
                                    *last = last.wrapping_add(k as u16);
                                }
                                map.insert(code, String::from_utf16_lossy(&units));
                            }
                        }
                        i += 3;
                    }
                }
            }
            _ => i += 1,
        }
    }
    map
}

fn cmap_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                let mut t = String::from("<");
                for d in chars.by_ref() {
                    t.push(d);
                    if d == '>' {
                        break;
                    }
                }
                out.push(t);
            }
            '[' | ']' => out.push(c.to_string()),
            '%' => {
                for d in chars.by_ref() {
                    if d == '\n' || d == '\r' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            _ => {
                let mut t = c.to_string();
                while let Some(&d) = chars.peek() {
                    if d.is_whitespace() || "<[]%".contains(d) {
                        break;
                    }
                    t.push(d);
                    chars.next();
                }
                out.push(t);
            }
        }
    }
    out
}

fn hex_bytes(t: &str) -> Option<Vec<u8>> {
    let h: String = t.strip_prefix('<')?.strip_suffix('>')?.chars().filter(|c| !c.is_whitespace()).collect();
    let h = if h.len() % 2 == 1 { format!("{h}0") } else { h };
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

fn hex_code(t: &str) -> Option<u32> {
    let b = hex_bytes(t)?;
    Some(b.iter().take(4).fold(0u32, |a, &x| a << 8 | u32::from(x)))
}

fn hex_units(t: &str) -> Option<Vec<u16>> {
    let b = hex_bytes(t)?;
    Some(b.chunks(2).map(|c| if c.len() == 2 { u16::from_be_bytes([c[0], c[1]]) } else { u16::from(c[0]) }).collect())
}

fn hex_utf16(t: &str) -> Option<String> {
    hex_units(t).map(|u| String::from_utf16_lossy(&u))
}
