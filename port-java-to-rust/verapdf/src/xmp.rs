//! Reads XMP: the parser of `org.verapdf.xmp` (Adobe's XMP Toolkit), without the normalization veraPDF turns off.
//!
//! What Java throws as an `XMPException` is the error here. Its messages are seen by nobody, so that there are none.

use java_compat::xml::{ByteOrderMark, XmlDocument};
use std::collections::HashMap;

pub const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const NS_XMP_MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
pub const NS_PDFA_ID: &str = "http://www.aiim.org/pdfa/ns/id/";
pub const NS_PDFUA_ID: &str = "http://www.aiim.org/pdfua/ns/id/";
pub const NS_PDFA_EXTENSION: &str = "http://www.aiim.org/pdfa/ns/extension/";
const NS_X: &str = "adobe:ns:meta/";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_DC_DEPRECATED: &str = "http://purl.org/dc/1.1/";
const ITEM: &str = "[]";
const LANG: &str = "xml:lang";
const DEFAULT: &str = "x-default";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bad;
type Res<T> = Result<T, Bad>;

/// `PropertyOptions`, as far as something asks for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub array: bool,
    pub ordered: bool,
    pub alternate: bool,
    pub alt_text: bool,
    pub structure: bool,
    has_language: bool,
}

impl Options {
    pub fn is_simple(self) -> bool {
        !self.array && !self.structure
    }

    pub fn is_bag(self) -> bool {
        self.array && !self.ordered && !self.alternate
    }

    fn merge(&mut self, o: Options) {
        self.array |= o.array;
        self.ordered |= o.ordered;
        self.alternate |= o.alternate;
        self.alt_text |= o.alt_text;
        self.structure |= o.structure;
        self.has_language |= o.has_language;
    }
}

/// `XMPNode`, and `VeraPDFXMPNode` in one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    /// As it is written in the XML.
    pub prefix: Option<String>,
    /// The namespace; an item of an array has none.
    pub ns: Option<String>,
    pub name: String,
    pub value: String,
    pub options: Options,
    pub children: Vec<Node>,
    /// The name with the prefix the namespace is registered with. Two of one name cannot be in one place.
    full_name: String,
    qualifiers: Vec<(String, String)>,
    has_value_child: bool,
}

impl Node {
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.name == name && self.ns.as_deref() == Some(ns)
    }

    pub fn is_language_alternative(&self) -> bool {
        !self.children.is_empty() && self.children.iter().all(|c| c.qualifiers.iter().any(|(n, _)| n == LANG))
    }

    fn add_qualifier(&mut self, name: String, value: String) -> Res<()> {
        if name != ITEM && self.qualifiers.iter().any(|(n, _)| *n == name) {
            return Err(Bad);
        }
        let at = match name.as_str() {
            LANG => {
                self.options.has_language = true;
                0
            }
            "rdf:type" => usize::from(self.options.has_language),
            _ => self.qualifiers.len(),
        };
        self.qualifiers.insert(at, (name, value));
        Ok(())
    }

    /// `fixupQualifiedNode`: the `rdf:value` among the children is the value, and the others qualify it.
    fn fix_qualified(&mut self) -> Res<()> {
        let mut children = std::mem::take(&mut self.children).into_iter();
        let mut value = children.next().ok_or(Bad)?;
        if value.options.has_language {
            if self.options.has_language {
                return Err(Bad);
            }
            let (name, text) = value.qualifiers.remove(0);
            value.options.has_language = false;
            self.add_qualifier(name, text)?;
        }
        for (name, text) in value.qualifiers {
            self.add_qualifier(name, text)?;
        }
        for child in children {
            self.add_qualifier(child.full_name, child.value)?;
        }
        self.has_value_child = false;
        self.options.structure = false;
        self.options.merge(value.options);
        self.value = value.value;
        self.children = value.children;
        Ok(())
    }

    /// `XMPNodeUtils.detectAltText` and `normalizeLangArray`.
    fn detect_alt_text(&mut self) {
        if !self.children.iter().any(|c| c.options.has_language) {
            return;
        }
        self.options.alt_text = true;
        let default = self.children.iter().skip(1).position(|c| c.qualifiers.first().is_some_and(|(_, v)| v == DEFAULT));
        if let Some(at) = default {
            let child = self.children.remove(at + 1);
            if at == 0 {
                self.children[0].value = child.value.clone();
            }
            self.children.insert(0, child);
        }
    }
}

/// `VeraPDFMeta`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub packet_header: Option<String>,
    pub encoding: Option<String>,
    /// All properties but the container of the extension schemas.
    pub properties: Vec<Node>,
    pub extensions: Option<Node>,
}

impl Meta {
    pub fn property(&self, ns: &str, name: &str) -> Option<&Node> {
        self.properties.iter().find(|p| p.is(ns, name))
    }

    pub fn has_namespace(&self, ns: &str) -> bool {
        self.properties.iter().any(|p| p.ns.as_deref() == Some(ns))
    }

    /// `getSimpleTextProperty`: an error where the property is not simple.
    pub fn simple(&self, ns: &str, name: &str) -> Res<Option<&str>> {
        match self.property(ns, name) {
            Some(p) if !p.options.is_simple() => Err(Bad),
            p => Ok(p.map(|p| p.value.as_str())),
        }
    }

    /// `getPDFAIdentificationPart` and the one for PDF/UA: `Integer.parseInt`.
    pub fn part(&self, ns: &str) -> Res<Option<i32>> {
        let Some(text) = self.simple(ns, "part")? else { return Ok(None) };
        text.parse().map(Some).map_err(|_| Bad)
    }

    pub fn parse(bytes: &[u8]) -> Res<Meta> {
        let (document, encoding) = document(bytes)?;
        let mut header = None;
        let Some(rdf) = find_root(document.doc().root(), &mut header) else { return Ok(Meta::default()) };
        let mut reader = Reader { text: document.text(), registry: Registry::default(), about: String::new(), schemas: Vec::new() };
        for child in reader.children(rdf) {
            if !child.is_white_space() {
                reader.node_element(None, child)?;
            }
        }
        let mut meta = Meta { packet_header: header, encoding: Some(encoding), ..Meta::default() };
        for property in reader.schemas.into_iter().flat_map(|s| s.children) {
            if property.is(NS_PDFA_EXTENSION, "schemas") {
                meta.extensions = Some(property);
            } else {
                meta.properties.push(property);
            }
        }
        Ok(meta)
    }
}

/// `XMPMetaParser`: XML that does not parse is read again as what else it could be.
fn document(bytes: &[u8]) -> Res<(XmlDocument, String)> {
    if let Ok(document) = XmlDocument::parse(bytes) {
        let encoding = input_encoding(bytes);
        return Ok((document, encoding));
    }
    let encoding = guess(bytes);
    let text = match encoding {
        "UTF-8" => String::from_utf8_lossy(&latin1_as_utf8(bytes)).into_owned(),
        _ => decode(bytes, encoding),
    };
    XmlDocument::parse_text(without_controls(&text)).map(|d| (d, encoding.to_string())).map_err(|_| Bad)
}

/// `Document.getInputEncoding`: what the bytes look like, whatever the XML declares.
fn input_encoding(bytes: &[u8]) -> String {
    match ByteOrderMark::of(bytes) {
        ByteOrderMark::Utf16Le | ByteOrderMark::NoneUtf16Le => "UTF-16LE",
        ByteOrderMark::Utf16Be | ByteOrderMark::NoneUtf16Be => "UTF-16BE",
        _ => "UTF-8",
    }
    .into()
}

/// `ByteBuffer.getEncoding`.
fn guess(b: &[u8]) -> &'static str {
    let long = b.len() >= 4;
    match b {
        [] | [_] => "UTF-8",
        [0, second, ..] if !long || *second != 0 => "UTF-16BE",
        [0, _, 0xFE, 0xFF, ..] => "UTF-32BE",
        [0, ..] => "UTF-32",
        [0..0x80, second, ..] if *second != 0 => "UTF-8",
        [0..0x80, _, rest @ ..] if !long || rest[0] != 0 => "UTF-16LE",
        [0..0x80, ..] => "UTF-32LE",
        [0xEF, ..] => "UTF-8",
        [0xFE, ..] => "UTF-16",
        [_, _, rest @ ..] if !long || rest[0] != 0 => "UTF-16",
        _ => "UTF-32",
    }
}

/// What an `InputStreamReader` makes of bytes in UTF-16 or UTF-32.
fn decode(bytes: &[u8], encoding: &str) -> String {
    let width = if encoding.starts_with("UTF-16") { 2 } else { 4 };
    let (mut bytes, mut little) = (bytes, encoding.ends_with("LE"));
    // The names without an order take it from the mark, and are big-endian without one.
    let marks: [&[u8]; 2] = if width == 2 { [&[0xFF, 0xFE], &[0xFE, 0xFF]] } else { [&[0xFF, 0xFE, 0, 0], &[0, 0, 0xFE, 0xFF]] };
    if !encoding.ends_with('E') || width == 4 {
        for (mark, is_little) in marks.into_iter().zip([true, false]) {
            if (!encoding.ends_with('E') || is_little == little) && bytes.starts_with(mark) {
                (bytes, little) = (&bytes[mark.len()..], is_little);
                break;
            }
        }
    }
    let units =
        bytes.chunks_exact(width).map(|c| c.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (8 * if little { i } else { width - 1 - i })));
    let mut text: String = if width == 2 {
        char::decode_utf16(units.map(|u| u as u16)).map(|c| c.unwrap_or('\u{fffd}')).collect()
    } else {
        units.map(|u| char::from_u32(u).unwrap_or('\u{fffd}')).collect()
    };
    if bytes.len() % width != 0 {
        text.push('\u{fffd}');
    }
    text
}

/// `Latin1Converter`: bytes that are no UTF-8 are taken for windows-1252.
fn latin1_as_utf8(bytes: &[u8]) -> Vec<u8> {
    const HIGH: [u16; 32] = [
        0x20AC, 0x20, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0x20, 0x17D, 0x20, 0x20, 0x2018, 0x2019, 0x201C,
        0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x20, 0x17E, 0x178,
    ];
    let one = |out: &mut Vec<u8>, b: u8| {
        let c = if (0x80..0xA0).contains(&b) { char::from_u32(HIGH[usize::from(b - 0x80)].into()).unwrap_or(' ') } else { char::from(b) };
        out.extend(c.encode_utf8(&mut [0; 4]).bytes());
    };
    let mut out = Vec::with_capacity(bytes.len() * 4 / 3);
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let more = if b >= 0xC0 { (b.leading_ones() as usize - 1).min(7) } else { 0 };
        let rest = bytes[i + 1..].iter().take(more).take_while(|b| **b & 0xC0 == 0x80).count();
        if more > 0 && rest == more {
            out.extend(&bytes[i..=i + more]);
            i += more;
        } else if more > 0 && i + 1 + rest == bytes.len() {
            bytes[i..].iter().for_each(|b| one(&mut out, *b));
            break;
        } else {
            one(&mut out, b);
        }
        i += 1;
    }
    out
}

/// `FixASCIIControlsReader`: control characters, and references to them, are spaces.
fn without_controls(text: &str) -> String {
    let is_control = |c: u32| (c <= 0x1F || c == 0x7F) && !matches!(c, 9 | 10 | 13);
    let reference = |rest: &str| {
        let digits = rest.strip_prefix("#")?;
        let (radix, most, digits) = match digits.strip_prefix('x') {
            Some(hex) => (16, 4, hex),
            None => (10, 5, digits),
        };
        let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
        let control = digits[..end].chars().fold(0u32, |n, c| n.wrapping_mul(radix) + c.to_digit(radix).unwrap_or(0));
        let fits = end <= most && (end > 0 || radix == 16) && digits[end..].starts_with(';') && is_control(control & 0xFFFF);
        fits.then(|| rest.len() - digits.len() + end + 1)
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c == '&'
            && let Some(length) = reference(rest)
        {
            out.push(' ');
            rest = &rest[length..];
        } else {
            out.push(if is_control(c.into()) { ' ' } else { c });
        }
    }
    out
}

/// `findRootNode`: the first `rdf:RDF`, and the data of the last `xpacket` before it.
fn find_root<'a, 'd>(parent: roxmltree::Node<'a, 'd>, header: &mut Option<String>) -> Option<roxmltree::Node<'a, 'd>> {
    for node in parent.children() {
        if let Some(pi) = node.pi().filter(|pi| pi.target == "xpacket") {
            *header = Some(pi.value.unwrap_or("").to_string());
        }
        if !node.is_element() {
            continue;
        }
        let name = node.tag_name();
        if matches!(name.name(), "xmpmeta" | "xapmeta") && name.namespace() == Some(NS_X) {
            return find_root(node, header);
        }
        if name.name() == "RDF" && name.namespace() == Some(NS_RDF) {
            return Some(node);
        }
        if let Some(found) = find_root(node, header) {
            return Some(found);
        }
    }
    None
}

/// `XMPSchemaRegistryImpl`: one prefix for each namespace.
struct Registry {
    prefixes: HashMap<String, String>,
    namespaces: HashMap<String, String>,
}

impl Default for Registry {
    fn default() -> Registry {
        let standard = || crate::xmp_types::namespaces().iter().map(|(ns, prefix)| (ns.to_string(), prefix.to_string()));
        Registry { prefixes: standard().collect(), namespaces: standard().map(|(ns, prefix)| (prefix, ns)).collect() }
    }
}

impl Registry {
    fn prefix(&mut self, ns: &str, suggested: Option<&str>) -> String {
        if let Some(prefix) = self.prefixes.get(ns) {
            return prefix.clone();
        }
        let suggested = suggested.unwrap_or("_dflt");
        let mut prefix = suggested.to_string();
        for i in 1.. {
            if !self.namespaces.contains_key(&prefix) {
                break;
            }
            prefix = format!("{suggested}_{i}_");
        }
        self.prefixes.insert(ns.to_string(), prefix.clone());
        self.namespaces.insert(prefix.clone(), ns.to_string());
        prefix
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Term {
    Other,
    Li,
    ParseType,
    Description,
    About,
    Resource,
    Rdf,
    Id,
    NodeId,
    DataType,
    /// The terms RDF had once.
    Old,
}

fn term(ns: Option<&str>, name: &str) -> Term {
    match name {
        _ if ns != Some(NS_RDF) => Term::Other,
        "li" => Term::Li,
        "parseType" => Term::ParseType,
        "Description" => Term::Description,
        "about" => Term::About,
        "resource" => Term::Resource,
        "RDF" => Term::Rdf,
        "ID" => Term::Id,
        "nodeID" => Term::NodeId,
        "datatype" => Term::DataType,
        "aboutEach" | "aboutEachPrefix" | "bagID" => Term::Old,
        _ => Term::Other,
    }
}

/// A node as the DOM has it.
#[derive(Clone, Copy)]
enum Dom<'a, 'd> {
    Element(roxmltree::Node<'a, 'd>),
    Text(&'a str),
    /// A CDATA section or a processing instruction. Neither may be anywhere in RDF.
    Other,
}

impl Dom<'_, '_> {
    fn is_white_space(self) -> bool {
        matches!(self, Dom::Text(t) if t.chars().all(java_compat::is_whitespace))
    }
}

/// An attribute, or an element by its name.
#[derive(Clone, Copy)]
struct Named<'a> {
    prefix: Option<&'a str>,
    ns: Option<&'a str>,
    name: &'a str,
    full: &'a str,
    value: &'a str,
}

impl Named<'_> {
    /// What an attribute of `element` is. RDF's "about" and "ID" need no prefix there.
    fn term_in(self, element: Named) -> Term {
        let is_rdf = self.ns.is_none() && matches!(self.name, "about" | "ID") && element.ns == Some(NS_RDF);
        term(if is_rdf { Some(NS_RDF) } else { self.ns }, self.name)
    }

    fn is_rdf(self, name: &str) -> bool {
        self.ns == Some(NS_RDF) && self.name == name
    }
}

struct Reader<'a> {
    text: &'a str,
    registry: Registry,
    /// The name of the tree: what it is about.
    about: String,
    schemas: Vec<Node>,
}

impl<'a> Reader<'a> {
    /// The children without the comments.
    fn children<'d>(&self, node: roxmltree::Node<'a, 'd>) -> Vec<Dom<'a, 'd>> {
        let of = |child: roxmltree::Node<'a, 'd>| {
            if child.is_element() {
                return Some(Dom::Element(child));
            }
            if child.is_text() {
                // roxmltree makes one text of a CDATA section and what is around it.
                let end = child.next_sibling().map_or(node.range().end, |n| n.range().start);
                let is_cdata = self.text[child.range().start..end].contains("<![CDATA[");
                return Some(if is_cdata { Dom::Other } else { Dom::Text(child.text().unwrap_or("")) });
            }
            child.is_pi().then_some(Dom::Other)
        };
        node.children().filter_map(of).collect()
    }

    fn named(&self, node: roxmltree::Node<'a, '_>) -> Named<'a> {
        let start = &self.text[node.range().start + 1..];
        let full = &start[..start.find([' ', '\t', '\r', '\n', '/', '>']).unwrap_or(start.len())];
        let (prefix, name) = split(full);
        Named { prefix, ns: node.tag_name().namespace(), name, full, value: "" }
    }

    /// The attributes in the order the DOM keeps them in, which is by name.
    fn attributes(&self, node: roxmltree::Node<'a, '_>) -> Vec<Named<'a>> {
        let of = |a: roxmltree::Attribute<'a, '_>| {
            let full = &self.text[a.range_qname()];
            let (prefix, name) = split(full);
            Named { prefix, ns: a.namespace(), name, full, value: a.value() }
        };
        let mut all: Vec<Named<'a>> = node.attributes().map(of).collect();
        all.sort_by_key(|a| a.full);
        all
    }

    /// `rdf_NodeElement` in `parent`, or at the top.
    fn node_element(&mut self, mut parent: Option<&mut Node>, node: Dom<'a, '_>) -> Res<()> {
        let Dom::Element(element) = node else { return Err(Bad) };
        let named = self.named(element);
        match term(named.ns, named.name) {
            Term::Description => {}
            Term::Other if parent.is_some() => {}
            _ => return Err(Bad),
        }
        let mut exclusive = false;
        for a in self.attributes(element) {
            match a.term_in(named) {
                Term::Other => {
                    let child = self.node(a, a.value)?;
                    self.add(parent.as_deref_mut(), child)?;
                }
                t @ (Term::Id | Term::NodeId | Term::About) => {
                    if std::mem::replace(&mut exclusive, true) {
                        return Err(Bad);
                    }
                    if parent.is_none() && t == Term::About {
                        if self.about.is_empty() {
                            self.about = a.value.to_string();
                        } else if self.about != a.value && !a.value.is_empty() {
                            return Err(Bad);
                        }
                    }
                }
                _ => return Err(Bad),
            }
        }
        self.property_elements(parent, element)
    }

    fn property_elements(&mut self, mut parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        for child in self.children(element) {
            match child {
                _ if child.is_white_space() => {}
                Dom::Element(e) => self.property_element(parent.as_deref_mut(), e)?,
                _ => return Err(Bad),
            }
        }
        Ok(())
    }

    fn property_element(&mut self, parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        let named = self.named(element);
        if !matches!(term(named.ns, named.name), Term::Other | Term::Li) {
            return Err(Bad);
        }
        let attributes = self.attributes(element);
        if attributes.len() > 3 {
            return self.empty_property(parent, element);
        }
        if let Some(a) = attributes.iter().find(|a| a.full != LANG) {
            return if a.is_rdf("datatype") {
                self.literal_property(parent, element)
            } else if !a.is_rdf("parseType") {
                self.empty_property(parent, element)
            } else if a.value == "Resource" {
                self.resource_type_property(parent, element)
            } else {
                Err(Bad)
            };
        }
        let children = self.children(element);
        if children.is_empty() {
            self.empty_property(parent, element)
        } else if children.iter().all(|c| matches!(c, Dom::Text(_))) {
            self.literal_property(parent, element)
        } else {
            self.resource_property(parent, element)
        }
    }

    /// A node for an element or an attribute, which [`Reader::add`] puts in its place.
    fn node(&mut self, named: Named<'a>, value: &str) -> Res<Node> {
        let ns = match named.ns {
            Some(NS_DC_DEPRECATED) => NS_DC,
            ns => ns.ok_or(Bad)?,
        };
        let prefix = self.registry.prefix(ns, named.prefix);
        Ok(Node {
            prefix: named.prefix.map(str::to_string),
            ns: Some(ns.to_string()),
            name: named.name.to_string(),
            value: value.to_string(),
            full_name: format!("{prefix}:{}", named.name),
            ..Node::default()
        })
    }

    /// The rest of `addChildNode`. At the top a node goes to the schema of its namespace.
    fn add(&mut self, parent: Option<&mut Node>, mut node: Node) -> Res<()> {
        let is_top = parent.is_none();
        let parent = match parent {
            Some(parent) => parent,
            None => {
                let ns = node.ns.as_deref().unwrap_or("");
                let at = self.schemas.iter().position(|s| s.name == ns).unwrap_or_else(|| {
                    self.schemas.push(Node { name: ns.to_string(), ..Node::default() });
                    self.schemas.len() - 1
                });
                &mut self.schemas[at]
            }
        };
        if parent.children.iter().any(|c| c.full_name == node.full_name) {
            return Err(Bad);
        }
        match node.full_name.as_str() {
            "rdf:value" if is_top || !parent.options.structure => return Err(Bad),
            "rdf:value" => {
                parent.has_value_child = true;
                parent.children.insert(0, node);
                return Ok(());
            }
            "rdf:li" if !parent.options.array => return Err(Bad),
            "rdf:li" => (node.ns, node.name, node.full_name) = (None, ITEM.into(), ITEM.into()),
            _ => {}
        }
        parent.children.push(node);
        Ok(())
    }

    /// The languages of a property element qualify its node; the only others may be those of `ignored`.
    fn languages(&self, node: &mut Node, element: roxmltree::Node<'a, '_>, ignored: &[&str]) -> Res<()> {
        for a in self.attributes(element) {
            if a.full == LANG {
                node.add_qualifier(LANG.into(), language(a.value))?;
            } else if !ignored.iter().any(|name| a.is_rdf(name)) {
                return Err(Bad);
            }
        }
        Ok(())
    }

    fn resource_property(&mut self, parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        let named = self.named(element);
        if parent.is_none() && named.full == "iX:changes" {
            return Ok(());
        }
        let mut node = self.node(named, "")?;
        self.languages(&mut node, element, &["ID"])?;
        let children: Vec<_> = self.children(element).into_iter().filter(|c| !c.is_white_space()).collect();
        let [child @ Dom::Element(inner)] = children[..] else { return Err(Bad) };
        let inner = self.named(inner);
        let is_rdf = inner.ns == Some(NS_RDF);
        if is_rdf && matches!(inner.name, "Bag" | "Seq" | "Alt") {
            node.options.array = true;
            node.options.ordered = inner.name != "Bag";
            node.options.alternate = inner.name == "Alt";
        } else {
            node.options.structure = true;
            if !is_rdf && inner.name != "Description" {
                node.add_qualifier("rdf:type".into(), format!("{}:{}", inner.ns.ok_or(Bad)?, inner.name))?;
            }
        }
        self.node_element(Some(&mut node), child)?;
        if node.has_value_child {
            node.fix_qualified()?;
        } else if node.options.alternate {
            node.detect_alt_text();
        }
        self.add(parent, node)
    }

    fn literal_property(&mut self, parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        let mut value = String::new();
        for child in self.children(element) {
            let Dom::Text(text) = child else { return Err(Bad) };
            value.push_str(text);
        }
        let mut node = self.node(self.named(element), &value)?;
        self.languages(&mut node, element, &["ID", "datatype"])?;
        self.add(parent, node)
    }

    fn resource_type_property(&mut self, parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        let mut node = self.node(self.named(element), "")?;
        node.options.structure = true;
        self.languages(&mut node, element, &["ID", "parseType"])?;
        self.property_elements(Some(&mut node), element)?;
        if node.has_value_child {
            node.fix_qualified()?;
        }
        self.add(parent, node)
    }

    fn empty_property(&mut self, parent: Option<&mut Node>, element: roxmltree::Node<'a, '_>) -> Res<()> {
        if !self.children(element).is_empty() {
            return Err(Bad);
        }
        let (named, attributes) = (self.named(element), self.attributes(element));
        let (mut has_fields, mut has_node_id) = (false, false);
        let (mut value, mut resource) = (None, None);
        for (i, a) in attributes.iter().enumerate() {
            match a.term_in(named) {
                Term::Id => {}
                Term::Resource if has_node_id || value.is_some() => return Err(Bad),
                Term::Resource => resource = Some(i),
                Term::NodeId if resource.is_some() => return Err(Bad),
                Term::NodeId => has_node_id = true,
                Term::Other if a.is_rdf("value") && resource.is_some() => return Err(Bad),
                Term::Other if a.is_rdf("value") => value = Some(i),
                Term::Other => has_fields |= a.full != LANG,
                _ => return Err(Bad),
            }
        }
        let holder = value.or(resource);
        let mut node = self.node(named, holder.map_or("", |i| attributes[i].value))?;
        node.options.structure = holder.is_none() && has_fields;
        for (i, a) in attributes.into_iter().enumerate() {
            match a.term_in(named) {
                _ if holder == Some(i) => {}
                Term::Id | Term::NodeId => {}
                Term::Resource => node.add_qualifier("rdf:resource".into(), a.value.to_string())?,
                _ if a.full == LANG => node.add_qualifier(LANG.into(), language(a.value))?,
                _ if node.options.structure => {
                    let field = self.node(a, a.value)?;
                    self.add(Some(&mut node), field)?;
                }
                _ => node.add_qualifier(a.full.to_string(), a.value.to_string())?,
            }
        }
        self.add(parent, node)
    }
}

fn split(full: &str) -> (Option<&str>, &str) {
    full.split_once(':').map_or((None, full), |(prefix, name)| (Some(prefix), name))
}

/// `Utils.normalizeLangValue`: the second part of a language is in upper case.
fn language(text: &str) -> String {
    if text == DEFAULT {
        return text.into();
    }
    let (mut part, mut out) = (1, String::with_capacity(text.len()));
    for c in text.chars() {
        match c {
            '-' | '_' => {
                out.push('-');
                part += 1;
            }
            ' ' => {}
            _ if part == 2 => out.extend(c.to_uppercase()),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}
