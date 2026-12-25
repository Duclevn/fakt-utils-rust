//! XML Signature core validation as the JDK's XMLDSig provider does it with secure validation on
//! (`SMPHttpResponseHandlerSigned.checkSignature`), with Canonical XML 1.0, 1.1 and Exclusive XML
//! Canonicalization.

use std::collections::{BTreeMap, HashSet};

use roxmltree::{Document, Node, NodeId};

use super::rsa::{self, Hash};
use super::x509::{self, Certificate, Crl};

pub const NS_DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const NS_XML: &str = "http://www.w3.org/XML/1998/namespace";

const C14N_10: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315";
const C14N_10_COMMENTS: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315#WithComments";
const C14N_11: &str = "http://www.w3.org/2006/12/xml-c14n11";
const C14N_11_COMMENTS: &str = "http://www.w3.org/2006/12/xml-c14n11#WithComments";
const EXC_C14N: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const EXC_C14N_COMMENTS: &str = "http://www.w3.org/2001/10/xml-exc-c14n#WithComments";
const ENVELOPED: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";

/// `secureValidation`: at most this many references and transforms per reference.
const MAX_REFERENCES: usize = 30;
const MAX_TRANSFORMS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Inclusive10,
    Inclusive11,
    Exclusive,
}

#[derive(Debug, Clone)]
struct C14n {
    mode: Mode,
    comments: bool,
    inclusive_prefixes: Vec<String>,
}

impl C14n {
    fn from(alg: &str, transform: Option<Node>) -> Option<C14n> {
        let (mode, comments) = match alg {
            C14N_10 => (Mode::Inclusive10, false),
            C14N_10_COMMENTS => (Mode::Inclusive10, true),
            C14N_11 => (Mode::Inclusive11, false),
            C14N_11_COMMENTS => (Mode::Inclusive11, true),
            EXC_C14N => (Mode::Exclusive, false),
            EXC_C14N_COMMENTS => (Mode::Exclusive, true),
            _ => return None,
        };
        let mut inclusive_prefixes = Vec::new();
        if mode == Mode::Exclusive {
            if let Some(list) = transform
                .and_then(|t| t.children().find(|c| c.is_element() && c.tag_name().name() == "InclusiveNamespaces"))
                .and_then(|n| n.attribute("PrefixList"))
            {
                inclusive_prefixes = list.split_whitespace().map(|p| if p == "#default" { String::new() } else { p.to_string() }).collect();
            }
        }
        Some(C14n { mode, comments, inclusive_prefixes })
    }
}

/// A node-set: the subtree of `apex`, without the excluded subtrees and maybe without comments.
struct NodeSet<'a, 'input> {
    apex: Node<'a, 'input>,
    excluded: HashSet<NodeId>,
    comments: bool,
}

/// The prefix of an element as written in the source.
fn element_prefix<'a>(node: &Node<'_, 'a>) -> &'a str {
    let text = node.document().input_text();
    let start = node.range().start + 1;
    let rest = &text[start.min(text.len())..];
    let end = rest.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(rest.len());
    let qname = &rest[..end];
    qname.split_once(':').map_or("", |(p, _)| p)
}

fn element_qname(node: &Node) -> String {
    let prefix = element_prefix(node);
    if prefix.is_empty() { node.tag_name().name().to_string() } else { format!("{prefix}:{}", node.tag_name().name()) }
}

fn attribute_qname(node: &Node, attr: &roxmltree::Attribute) -> String {
    node.document().input_text()[attr.range_qname()].to_string()
}

/// The namespaces in scope of an element: prefix ("" for the default) to URI.
fn in_scope(node: &Node) -> BTreeMap<String, String> {
    node.namespaces()
        // An undeclared default namespace (xmlns="") is no namespace in scope.
        .filter(|ns| ns.name() != Some("xml") && !(ns.name().is_none() && ns.uri().is_empty()))
        .map(|ns| (ns.name().unwrap_or("").to_string(), ns.uri().to_string()))
        .collect()
}

fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}

/// Canonicalizes a node-set.
fn canonicalize(set: &NodeSet, c14n: &C14n) -> String {
    let mut out = String::new();
    let comments = set.comments && c14n.comments;
    if set.apex.is_root() {
        let root_element = set.apex.children().position(|c| c.is_element());
        for (i, child) in set.apex.children().enumerate() {
            let before = root_element.is_some_and(|r| i < r);
            match child.node_type() {
                roxmltree::NodeType::Element => {
                    write_element(child, set, c14n, &BTreeMap::new(), true, &mut out);
                }
                roxmltree::NodeType::Comment if comments => {
                    if !before {
                        out.push('\n');
                    }
                    out.push_str("<!--");
                    out.push_str(child.text().unwrap_or(""));
                    out.push_str("-->");
                    if before {
                        out.push('\n');
                    }
                }
                roxmltree::NodeType::PI => {
                    if !before {
                        out.push('\n');
                    }
                    write_pi(&child, &mut out);
                    if before {
                        out.push('\n');
                    }
                }
                _ => {}
            }
        }
    } else {
        write_element(set.apex, set, c14n, &BTreeMap::new(), true, &mut out);
    }
    out
}

fn write_pi(node: &Node, out: &mut String) {
    if let Some(pi) = node.pi() {
        out.push_str("<?");
        out.push_str(pi.target);
        if let Some(v) = pi.value.filter(|v| !v.is_empty()) {
            out.push(' ');
            out.push_str(v);
        }
        out.push_str("?>");
    }
}

/// Writes an element; `rendered` holds the namespace declarations in effect in the output.
fn write_element(node: Node, set: &NodeSet, c14n: &C14n, rendered: &BTreeMap<String, String>, apex: bool, out: &mut String) {
    if set.excluded.contains(&node.id()) {
        return;
    }
    let scope = in_scope(&node);
    let mut declarations: BTreeMap<String, String> = BTreeMap::new();
    match c14n.mode {
        Mode::Inclusive10 | Mode::Inclusive11 => {
            for (prefix, uri) in &scope {
                if rendered.get(prefix) != Some(uri) {
                    declarations.insert(prefix.clone(), uri.clone());
                }
            }
            if !scope.contains_key("") && rendered.get("").is_some_and(|u| !u.is_empty()) {
                declarations.insert(String::new(), String::new());
            }
        }
        Mode::Exclusive => {
            let mut used: Vec<String> = vec![element_prefix(&node).to_string()];
            for attr in node.attributes() {
                if let Some((p, _)) = attribute_qname(&node, &attr).split_once(':') {
                    if p != "xml" {
                        used.push(p.to_string());
                    }
                }
            }
            for p in &c14n.inclusive_prefixes {
                if scope.contains_key(p) {
                    used.push(p.clone());
                }
            }
            for prefix in used {
                match scope.get(&prefix) {
                    Some(uri) => {
                        if rendered.get(&prefix) != Some(uri) {
                            declarations.insert(prefix, uri.clone());
                        }
                    }
                    None if prefix.is_empty() => {
                        if rendered.get("").is_some_and(|u| !u.is_empty()) {
                            declarations.insert(String::new(), String::new());
                        }
                    }
                    None => {}
                }
            }
        }
    }

    out.push('<');
    let qname = element_qname(&node);
    out.push_str(&qname);
    for (prefix, uri) in &declarations {
        if prefix.is_empty() {
            out.push_str(" xmlns=\"");
        } else {
            out.push_str(" xmlns:");
            out.push_str(prefix);
            out.push_str("=\"");
        }
        escape_attr(uri, out);
        out.push('"');
    }

    // Attributes, sorted by namespace URI then local name; no-namespace attributes first.
    let mut attrs: Vec<(String, String, String, String)> = node
        .attributes()
        .map(|a| (a.namespace().unwrap_or("").to_string(), a.name().to_string(), attribute_qname(&node, &a), a.value().to_string()))
        .collect();
    if apex && c14n.mode != Mode::Exclusive && !node.parent().is_some_and(|p| p.is_root()) {
        // Inclusive canonicalization of a document subset: xml:* attributes of the ancestors.
        let own: HashSet<String> = attrs.iter().filter(|a| a.0 == NS_XML).map(|a| a.1.clone()).collect();
        let mut inherited: BTreeMap<String, String> = BTreeMap::new();
        for ancestor in node.ancestors().skip(1) {
            for a in ancestor.attributes() {
                if a.namespace() == Some(NS_XML) {
                    let name = a.name().to_string();
                    let wanted = match c14n.mode {
                        Mode::Inclusive11 => name == "lang" || name == "space",
                        _ => true,
                    };
                    if wanted && !own.contains(&name) && !inherited.contains_key(&name) {
                        inherited.insert(name, a.value().to_string());
                    }
                }
            }
        }
        for (name, value) in inherited {
            attrs.push((NS_XML.to_string(), name.clone(), format!("xml:{name}"), value));
        }
    }
    attrs.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
    for (_, _, qname, value) in &attrs {
        out.push(' ');
        out.push_str(qname);
        out.push_str("=\"");
        escape_attr(value, out);
        out.push('"');
    }
    out.push('>');

    let mut now_rendered = rendered.clone();
    for (prefix, uri) in declarations {
        now_rendered.insert(prefix, uri);
    }
    for child in node.children() {
        match child.node_type() {
            roxmltree::NodeType::Element => write_element(child, set, c14n, &now_rendered, false, out),
            roxmltree::NodeType::Text => escape_text(child.text().unwrap_or(""), out),
            roxmltree::NodeType::Comment if set.comments && c14n.comments => {
                out.push_str("<!--");
                out.push_str(child.text().unwrap_or(""));
                out.push_str("-->");
            }
            roxmltree::NodeType::PI => write_pi(&child, out),
            _ => {}
        }
    }
    out.push_str("</");
    out.push_str(&qname);
    out.push('>');
}

fn digest(alg: &str, data: &[u8]) -> Option<Vec<u8>> {
    let hash = match alg {
        "http://www.w3.org/2001/04/xmldsig-more#sha224" => Hash::Sha224,
        "http://www.w3.org/2001/04/xmlenc#sha256" => Hash::Sha256,
        "http://www.w3.org/2001/04/xmldsig-more#sha384" => Hash::Sha384,
        "http://www.w3.org/2001/04/xmlenc#sha512" => Hash::Sha512,
        _ => return None,
    };
    Some(hash.digest(data))
}

/// How a signature is checked.
enum Verifier {
    Ring(&'static dyn ring::signature::VerificationAlgorithm),
    RsaPkcs1(Hash),
    RsaPss(Hash),
}

impl Verifier {
    fn verify(&self, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        match self {
            Verifier::Ring(alg) => ring::signature::UnparsedPublicKey::new(*alg, key).verify(message, signature).is_ok(),
            Verifier::RsaPkcs1(hash) => rsa::verify_pkcs1(key, *hash, message, signature),
            Verifier::RsaPss(hash) => rsa::verify_pss(key, *hash, message, signature),
        }
    }
}

/// `TrustStoreBasedX509KeySelector.algorithmEquals` for the algorithms that can be checked here. Of those the JDK
/// allows with secure validation, SHA-3, DSA, P-521 and ECDSA with SHA-224 are missing: such a signature is refused.
fn signature_algorithm(uri: &str, key_alg: &str, key_bits: u32) -> Option<Verifier> {
    use ring::signature as s;
    let alg: &'static dyn s::VerificationAlgorithm = match (key_alg, uri) {
        ("RSA", "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256") => &s::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        ("RSA", "http://www.w3.org/2001/04/xmldsig-more#rsa-sha224") => return Some(Verifier::RsaPkcs1(Hash::Sha224)),
        ("RSA", "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384") if key_bits < 2048 => return Some(Verifier::RsaPkcs1(Hash::Sha384)),
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha224-rsa-MGF1") => return Some(Verifier::RsaPss(Hash::Sha224)),
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha256-rsa-MGF1") if key_bits < 2048 => return Some(Verifier::RsaPss(Hash::Sha256)),
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha384-rsa-MGF1") if key_bits < 2048 => return Some(Verifier::RsaPss(Hash::Sha384)),
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha512-rsa-MGF1") if key_bits < 2048 => return Some(Verifier::RsaPss(Hash::Sha512)),
        ("RSA", "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384") => &s::RSA_PKCS1_2048_8192_SHA384,
        ("RSA", "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512") => &s::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha256-rsa-MGF1") => &s::RSA_PSS_2048_8192_SHA256,
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha384-rsa-MGF1") => &s::RSA_PSS_2048_8192_SHA384,
        ("RSA", "http://www.w3.org/2007/05/xmldsig-more#sha512-rsa-MGF1") => &s::RSA_PSS_2048_8192_SHA512,
        ("EC", "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256") if key_bits == 256 => &s::ECDSA_P256_SHA256_FIXED,
        ("EC", "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha384") if key_bits == 384 => &s::ECDSA_P384_SHA384_FIXED,
        _ => return None,
    };
    Some(Verifier::Ring(alg))
}

/// What a signature check needs besides the document: the key selector.
pub trait KeySelector {
    /// The result of the certificate check, `Err` with the selector's message where it fails.
    fn check(&self, cert: &Certificate) -> Result<(), String>;
}

fn dsig_child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(NS_DSIG) && c.tag_name().name() == name)
}

fn dsig_children<'a, 'input>(node: Node<'a, 'input>, name: &'a str) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children().filter(move |c| c.is_element() && c.tag_name().namespace() == Some(NS_DSIG) && c.tag_name().name() == name)
}

/// The text of an element: its text nodes, whatever comments stand between them.
pub(super) fn text(node: Node) -> String {
    node.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect()
}

/// The X509Certificate values of a Signature's KeyInfo, decoded, in document order.
pub fn key_info_certificates(signature: Node) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let Some(key_info) = dsig_child(signature, "KeyInfo") else { return out };
    for data in dsig_children(key_info, "X509Data") {
        for cert in dsig_children(data, "X509Certificate") {
            if let Some(der) = x509::base64_decode(&text(cert)) {
                out.push(der);
            }
        }
    }
    out
}

/// Checks every Signature of the document; `Err` names why the first failing one failed.
pub fn check_signatures(doc: &Document, selector: &dyn KeySelector) -> Result<(), String> {
    let signatures: Vec<Node> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().namespace() == Some(NS_DSIG) && n.tag_name().name() == "Signature")
        .collect();
    if signatures.is_empty() {
        return Err("Element <Signature> not found in SMP XML response".into());
    }
    let mut ids = BTreeMap::new();
    let mut failure = None;
    for signature in signatures {
        register_ids(signature, &mut ids);
        if let Err(e) = check_signature(doc, signature, selector, &ids) {
            failure.get_or_insert(e);
        }
    }
    failure.map_or(Ok(()), Err)
}

/// The elements whose `Id` reading a Signature makes an XML ID. An answer has no DTD, so nothing else of the
/// document has one, whatever its attributes are called; not even Signature and SignedInfo.
fn register_ids(signature: Node, ids: &mut BTreeMap<String, Vec<NodeId>>) {
    const WITH_ID: [&str; 8] = ["SignatureValue", "KeyInfo", "Reference", "Object", "Manifest", "SignatureProperties", "SignatureProperty", "SignatureMethod"];
    for node in signature.descendants().filter(|n| n.is_element() && n.tag_name().namespace() == Some(NS_DSIG) && WITH_ID.contains(&n.tag_name().name())) {
        if let Some(id) = node.attribute("Id") {
            ids.entry(id.to_string()).or_default().push(node.id());
        }
    }
}

/// `DOMKeyInfo`: every certificate and CRL of the KeyInfo has to be readable, also those the key is not taken from.
fn readable_key_info(signature: Node) -> bool {
    let Some(key_info) = dsig_child(signature, "KeyInfo") else { return true };
    let mut data = dsig_children(key_info, "X509Data");
    data.all(|data| {
        dsig_children(data, "X509Certificate").all(|c| x509::base64_decode(&text(c)).is_some_and(|der| Certificate::parse(&der).is_some()))
            && dsig_children(data, "X509CRL").all(|c| x509::base64_decode(&text(c)).is_some_and(|der| Crl::parse(&der).is_some()))
    })
}

fn check_signature(doc: &Document, signature: Node, selector: &dyn KeySelector, ids: &BTreeMap<String, Vec<NodeId>>) -> Result<(), String> {
    let signed_info = dsig_child(signature, "SignedInfo").ok_or("SignedInfo is missing")?;
    let c14n_method = dsig_child(signed_info, "CanonicalizationMethod").ok_or("CanonicalizationMethod is missing")?;
    let c14n = C14n::from(c14n_method.attribute("Algorithm").unwrap_or(""), Some(c14n_method)).ok_or("unsupported canonicalization")?;
    let method = dsig_child(signed_info, "SignatureMethod").and_then(|m| m.attribute("Algorithm")).ok_or("SignatureMethod is missing")?;
    let references: Vec<Node> = dsig_children(signed_info, "Reference").collect();
    if references.is_empty() || references.len() > MAX_REFERENCES {
        return Err("invalid number of references".into());
    }
    let value_text = text(dsig_child(signature, "SignatureValue").ok_or("SignatureValue is missing")?);
    let signature_value = x509::base64_decode(&value_text).ok_or("SignatureValue is not Base64")?;
    if !readable_key_info(signature) {
        return Err("Cannot create X509Certificate".into());
    }

    // The key selector: every certificate is checked, and the first whose key fits is used.
    let mut key = None;
    for der in key_info_certificates(signature) {
        let Some(cert) = Certificate::parse(&der) else { continue };
        selector.check(&cert)?;
        let key_alg = cert.key_algorithm();
        if let Some(alg) = signature_algorithm(method, &key_alg, cert.key_size_bits()) {
            let bits = cert.key_size_bits();
            if (key_alg == "RSA" && bits < 1024) || (key_alg == "EC" && bits < 224) {
                return Err("key too small for secure validation".into());
            }
            key = Some((alg, cert.key.to_vec()));
            break;
        }
    }
    let (alg, public_key) = key.ok_or("No public key found!")?;

    let set = NodeSet { apex: signed_info, excluded: HashSet::new(), comments: true };
    let canonical = canonicalize(&set, &c14n);
    if !alg.verify(&public_key, canonical.as_bytes(), &signature_value) {
        return Err("Signature failed core validation".into());
    }

    for reference in references {
        check_reference(doc, signature, reference, ids)?;
    }
    Ok(())
}

fn check_reference(doc: &Document, signature: Node, reference: Node, ids: &BTreeMap<String, Vec<NodeId>>) -> Result<(), String> {
    let uri = reference.attribute("URI").ok_or("Reference without URI")?;
    let apex = if uri.is_empty() || uri == "#xpointer(/)" {
        doc.root()
    } else if let Some(id) = uri.strip_prefix('#') {
        let id = id.strip_prefix("xpointer(id('").and_then(|s| s.strip_suffix("'))")).unwrap_or(id);
        match ids.get(id).map(Vec::as_slice) {
            Some([one]) => doc.get_node(*one).ok_or("unknown reference")?,
            Some(_) => return Err(format!("Multiple Elements with the same ID {id} detected")),
            None => return Err("unknown reference".into()),
        }
    } else {
        return Err("external references are not allowed".into());
    };
    let mut set = NodeSet { apex, excluded: HashSet::new(), comments: uri.starts_with("#xpointer") };
    let mut c14n = None;
    let transforms: Vec<Node> = dsig_child(reference, "Transforms").map(|t| dsig_children(t, "Transform").collect()).unwrap_or_default();
    if transforms.len() > MAX_TRANSFORMS {
        return Err("too many transforms".into());
    }
    for transform in transforms {
        let alg = transform.attribute("Algorithm").unwrap_or("");
        if alg == ENVELOPED {
            set.excluded.insert(signature.id());
        } else if c14n.is_none() {
            c14n = Some(C14n::from(alg, Some(transform)).ok_or("unsupported transform")?);
        } else {
            return Err("unsupported transform chain".into());
        }
    }
    let c14n = c14n.unwrap_or(C14n { mode: Mode::Inclusive10, comments: false, inclusive_prefixes: Vec::new() });
    let octets = canonicalize(&set, &c14n);
    let digest_alg = dsig_child(reference, "DigestMethod").and_then(|m| m.attribute("Algorithm")).ok_or("DigestMethod is missing")?;
    let expected_text = text(dsig_child(reference, "DigestValue").ok_or("DigestValue is missing")?);
    let expected = x509::base64_decode(&expected_text).ok_or("DigestValue is not Base64")?;
    let actual = digest(digest_alg, octets.as_bytes()).ok_or("unsupported digest")?;
    if actual != expected {
        return Err("Reference digest does not match".into());
    }
    Ok(())
}

/// Canonical XML 1.0 of a whole document, for tests and oracles.
pub fn canonicalize_document(doc: &Document, algorithm: &str) -> Option<String> {
    let c14n = C14n::from(algorithm, None)?;
    Some(canonicalize(&NodeSet { apex: doc.root(), excluded: HashSet::new(), comments: true }, &c14n))
}
