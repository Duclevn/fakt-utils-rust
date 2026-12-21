//! veraPDF's PDF/A-3 rules on page content: device colour spaces without an output intent
//! (6.2.4.3-2/-3/-4), fonts that are not embedded (6.2.11.4.1-1) and CIDSet streams that do not
//! list the CIDs of an embedded TrueType CID font (6.2.11.4.2-2).
//!
//! veraPDF walks each page's content stream operator by operator; a finding's location names the
//! page, the content stream, the operator's position and the link of its model object (`fillCS`,
//! `strokeCS`, `colorSpace`, `font`, `xObject`). Fonts and images are checked once each, at their
//! first use, as veraPDF checks an object it has met before only once.

use std::collections::HashSet;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::pdf::*;
use crate::validator::{HybridFinding, Severity};

const MSG_RGB: &str = "DeviceRGB shall only be used if a device independent DefaultRGB colour space has been set when the DeviceRGB colour space is used, or if the file has a PDF/A OutputIntent that contains an RGB destination profile";
const MSG_CMYK: &str = "DeviceCMYK shall only be used if a device independent DefaultCMYK colour space has been set or if a DeviceN-based DefaultCMYK colour space has been set when the DeviceCMYK colour space is used or the file has a PDF/A OutputIntent that contains a CMYK destination profile";
const MSG_GRAY: &str = "DeviceGray shall only be used if a device independent DefaultGray colour space has been set when the DeviceGray colour space is used, or if a PDF/A OutputIntent is present";
const MSG_FONT_EMBEDDED: &str = "The font programs for all fonts used for rendering within a conforming file shall be embedded within that file, as defined in ISO 32000-1:2008, 9.9";
const MSG_CIDSET: &str = "If the FontDescriptor dictionary of an embedded CID font contains a CIDSet stream, then it shall identify all CIDs which are present in the font program, regardless of whether a CID in the font is referenced or used by the PDF or not";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Device {
    Gray,
    Rgb,
    Cmyk,
    Other,
}

#[derive(Clone)]
struct GState {
    fill: Device,
    stroke: Device,
    font: Option<Object>,
    render_mode: i64,
}

struct Walker<'a> {
    doc: &'a Document,
    /// The colour space of the PDF/A output intent's profile ("RGB ", "CMYK", "GRAY"), if any.
    output_cs: Option<[u8; 4]>,
    seen_fonts: HashSet<ObjectId>,
    seen_images: HashSet<ObjectId>,
    seen_forms: HashSet<ObjectId>,
    out: Vec<HybridFinding>,
}

fn err(rule: &str, message: &str, location: String) -> HybridFinding {
    HybridFinding { rule_id: rule.to_string(), severity: Severity::Error, message: message.to_string(), location: Some(location) }
}

fn label((n, g): ObjectId, kind: &str) -> String {
    format!("({n} {g} obj {kind})")
}

fn number(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(f64::from(*r)),
        _ => None,
    }
}

fn name_of(o: &Object) -> Option<&[u8]> {
    o.as_name().ok()
}

/// The output intent's destination profile colour space, from the ICC header (bytes 16 to 19).
fn output_colour_space(doc: &Document) -> Option<[u8; 4]> {
    let catalog = doc.catalog().ok()?;
    let intents = dict_get(doc, catalog, b"OutputIntents").and_then(|o| as_array(doc, o))?;
    for intent in intents {
        let Some(d) = as_dict(doc, intent) else { continue };
        if dict_get(doc, d, b"S").and_then(name_of) != Some(b"GTS_PDFA1".as_slice()) {
            continue;
        }
        let profile = dict_get(doc, d, b"DestOutputProfile").and_then(|o| as_stream(doc, o))?;
        let bytes = decoded(profile).ok()?;
        return bytes.get(16..20).map(|s| [s[0], s[1], s[2], s[3]]);
    }
    None
}

pub fn content_findings(doc: &Document) -> Vec<HybridFinding> {
    let mut w = Walker {
        doc,
        output_cs: output_colour_space(doc),
        seen_fonts: HashSet::new(),
        seen_images: HashSet::new(),
        seen_forms: HashSet::new(),
        out: Vec::new(),
    };
    for (i, (_, page_id)) in doc.get_pages().into_iter().enumerate() {
        let Ok(page) = doc.get_dictionary(page_id) else { continue };
        let Some((content_id, data)) = page_content(doc, page) else { continue };
        let resources = inherited(doc, page, b"Resources").and_then(|o| as_dict(doc, o));
        let prefix = format!(
            "root/document[0]/pages[{i}]{}/contentStream[0]{}",
            label(page_id, "PDPage"),
            label(content_id, "PDContentStream")
        );
        let gs = GState { fill: Device::Gray, stroke: Device::Gray, font: None, render_mode: 0 };
        w.walk(&data, resources, &prefix, gs);
    }
    w.out
}

/// A page's content: its stream, or the streams of its array joined, under the first one's id.
fn page_content(doc: &Document, page: &Dictionary) -> Option<(ObjectId, Vec<u8>)> {
    match page.get(b"Contents").ok()? {
        Object::Reference(id) => match doc.get_object(*id).ok()? {
            Object::Stream(s) => Some((*id, decoded(s).ok()?)),
            Object::Array(a) => joined(doc, a),
            _ => None,
        },
        Object::Array(a) => joined(doc, a),
        _ => None,
    }
}

fn joined(doc: &Document, items: &[Object]) -> Option<(ObjectId, Vec<u8>)> {
    let first = items.iter().find_map(|o| o.as_reference().ok())?;
    let mut data = Vec::new();
    for item in items {
        if let Some(s) = as_stream(doc, item)
            && let Ok(d) = decoded(s)
        {
            data.extend_from_slice(&d);
            data.push(b'\n');
        }
    }
    Some((first, data))
}

fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut node = page;
    for _ in 0..32 {
        if let Ok(v) = node.get(key) {
            return Some(v);
        }
        node = dict_get(doc, node, b"Parent").and_then(|o| as_dict(doc, o))?;
    }
    None
}

impl Walker<'_> {
    fn resource<'r>(&'r self, resources: Option<&'r Dictionary>, kind: &[u8], name: &[u8]) -> Option<&'r Object> {
        let r = resources?;
        let group = dict_get(self.doc, r, kind).and_then(|o| as_dict(self.doc, o))?;
        group.get(name).ok()
    }

    /// Whether the resources define a default colour space (`DefaultRGB` and the like), which
    /// replaces the device space it names.
    fn has_default(&self, resources: Option<&Dictionary>, key: &[u8]) -> bool {
        self.resource(resources, b"ColorSpace", key).is_some()
    }

    fn device_of_name(&self, resources: Option<&Dictionary>, name: &[u8]) -> Device {
        match name {
            b"DeviceGray" | b"G" => Device::Gray,
            b"DeviceRGB" | b"RGB" => Device::Rgb,
            b"DeviceCMYK" | b"CMYK" => Device::Cmyk,
            b"Pattern" => Device::Other,
            other => match self.resource(resources, b"ColorSpace", other).map(|o| resolve(self.doc, o)) {
                Some(Object::Name(n)) if n != other => self.device_of_name(None, n),
                _ => Device::Other,
            },
        }
    }

    /// The finding for using `device` at `location`, if the rules forbid it there.
    fn check_device(&mut self, device: Device, resources: Option<&Dictionary>, location: String) {
        let (rule, message, default_key, allowed) = match device {
            Device::Rgb => ("VERAPDF-6.2.4.3-2", MSG_RGB, b"DefaultRGB".as_slice(), self.output_cs == Some(*b"RGB ")),
            Device::Cmyk => ("VERAPDF-6.2.4.3-3", MSG_CMYK, b"DefaultCMYK".as_slice(), self.output_cs == Some(*b"CMYK")),
            Device::Gray => ("VERAPDF-6.2.4.3-4", MSG_GRAY, b"DefaultGray".as_slice(), self.output_cs.is_some()),
            Device::Other => return,
        };
        if !allowed && !self.has_default(resources, default_key) {
            self.out.push(err(rule, message, location));
        }
    }

    fn walk(&mut self, data: &[u8], resources: Option<&Dictionary>, prefix: &str, start: GState) {
        let Ok(content) = Content::decode(data) else { return };
        let mut gs = start;
        let mut stack: Vec<GState> = Vec::new();
        for (k, op) in content.operations.iter().enumerate() {
            let at = format!("{prefix}/operators[{k}]");
            let operands = &op.operands;
            match op.operator.as_str() {
                "q" => stack.push(gs.clone()),
                "Q" => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                "g" => {
                    gs.fill = Device::Gray;
                    self.check_device(Device::Gray, resources, format!("{at}/colorSpace[0]"));
                }
                "G" => {
                    gs.stroke = Device::Gray;
                    self.check_device(Device::Gray, resources, format!("{at}/colorSpace[0]"));
                }
                "rg" => {
                    gs.fill = Device::Rgb;
                    self.check_device(Device::Rgb, resources, format!("{at}/colorSpace[0]"));
                }
                "RG" => {
                    gs.stroke = Device::Rgb;
                    self.check_device(Device::Rgb, resources, format!("{at}/colorSpace[0]"));
                }
                "k" => {
                    gs.fill = Device::Cmyk;
                    self.check_device(Device::Cmyk, resources, format!("{at}/colorSpace[0]"));
                }
                "K" => {
                    gs.stroke = Device::Cmyk;
                    self.check_device(Device::Cmyk, resources, format!("{at}/colorSpace[0]"));
                }
                "cs" | "CS" => {
                    let d = operands.first().and_then(name_of).map(|n| self.device_of_name(resources, n)).unwrap_or(Device::Other);
                    if op.operator == "cs" {
                        gs.fill = d;
                    } else {
                        gs.stroke = d;
                    }
                    self.check_device(d, resources, format!("{at}/colorSpace[0]"));
                }
                "Tf" => gs.font = operands.first().and_then(name_of).and_then(|n| self.resource(resources, b"Font", n)).cloned(),
                "Tr" => gs.render_mode = operands.first().and_then(number).map(|n| n as i64).unwrap_or(0),
                "f" | "F" | "f*" => self.check_device(gs.fill, resources, format!("{at}/fillCS[0]")),
                "S" | "s" => self.check_device(gs.stroke, resources, format!("{at}/strokeCS[0]")),
                "B" | "B*" | "b" | "b*" => {
                    self.check_device(gs.fill, resources, format!("{at}/fillCS[0]"));
                    self.check_device(gs.stroke, resources, format!("{at}/strokeCS[0]"));
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if let Some(font) = gs.font.clone() {
                        self.check_font(&font, gs.render_mode, &at);
                    }
                    let mode = gs.render_mode;
                    if matches!(mode, 0 | 2 | 4 | 6) {
                        self.check_device(gs.fill, resources, format!("{at}/fillCS[0]"));
                    }
                    if matches!(mode, 1 | 2 | 5 | 6) {
                        self.check_device(gs.stroke, resources, format!("{at}/strokeCS[0]"));
                    }
                }
                "Do" => {
                    let Some(Object::Reference(id)) = operands.first().and_then(name_of).and_then(|n| self.resource(resources, b"XObject", n)).cloned() else {
                        continue;
                    };
                    let Some(stream) = self.doc.get_object(id).ok().and_then(|o| o.as_stream().ok()) else { continue };
                    match dict_get(self.doc, &stream.dict, b"Subtype").and_then(name_of) {
                        Some(b"Image") => {
                            if !self.seen_images.insert(id) {
                                continue;
                            }
                            let mask = matches!(dict_get(self.doc, &stream.dict, b"ImageMask"), Some(Object::Boolean(true)));
                            if mask {
                                continue;
                            }
                            if let Some(n) = dict_get(self.doc, &stream.dict, b"ColorSpace").and_then(name_of) {
                                let d = self.device_of_name(resources, n);
                                self.check_device(d, resources, format!("{at}/xObject[0]{}/imageCS[0]", label(id, "PDXImage")));
                            }
                        }
                        Some(b"Form") => {
                            if !self.seen_forms.insert(id) {
                                continue;
                            }
                            let Ok(data) = decoded(stream) else { continue };
                            let form_resources = dict_get(self.doc, &stream.dict, b"Resources").and_then(|o| as_dict(self.doc, o)).or(resources);
                            let form_prefix = format!("{at}/xObject[0]{}/contentStream[0]{}", label(id, "PDXForm"), label(id, "PDContentStream"));
                            self.walk(&data, form_resources, &form_prefix, gs.clone());
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn check_font(&mut self, font_obj: &Object, render_mode: i64, at: &str) {
        let doc = self.doc;
        let Object::Reference(id) = font_obj else { return };
        if !self.seen_fonts.insert(*id) {
            return;
        }
        let Some(font) = as_dict(doc, font_obj) else { return };
        let base = dict_get(doc, font, b"BaseFont").and_then(name_of).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        let subtype = dict_get(doc, font, b"Subtype").and_then(name_of).unwrap_or_default();
        let loc = format!("{at}/font[0]({base})");
        if subtype != b"Type3" && subtype != b"Type0" && render_mode != 3 && !contains_font_file(doc, font) {
            self.out.push(err("VERAPDF-6.2.11.4.1-1", MSG_FONT_EMBEDDED, loc.clone()));
        }
        if subtype == b"Type0"
            && let Some(cid) = dict_get(doc, font, b"DescendantFonts").and_then(|o| as_array(doc, o)).and_then(|a| a.first()).and_then(|o| as_dict(doc, o))
        {
            let cid_base = dict_get(doc, cid, b"BaseFont").and_then(name_of).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
            let cid_loc = format!("{loc}/DescendantFonts[0]({cid_base})");
            let embedded = contains_font_file(doc, cid);
            if render_mode != 3 && !embedded {
                self.out.push(err("VERAPDF-6.2.11.4.1-1", MSG_FONT_EMBEDDED, cid_loc.clone()));
            }
            if embedded && is_subset_name(&cid_base) && !cid_set_lists_all_glyphs(doc, cid) {
                self.out.push(err("VERAPDF-6.2.11.4.2-2", MSG_CIDSET, cid_loc));
            }
        }
    }
}

fn descriptor<'a>(doc: &'a Document, font: &'a Dictionary) -> Option<&'a Dictionary> {
    dict_get(doc, font, b"FontDescriptor").and_then(|o| as_dict(doc, o))
}

fn contains_font_file(doc: &Document, font: &Dictionary) -> bool {
    descriptor(doc, font).is_some_and(|d| [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"].iter().any(|k| dict_get(doc, d, k).and_then(|o| as_stream(doc, o)).is_some()))
}

/// `fontName.search(/[A-Z]{6}\+/) == 0`: a subset prefix such as `ABCDEF+`.
fn is_subset_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 7 && b[..6].iter().all(u8::is_ascii_uppercase) && b[6] == b'+'
}

/// `cidSetListsAllGlyphs` for a TrueType CID font (CIDFontType2): every CID of the font program
/// (but CID 0) is in the CIDSet, and every CID in the CIDSet is in the font program. A CIDFont
/// without a CIDSet passes; one with another kind of font program is not checked here.
fn cid_set_lists_all_glyphs(doc: &Document, cid: &Dictionary) -> bool {
    let Some(desc) = descriptor(doc, cid) else { return true };
    let Some(set_stream) = dict_get(doc, desc, b"CIDSet").and_then(|o| as_stream(doc, o)) else { return true };
    let Some(program) = dict_get(doc, desc, b"FontFile2").and_then(|o| as_stream(doc, o)) else { return true };
    let Ok(set) = decoded(set_stream) else { return false };
    let Ok(ttf) = decoded(program) else { return false };
    let Some((num_glyphs, num_hmetrics)) = truetype_counts(&ttf) else { return false };
    let bit = |i: usize| set.get(i / 8).is_some_and(|b| b >> (7 - i % 8) & 1 == 1);
    let set_len = (0..set.len() * 8).rev().find(|&i| bit(i)).map_or(0, |i| i + 1);
    // CIDToGIDMap: Identity (the default) or a stream of two-byte GIDs.
    let map: Option<Vec<usize>> = match dict_get(doc, cid, b"CIDToGIDMap") {
        Some(o) => match as_stream(doc, o) {
            Some(s) => decoded(s).ok().map(|m| m.chunks_exact(2).map(|c| usize::from(u16::from_be_bytes([c[0], c[1]]))).collect()),
            None => None,
        },
        None => None,
    };
    let contains = |c: usize| match &map {
        None => c < num_glyphs,
        Some(m) => m.get(c).is_some_and(|&g| g < num_glyphs),
    };
    let cid_list: Vec<usize> = match &map {
        None => (0..num_hmetrics).collect(),
        Some(m) => (0..m.len()).filter(|&c| contains(c)).collect(),
    };
    if cid_list.iter().any(|&c| c != 0 && !bit(c)) {
        return false;
    }
    !(1..set_len).any(|i| bit(i) && !contains(i))
}

/// numGlyphs (maxp) and numberOfHMetrics (hhea) of a TrueType font program.
fn truetype_counts(ttf: &[u8]) -> Option<(usize, usize)> {
    let u16_at = |o: usize| ttf.get(o..o + 2).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])));
    let u32_at = |o: usize| ttf.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let tables = u16_at(4)?;
    let mut maxp = None;
    let mut hhea = None;
    for t in 0..tables {
        let rec = 12 + t * 16;
        let tag = ttf.get(rec..rec + 4)?;
        let offset = u32_at(rec + 8)?;
        match tag {
            b"maxp" => maxp = u16_at(offset + 4),
            b"hhea" => hhea = u16_at(offset + 34),
            _ => {}
        }
    }
    Some((maxp?, hhea?))
}
