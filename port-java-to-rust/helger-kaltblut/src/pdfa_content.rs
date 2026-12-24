//! veraPDF's PDF/A-3 rules on page content: device colour spaces without an output intent
//! (6.2.4.3-2/-3/-4), fonts that are not embedded (6.2.11.4.1-1) and CIDSet streams that do not
//! list the CIDs of an embedded TrueType CID font (6.2.11.4.2-2).
//!
//! veraPDF walks each page's content stream operator by operator; a finding's location names the
//! page, the content stream, the operator's position and the link of its model object (`fillCS`,
//! `strokeCS`, `colorSpace`, `font`, `xObject`). Fonts and images are checked once each, at their
//! first use, as veraPDF checks an object it has met before only once.

use std::collections::{HashMap, HashSet};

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

pub(crate) struct Walker<'a> {
    doc: &'a Document,
    /// The colour space of the PDF/A output intent's profile ("RGB ", "CMYK", "GRAY"), if any.
    output_cs: Option<[u8; 4]>,
    pub(crate) require_unicode: bool,
    unicode_maps: HashMap<ObjectId, HashMap<u32, String>>,
    glyph_errors: HashSet<(ObjectId, &'static str)>,
    seen_fonts: HashSet<ObjectId>,
    seen_images: HashSet<ObjectId>,
    /// Content streams already walked (a form's, an appearance's), by their stream's id.
    seen_forms: HashSet<ObjectId>,
    seen_gs: HashSet<ObjectId>,
    pub(crate) out: Vec<HybridFinding>,
}

const BLEND_MODES: [&[u8]; 17] = [
    b"Normal", b"Compatible", b"Multiply", b"Screen", b"Overlay", b"Darken", b"Lighten", b"ColorDodge", b"ColorBurn",
    b"HardLight", b"SoftLight", b"Difference", b"Exclusion", b"Hue", b"Saturation", b"Color", b"Luminosity",
];

/// The operators of ISO 32000-1 (Annex A).
pub(crate) fn is_defined_operator(op: &str) -> bool {
    matches!(
        op,
        "b" | "B" | "b*" | "B*" | "BDC" | "BI" | "BMC" | "BT" | "BX" | "c" | "cm" | "CS" | "cs" | "d" | "d0" | "d1" | "Do" | "DP"
            | "EI" | "EMC" | "ET" | "EX" | "f" | "F" | "f*" | "G" | "g" | "gs" | "h" | "i" | "ID" | "j" | "J" | "K" | "k" | "l"
            | "m" | "M" | "MP" | "n" | "q" | "Q" | "re" | "RG" | "rg" | "ri" | "s" | "S" | "SC" | "sc" | "SCN" | "scn" | "sh"
            | "T*" | "Tc" | "Td" | "TD" | "Tf" | "Tj" | "TJ" | "TL" | "Tm" | "Tr" | "Ts" | "Tw" | "Tz" | "v" | "w" | "W" | "W*"
            | "y" | "'" | "\""
    )
}

/// A finding of rule `id` (as "6.3.2-1") with the profile's description.
pub(crate) fn rule(id: &str, location: String) -> HybridFinding {
    err(&format!("VERAPDF-{id}"), crate::pdfa_rules::description(id), location)
}

fn err(rule: &str, message: &str, location: String) -> HybridFinding {
    HybridFinding { rule_id: rule.to_string(), severity: Severity::Error, message: message.to_string(), location: Some(location) }
}

pub(crate) fn label((n, g): ObjectId, kind: &str) -> String {
    format!("({n} {g} obj {kind})")
}

pub(crate) fn number(o: &Object) -> Option<f64> {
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
    let mut w = Walker::new(doc);
    for (i, (_, page_id)) in doc.get_pages().into_iter().enumerate() {
        w.walk_page(i, page_id);
    }
    w.out
}

const START: GState = GState { fill: Device::Gray, stroke: Device::Gray, font: None, render_mode: 0 };

impl<'a> Walker<'a> {
    pub(crate) fn new(doc: &'a Document) -> Self {
        Walker {
            doc,
            output_cs: output_colour_space(doc),
            require_unicode: false,
            unicode_maps: HashMap::new(),
            glyph_errors: HashSet::new(),
            seen_fonts: HashSet::new(),
            seen_images: HashSet::new(),
            seen_forms: HashSet::new(),
            seen_gs: HashSet::new(),
            out: Vec::new(),
        }
    }

    /// The content stream of page `i`: `root/document[0]/pages[i](..)/contentStream[0]..`.
    pub(crate) fn walk_page(&mut self, i: usize, page_id: ObjectId) {
        let doc = self.doc;
        let Ok(page) = doc.get_dictionary(page_id) else { return };
        let Some((content_id, data)) = page_content(doc, page) else { return };
        let resources = inherited(doc, page, b"Resources").and_then(|o| as_dict(doc, o));
        let stream_label = content_id.map(|id| label(id, "PDContentStream")).unwrap_or_default();
        let prefix = format!("root/document[0]/pages[{i}]{}/contentStream[0]{stream_label}", label(page_id, "PDPage"));
        self.walk(&data, resources, &prefix, START);
    }

    /// An annotation's appearance stream: `<annot>/appearance[0]/contentStream[0](..)`, walked once.
    pub(crate) fn walk_appearance(&mut self, annot_path: &str, index: usize, form: &Object) {
        let Object::Reference(id) = form else { return };
        let Some(stream) = self.doc.get_object(*id).ok().and_then(|o| o.as_stream().ok()) else { return };
        if !self.seen_forms.insert(*id) {
            return;
        }
        let Ok(data) = decoded(stream) else { return };
        let resources = dict_get(self.doc, &stream.dict, b"Resources").and_then(|o| as_dict(self.doc, o));
        let prefix = format!("{annot_path}/appearance[{index}]/contentStream[0]{}", label(*id, "PDContentStream"));
        self.walk(&data, resources, &prefix, START);
    }
}

/// A page's content: its stream (with its id), or the streams of its array joined (no id).
fn page_content(doc: &Document, page: &Dictionary) -> Option<(Option<ObjectId>, Vec<u8>)> {
    match page.get(b"Contents").ok()? {
        Object::Reference(id) => match doc.get_object(*id).ok()? {
            Object::Stream(s) => Some((Some(*id), decoded(s).ok()?)),
            Object::Array(a) => joined(doc, a),
            _ => None,
        },
        Object::Array(a) => joined(doc, a),
        _ => None,
    }
}

fn joined(doc: &Document, items: &[Object]) -> Option<(Option<ObjectId>, Vec<u8>)> {
    items.iter().find_map(|o| o.as_reference().ok())?;
    let mut data = Vec::new();
    for item in items {
        if let Some(s) = as_stream(doc, item)
            && let Ok(d) = decoded(s)
        {
            data.extend_from_slice(&d);
            data.push(b'\n');
        }
    }
    Some((None, data))
}

pub(crate) fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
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
                "q" => {
                    stack.push(gs.clone());
                    if stack.len() > 28 {
                        self.out.push(rule("6.1.13-8", at.clone()));
                    }
                }
                "Q" => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                "gs" => {
                    if let Some(g) = operands.first().and_then(name_of).and_then(|n| self.resource(resources, b"ExtGState", n)).cloned() {
                        self.check_ext_gstate(&g, &at);
                    }
                }
                "ri" => {
                    if let Some(n) = operands.first().and_then(name_of) {
                        self.check_intent(n, format!("{at}/renderingIntent[0]"));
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
                        self.check_glyphs(&font, operands, gs.render_mode, &at);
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
                            let loc = format!("{at}/xObject[0]{}", label(id, "PDXImage"));
                            self.image_rules(&stream.dict, &loc, false);
                            let mask = matches!(dict_get(self.doc, &stream.dict, b"ImageMask"), Some(Object::Boolean(true)));
                            if !mask && let Some(n) = dict_get(self.doc, &stream.dict, b"ColorSpace").and_then(name_of) {
                                let d = self.device_of_name(resources, n);
                                self.check_device(d, resources, format!("{loc}/imageCS[0]"));
                            }
                            self.image_links(&stream.dict, &loc, resources);
                        }
                        Some(b"Form") => {
                            let loc = format!("{at}/xObject[0]");
                            if stream.dict.get(b"Ref").is_ok() {
                                self.out.push(rule("6.2.9-2", loc.clone()));
                            }
                            let ps2 = dict_get(self.doc, &stream.dict, b"Subtype2").and_then(name_of) == Some(b"PS".as_slice());
                            if ps2 || stream.dict.get(b"PS").is_ok() || stream.dict.get(b"OPI").is_ok() {
                                self.out.push(rule("6.2.9-1", loc.clone()));
                            }
                            if !self.seen_forms.insert(id) {
                                continue;
                            }
                            let Ok(data) = decoded(stream) else { continue };
                            let form_resources = dict_get(self.doc, &stream.dict, b"Resources").and_then(|o| as_dict(self.doc, o)).or(resources);
                            let form_prefix = format!("{loc}/contentStream[0]{}", label(id, "PDContentStream"));
                            self.walk(&data, form_resources, &form_prefix, gs.clone());
                        }
                        Some(b"PS") => {
                            if self.seen_images.insert(id) {
                                self.out.push(rule("6.2.9-3", format!("{at}/xObject[0]{}", label(id, "PDXObject"))));
                            }
                        }
                        _ => {}
                    }
                }
                other => {
                    if !is_defined_operator(other) {
                        self.out.push(rule("6.2.2-1", at.clone()));
                    }
                }
            }
        }
    }

    /// `PDExtGState`: 6.2.5-1, -2, -3, then its links HT, bm and RI.
    fn check_ext_gstate(&mut self, g: &Object, at: &str) {
        let doc = self.doc;
        let id = g.as_reference().ok();
        if let Some(id) = id
            && !self.seen_gs.insert(id)
        {
            return;
        }
        let Some(d) = as_dict(doc, g) else { return };
        let loc = format!("{at}/extGState[0]{}", id.map(|i| label(i, "PDExtGState")).unwrap_or_default());
        if d.get(b"TR").is_ok() {
            self.out.push(rule("6.2.5-1", loc.clone()));
        }
        if let Some(tr2) = dict_get(doc, d, b"TR2")
            && name_of(tr2) != Some(b"Default".as_slice())
        {
            self.out.push(rule("6.2.5-2", loc.clone()));
        }
        if d.get(b"HTP").is_ok() {
            self.out.push(rule("6.2.5-3", loc.clone()));
        }
        if let Some(ht) = d.get(b"HT").ok()
            && let Some(h) = as_dict(doc, ht).or_else(|| as_stream(doc, ht).map(|s| &s.dict))
        {
            let hl = format!("{loc}/HT[0]{}", ht.as_reference().ok().map(|i| label(i, "PDHalftone")).unwrap_or_default());
            let kind = dict_get(doc, h, b"HalftoneType").and_then(number);
            if !matches!(kind, Some(t) if t == 1.0 || t == 5.0) {
                self.out.push(rule("6.2.5-4", hl.clone()));
            }
            if h.get(b"HalftoneName").is_ok() {
                self.out.push(rule("6.2.5-5", hl));
            }
        }
        if let Some(bm) = dict_get(doc, d, b"BM") {
            let name = match bm {
                Object::Array(a) => a.first().and_then(name_of),
                o => name_of(o),
            };
            if let Some(n) = name
                && !BLEND_MODES.contains(&n)
            {
                self.out.push(rule("6.2.10-1", format!("{loc}/bm[0]")));
            }
        }
        if let Some(n) = dict_get(doc, d, b"RI").and_then(name_of) {
            self.check_intent(n, format!("{loc}/RI[0]"));
        }
    }

    fn check_intent(&mut self, name: &[u8], location: String) {
        if !matches!(name, b"RelativeColorimetric" | b"AbsoluteColorimetric" | b"Perceptual" | b"Saturation") {
            self.out.push(rule("6.2.6-1", location));
        }
    }

    /// `PDXImage` (6.2.8-2, -4, -1, -3), after `PDMaskImage`'s 6.2.8-5 for a stencil mask.
    fn image_rules(&mut self, d: &Dictionary, loc: &str, stencil_mask: bool) {
        let doc = self.doc;
        let bpc = dict_get(doc, d, b"BitsPerComponent").and_then(number);
        if stencil_mask && bpc.is_some_and(|b| b != 1.0) {
            self.out.push(rule("6.2.8-5", loc.to_string()));
        }
        if d.get(b"OPI").is_ok() {
            self.out.push(rule("6.2.8-2", loc.to_string()));
        }
        let is_mask = matches!(dict_get(doc, d, b"ImageMask"), Some(Object::Boolean(true)));
        if !is_mask && bpc.is_some_and(|b| ![1.0, 2.0, 4.0, 8.0, 16.0].contains(&b)) {
            self.out.push(rule("6.2.8-4", loc.to_string()));
        }
        if d.get(b"Alternates").is_ok() {
            self.out.push(rule("6.2.8-1", loc.to_string()));
        }
        if matches!(dict_get(doc, d, b"Interpolate"), Some(Object::Boolean(true))) {
            self.out.push(rule("6.2.8-3", loc.to_string()));
        }
    }

    /// The links of `PDXImage` after `imageCS`: Intent, SMask and Mask.
    fn image_links(&mut self, d: &Dictionary, loc: &str, resources: Option<&Dictionary>) {
        let doc = self.doc;
        if let Some(n) = dict_get(doc, d, b"Intent").and_then(name_of) {
            self.check_intent(n, format!("{loc}/Intent[0]"));
        }
        for (key, kind) in [(b"SMask".as_slice(), "PDSMaskImage"), (b"Mask", "PDMaskImage")] {
            let Some(Object::Reference(id)) = d.get(key).ok() else { continue };
            let Some(s) = doc.get_object(*id).ok().and_then(|o| o.as_stream().ok()) else { continue };
            if !self.seen_images.insert(*id) {
                continue;
            }
            let ml = format!("{loc}/{}[0]{}", String::from_utf8_lossy(key), label(*id, kind));
            self.image_rules(&s.dict, &ml, kind == "PDMaskImage");
            let mask = matches!(dict_get(doc, &s.dict, b"ImageMask"), Some(Object::Boolean(true)));
            if !mask && let Some(n) = dict_get(doc, &s.dict, b"ColorSpace").and_then(name_of) {
                let dv = self.device_of_name(resources, n);
                self.check_device(dv, resources, format!("{ml}/imageCS[0]"));
            }
        }
    }

    // Identity CMaps use two-byte character codes equal to the CID. Check only codes
    // actually shown, including strings interleaved with positioning numbers in TJ.
    fn check_glyphs(&mut self, obj: &Object, operands: &[Object], mode: i64, at: &str) {
        let doc = self.doc;
        let Object::Reference(id) = obj else { return };
        let Some(font) = as_dict(doc, obj) else { return };
        if !matches!(dict_get(doc, font, b"Encoding").and_then(name_of), Some(b"Identity-H" | b"Identity-V")) {
            return;
        }
        let Some(cid) = dict_get(doc, font, b"DescendantFonts").and_then(|o| as_array(doc, o))
            .and_then(|a| a.first()).and_then(|o| as_dict(doc, o)) else { return };
        let no_map = missing_gid_map(doc, cid);
        if !self.require_unicode && !no_map {
            return;
        }
        let unicode = self.unicode_maps.entry(*id).or_insert_with(|| {
            dict_get(doc, font, b"ToUnicode").and_then(|o| as_stream(doc, o))
                .and_then(|s| decoded(s).ok()).map(|data| crate::text::parse_cmap(&data)).unwrap_or_default()
        });
        let strings = operands.iter().flat_map(|op| match op {
            Object::Array(a) => a.as_slice(),
            o => std::slice::from_ref(o),
        }).filter_map(|o| o.as_str().ok());
        for (i, bytes) in strings.flat_map(|s| s.chunks_exact(2)).enumerate() {
            let code = u32::from(u16::from_be_bytes([bytes[0], bytes[1]]));
            let mut report = |rule_id| {
                if self.glyph_errors.insert((*id, rule_id)) {
                    self.out.push(rule(rule_id, format!("{at}/usedGlyphs[{i}]")));
                }
            };
            if self.require_unicode {
                match unicode.get(&code) {
                    None => report("6.2.11.7.2-1"),
                    Some(s) if s.contains(['\0', '\u{feff}', '\u{fffe}']) => report("6.2.11.7.2-2"),
                    _ => {}
                }
            }
            // Without the required Type 2 mapping veraPDF resolves the glyph to
            // .notdef. Its program width cannot be matched to the requested CID.
            if no_map && code != 0 {
                report("6.2.11.8-1");
                if mode != 3 {
                    report("6.2.11.4.1-2");
                    report("6.2.11.5-1");
                }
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
            if missing_gid_map(doc, cid) {
                self.out.push(rule("6.2.11.3.2-1", cid_loc.clone()));
            }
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

fn missing_gid_map(doc: &Document, cid: &Dictionary) -> bool {
    dict_get(doc, cid, b"Subtype").and_then(name_of) == Some(b"CIDFontType2")
        && !matches!(dict_get(doc, cid, b"CIDToGIDMap"), Some(Object::Stream(_)))
        && dict_get(doc, cid, b"CIDToGIDMap").and_then(name_of) != Some(b"Identity")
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
