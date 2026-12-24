//! veraPDF's walk over a PDF/A-3 document, for the rules that are not about content streams:
//! the file's objects (strings, numbers, names, streams, file specifications), the catalog, the
//! pages' actions, annotations and boxes, the interactive form, signatures, outlines and optional
//! content.
//!
//! veraPDF checks each object when its walk reaches it: depth first, along the links of the
//! object's model type in their order (`CosDocument`: EmbeddedFiles, trailer, indirectObjects,
//! document; `PDDocument`: pages, metadata, AcroForm, AA, OpenAction, Outlines, OCProperties,
//! Perms; ...). An object with an id (an indirect PD object) is checked once; the location names
//! the path to the first visit. Where several rules fail on one object, veraPDF reports them in
//! the iteration order of a hash set that depends on the Java VM's state, so that order varies
//! between runs of the Java app; this walk uses one fixed order.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::java_map::java_string_hash;
use crate::pdf::*;
use crate::pdfa_content::{inherited, label, number, rule, Walker};

pub(crate) struct Model<'a> {
    doc: &'a Document,
    bytes: &'a [u8],
    pub(crate) w: Walker<'a>,
    seen: HashSet<String>,
}

fn name_of(o: &Object) -> Option<&[u8]> {
    o.as_name().ok()
}

fn id_label(o: &Object, kind: &str) -> String {
    o.as_reference().ok().map(|id| label(id, kind)).unwrap_or_default()
}

/// The keys of a dictionary in the iteration order of veraPDF's `HashMap<ASAtom, COSObject>`
/// (filled in the order of the file).
pub(crate) fn java_key_order(d: &Dictionary) -> Vec<(&[u8], &Object)> {
    let entries: Vec<(&[u8], &Object)> = d.iter().map(|(k, v)| (k.as_slice(), v)).collect();
    let mut cap: usize = 16;
    while entries.len() as f64 > cap as f64 * 0.75 {
        cap *= 2;
    }
    let bucket = |k: &[u8]| {
        let h = java_string_hash(&String::from_utf8_lossy(k)) as u32;
        ((h ^ (h >> 16)) as usize) & (cap - 1)
    };
    let mut ordered: Vec<(usize, usize, (&[u8], &Object))> = entries.into_iter().enumerate().map(|(i, e)| (bucket(e.0), i, e)).collect();
    ordered.sort_by_key(|(b, i, _)| (*b, *i));
    ordered.into_iter().map(|(_, _, e)| e).collect()
}

/// Strings in the iteration order of a `HashMap<String, _>` filled in the given order.
fn java_string_order(keys: Vec<String>) -> Vec<String> {
    let mut cap: usize = 16;
    while keys.len() as f64 > cap as f64 * 0.75 {
        cap *= 2;
    }
    let mut ordered: Vec<(usize, usize, String)> = keys
        .into_iter()
        .enumerate()
        .map(|(i, k)| {
            let h = java_string_hash(&k) as u32;
            (((h ^ (h >> 16)) as usize) & (cap - 1), i, k)
        })
        .collect();
    ordered.sort_by_key(|(b, i, _)| (*b, *i));
    ordered.into_iter().map(|(_, _, k)| k).collect()
}

const ANNOT_TYPES: [&[u8]; 22] = [
    b"Text", b"Link", b"FreeText", b"Line", b"Square", b"Circle", b"Polygon", b"PolyLine", b"Highlight", b"Underline",
    b"Squiggly", b"StrikeOut", b"Stamp", b"Caret", b"Ink", b"Popup", b"FileAttachment", b"Widget", b"PrinterMark",
    b"TrapNet", b"Watermark", b"Redact",
];

fn annot_kind(subtype: Option<&[u8]>) -> &'static str {
    match subtype.unwrap_or_default() {
        b"3D" => "PD3DAnnot",
        b"FileAttachment" => "PDFileAttachmentAnnot",
        b"Ink" => "PDInkAnnot",
        b"Link" => "PDLinkAnnot",
        b"Movie" => "PDMovieAnnot",
        b"Popup" => "PDPopupAnnot",
        b"PrinterMark" => "PDPrinterMarkAnnot",
        b"RichMedia" => "PDRichMediaAnnot",
        b"Screen" => "PDScreenAnnot",
        b"Sound" => "PDSoundAnnot",
        b"Stamp" => "PDRubberStampAnnot",
        b"TrapNet" => "PDTrapNetAnnot",
        b"Watermark" => "PDWatermarkAnnot",
        b"Widget" => "PDWidgetAnnot",
        b"Caret" | b"Circle" | b"FreeText" | b"Highlight" | b"Line" | b"Polygon" | b"PolyLine" | b"Redact" | b"StrikeOut"
        | b"Square" | b"Squiggly" | b"Text" | b"Underline" => "PDMarkupAnnot",
        _ => "PDAnnot",
    }
}

const FILTERS: [&[u8]; 8] =
    [b"ASCIIHexDecode", b"ASCII85Decode", b"FlateDecode", b"RunLengthDecode", b"CCITTFaxDecode", b"JBIG2Decode", b"DCTDecode", b"JPXDecode"];

impl<'a> Model<'a> {
    pub(crate) fn new(doc: &'a Document, bytes: &'a [u8]) -> Self {
        Model { doc, bytes, w: Walker::new(doc), seen: HashSet::new() }
    }

    fn push(&mut self, id: &str, location: String) {
        self.w.out.push(rule(id, location));
    }

    /// Whether `key` (an object id with its model type) is met for the first time.
    fn first_visit(&mut self, o: &Object, kind: &str) -> bool {
        match o.as_reference() {
            Ok((n, g)) => self.seen.insert(format!("{n} {g} {kind}")),
            Err(_) => true,
        }
    }

    // -----------------------------------------------------------------------------------------
    // The COS layer

    /// `root/EmbeddedFiles[i]`: the file specifications of the embedded files name tree.
    pub(crate) fn embedded_files(&mut self, files: &[&'a Object]) {
        for (i, f) in files.iter().enumerate() {
            if let Some(d) = as_dict(self.doc, f) {
                self.cos_dict(d, &format!("root/EmbeddedFiles[{i}]"), true);
            }
        }
    }

    /// `root/trailer[0]`: 6.1.3-2, then the Info dictionary, then the trailer's own entries.
    pub(crate) fn trailer(&mut self) {
        let doc = self.doc;
        let trailer = &doc.trailer;
        // lopdf removes Encrypt when the empty password opens the file.
        if doc.was_encrypted() || trailer.get(b"Encrypt").is_ok() {
            self.push("6.1.3-2", "root/trailer[0]".into());
        }
        if let Some(info) = dict_get(doc, trailer, b"Info").and_then(|o| as_dict(doc, o)) {
            self.cos_dict(info, "root/trailer[0]/Info[0]", false);
        }
        self.cos_entries(trailer, "root/trailer[0]");
    }

    /// `root/indirectObjects[i](n g)/directObject[0]`, in veraPDF's order of the objects.
    pub(crate) fn indirect_objects(&mut self, order: &[ObjectId]) {
        let doc = self.doc;
        for (i, id) in order.iter().enumerate() {
            let Ok(o) = doc.get_object(*id) else { continue };
            self.cos_object(o, &format!("root/indirectObjects[{i}]({} {})/directObject[0]", id.0, id.1));
        }
    }

    fn cos_object(&mut self, o: &'a Object, path: &str) {
        match o {
            Object::Dictionary(d) => self.cos_dict(d, path, is_filespec(d)),
            Object::Stream(s) => {
                if s.dict.get(b"F").is_ok() || s.dict.get(b"FFilter").is_ok() || s.dict.get(b"FDecodeParms").is_ok() {
                    self.push("6.1.7.1-3", path.to_string());
                }
                let filters: Vec<&[u8]> = match dict_get(self.doc, &s.dict, b"Filter") {
                    Some(Object::Name(n)) => vec![n.as_slice()],
                    Some(Object::Array(a)) => a.iter().filter_map(|f| name_of(resolve(self.doc, f))).collect(),
                    _ => vec![],
                };
                for (j, f) in filters.iter().enumerate() {
                    let crypt_identity = *f == b"Crypt"
                        && dict_get(self.doc, &s.dict, b"DecodeParms").and_then(|p| as_dict(self.doc, p)).and_then(|p| dict_get(self.doc, p, b"Name")).and_then(name_of)
                            == Some(b"Identity".as_slice());
                    if !FILTERS.contains(f) && !crypt_identity {
                        self.push("6.1.7.2-1", format!("{path}/filters[{j}]"));
                    }
                }
                self.cos_entries(&s.dict, path);
            }
            Object::Array(a) => {
                for (j, e) in a.iter().enumerate() {
                    if !matches!(e, Object::Reference(_)) {
                        self.cos_object(e, &format!("{path}/elements[{j}]"));
                    }
                }
            }
            Object::String(s, _) => {
                if s.len() >= 32768 {
                    self.push("6.1.13-3", path.to_string());
                }
            }
            Object::Integer(i) => {
                if *i > i64::from(i32::MAX) || *i < i64::from(i32::MIN) {
                    self.push("6.1.13-1", path.to_string());
                }
            }
            Object::Real(r) => {
                let r = f64::from(*r);
                if r != 0.0 && r.abs() < 1.175e-38 {
                    self.push("6.1.13-5", path.to_string());
                }
                if !(-3.403e38..=3.403e38).contains(&r) {
                    self.push("6.1.13-2", path.to_string());
                }
            }
            Object::Name(n) => {
                if n.len() > 127 {
                    self.push("6.1.13-4", path.to_string());
                }
            }
            _ => {}
        }
    }

    /// A dictionary: as a file specification (6.8-2, 6.8-3, its embedded file), then its keys
    /// and its direct values.
    fn cos_dict(&mut self, d: &'a Dictionary, path: &str, filespec: bool) {
        let doc = self.doc;
        if filespec {
            let ef = dict_get(doc, d, b"EF").and_then(|o| as_dict(doc, o));
            if ef.is_some() && (d.get(b"F").is_err() || d.get(b"UF").is_err()) {
                self.push("6.8-2", path.to_string());
            }
            if d.get(b"AFRelationship").is_err() {
                self.push("6.8-3", path.to_string());
            }
            if let Some(ef) = ef {
                for (j, key) in [b"F".as_slice(), b"UF"].iter().enumerate() {
                    let Some(o) = ef.get(key).ok() else { continue };
                    let Some(stream) = as_stream(doc, o) else { continue };
                    if !self.first_visit(o, "EmbeddedFile") {
                        continue;
                    }
                    let subtype = dict_get(doc, &stream.dict, b"Subtype").and_then(name_of).map(|n| String::from_utf8_lossy(n).into_owned());
                    if !subtype.as_deref().is_some_and(is_mime_type) {
                        self.push("6.8-1", format!("{path}/EF[{j}]{}", id_label(o, "EmbeddedFile")));
                    }
                }
            }
        }
        self.cos_entries(d, path);
    }

    fn cos_entries(&mut self, d: &'a Dictionary, path: &str) {
        let entries = java_key_order(d);
        for (k, (key, _)) in entries.iter().enumerate() {
            if key.len() > 127 {
                self.push("6.1.13-4", format!("{path}/keys[{k}]"));
            }
        }
        for (k, (_, value)) in entries.iter().enumerate() {
            if !matches!(value, Object::Reference(_)) {
                self.cos_object(value, &format!("{path}/values[{k}]"));
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The PD layer

    /// `PDDocument` (6.10-1; 6.6.2.1-1 is reported by the caller; then 6.5.2-1).
    pub(crate) fn document_rules_before(&mut self) {
        let doc = self.doc;
        let Ok(catalog) = doc.catalog() else { return };
        let alt = dict_get(doc, catalog, b"Names").and_then(|o| as_dict(doc, o)).is_some_and(|n| n.get(b"AlternatePresentations").is_ok());
        if alt {
            self.push("6.10-1", "root/document[0]".into());
        }
    }

    pub(crate) fn document_rules_after(&mut self) {
        let doc = self.doc;
        let Ok(catalog) = doc.catalog() else { return };
        if catalog.get(b"AA").is_ok() {
            self.push("6.5.2-1", "root/document[0]".into());
        }
    }

    /// `root/document[0]/pages[i]`: the page's rules, its actions, its content, its annotations
    /// and its boxes.
    pub(crate) fn page(&mut self, i: usize, page_id: ObjectId) {
        let doc = self.doc;
        let Ok(page) = doc.get_dictionary(page_id) else { return };
        let path = format!("root/document[0]/pages[{i}]{}", label(page_id, "PDPage"));
        if page.get(b"AA").is_ok() {
            self.push("6.5.2-2", path.clone());
        }
        if page.get(b"PresSteps").is_ok() {
            self.push("6.10-2", path.clone());
        }
        if let Some(aa) = dict_get(doc, page, b"AA").and_then(|o| as_dict(doc, o)) {
            self.additional_actions(aa, &[b"O", b"C"], &format!("{path}/AA[0]"));
        }
        self.w.walk_page(i, page_id);
        if let Some(annots) = dict_get(doc, page, b"Annots").and_then(|o| as_array(doc, o)) {
            for (j, a) in annots.iter().enumerate() {
                self.annotation(a, &path, j);
            }
        }
        for key in [b"MediaBox".as_slice(), b"CropBox", b"BleedBox", b"TrimBox", b"ArtBox"] {
            let value = if key == b"MediaBox" || key == b"CropBox" { inherited(doc, page, key) } else { page.get(key).ok() };
            let Some(bbox) = value.and_then(|o| as_array(doc, o)) else { continue };
            let n: Vec<f64> = bbox.iter().filter_map(|o| number(resolve(doc, o))).collect();
            if n.len() == 4 {
                let (w, h) = ((n[2] - n[0]).abs(), (n[3] - n[1]).abs());
                if !(3.0..=14400.0).contains(&w) || !(3.0..=14400.0).contains(&h) {
                    self.push("6.1.13-11", format!("{path}/{}[0]", String::from_utf8_lossy(key)));
                }
            }
        }
    }

    fn annotation(&mut self, a: &'a Object, page_path: &str, j: usize) {
        let doc = self.doc;
        let Some(d) = as_dict(doc, a) else { return };
        let subtype = dict_get(doc, d, b"Subtype").and_then(name_of);
        let kind = annot_kind(subtype);
        if !self.first_visit(a, kind) {
            return;
        }
        let path = format!("{page_path}/annots[{j}]{}", id_label(a, kind));
        if kind == "PDWidgetAnnot" && (d.get(b"A").is_ok() || d.get(b"AA").is_ok()) {
            self.push("6.4.1-1", path.clone());
        }
        let f = dict_get(doc, d, b"F").and_then(number).map(|f| f as i64);
        let ap = dict_get(doc, d, b"AP").and_then(|o| as_dict(doc, o));
        let ap_only_n = ap.is_some_and(|ap| ap.len() == 1 && ap.get(b"N").is_ok());
        let n = ap.and_then(|ap| ap.get(b"N").ok()).map(|n| resolve(doc, n));
        let n_type = match n {
            Some(Object::Dictionary(_)) => Some("Dict"),
            Some(Object::Stream(_)) => Some("Stream"),
            _ => None,
        };
        let ft = field_type(doc, d);
        let widget_btn = subtype == Some(b"Widget".as_slice()) && ft.as_deref() == Some(b"Btn".as_slice());
        let has_appearances = matches!(n, Some(Object::Dictionary(states)) if !states.is_empty() && states.iter().all(|(_, s)| as_stream(doc, s).is_some()));
        let rect: Vec<f64> = dict_get(doc, d, b"Rect").and_then(|o| as_array(doc, o)).map(|r| r.iter().filter_map(|o| number(resolve(doc, o))).collect()).unwrap_or_default();
        // Without a /Rect, width and height are null, and null is not 0.
        let (width, height) = if rect.len() == 4 { (rect[2] - rect[0], rect[3] - rect[1]) } else { (f64::NAN, f64::NAN) };
        let is = |t: &[u8]| subtype == Some(t);
        // 6.3.3-3, 6.3.2-1, 6.3.3-4, 6.3.3-1, 6.3.2-2, 6.3.1-1, 6.3.3-2
        if ap_only_n && widget_btn && !(n_type == Some("Dict") && has_appearances) {
            self.push("6.3.3-3", path.clone());
        }
        if !is(b"Popup") && f.is_none() {
            self.push("6.3.2-1", path.clone());
        }
        if ap_only_n && !widget_btn && n_type != Some("Stream") {
            self.push("6.3.3-4", path.clone());
        }
        if !(width == 0.0 && height == 0.0) && !is(b"Popup") && !is(b"Link") && ap.is_none() {
            self.push("6.3.3-1", path.clone());
        }
        if let Some(f) = f
            && !(f & 1 == 0 && f & 2 == 0 && f & 4 == 4 && f & 32 == 0 && f & 256 == 0)
        {
            self.push("6.3.2-2", path.clone());
        }
        if !subtype.is_some_and(|s| ANNOT_TYPES.contains(&s)) {
            self.push("6.3.1-1", path.clone());
        }
        if ap.is_some() && !ap_only_n {
            self.push("6.3.3-2", path.clone());
        }
        // Links: appearance, A, AA.
        if let Some(ap) = ap {
            let mut streams: Vec<&Object> = Vec::new();
            for key in [b"N".as_slice(), b"R", b"D"] {
                let Some(v) = ap.get(key).ok() else { continue };
                match resolve(doc, v) {
                    Object::Stream(_) => streams.push(v),
                    Object::Dictionary(states) => streams.extend(java_key_order(states).into_iter().map(|(_, s)| s)),
                    _ => {}
                }
            }
            for (k, s) in streams.into_iter().enumerate() {
                self.w.walk_appearance(&path, k, s);
            }
        }
        if let Some(action) = d.get(b"A").ok() {
            self.action(action, &format!("{path}/A[0]"));
        }
        if let Some(aa) = dict_get(doc, d, b"AA").and_then(|o| as_dict(doc, o)) {
            self.additional_actions(aa, &[b"E", b"X", b"D", b"U", b"Fo", b"Bl", b"PO", b"PC", b"PV", b"PI"], &format!("{path}/AA[0]"));
        }
    }

    fn additional_actions(&mut self, aa: &'a Dictionary, keys: &[&[u8]], path: &str) {
        let doc = self.doc;
        let actions: Vec<&Object> = keys.iter().filter_map(|k| aa.get(k).ok()).filter(|o| as_dict(doc, o).is_some()).collect();
        for (i, a) in actions.into_iter().enumerate() {
            self.action(a, &format!("{path}/Actions[{i}]"));
        }
    }

    fn action(&mut self, a: &'a Object, path: &str) {
        let doc = self.doc;
        let Some(d) = as_dict(doc, a) else { return };
        let s = dict_get(doc, d, b"S").and_then(name_of).unwrap_or_default();
        let kind = match s {
            b"Named" => "PDNamedAction",
            b"GoTo" => "PDGoToAction",
            b"GoToR" => "PDGoToRemoteAction",
            b"Rendition" => "PDRenditionAction",
            _ => "PDAction",
        };
        if !self.first_visit(a, kind) {
            return;
        }
        let path = format!("{path}{}", id_label(a, kind));
        if kind == "PDNamedAction" {
            let n = dict_get(doc, d, b"N").and_then(name_of).unwrap_or_default();
            if !matches!(n, b"NextPage" | b"PrevPage" | b"FirstPage" | b"LastPage") {
                self.push("6.5.1-2", path.clone());
            }
        }
        if !matches!(s, b"GoTo" | b"GoToR" | b"GoToE" | b"Thread" | b"URI" | b"Named" | b"SubmitForm") {
            self.push("6.5.1-1", path.clone());
        }
        match d.get(b"Next").ok() {
            Some(next) if as_dict(doc, next).is_some() => self.action(next, &format!("{path}/Next[0]")),
            Some(next) => {
                if let Some(list) = as_array(doc, next) {
                    for (i, n) in list.iter().enumerate() {
                        self.action(n, &format!("{path}/Next[{i}]"));
                    }
                }
            }
            None => {}
        }
    }

    /// `root/document[0]/AcroForm[0]`, `AA`, `OpenAction`, `Outlines`, `OCProperties`, `Perms`:
    /// the links of `PDDocument` after the metadata.
    pub(crate) fn after_metadata(&mut self) {
        let doc = self.doc;
        let Ok(catalog) = doc.catalog() else { return };
        if let Some(form_obj) = catalog.get(b"AcroForm").ok()
            && let Some(form) = as_dict(doc, form_obj)
        {
            let path = format!("root/document[0]/AcroForm[0]{}", id_label(form_obj, "PDAcroForm"));
            if matches!(dict_get(doc, form, b"NeedAppearances"), Some(Object::Boolean(true))) {
                self.push("6.4.1-3", path.clone());
            }
            if form.get(b"XFA").is_ok() {
                self.push("6.4.2-1", path.clone());
            }
            if let Some(fields) = dict_get(doc, form, b"Fields").and_then(|o| as_array(doc, o)) {
                let fields: Vec<&Object> = fields.iter().filter(|f| as_dict(doc, f).is_some()).collect();
                for (i, f) in fields.into_iter().enumerate() {
                    self.form_field(f, &format!("{path}/formFields[{i}]"), None);
                }
            }
        }
        if let Some(aa) = dict_get(doc, catalog, b"AA").and_then(|o| as_dict(doc, o)) {
            self.additional_actions(aa, &[b"WC", b"WS", b"DS", b"WP", b"DP"], "root/document[0]/AA[0]");
        }
        if let Some(open) = catalog.get(b"OpenAction").ok()
            && as_dict(doc, open).is_some()
        {
            self.action(open, "root/document[0]/OpenAction[0]");
        }
        self.outlines(catalog);
        self.oc_properties(catalog);
        if let Some(perms) = dict_get(doc, catalog, b"Perms").and_then(|o| as_dict(doc, o))
            && perms.iter().any(|(k, _)| k != b"UR3" && k != b"DocMDP")
        {
            self.push("6.1.12-1", "root/document[0]/Perms[0]".into());
        }
    }

    fn form_field(&mut self, f: &'a Object, path: &str, parent_ft: Option<Vec<u8>>) {
        let doc = self.doc;
        let Some(d) = as_dict(doc, f) else { return };
        let ft = dict_get(doc, d, b"FT").and_then(name_of).map(<[u8]>::to_vec).or(parent_ft);
        let kind = match ft.as_deref() {
            Some(b"Sig") => "PDSignatureField",
            Some(b"Tx") => "PDTextField",
            _ => "PDFormField",
        };
        if !self.first_visit(f, kind) {
            return;
        }
        let path = format!("{path}{}", id_label(f, kind));
        if d.get(b"AA").is_ok() {
            self.push("6.4.1-2", path.clone());
        }
        if kind == "PDSignatureField"
            && let Some(v) = d.get(b"V").ok()
            && let Some(sig) = as_dict(doc, v)
        {
            self.signature(v, sig, &format!("{path}/V[0]"));
        }
        if let Some(aa) = dict_get(doc, d, b"AA").and_then(|o| as_dict(doc, o)) {
            self.additional_actions(aa, &[b"K", b"F", b"V", b"C"], &format!("{path}/AA[0]"));
        }
        if let Some(kids) = dict_get(doc, d, b"Kids").and_then(|o| as_array(doc, o)) {
            let kids: Vec<&Object> = kids.iter().filter(|k| as_dict(doc, k).is_some_and(|k| k.get(b"T").is_ok())).collect();
            for (j, k) in kids.into_iter().enumerate() {
                self.form_field(k, &format!("{path}/Kids[{j}]"), ft.clone());
            }
        }
    }

    fn signature(&mut self, v: &'a Object, sig: &'a Dictionary, path: &str) {
        let doc = self.doc;
        if !self.first_visit(v, "PDSignature") {
            return;
        }
        let path = format!("{path}{}", id_label(v, "PDSignature"));
        if !self.byte_range_covers_document(v, sig) {
            self.push("6.4.3-1", path.clone());
        }
        let doc_mdp = doc.catalog().ok().and_then(|c| dict_get(doc, c, b"Perms")).and_then(|o| as_dict(doc, o)).is_some_and(|p| p.get(b"DocMDP").is_ok());
        if let Some(refs) = dict_get(doc, sig, b"Reference").and_then(|o| as_array(doc, o)) {
            for (i, r) in refs.iter().enumerate() {
                let Some(rd) = as_dict(doc, r) else { continue };
                if !self.first_visit(r, "PDSigRef") {
                    continue;
                }
                if doc_mdp && (rd.get(b"DigestLocation").is_ok() || rd.get(b"DigestMethod").is_ok() || rd.get(b"DigestValue").is_ok()) {
                    self.push("6.1.12-2", format!("{path}/Reference[{i}]{}", id_label(r, "PDSigRef")));
                }
            }
        }
    }

    /// `doesByteRangeCoverEntireDocument`: the /ByteRange is the one veraPDF's `SignatureParser`
    /// computes from the signature dictionary in the file: from byte zero to its /Contents
    /// string, and from after that string to the end of the revision (its %%EOF).
    fn byte_range_covers_document(&self, v: &Object, sig: &Dictionary) -> bool {
        let doc = self.doc;
        let actual: Vec<i64> =
            dict_get(doc, sig, b"ByteRange").and_then(|o| as_array(doc, o)).map(|a| a.iter().filter_map(|o| resolve(doc, o).as_i64().ok()).collect()).unwrap_or_default();
        if actual.len() != 4 {
            return false;
        }
        let Some((start, end)) = v.as_reference().ok().and_then(|id| self.contents_span(id)) else { return false };
        if actual[0] != 0 || actual[1] != start as i64 || actual[2] != end as i64 {
            return false;
        }
        let Some(eof) = find(self.bytes, b"%%EOF", end) else { return false };
        let mut revision_end = eof + 5;
        let mut floating = 0;
        for &b in self.bytes.get(revision_end..revision_end + 2).unwrap_or_default() {
            if b == b'\r' || b == b'\n' {
                floating += 1;
            } else {
                break;
            }
        }
        if revision_end + floating >= self.bytes.len() {
            revision_end += floating;
            return actual[3] == (revision_end - end) as i64;
        }
        let base = (revision_end - end) as i64;
        actual[3] >= base && actual[3] <= base + floating as i64
    }

    /// The offsets of the signature dictionary's /Contents string: of its `<` and after its `>`.
    fn contents_span(&self, id: ObjectId) -> Option<(usize, usize)> {
        let offset = match self.doc.reference_table.get(id.0)? {
            lopdf::xref::XrefEntry::Normal { offset, .. } => *offset as usize,
            _ => return None,
        };
        let end = find(self.bytes, b"endobj", offset)?;
        let body = &self.bytes[offset..end];
        let key = find(body, b"/Contents", 0)?;
        let mut i = key + 9;
        while body.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if body.get(i) != Some(&b'<') {
            return None;
        }
        let close = find(body, b">", i)?;
        Some((offset + i, offset + close + 1))
    }

    /// `Outlines[i](outline n g)`: every outline item, in the order of a `HashMap` keyed by
    /// "outline n g", then each one's action.
    fn outlines(&mut self, catalog: &'a Dictionary) {
        let doc = self.doc;
        let Some(root) = dict_get(doc, catalog, b"Outlines").and_then(|o| as_dict(doc, o)) else { return };
        let Some(first) = root.get(b"First").ok().and_then(|o| o.as_reference().ok()) else { return };
        let mut queue = std::collections::VecDeque::from([first]);
        let mut keys: Vec<String> = Vec::new();
        let mut items: std::collections::HashMap<String, ObjectId> = std::collections::HashMap::new();
        while let Some(id) = queue.pop_front() {
            let key = format!("outline {} {}", id.0, id.1);
            let Ok(item) = doc.get_dictionary(id) else { continue };
            for link in [b"First".as_slice(), b"Next"] {
                if let Some(next) = item.get(link).ok().and_then(|o| o.as_reference().ok()) {
                    let k = format!("outline {} {}", next.0, next.1);
                    if !items.contains_key(&k) && k != key {
                        queue.push_back(next);
                    }
                }
            }
            if items.insert(key.clone(), id).is_none() {
                keys.push(key);
            }
            if keys.len() > 100_000 {
                break;
            }
        }
        for (i, key) in java_string_order(keys).into_iter().enumerate() {
            let id = items[&key];
            let Ok(item) = doc.get_dictionary(id) else { continue };
            if let Some(a) = item.get(b"A").ok() {
                self.action(a, &format!("root/document[0]/Outlines[{i}]({key})/A[0]"));
            }
        }
    }

    fn oc_properties(&mut self, catalog: &'a Dictionary) {
        let doc = self.doc;
        let Some(props_obj) = catalog.get(b"OCProperties").ok() else { return };
        let Some(props) = as_dict(doc, props_obj) else { return };
        let path = format!("root/document[0]/OCProperties[0]{}", id_label(props_obj, "PDOCProperties"));
        let ocgs: Vec<ObjectId> =
            dict_get(doc, props, b"OCGs").and_then(|o| as_array(doc, o)).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default();
        let mut configs: Vec<(String, &Dictionary)> = Vec::new();
        if let Some(d) = dict_get(doc, props, b"D").and_then(|o| as_dict(doc, o)) {
            configs.push((format!("{path}/D[0]"), d));
        }
        if let Some(list) = dict_get(doc, props, b"Configs").and_then(|o| as_array(doc, o)) {
            for (i, c) in list.iter().filter_map(|c| as_dict(doc, c)).enumerate() {
                configs.push((format!("{path}/Configs[{i}]"), c));
            }
        }
        let mut names: Vec<Vec<u8>> = Vec::new();
        for (path, c) in configs {
            let name = dict_get(doc, c, b"Name").and_then(|o| match o {
                Object::String(s, _) => Some(s.clone()),
                _ => None,
            });
            if let Some(order) = dict_get(doc, c, b"Order") {
                let mut listed = HashSet::new();
                collect_refs(doc, order, &mut listed, 0);
                if ocgs.iter().any(|g| !listed.contains(g)) {
                    self.push("6.9-3", path.clone());
                }
            }
            if let Some(n) = &name
                && names.contains(n)
            {
                self.push("6.9-2", path.clone());
            }
            if name.as_ref().is_none_or(|n| n.is_empty()) {
                self.push("6.9-1", path.clone());
            }
            if c.get(b"AS").is_ok() {
                self.push("6.9-4", path.clone());
            }
            if let Some(n) = name {
                names.push(n);
            }
        }
    }
}

fn collect_refs(doc: &Document, o: &Object, out: &mut HashSet<ObjectId>, depth: usize) {
    if depth > 32 {
        return;
    }
    match o {
        Object::Reference(id) => {
            if out.insert(*id)
                && let Ok(Object::Array(a)) = doc.get_object(*id) {
                for e in a {
                    collect_refs(doc, e, out, depth + 1);
                }
            }
        }
        Object::Array(a) => {
            for e in a {
                collect_refs(doc, e, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// The field type of a widget or field: its own /FT or a parent's.
fn field_type(doc: &Document, d: &Dictionary) -> Option<Vec<u8>> {
    let mut node = d;
    for _ in 0..32 {
        if let Some(ft) = dict_get(doc, node, b"FT").and_then(name_of) {
            return Some(ft.to_vec());
        }
        node = dict_get(doc, node, b"Parent").and_then(|o| as_dict(doc, o))?;
    }
    None
}

fn is_filespec(d: &Dictionary) -> bool {
    d.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Filespec".as_slice())
}

/// `/^[-\w+\.]+\/[-\w+\.]+$/`.
fn is_mime_type(s: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'));
    match s.split_once('/') {
        Some((a, b)) => part(a) && part(b),
        None => false,
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}
