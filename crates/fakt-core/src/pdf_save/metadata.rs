//! What a saved PDF tells about itself: the XML's profile, the XMP made from what the PDF said before, and the time.

use super::*;

/// The guideline of invoice XML, as `summarizeGuideline` reads it.
pub(super) fn guideline(xml: &[u8]) -> Option<String> {
    let parsed = XmlDocument::parse(xml).ok()?;
    let doc = parsed.doc();
    let root = doc.root_element();
    let local = root.tag_name().name();
    let value = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "GuidelineSpecifiedDocumentContextParameter")
        .and_then(|p| p.children().find(|c| c.is_element() && c.tag_name().name() == "ID"))
        .map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>())
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            matches!(local, "Invoice" | "CreditNote")
                .then(|| root.children().find(|c| c.is_element() && c.tag_name().name() == "CustomizationID"))
                .flatten()
                .map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>())
                .filter(|v| !v.trim().is_empty())
        });
    Some(value.unwrap_or_default())
}

pub(super) fn profile_key(xml: &[u8]) -> &'static str {
    guideline(xml).map(|g| identity::profile_key_from_guideline(&g)).unwrap_or("")
}

/// Mustang's profile for the XML: its name in the XMP and whether the XML is `Data`.
pub(super) struct Profile {
    pub(super) xmp_name: &'static str,
    pub(super) xrechnung: bool,
    pub(super) data: bool,
}

pub(super) fn profile_of(xml: &[u8]) -> Profile {
    let (xmp_name, data) = match profile_key(xml) {
        "xrechnung" => ("XRECHNUNG", false),
        "minimum" => ("MINIMUM", true),
        "basicwl" => ("BASIC WL", true),
        "basic" => ("BASIC", false),
        "extended" => ("EXTENDED", false),
        _ => ("EN 16931", false),
    };
    Profile { xmp_name, xrechnung: xmp_name == "XRECHNUNG", data }
}

pub(super) fn relationship(xml: &[u8]) -> &'static str {
    match profile_key(xml) {
        "minimum" | "basicwl" => "Data",
        _ => "Alternative",
    }
}

/// From ZUGFeRD 2.6 (2027-01-04) the XRECHNUNG profile names the XRechnung version in fx:Version.
pub(super) fn xrechnung_version(xml: &[u8]) -> Option<String> {
    if profile_key(xml) != "xrechnung" || crate::registry::reference_date() < (2027, 1, 4) {
        return None;
    }
    let g = guideline(xml)?.to_lowercase();
    let at = g.find("xrechnung_")? + "xrechnung_".len();
    let rest = &g[at..];
    let major: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let after = rest[major.len()..].strip_prefix('.')?;
    let minor: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!major.is_empty() && !minor.is_empty()).then(|| format!("{major}.{minor}"))
}

pub(super) struct InputMetadata {
    pub(super) title: Option<String>,
    pub(super) subject: Option<String>,
    pub(super) keywords: Option<String>,
}

pub(super) fn blank(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// The catalog's XMP, if any, as text; an error when Mustang's XMP parser would refuse it.
pub(super) fn catalog_xmp(doc: &Document) -> Result<Option<String>> {
    let Ok(catalog) = doc.catalog() else { return Ok(None) };
    let Some(stream) = dict_get(doc, catalog, b"Metadata").and_then(|o| helger_kaltblut::pdf::as_stream(doc, o)) else {
        return Ok(None);
    };
    let bytes = helger_kaltblut::pdf::decoded(stream).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&bytes).trim_start_matches('\u{FEFF}').to_string();
    roxmltree::Document::parse(&text).map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))?;
    Ok(Some(text))
}

pub(super) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub(super) const DC: &str = "http://purl.org/dc/elements/1.1/";
pub(super) const PDF_NS: &str = "http://ns.adobe.com/pdf/1.3/";

/// A property of the XMP: an element `ns:local` (its x-default `rdf:li` for Alt) or an
/// attribute of the same name on an `rdf:Description`.
pub(super) fn xmp_property(text: &str, ns: &str, local: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    for d in doc.descendants().filter(|n| n.has_tag_name((RDF, "Description"))) {
        if let Some(v) = d.attribute((ns, local)) {
            return Some(v.to_string());
        }
        if let Some(p) = d.children().find(|c| c.has_tag_name((ns, local))) {
            let items: Vec<_> = p.descendants().filter(|n| n.has_tag_name((RDF, "li"))).collect();
            if items.is_empty() {
                return Some(p.text().unwrap_or("").to_string());
            }
            // Without a default language XMPBox has no value, whatever the others are.
            let default = items.iter().find(|li| li.attribute(("http://www.w3.org/XML/1998/namespace", "lang")) == Some("x-default"));
            return default.map(|li| li.text().unwrap_or("").to_string());
        }
    }
    None
}

pub(super) fn info_string(doc: &Document, key: &[u8]) -> Option<String> {
    let info = doc.trailer.get(b"Info").ok().and_then(|o| as_dict(doc, o))?;
    get_string(doc, info, key)
}

pub(super) fn read_input_metadata(doc: &Document) -> Result<InputMetadata> {
    let xmp = catalog_xmp(doc)?;
    let mut title = xmp.as_deref().and_then(|x| xmp_property(x, DC, "title"));
    let mut subject = xmp.as_deref().and_then(|x| xmp_property(x, DC, "description"));
    let mut keywords = xmp.as_deref().and_then(|x| xmp_property(x, PDF_NS, "Keywords"));
    if blank(&title) || title.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("untitled")) {
        let t = info_string(doc, b"Title");
        title = if t.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("untitled")) { None } else { t };
    }
    if blank(&subject) {
        subject = info_string(doc, b"Subject");
    }
    if blank(&keywords) {
        keywords = info_string(doc, b"Keywords");
    }
    let keep = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    Ok(InputMetadata { title: keep(title), subject: keep(subject), keywords: keep(keywords) })
}

pub(super) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The XMP packet Mustang writes: Adobe PDF, PDF/A identification, Dublin Core, XMP basic, the
/// Factur-X schema and its PDF/A extension schema description.
pub(super) fn build_xmp(input: &InputMetadata, now: &Now, profile: &Profile, filename: &str, version: Option<&str>) -> String {
    let date = now.xmp();
    let mut x = String::new();
    // As XmpBox serializes it for Mustang: the namespaces of the PDF/A schemas on rdf:RDF.
    x.push_str("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    x.push_str("   <rdf:RDF xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    x.push_str("            xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n");
    x.push_str("            xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\"\n");
    x.push_str("            xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"\n");
    x.push_str("            xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"\n");
    x.push_str("            xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str(&format!("         <pdf:Producer>{}</pdf:Producer>\n", esc(TOOL)));
    if let Some(k) = &input.keywords {
        x.push_str(&format!("         <pdf:Keywords>{}</pdf:Keywords>\n", esc(k)));
    }
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str("         <pdfaid:conformance>U</pdfaid:conformance>\n         <pdfaid:part>3</pdfaid:part>\n");
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str("         <dc:format>application/pdf</dc:format>\n");
    x.push_str(&format!(
        "         <dc:creator>\n            <rdf:Seq>\n               <rdf:li>{}</rdf:li>\n            </rdf:Seq>\n         </dc:creator>\n",
        esc(TOOL)
    ));
    x.push_str(&format!("         <dc:date>\n            <rdf:Seq>\n               <rdf:li>{date}</rdf:li>\n            </rdf:Seq>\n         </dc:date>\n"));
    for (name, value) in [("title", &input.title), ("description", &input.subject)] {
        if let Some(v) = value {
            x.push_str(&format!(
                "         <dc:{name}>\n            <rdf:Alt>\n               <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n            </rdf:Alt>\n         </dc:{name}>\n",
                esc(v)
            ));
        }
    }
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" rdf:about=\"\">\n");
    x.push_str(&format!("         <xmp:CreatorTool>{}</xmp:CreatorTool>\n", esc(TOOL)));
    x.push_str(&format!("         <xmp:CreateDate>{date}</xmp:CreateDate>\n"));
    x.push_str("      </rdf:Description>\n");
    x.push_str(&format!("      <rdf:Description xmlns:fx=\"{FACTURX_NS}\"\n                       rdf:about=\"\">\n"));
    x.push_str(&format!("         <fx:ConformanceLevel>{}</fx:ConformanceLevel>\n", profile.xmp_name));
    x.push_str("         <fx:DocumentType>INVOICE</fx:DocumentType>\n");
    x.push_str(&format!("         <fx:DocumentFileName>{filename}</fx:DocumentFileName>\n"));
    x.push_str(&format!("         <fx:Version>{}</fx:Version>\n", esc(version.unwrap_or("1.0"))));
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" rdf:about=\"\">\n");
    x.push_str("         <pdfaExtension:schemas>\n            <rdf:Bag>\n               <rdf:li rdf:parseType=\"Resource\">\n");
    x.push_str("                  <pdfaSchema:schema>Factur-X PDFA Extension Schema</pdfaSchema:schema>\n");
    x.push_str(&format!("                  <pdfaSchema:namespaceURI>{FACTURX_NS}</pdfaSchema:namespaceURI>\n"));
    x.push_str("                  <pdfaSchema:prefix>fx</pdfaSchema:prefix>\n");
    x.push_str("                  <pdfaSchema:property>\n                     <rdf:Seq>\n");
    for (name, description) in [
        ("DocumentFileName", "name of the embedded XML invoice file"),
        ("DocumentType", "INVOICE"),
        ("Version", "The actual version of the ZUGFeRD XML schema"),
        ("ConformanceLevel", "The selected ZUGFeRD profile completeness"),
    ] {
        x.push_str(&format!(
            "                        <rdf:li rdf:parseType=\"Resource\">\n                           <pdfaProperty:name>{name}</pdfaProperty:name>\n                           <pdfaProperty:valueType>Text</pdfaProperty:valueType>\n                           <pdfaProperty:category>external</pdfaProperty:category>\n                           <pdfaProperty:description>{description}</pdfaProperty:description>\n                        </rdf:li>\n"
        ));
    }
    x.push_str("                     </rdf:Seq>\n                  </pdfaSchema:property>\n               </rdf:li>\n            </rdf:Bag>\n         </pdfaExtension:schemas>\n");
    x.push_str("      </rdf:Description>\n   </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    x
}

/// The current time in UTC, as XMP and PDF dates.
pub(super) struct Now {
    y: i64,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
    s: u32,
}

impl Now {
    pub(super) fn get() -> Now {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let rem = secs.rem_euclid(86_400);
        let java_compat::Date { year, month: mo, day: d } = java_compat::Date::from_epoch_day(secs.div_euclid(86_400));
        Now { y: year.into(), mo, d, h: (rem / 3600) as u32, mi: (rem % 3600 / 60) as u32, s: (rem % 60) as u32 }
    }

    pub(super) fn xmp(&self) -> String {
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00", self.y, self.mo, self.d, self.h, self.mi, self.s)
    }

    pub(super) fn pdf(&self) -> String {
        format!("D:{:04}{:02}{:02}{:02}{:02}{:02}+00'00'", self.y, self.mo, self.d, self.h, self.mi, self.s)
    }
}
