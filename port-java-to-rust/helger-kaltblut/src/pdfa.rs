//! A subset of veraPDF's PDF/A-3 checks, reported as Kaltblut's veraPDF layer reports them.
//!
//! Kaltblut runs the full veraPDF engine. This port implements selected document, metadata,
//! content stream, font and colour rules.

use lopdf::Object;

use crate::document::{xml_text, HybridDocument};
use crate::pdf::*;
use crate::validator::{HybridFinding, Severity};

const PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";

fn err(rule: &str, message: &str, location: Option<String>) -> HybridFinding {
    HybridFinding { rule_id: rule.to_string(), severity: Severity::Error, message: message.to_string(), location }
}

/// The PDF/A identification of the XMP: (part, conformance) as written.
fn identification(doc: &HybridDocument) -> Option<(String, Option<String>, Option<(u32, u16)>)> {
    let d = &doc.doc;
    let catalog = d.catalog().ok()?;
    let md_ref = catalog.get(b"Metadata").ok().and_then(|o| o.as_reference().ok());
    let stream = dict_get(d, catalog, b"Metadata").and_then(|o| as_stream(d, o))?;
    let bytes = decoded(stream).ok()?;
    let text = xml_text(&bytes)?;
    let x = roxmltree::Document::parse(&text).ok()?;
    let mut part = None;
    let mut conformance = None;
    for n in x.descendants().filter(|n| n.is_element()) {
        for a in n.attributes().filter(|a| a.namespace() == Some(PDFAID)) {
            match a.name() {
                "part" => part = part.or(Some(a.value().trim().to_string())),
                "conformance" => conformance = conformance.or(Some(a.value().trim().to_string())),
                _ => {}
            }
        }
        if n.tag_name().namespace() == Some(PDFAID) {
            let v: String = n.descendants().filter(|t| t.is_text()).filter_map(|t| t.text()).collect();
            match n.tag_name().name() {
                "part" => part = part.or(Some(v.trim().to_string())),
                "conformance" => conformance = conformance.or(Some(v.trim().to_string())),
                _ => {}
            }
        }
    }
    Some((part?, conformance, md_ref))
}

/// The namespaces whose schemas XMP 2005 and PDF/A define, so that a file need not describe them. A wrong
/// property inside one of them is not told apart from a right one.
const PREDEFINED_XMP: [&str; 17] = [
    "http://purl.org/dc/elements/1.1/",
    "http://ns.adobe.com/xap/1.0/",
    "http://ns.adobe.com/xap/1.0/rights/",
    "http://ns.adobe.com/xap/1.0/mm/",
    "http://ns.adobe.com/xap/1.0/bj/",
    "http://ns.adobe.com/xap/1.0/t/pg/",
    "http://ns.adobe.com/xmp/1.0/DynamicMedia/",
    "http://ns.adobe.com/pdf/1.3/",
    "http://ns.adobe.com/photoshop/1.0/",
    "http://ns.adobe.com/camera-raw-settings/1.0/",
    "http://ns.adobe.com/tiff/1.0/",
    "http://ns.adobe.com/exif/1.0/",
    "http://ns.adobe.com/exif/1.0/aux/",
    "http://www.aiim.org/pdfa/ns/id/",
    "http://www.aiim.org/pdfa/ns/extension/",
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
    "http://www.w3.org/XML/1998/namespace",
];

const PDFA_SCHEMA: &str = "http://www.aiim.org/pdfa/ns/schema#";
const PDFA_PROPERTY: &str = "http://www.aiim.org/pdfa/ns/property#";

/// The properties of the catalog's XMP that neither a predefined schema nor an extension schema has.
fn undeclared_properties(doc: &HybridDocument) -> Vec<String> {
    let d = &doc.doc;
    let text = d.catalog().ok().and_then(|c| dict_get(d, c, b"Metadata")).and_then(|o| as_stream(d, o)).and_then(|s| decoded(s).ok()).and_then(|b| xml_text(&b));
    let Some(x) = text.as_deref().and_then(|t| roxmltree::Document::parse(t).ok()) else { return Vec::new() };
    let rdf = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    // A value is an attribute, or an element with a text (comments may cut it) or an rdf:resource.
    let value = |n: roxmltree::Node<'_, '_>, ns: &str, name: &str| -> Option<String> {
        n.attribute((ns, name)).map(str::to_string).or_else(|| {
            let element = n.children().find(|c| c.has_tag_name((ns, name)))?;
            Some(element.attribute((rdf, "resource")).map_or_else(|| element.children().filter(|t| t.is_text()).filter_map(|t| t.text()).collect(), str::to_string))
        })
    };
    // What the extension schemas describe: (namespace, name).
    let mut declared = std::collections::HashSet::new();
    for schema in x.descendants().filter(|n| n.is_element()) {
        let Some(namespace) = value(schema, PDFA_SCHEMA, "namespaceURI") else { continue };
        for property in schema.descendants().filter(|n| n.is_element()) {
            if let Some(name) = value(property, PDFA_PROPERTY, "name") {
                declared.insert((namespace.trim().to_string(), name.trim().to_string()));
            }
        }
    }
    let mut out = Vec::new();
    let descriptions = x.descendants().filter(|n| n.has_tag_name((rdf, "Description")) && n.parent().is_some_and(|p| p.has_tag_name((rdf, "RDF"))));
    for description in descriptions {
        let attributes = description.attributes().filter_map(|a| Some((a.namespace()?, a.name())));
        let elements = description.children().filter(|c| c.is_element()).filter_map(|c| Some((c.tag_name().namespace()?, c.tag_name().name())));
        for (ns, name) in attributes.chain(elements) {
            if !PREDEFINED_XMP.contains(&ns) && !declared.contains(&(ns.to_string(), name.to_string())) {
                out.push(format!("{{{ns}}}{name}"));
            }
        }
    }
    out
}

/// Whether the last `startxref` names a place where a cross-reference table or stream starts. Readers
/// rebuild a wrong one without a word. The offset may also count from the header, after bytes before it.
fn cross_reference_is_where_stated(bytes: &[u8]) -> bool {
    let Some(at) = bytes.windows(9).rposition(|w| w == b"startxref") else { return false };
    let digits: String = bytes[at + 9..].iter().skip_while(|b| b.is_ascii_whitespace()).take_while(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
    let Ok(offset) = digits.parse::<usize>() else { return false };
    let header = bytes[..bytes.len().min(1024)].windows(5).position(|w| w == b"%PDF-").unwrap_or(0);
    [offset, offset.saturating_add(header)].into_iter().any(|start| {
        let Some(rest) = bytes.get(start..) else { return false };
        let rest = &rest[rest.iter().take_while(|b| b.is_ascii_whitespace()).count()..];
        // "xref", or the object number that starts a cross-reference stream.
        rest.starts_with(b"xref") || rest.first().is_some_and(u8::is_ascii_digit) && rest[..rest.len().min(32)].windows(3).any(|w| w == b"obj")
    })
}

pub fn validate_pdf_a3(doc: &HybridDocument) -> Vec<HybridFinding> {
    let mut out = Vec::new();
    let id = identification(doc).filter(|(p, _, _)| matches!(p.as_str(), "1" | "2" | "3" | "4"));
    let Some((part, conformance, md_ref)) = id else {
        out.push(err(
            "VERAPDF-FLAVOUR",
            "No PDF/A identification found in the XMP metadata. Expected PDF/A-3 (3a, 3b or 3u) or PDF/A-4f.",
            None,
        ));
        return out;
    };
    let level = conformance.clone().unwrap_or_default().to_lowercase();
    let flavour = format!("{part}{level}");
    let acceptable = part == "3" && matches!(level.as_str(), "a" | "b" | "u") || flavour == "4f";
    if !acceptable {
        out.push(err(
            "VERAPDF-FLAVOUR",
            &format!("PDF/A flavor '{flavour}' is not acceptable for a hybrid invoice. Expected PDF/A-3 (3a, 3b or 3u) or PDF/A-4f."),
            None,
        ));
        return out;
    }
    let bytes = &doc.bytes;
    let pdf = &doc.doc;
    let catalog = pdf.catalog().ok();
    // CosDocument: 6.1.2-1, 6.1.3-3, 6.11-1, 6.4.2-2, 6.1.2-2, 6.1.3-1.
    // 6.1.2-1: the header is "%PDF-1.n" (n from 0 to 7) at byte zero.
    let header_at = bytes[..bytes.len().min(1024)].windows(5).position(|w| w == b"%PDF-");
    let header_ok = part != "3" || header_at == Some(0) && {
        let end = bytes.iter().position(|&b| b == b'\n' || b == b'\r').unwrap_or(bytes.len());
        let h = &bytes[..end];
        h.len() == 8 && h.starts_with(b"%PDF-1.") && (b'0'..=b'7').contains(&h[7])
    };
    if !header_ok {
        out.push(err(
            "VERAPDF-6.1.2-1",
            "The file header shall begin at byte zero and shall consist of \"%PDF-1.n\" followed by a single EOL marker, where 'n' is a single digit number between 0 (30h) and 7 (37h)",
            Some("root".into()),
        ));
    }
    if part == "3" {
        // 6.1.3-3: nothing after the last %%EOF but one end-of-line marker.
        if let Some(eof) = bytes.windows(5).rposition(|w| w == b"%%EOF") {
            let tail = &bytes[eof + 5..];
            if !matches!(tail, b"" | b"\n" | b"\r" | b"\r\n") {
                out.push(crate::pdfa_content::rule("6.1.3-3", "root".into()));
            }
        }
        if catalog.is_some_and(|c| c.get(b"Requirements").is_ok()) {
            out.push(crate::pdfa_content::rule("6.11-1", "root".into()));
        }
        if catalog.and_then(|c| dict_get(pdf, c, b"NeedsRendering")).is_some_and(|o| matches!(o, Object::Boolean(true))) {
            out.push(crate::pdfa_content::rule("6.4.2-2", "root".into()));
        }
    }
    // 6.1.2-2: the header line is followed by a comment of at least four bytes above 127.
    if let Some(eol) = bytes.iter().position(|&b| b == b'\n' || b == b'\r') {
        let mut i = eol + 1;
        if bytes[eol] == b'\r' && bytes.get(i) == Some(&b'\n') {
            i += 1;
        }
        let ok = bytes.get(i) == Some(&b'%') && bytes.get(i + 1..i + 5).is_some_and(|s| s.iter().all(|&b| b > 127));
        if !ok {
            out.push(err(
                "VERAPDF-6.1.2-2",
                "The aforementioned EOL marker shall be immediately followed by a % (25h) character followed by at least four bytes, each of whose encoded byte values shall have a decimal value greater than 127",
                Some("root".into()),
            ));
        }
    }
    // 6.1.3-1: the trailer has an ID.
    if !matches!(doc.doc.trailer.get(b"ID"), Ok(Object::Array(_))) {
        out.push(err(
            "VERAPDF-6.1.3-1",
            "The file trailer dictionary shall contain the ID keyword whose value shall be File Identifiers as defined in ISO 32000-1:2008, 14.4",
            Some("root".into()),
        ));
    }
    let mut model = crate::pdfa_model::Model::new(pdf, bytes);
    model.w.require_unicode = matches!(level.as_str(), "a" | "u");
    let order = indirect_object_order(pdf);
    let files = embedded_file_specs(pdf);
    if part == "3" {
        // The links of CosDocument: EmbeddedFiles, trailer, indirectObjects.
        model.embedded_files(&files);
        model.trailer();
        model.indirect_objects(&order);
        // PDDocument: 6.10-1, 6.6.2.1-1, 6.5.2-1.
        model.document_rules_before();
    }
    out.append(&mut model.w.out);
    // 6.6.2.1-1: the catalog's metadata is a stream of /Type /Metadata and /Subtype /XML.
    let contains_metadata = doc.doc.catalog().ok().and_then(|c| dict_get(&doc.doc, c, b"Metadata")).and_then(|o| as_stream(&doc.doc, o)).is_some_and(|s| {
        s.dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Metadata".as_slice())
            && s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"XML".as_slice())
    });
    if !contains_metadata {
        out.push(err(
            "VERAPDF-6.6.2.1-1",
            "The Catalog dictionary of a conforming file shall contain the Metadata key whose value is a metadata stream as defined in ISO 32000-1:2008, 14.3.2. The metadata stream dictionary shall contain entry Type with value /Metadata and entry Subtype with value /XML",
            Some("root/document[0]".into()),
        ));
    }
    // 6.6.2.3.1: every property is of a schema of XMP 2005 or PDF/A, or one an extension schema describes.
    if part == "3" {
        for property in undeclared_properties(doc) {
            for test in ["6.6.2.3.1-1", "6.6.2.3.1-2"] {
                out.push(crate::pdfa_content::rule(test, format!("root/document[0]/metadata[0]/XMPPackage[0]/{property}")));
            }
        }
        if !cross_reference_is_where_stated(bytes) {
            out.push(err(
                "VERAPDF-ERROR",
                "The cross-reference table is not where the end of the file says it is, so PDF/A-3 conformance was not confirmed.",
                Some("root".into()),
            ));
        }
    }
    // The pages (their rules, actions, content, annotations and boxes), in veraPDF's walk order
    // (pages before the metadata).
    if part == "3" {
        model.document_rules_after();
        for (i, (_, page_id)) in pdf.get_pages().into_iter().enumerate() {
            model.page(i, page_id);
        }
        out.append(&mut model.w.out);
    }
    // 6.6.4-3: pdfaid:conformance is A, B or U as written.
    if part == "3" && !matches!(conformance.as_deref(), Some("A" | "B" | "U")) {
        let obj = md_ref.map(|(n, g)| format!("({n} {g} obj PDMetadata)")).unwrap_or_default();
        out.push(err(
            "VERAPDF-6.6.4-3",
            "A Level A conforming file shall specify the value of \"pdfaid:conformance\" as A. A Level B conforming file shall specify the value of \"pdfaid:conformance\" as B. A Level U conforming file shall specify the value of \"pdfaid:conformance\" as U",
            Some(format!("root/document[0]/metadata[0]{obj}/XMPPackage[0]/PDFAIdentification[0]")),
        ));
    }
    if part == "3" {
        // AcroForm, AA, OpenAction, Outlines, OCProperties, Perms.
        model.after_metadata();
        out.append(&mut model.w.out);
        // 6.8-4 (deferred, so last): every file specification is associated with the document or
        // a part of it through an /AF array.
        out.extend(associated_file_findings(&doc.doc));
    }
    // veraPDF reports at most 100 failed checks of one rule.
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    out.retain(|f| {
        let n = counts.entry(f.rule_id.clone()).or_default();
        *n += 1;
        *n <= 100
    });
    out
}

const RULE_6_8_4: &str = "The additional information provided for associated files as well as the usage requirements for associated files indicate the relationship between the embedded file and the PDF document or the part of the PDF document with which it is associated";

/// The objects that /AF arrays of the catalog, the structure elements, the pages, their
/// annotations and the XObjects they use name, as veraPDF's `FileSpecificationKeysHelper` finds them.
fn associated_keys(doc: &lopdf::Document) -> std::collections::HashSet<lopdf::ObjectId> {
    use std::collections::HashSet;
    let mut keys = HashSet::new();
    let add_af = |d: &lopdf::Dictionary, keys: &mut HashSet<lopdf::ObjectId>| {
        if let Some(af) = dict_get(doc, d, b"AF").and_then(|o| as_array(doc, o)) {
            for item in af {
                if let Object::Reference(id) = item {
                    keys.insert(*id);
                }
            }
        }
    };
    let Ok(catalog) = doc.catalog() else { return keys };
    add_af(catalog, &mut keys);
    // Structure elements.
    let mut stack: Vec<&Object> = Vec::new();
    let mut seen: HashSet<lopdf::ObjectId> = HashSet::new();
    if let Some(root) = dict_get(doc, catalog, b"StructTreeRoot").and_then(|o| as_dict(doc, o))
        && let Ok(k) = root.get(b"K")
    {
        stack.push(k);
    }
    while let Some(o) = stack.pop() {
        if let Object::Reference(id) = o
            && !seen.insert(*id)
        {
            continue;
        }
        match resolve(doc, o) {
            Object::Array(a) => stack.extend(a.iter().rev()),
            Object::Dictionary(d) if d.get(b"S").is_ok() => {
                add_af(d, &mut keys);
                if let Ok(k) = d.get(b"K") {
                    stack.push(k);
                }
            }
            _ => {}
        }
    }
    // Pages, annotations and XObjects.
    let mut visited: HashSet<lopdf::ObjectId> = HashSet::new();
    fn xobjects<'a>(doc: &'a lopdf::Document, res: Option<&'a lopdf::Dictionary>) -> Vec<&'a Object> {
        res.and_then(|r| dict_get(doc, r, b"XObject")).and_then(|o| as_dict(doc, o)).map(|x| x.iter().map(|(_, v)| v).collect()).unwrap_or_default()
    }
    let mut pending: Vec<&Object> = Vec::new();
    for (_, page_id) in doc.get_pages() {
        let Ok(page) = doc.get_dictionary(page_id) else { continue };
        add_af(page, &mut keys);
        if let Some(annots) = dict_get(doc, page, b"Annots").and_then(|o| as_array(doc, o)) {
            for a in annots {
                let Some(annot) = as_dict(doc, a) else { continue };
                add_af(annot, &mut keys);
                if let Some(ap) = dict_get(doc, annot, b"AP").and_then(|o| as_dict(doc, o)) {
                    for which in [b"N".as_slice(), b"D", b"R"] {
                        match ap.get(which).map(|o| (o, resolve(doc, o))) {
                            Ok((o, Object::Stream(_))) => pending.push(o),
                            Ok((_, Object::Dictionary(states))) => pending.extend(states.iter().map(|(_, v)| v)),
                            _ => {}
                        }
                    }
                }
            }
        }
        let res = inherited_resources(doc, page);
        pending.extend(xobjects(doc, res));
    }
    while let Some(o) = pending.pop() {
        let Object::Reference(id) = o else { continue };
        if !visited.insert(*id) {
            continue;
        }
        let Some(stream) = as_stream(doc, o) else { continue };
        add_af(&stream.dict, &mut keys);
        let subtype = stream.dict.get(b"Subtype").ok().and_then(|s| s.as_name().ok());
        if subtype == Some(b"Form".as_slice()) {
            pending.extend(xobjects(doc, dict_get(doc, &stream.dict, b"Resources").and_then(|r| as_dict(doc, r))));
        } else if subtype == Some(b"Image".as_slice()) {
            for key in [b"Mask".as_slice(), b"SMask"] {
                if let Ok(m) = stream.dict.get(key) {
                    pending.push(m);
                }
            }
        }
    }
    keys
}

fn inherited_resources<'a>(doc: &'a lopdf::Document, page: &'a lopdf::Dictionary) -> Option<&'a lopdf::Dictionary> {
    let mut node = page;
    for _ in 0..32 {
        if let Some(r) = dict_get(doc, node, b"Resources").and_then(|o| as_dict(doc, o)) {
            return Some(r);
        }
        node = dict_get(doc, node, b"Parent").and_then(|o| as_dict(doc, o))?;
    }
    None
}

/// veraPDF's list of indirect objects: a `java.util.HashMap` keyed by object number and
/// generation (hash `31 * number + generation`), in its iteration order.
fn indirect_object_order(doc: &lopdf::Document) -> Vec<lopdf::ObjectId> {
    let ids: Vec<lopdf::ObjectId> = doc.objects.keys().copied().collect();
    let mut cap: u32 = 16;
    while ids.len() as f64 > cap as f64 * 0.75 && cap < (1 << 30) {
        cap *= 2;
    }
    let bucket = |&(n, g): &lopdf::ObjectId| {
        let h = (31u32.wrapping_mul(n)).wrapping_add(u32::from(g));
        (h ^ (h >> 16)) & (cap - 1)
    };
    let mut ordered: Vec<(u32, usize, lopdf::ObjectId)> = ids.iter().enumerate().map(|(i, id)| (bucket(id), i, *id)).collect();
    ordered.sort();
    ordered.into_iter().map(|(_, _, id)| id).collect()
}

fn is_filespec(d: &lopdf::Dictionary) -> bool {
    d.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Filespec".as_slice())
}

/// 6.8-4: the embedded files' specifications first, then every indirect file specification.
fn associated_file_findings(doc: &lopdf::Document) -> Vec<HybridFinding> {
    let keys = associated_keys(doc);
    let mut out = Vec::new();
    let files = embedded_file_specs(doc);
    for (i, f) in files.iter().enumerate() {
        let associated = matches!(f, Object::Reference(id) if keys.contains(id));
        if !associated {
            out.push(err("VERAPDF-6.8-4", RULE_6_8_4, Some(format!("root/EmbeddedFiles[{i}]"))));
        }
    }
    for (i, id) in indirect_object_order(doc).into_iter().enumerate() {
        let Ok(Object::Dictionary(d)) = doc.get_object(id) else { continue };
        if is_filespec(d) && !keys.contains(&id) {
            out.push(err("VERAPDF-6.8-4", RULE_6_8_4, Some(format!("root/indirectObjects[{i}]({} {})/directObject[0]", id.0, id.1))));
        }
    }
    out
}

/// root/EmbeddedFiles[i]: the values of the name tree, as a LinkedHashMap keeps them per node.
fn embedded_file_specs(doc: &lopdf::Document) -> Vec<&Object> {
    let mut files: Vec<&Object> = Vec::new();
    for node in embedded_files_root(doc).into_iter().flat_map(|root| name_tree_nodes(doc, root)) {
        let (names, _) = name_tree_node(doc, node);
        let mut seen: Vec<String> = Vec::new();
        let mut values: Vec<&Object> = Vec::new();
        for (k, v) in names {
            match seen.iter().position(|s| *s == k) {
                Some(i) => values[i] = v,
                None => {
                    seen.push(k);
                    values.push(v);
                }
            }
        }
        files.extend(values.into_iter().filter(|v| as_dict(doc, v).is_some()));
    }
    files
}
