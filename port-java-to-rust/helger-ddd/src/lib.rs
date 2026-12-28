//! Port of Helger's DDD (Document Details Determinator): finds the syntax of an XML document from
//! its root element, reads identifiers with the XPath getters of that syntax, and maps them to a
//! profile name and a validation rule set (VESID) with the value providers.
//!
//! The logic follows `DocumentDetailsDeterminator` of DDD 1.0.0. The two data files, which carry
//! nearly all of DDD's updates, are Helger's own and are embedded unchanged from `data/`.
//! Upstream version: see `port-java-to-rust/UPSTREAM.toml`.

use std::collections::{BTreeMap, BTreeSet};

use fakt_xpath::{Expr, Namespaces, parse};

const SYNTAXES_XML: &str = include_str!("../data/syntaxes.xml");
const VALUE_PROVIDERS_XML: &str = include_str!("../data/value-providers.xml");

#[derive(Debug, thiserror::Error)]
pub enum DddError {
    #[error("DDD data is not well-formed: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("DDD data: {0}")]
    Data(String),
    #[error(transparent)]
    XPath(#[from] fakt_xpath::XPathError),
}

/// The fields DDD reads from a document (`EDDDSourceField`), in the order it consults them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceField {
    CustomizationId,
    ProcessId,
    BusinessDocumentId,
    SenderIdScheme,
    SenderIdValue,
    SenderName,
    SenderCountryCode,
    ReceiverIdScheme,
    ReceiverIdValue,
    ReceiverName,
    ReceiverCountryCode,
}

impl SourceField {
    const ALL: [SourceField; 11] = [
        SourceField::CustomizationId,
        SourceField::ProcessId,
        SourceField::BusinessDocumentId,
        SourceField::SenderIdScheme,
        SourceField::SenderIdValue,
        SourceField::SenderName,
        SourceField::SenderCountryCode,
        SourceField::ReceiverIdScheme,
        SourceField::ReceiverIdValue,
        SourceField::ReceiverName,
        SourceField::ReceiverCountryCode,
    ];

    pub fn id(self) -> &'static str {
        match self {
            SourceField::CustomizationId => "CustomizationID",
            SourceField::ProcessId => "ProcessID",
            SourceField::BusinessDocumentId => "BusinessDocumentID",
            SourceField::SenderIdScheme => "SenderIDScheme",
            SourceField::SenderIdValue => "SenderIDValue",
            SourceField::SenderName => "SenderName",
            SourceField::SenderCountryCode => "SenderCountryCode",
            SourceField::ReceiverIdScheme => "ReceiverIDScheme",
            SourceField::ReceiverIdValue => "ReceiverIDValue",
            SourceField::ReceiverName => "ReceiverName",
            SourceField::ReceiverCountryCode => "ReceiverCountryCode",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.id() == id)
    }
}

/// The fields DDD can deduce (`EDDDDeterminedField`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeterminedField {
    ProcessId,
    SyntaxVersion,
    VesId,
    ProfileName,
}

impl DeterminedField {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "ProcessID" => DeterminedField::ProcessId,
            "SyntaxVersion" => DeterminedField::SyntaxVersion,
            "VESID" => DeterminedField::VesId,
            "ProfileName" => DeterminedField::ProfileName,
            _ => return None,
        })
    }
}

#[derive(Debug)]
struct Syntax {
    id: String,
    ns: String,
    root: String,
    name: String,
    version: String,
    getters: BTreeMap<SourceField, Vec<(String, Expr)>>,
}

#[derive(Debug, Default)]
struct If {
    values: BTreeMap<DeterminedField, String>,
    flags: BTreeSet<String>,
    nested: BTreeMap<SourceField, Select>,
}

#[derive(Debug, Default)]
struct Select {
    ifs: BTreeMap<String, If>,
}

/// What DDD found out about a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocumentDetails {
    pub syntax_id: String,
    pub syntax_name: String,
    pub syntax_version: Option<String>,
    pub customization_id: Option<String>,
    pub process_id: Option<String>,
    pub business_document_id: Option<String>,
    pub sender_id_scheme: Option<String>,
    pub sender_id_value: Option<String>,
    pub sender_name: Option<String>,
    pub sender_country_code: Option<String>,
    pub receiver_id_scheme: Option<String>,
    pub receiver_id_value: Option<String>,
    pub receiver_name: Option<String>,
    pub receiver_country_code: Option<String>,
    pub vesid: Option<String>,
    pub profile_name: Option<String>,
    pub flags: BTreeSet<String>,
}

/// The determinator with Helger's built-in syntaxes and value providers.
#[derive(Debug)]
pub struct Determinator {
    syntaxes: Vec<Syntax>,
    providers: BTreeMap<String, BTreeMap<SourceField, Select>>,
}

fn child_elems<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + 'a {
    n.children().filter(move |c| c.is_element() && c.tag_name().name() == name)
}

impl Determinator {
    /// The determinator built from the data files DDD ships.
    pub fn new() -> Result<Self, DddError> {
        Self::from_data(SYNTAXES_XML, VALUE_PROVIDERS_XML)
    }

    pub fn from_data(syntaxes_xml: &str, value_providers_xml: &str) -> Result<Self, DddError> {
        let ns = Namespaces::new();
        let sdoc = roxmltree::Document::parse(syntaxes_xml)?;
        let mut syntaxes = Vec::new();
        for s in child_elems(sdoc.root_element(), "syntax") {
            let text = |name: &str| {
                s.children()
                    .find(|c| c.is_element() && c.tag_name().name() == name)
                    .and_then(|c| c.text())
                    .map(|t| t.trim_matches(|c: char| c <= ' ').to_string())
            };
            let mut getters: BTreeMap<SourceField, Vec<(String, Expr)>> = BTreeMap::new();
            for g in child_elems(s, "get") {
                let id = g.attribute("id").unwrap_or_default();
                let field = SourceField::from_id(id).ok_or_else(|| DddError::Data(format!("unknown getter '{id}'")))?;
                for x in child_elems(g, "xpath") {
                    let src = x.text().unwrap_or_default().trim_matches(|c: char| c <= ' ').to_string();
                    let e = parse(&src, &ns).map_err(|e| DddError::Data(format!("getter xpath '{src}': {e}")))?;
                    getters.entry(field).or_default().push((src, e));
                }
            }
            syntaxes.push(Syntax {
                id: s.attribute("id").unwrap_or_default().to_string(),
                ns: s.attribute("nsuri").unwrap_or_default().to_string(),
                root: s.attribute("root").unwrap_or_default().to_string(),
                name: text("name").unwrap_or_default(),
                version: text("version").unwrap_or_default(),
                getters,
            });
        }
        let vdoc = roxmltree::Document::parse(value_providers_xml)?;
        let mut providers = BTreeMap::new();
        for s in child_elems(vdoc.root_element(), "syntax") {
            let mut selects = BTreeMap::new();
            for sel in child_elems(s, "select") {
                let (f, select) = read_select(sel)?;
                selects.insert(f, select);
            }
            providers.insert(s.attribute("id").unwrap_or_default().to_string(), selects);
        }
        Ok(Determinator { syntaxes, providers })
    }

    /// Finds the details of `doc`, or of the document its SBDH or XHE envelope holds; `None` when no syntax
    /// matches the root element.
    pub fn find(&self, doc: &roxmltree::Document<'_>) -> Result<Option<DocumentDetails>, DddError> {
        let root = unwrap(doc.root_element());
        let ns = root.tag_name().namespace().unwrap_or("");
        let local = root.tag_name().name();
        let Some(syntax) = self.syntaxes.iter().find(|s| s.ns == ns && s.root == local) else { return Ok(None) };
        let mut values: BTreeMap<SourceField, Option<String>> = BTreeMap::new();
        for f in SourceField::ALL {
            values.insert(f, self.get_value(syntax, f, doc, root)?);
        }
        let mut det = DocumentDetails {
            syntax_id: syntax.id.clone(),
            syntax_name: syntax.name.clone(),
            syntax_version: Some(syntax.version.clone()).filter(|v| !v.is_empty()),
            customization_id: values[&SourceField::CustomizationId].clone(),
            process_id: values[&SourceField::ProcessId].clone(),
            business_document_id: values[&SourceField::BusinessDocumentId].clone(),
            sender_id_scheme: values[&SourceField::SenderIdScheme].clone(),
            sender_id_value: values[&SourceField::SenderIdValue].clone(),
            sender_name: values[&SourceField::SenderName].clone(),
            sender_country_code: values[&SourceField::SenderCountryCode].clone(),
            receiver_id_scheme: values[&SourceField::ReceiverIdScheme].clone(),
            receiver_id_value: values[&SourceField::ReceiverIdValue].clone(),
            receiver_name: values[&SourceField::ReceiverName].clone(),
            receiver_country_code: values[&SourceField::ReceiverCountryCode].clone(),
            ..Default::default()
        };
        let mut determined = BTreeMap::new();
        let mut flags = BTreeSet::new();
        if let Some(selects) = self.providers.get(&syntax.id) {
            deduce(selects, &values, &mut determined, &mut flags);
        }
        for (k, v) in determined {
            match k {
                DeterminedField::ProcessId => det.process_id = Some(v),
                DeterminedField::SyntaxVersion => det.syntax_version = Some(v),
                DeterminedField::VesId => det.vesid = Some(v),
                DeterminedField::ProfileName => det.profile_name = Some(v),
            }
        }
        if flags.remove("Action-SwapSenderAndReceiver") {
            std::mem::swap(&mut det.sender_id_scheme, &mut det.receiver_id_scheme);
            std::mem::swap(&mut det.sender_id_value, &mut det.receiver_id_value);
            std::mem::swap(&mut det.sender_name, &mut det.receiver_name);
            std::mem::swap(&mut det.sender_country_code, &mut det.receiver_country_code);
        }
        det.flags = flags;
        Ok(Some(det))
    }

    /// `DDDSyntax.getValue`: the first getter that yields a value, trimmed.
    fn get_value(&self, syntax: &Syntax, field: SourceField, doc: &roxmltree::Document<'_>, root: roxmltree::Node<'_, '_>) -> Result<Option<String>, DddError> {
        let Some(getters) = syntax.getters.get(&field) else { return Ok(None) };
        let mut ev = fakt_xpath::Evaluator::new(doc, &fakt_xpath::NoHost);
        let focus = fakt_xpath::Focus::node(fakt_xpath::XNode::new(root));
        for (_, e) in getters {
            if let Some(v) = getter_value(&mut ev, e, &focus)? {
                return Ok(Some(v.trim_matches(|c: char| c <= ' ').to_string()));
            }
        }
        Ok(None)
    }
}

/// `DDDDocumentUnwrapperSBDH` and `DDDDocumentUnwrapperXHE`: the document that the envelopes around it hold.
pub fn unwrap<'a, 'i>(mut root: roxmltree::Node<'a, 'i>) -> roxmltree::Node<'a, 'i> {
    const SBDH: &str = "http://www.unece.org/cefact/namespaces/StandardBusinessDocumentHeader";
    const XHE: &str = "http://docs.oasis-open.org/bdxr/ns/XHE/1/ExchangeHeaderEnvelope";
    const XHE_PARTS: &str = "http://docs.oasis-open.org/bdxr/ns/XHE/1/AggregateComponents";
    loop {
        let inner = if root.has_tag_name((SBDH, "StandardBusinessDocument")) {
            root.children().find(|c| c.is_element() && !c.has_tag_name((SBDH, "StandardBusinessDocumentHeader")))
        } else if root.has_tag_name((XHE, "XHE")) {
            let part = |of: Option<roxmltree::Node<'a, 'i>>, name| of?.children().find(|c| c.has_tag_name((XHE_PARTS, name)));
            ["Payloads", "Payload", "PayloadContent"].into_iter().fold(Some(root), part).and_then(|c| c.first_element_child())
        } else {
            None
        };
        match inner {
            Some(inner) => root = inner,
            None => return root,
        }
    }
}

/// The text up to where a CDATA section starts or ends: Java gets the first text node of its DOM, which keeps
/// the sections apart. An invoice whose identifier is split like that is not of the format it seems to be.
fn first_text(node: roxmltree::Node<'_, '_>) -> String {
    const CDATA: &str = "<![CDATA[";
    // The range of the node ends there too; its text goes on.
    let (source, range) = (node.document().input_text(), node.range());
    let first = &source[range.clone()];
    if let Some(section) = first.strip_prefix(CDATA) {
        return section.strip_suffix("]]>").unwrap_or(section).to_string();
    }
    if !source[range.end..].starts_with(CDATA) {
        return node.text().unwrap_or_default().to_string();
    }
    let alone = format!("<x>{first}</x>");
    let parsed = roxmltree::Document::parse(&alone).ok();
    parsed.and_then(|d| d.root_element().text().map(str::to_string)).unwrap_or_default()
}

/// `DDDGetterXPath.getValue`: one node gives its text unless it is a structured element; no node
/// falls back to the expression's string value.
fn getter_value<'d>(ev: &mut fakt_xpath::Evaluator<'d, '_>, e: &Expr, focus: &fakt_xpath::Focus<'d>) -> Result<Option<String>, DddError> {
    let v = ev.eval(e, focus)?;
    let nodes: Vec<_> = v.iter().filter_map(|i| if let fakt_xpath::Item::Node(n) = i { Some(*n) } else { None }).collect();
    if nodes.len() == v.len() {
        match nodes.len() {
            1 => {
                let n = nodes[0];
                if n.is_element() && n.node.children().any(|c| c.is_element()) {
                    return Ok(None);
                }
                if n.node.is_text() {
                    return Ok(Some(first_text(n.node)));
                }
                return Ok(Some(n.string_value()));
            }
            0 => {}
            _ => return Ok(None),
        }
    }
    let s: String = match v.first() {
        Some(i) => i.string_value(),
        None => String::new(),
    };
    Ok((!s.is_empty()).then_some(s))
}

fn read_select(sel: roxmltree::Node<'_, '_>) -> Result<(SourceField, Select), DddError> {
    let id = sel.attribute("id").unwrap_or_default();
    let field = SourceField::from_id(id).ok_or_else(|| DddError::Data(format!("unknown selector '{id}'")))?;
    let mut select = Select::default();
    for i in child_elems(sel, "if") {
        let value = i.attribute("value").unwrap_or_default().to_string();
        let mut vif = If::default();
        for s in child_elems(i, "set") {
            let sid = s.attribute("id").unwrap_or_default();
            let f = DeterminedField::from_id(sid).ok_or_else(|| DddError::Data(format!("unknown setter '{sid}'")))?;
            vif.values.insert(f, s.text().unwrap_or_default().trim_matches(|c: char| c <= ' ').to_string());
        }
        for f in child_elems(i, "flag") {
            vif.flags.insert(f.text().unwrap_or_default().trim_matches(|c: char| c <= ' ').to_string());
        }
        for n in child_elems(i, "select") {
            let (f, s) = read_select(n)?;
            vif.nested.insert(f, s);
        }
        select.ifs.insert(value, vif);
    }
    Ok((field, select))
}

/// `DDDValueProviderPerSyntax._getAllDeducedValuesRecursive`.
fn deduce(
    selects: &BTreeMap<SourceField, Select>,
    values: &BTreeMap<SourceField, Option<String>>,
    out: &mut BTreeMap<DeterminedField, String>,
    flags: &mut BTreeSet<String>,
) -> bool {
    for (field, select) in selects {
        let Some(Some(v)) = values.get(field) else { continue };
        let Some(vif) = select.ifs.get(v) else { continue };
        if !vif.values.is_empty() || !vif.flags.is_empty() {
            out.extend(vif.values.iter().map(|(k, v)| (*k, v.clone())));
            flags.extend(vif.flags.iter().cloned());
            return true;
        }
        if deduce(&vif.nested, values, out, flags) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_xpath_is_not_a_missing_value() {
        let syntax = r#"<syntaxes><syntax id="x" root="Invoice">
            <get id="CustomizationID"><xpath>1 idiv 0</xpath><xpath>'fallback'</xpath></get>
            </syntax></syntaxes>"#;
        let d = Determinator::from_data(syntax, "<providers/>").unwrap();
        let doc = roxmltree::Document::parse("<Invoice/>").unwrap();
        assert!(matches!(d.find(&doc), Err(DddError::XPath(_))));
    }

    #[test]
    fn peppol_ubl_invoice() {
        let xml = r#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
            xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
            <cbc:CustomizationID>urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0</cbc:CustomizationID>
            <cbc:ProfileID>urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</cbc:ProfileID>
            <cbc:ID>INV-1</cbc:ID></Invoice>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let d = Determinator::new().unwrap().find(&doc).unwrap().unwrap();
        assert_eq!(d.syntax_id, "ubl2-invoice");
        assert_eq!(d.business_document_id.as_deref(), Some("INV-1"));
        assert!(d.vesid.as_deref().unwrap().starts_with("eu.peppol.bis3:invoice:"), "{:?}", d.vesid);
    }

    /// As Java 2.4.9 finds them.
    #[test]
    fn an_identifier_ends_where_a_cdata_section_starts() {
        let found = |id: &str| {
            let xml = format!(
                "<Invoice xmlns='urn:oasis:names:specification:ubl:schema:xsd:Invoice-2' xmlns:b='urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2'><b:CustomizationID>{id}</b:CustomizationID></Invoice>"
            );
            Determinator::new().unwrap().find(&roxmltree::Document::parse(&xml).unwrap()).unwrap().unwrap()
        };
        let peppol = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
        assert_eq!(found(&format!("<![CDATA[{peppol}]]>")).customization_id.as_deref(), Some(peppol));
        assert_eq!(found(&peppol.replace("16931", "<![CDATA[16931]]>")).customization_id.as_deref(), Some("urn:cen.eu:en"));
        assert_eq!(found("a&amp;b<![CDATA[c]]>").customization_id.as_deref(), Some("a&b"));
        assert_eq!(found("<![CDATA[a]]>b<![CDATA[c]]>").customization_id.as_deref(), Some("a"));
        assert_eq!(found("<![CDATA[]]>x").customization_id.as_deref(), Some(""));
        assert_eq!(found(" <![CDATA[a]]> ").customization_id.as_deref(), Some(""));
        assert_eq!(found("a<!-- c -->b").customization_id, None);
        let en = found("urn:cen.eu:en16931:2017<![CDATA[#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0]]>");
        assert_eq!(en.vesid.as_deref(), Some("eu.cen.en16931:ubl:latest"));
    }

    #[test]
    fn envelopes_are_opened() {
        let cii = "<c:CrossIndustryInvoice xmlns:c='urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100'/>";
        let xhe = format!(
            "<x:XHE xmlns:x='http://docs.oasis-open.org/bdxr/ns/XHE/1/ExchangeHeaderEnvelope' xmlns:a='http://docs.oasis-open.org/bdxr/ns/XHE/1/AggregateComponents'><a:Payloads><a:Payload><a:PayloadContent>{cii}</a:PayloadContent></a:Payload></a:Payloads></x:XHE>"
        );
        let sbdh = format!(
            "<s:StandardBusinessDocument xmlns:s='http://www.unece.org/cefact/namespaces/StandardBusinessDocumentHeader'><s:StandardBusinessDocumentHeader/>{xhe}</s:StandardBusinessDocument>"
        );
        for xml in [&xhe, &sbdh] {
            let d = Determinator::new().unwrap().find(&roxmltree::Document::parse(xml).unwrap()).unwrap().unwrap();
            assert_eq!(d.syntax_id, "cii");
        }
        assert_eq!(Determinator::new().unwrap().find(&roxmltree::Document::parse(&xhe.replace(cii, "")).unwrap()).unwrap(), None);
    }

    #[test]
    fn en16931_cii() {
        let xml = r#"<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
            xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
            <rsm:ExchangedDocumentContext><ram:GuidelineSpecifiedDocumentContextParameter><ram:ID>urn:cen.eu:en16931:2017</ram:ID></ram:GuidelineSpecifiedDocumentContextParameter></rsm:ExchangedDocumentContext>
            </rsm:CrossIndustryInvoice>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let d = Determinator::new().unwrap().find(&doc).unwrap().unwrap();
        assert_eq!(d.syntax_id, "cii");
        assert_eq!(d.vesid.as_deref(), Some("eu.cen.en16931:cii:latest"));
        assert!(d.flags.contains("IsEN16931-2017CIUS"));
    }
}
