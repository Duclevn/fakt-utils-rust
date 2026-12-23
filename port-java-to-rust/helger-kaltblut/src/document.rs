//! `HybridDocument`: a hybrid PDF's XMP metadata, its /AF invoice file and its attachments.

use lopdf::{Dictionary, Document};

use crate::java_map::hashmap_order;
use crate::model::*;
use crate::pdf::*;

pub struct HybridDocument {
    pub(crate) doc: Document,
    pub(crate) bytes: Vec<u8>,
    limits: HybridLimits,
    metadata: Option<HybridMetadata>,
    attachments: Option<Vec<HybridAttachment>>,
}

const MAX_NAME_TREE_DEPTH: usize = 100;

impl HybridDocument {
    /// Parses the PDF; the error is the message an `IOException` would carry.
    pub fn open(bytes: &[u8], limits: HybridLimits) -> Result<HybridDocument, String> {
        if bytes.len() as u64 > limits.max_pdf_bytes {
            return Err(format!("PDF exceeds limit of {} bytes", limits.max_pdf_bytes));
        }
        let doc = Document::load_mem(bytes).map_err(|e| e.to_string())?;
        Ok(HybridDocument { doc, bytes: bytes.to_vec(), limits, metadata: None, attachments: None })
    }

    pub fn page_count(&self) -> usize {
        page_count(&self.doc)
    }

    pub fn read_metadata(&mut self) -> Result<HybridMetadata, String> {
        if self.metadata.is_none() {
            self.metadata = Some(self.do_read_metadata()?);
        }
        Ok(self.metadata.clone().unwrap())
    }

    fn do_read_metadata(&self) -> Result<HybridMetadata, String> {
        let doc = &self.doc;
        let catalog = doc.catalog().map_err(|e| e.to_string())?;
        let mut m = HybridMetadata::default();
        let mut fields: Vec<(String, String)> = Vec::new();
        if let Some(stream) = dict_get(doc, catalog, b"Metadata").and_then(|o| as_stream(doc, o)) {
            let xmp = decoded(stream)?;
            if xmp.len() as u64 > self.limits.max_pdf_bytes {
                return Err(format!("XMP metadata exceeded limit of {} bytes", self.limits.max_pdf_bytes));
            }
            if !xmp.is_empty()
                && let Some(text) = xml_text(&xmp)
                && let Ok(x) = roxmltree::Document::parse(&text)
            {
                for flavor in Flavor::ALL {
                    let mut f = Vec::new();
                    collect_fields(x.root_element(), flavor.namespace_uri(), &mut f);
                    if !f.is_empty() {
                        m.namespace_uri = Some(flavor.namespace_uri().to_string());
                        m.flavor = Some(flavor);
                        fields = f;
                        break;
                    }
                }
            }
        }
        let field = |name: &str| fields.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        m.xmp_document_type = field("DocumentType");
        m.xmp_document_file_name = field("DocumentFileName");
        m.xmp_version = field("Version");
        m.raw_profile = field("ConformanceLevel");
        m.profile = Profile::from_id(m.raw_profile.as_deref());
        if let Some(spec) = find_invoice_file_spec(doc, catalog, m.xmp_document_file_name.as_deref(), m.flavor) {
            m.embedded_file_name = get_string(doc, spec, b"UF").or_else(|| get_string(doc, spec, b"F"));
            m.raw_af_relationship = get_name_as_string(doc, spec, b"AFRelationship");
            m.af_relationship = AfRelationship::from_id(m.raw_af_relationship.as_deref());
        }
        Ok(m)
    }

    /// Every file of /Names/EmbeddedFiles, in Kaltblut's order (a Java HashMap's).
    pub fn list_attachments(&mut self) -> Result<Vec<HybridAttachment>, String> {
        if self.attachments.is_none() {
            let invoice = self.read_metadata()?.embedded_file_name;
            self.attachments = Some(self.do_list_attachments(invoice.as_deref())?);
        }
        Ok(self.attachments.clone().unwrap())
    }

    fn do_list_attachments(&self, invoice_name: Option<&str>) -> Result<Vec<HybridAttachment>, String> {
        let doc = &self.doc;
        let Some(root) = embedded_files_root(doc) else { return Ok(Vec::new()) };
        let mut batches: Vec<Vec<String>> = Vec::new();
        let mut specs: Vec<(String, &Dictionary)> = Vec::new();
        let mut visited: Vec<*const Dictionary> = Vec::new();
        collect_tree(doc, root, 0, &mut visited, &mut batches, &mut specs)?;
        let order = hashmap_order(&batches);
        let count = order.len();
        if count > self.limits.max_attachment_count {
            return Err(format!("Embedded file count {count} exceeds limit of {}", self.limits.max_attachment_count));
        }
        let mut out = Vec::new();
        let mut aggregate = 0u64;
        for name in order {
            // putAll keeps the last value of a repeated key.
            let Some((_, spec)) = specs.iter().rev().find(|(k, _)| *k == name) else { continue };
            let Some(stream) = embedded_file(doc, spec, &[b"UF", b"F", b"DOS", b"Mac", b"Unix"]) else { continue };
            let bytes = decoded(stream)?;
            if bytes.len() as u64 > self.limits.max_attachment_bytes {
                return Err(format!("Embedded file '{name}' exceeded limit of {} bytes", self.limits.max_attachment_bytes));
            }
            aggregate += bytes.len() as u64;
            if aggregate > self.limits.max_aggregate_attachment_bytes {
                return Err(format!(
                    "Aggregate embedded-file size exceeded limit of {} bytes at attachment '{name}'",
                    self.limits.max_aggregate_attachment_bytes
                ));
            }
            let raw_rel = get_name_as_string(doc, spec, b"AFRelationship");
            out.push(HybridAttachment {
                is_invoice_xml: invoice_name == Some(name.as_str()),
                mime_type: get_name_as_string(doc, &stream.dict, b"Subtype"),
                af_relationship: AfRelationship::from_id(raw_rel.as_deref()),
                raw_af_relationship: raw_rel,
                bytes,
                name,
            });
        }
        Ok(out)
    }
}

fn collect_tree<'a>(
    doc: &'a Document,
    node: &'a Dictionary,
    depth: usize,
    visited: &mut Vec<*const Dictionary>,
    batches: &mut Vec<Vec<String>>,
    specs: &mut Vec<(String, &'a Dictionary)>,
) -> Result<(), String> {
    if depth > MAX_NAME_TREE_DEPTH {
        return Err(format!("Embedded-files name tree exceeds the maximum depth of {MAX_NAME_TREE_DEPTH}"));
    }
    if visited.contains(&(node as *const Dictionary)) {
        return Ok(());
    }
    visited.push(node);
    let (names, kids) = name_tree_node(doc, node);
    let mut batch = Vec::new();
    for (k, v) in names {
        if let Some(spec) = as_dict(doc, v) {
            batch.push(k.clone());
            specs.push((k, spec));
        }
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    for kid in kids {
        collect_tree(doc, kid, depth + 1, visited, batches, specs)?;
    }
    Ok(())
}

/// The /AF entry that names the invoice: the one named as the XMP says, else the flavor's
/// default name, else the first file specification.
fn find_invoice_file_spec<'a>(doc: &'a Document, catalog: &'a Dictionary, xmp_name: Option<&str>, flavor: Option<Flavor>) -> Option<&'a Dictionary> {
    let af = dict_get(doc, catalog, b"AF").and_then(|o| as_array(doc, o))?;
    let (mut by_flavor, mut first) = (None, None);
    for item in af {
        let Some(spec) = as_dict(doc, item) else { continue };
        first.get_or_insert(spec);
        let Some(name) = get_string(doc, spec, b"UF").or_else(|| get_string(doc, spec, b"F")) else { continue };
        if xmp_name == Some(name.as_str()) {
            return Some(spec);
        }
        if flavor.is_some_and(|f| f.default_embedded_file_name() == name) {
            by_flavor = Some(spec);
        }
    }
    by_flavor.or(first)
}

fn interesting(local: &str) -> bool {
    matches!(local, "DocumentType" | "DocumentFileName" | "Version" | "ConformanceLevel")
}

/// The last DocumentType, DocumentFileName, Version and ConformanceLevel of the namespace, as
/// attributes or elements, in document order.
fn collect_fields(root: roxmltree::Node<'_, '_>, ns: &str, out: &mut Vec<(String, String)>) {
    // Not by calling itself, and with the text of the last ones only: a hostile file can have them as deep in
    // each other as it likes.
    let mut last: std::collections::BTreeMap<&str, Result<&str, roxmltree::Node>> = Default::default();
    for n in root.descendants().filter(|n| n.is_element()) {
        for a in n.attributes() {
            if a.namespace() == Some(ns) && interesting(a.name()) {
                last.insert(a.name(), Ok(a.value()));
            }
        }
        if n.tag_name().namespace() == Some(ns) && interesting(n.tag_name().name()) {
            last.insert(n.tag_name().name(), Err(n));
        }
    }
    for (name, found) in last {
        let value = found.map_or_else(
            |n| {
                let text: String = n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
                text.trim_matches(|c: char| c <= ' ').to_string()
            },
            str::to_string,
        );
        out.push((name.to_string(), value));
    }
}

/// XML bytes as text, by byte order mark or as UTF-8.
pub(crate) fn xml_text(bytes: &[u8]) -> Option<String> {
    xml_text_any(bytes).filter(|t| declared_encoding_is_legal(t))
}

fn xml_text_any(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8(rest.to_vec()).ok();
    }
    if bytes.starts_with(b"\xFE\xFF") || bytes.starts_with(b"\xFF\xFE") {
        let be = bytes[0] == 0xFE;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16(&units).ok();
    }
    match String::from_utf8(bytes.to_vec()) {
        Ok(s) => Some(s),
        Err(_) => Some(bytes.iter().map(|&b| b as char).collect()),
    }
}

/// Whether the encoding an XML declaration names, if any, is a legal `EncName`
/// (`[A-Za-z] ([A-Za-z0-9._] | '-')*`); the Java parser refuses the document otherwise.
pub fn declared_encoding_is_legal(text: &str) -> bool {
    let text = text.trim_start_matches('\u{FEFF}');
    let Some(decl) = text.strip_prefix("<?xml").and_then(|d| d.split("?>").next()) else { return true };
    let Some(after) = decl.split("encoding").nth(1) else { return true };
    let Some(name) = after.split(['"', '\'']).nth(1) else { return true };
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_can_be_as_deep_as_it_likes() {
        let ns = "urn:x";
        let xml = format!("<r xmlns:f='{ns}' f:Version='1'>{}<f:Version> 2 </f:Version>{}</r>", "<a>".repeat(300_000), "</a>".repeat(300_000));
        let mut out = vec![];
        collect_fields(roxmltree::Document::parse(&xml).unwrap().root_element(), ns, &mut out);
        assert_eq!(out, [("Version".to_string(), "2".to_string())]);
        // 20,000 times 1 MB of text would not fit.
        let xml = format!("<r xmlns:f='{ns}'>{}{}{}</r>", "<f:Version>".repeat(20_000), "3".repeat(1 << 20), "</f:Version>".repeat(20_000));
        out.clear();
        collect_fields(roxmltree::Document::parse(&xml).unwrap().root_element(), ns, &mut out);
        assert_eq!((out.len(), out[0].1.len()), (1, 1 << 20));
    }
}
