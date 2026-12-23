//! A small XML tree that the app builds or edits in memory, and its serializer.
//!
//! The Java app serializes its DOM documents with the JAXP identity transformer, which is Saxon's
//! (Saxon-HE is on its class path). [`serialize`] writes exactly what Saxon writes for the same
//! tree: the `XMLEmitter` (escaping, empty tags, namespace declarations sorted by prefix) and, when
//! indenting, the `XMLIndenter` (3 spaces, whitespace text replaced, attributes wrapped past 80
//! characters). Attributes come out in the order the Xerces DOM keeps them: sorted by name.

use std::collections::BTreeMap;

const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// A node in element content.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
    Comment(String),
    Pi { target: String, data: String },
}

/// An attribute; `prefix` and `ns` are empty for one in no namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub prefix: String,
    pub local: String,
    pub ns: String,
    pub value: String,
}

impl Attr {
    pub fn plain(local: &str, value: &str) -> Attr {
        Attr { prefix: String::new(), local: local.into(), ns: String::new(), value: value.into() }
    }

    pub fn qname(&self) -> String {
        if self.prefix.is_empty() { self.local.clone() } else { format!("{}:{}", self.prefix, self.local) }
    }
}

/// An element. `declarations` are the `xmlns` attributes written on it (prefix "" for the default
/// namespace; an empty URI undeclares the default namespace).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    pub prefix: String,
    pub local: String,
    pub ns: String,
    pub declarations: Vec<(String, String)>,
    pub attributes: Vec<Attr>,
    pub children: Vec<Node>,
}

impl Element {
    /// An element in namespace `ns` with the qualified name `qname` (`prefix:local` or `local`).
    pub fn new(ns: &str, qname: &str) -> Element {
        let (prefix, local) = match qname.split_once(':') {
            Some((p, l)) => (p.to_string(), l.to_string()),
            None => (String::new(), qname.to_string()),
        };
        Element { prefix, local, ns: ns.into(), ..Default::default() }
    }

    pub fn qname(&self) -> String {
        if self.prefix.is_empty() { self.local.clone() } else { format!("{}:{}", self.prefix, self.local) }
    }

    /// Sets an attribute in no namespace, replacing one of the same name.
    pub fn set_attribute(&mut self, name: &str, value: &str) {
        if let Some(a) = self.attributes.iter_mut().find(|a| a.prefix.is_empty() && a.local == name) {
            a.value = value.into();
        } else {
            self.attributes.push(Attr::plain(name, value));
        }
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|a| a.prefix.is_empty() && a.local == name).map(|a| a.value.as_str())
    }

    /// Appends a child element and returns it.
    pub fn append(&mut self, child: Element) -> &mut Element {
        self.children.push(Node::Element(child));
        match self.children.last_mut() {
            Some(Node::Element(e)) => e,
            _ => unreachable!(),
        }
    }

    /// The text of this element and its descendants (DOM `getTextContent`).
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        collect_text(&self.children, &mut out);
        out
    }

    /// Replaces the children with one text node (DOM `setTextContent`; nothing for "").
    pub fn set_text_content(&mut self, text: &str) {
        self.children.clear();
        if !text.is_empty() {
            self.children.push(Node::Text(text.into()));
        }
    }

    pub fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| if let Node::Element(e) = n { Some(e) } else { None })
    }

    pub fn child_elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|n| if let Node::Element(e) = n { Some(e) } else { None })
    }
}

fn collect_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Element(e) => collect_text(&e.children, out),
            _ => {}
        }
    }
}

/// A document: the root element with the comments and processing instructions around it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub children: Vec<Node>,
}

impl Document {
    pub fn with_root(root: Element) -> Document {
        Document { children: vec![Node::Element(root)] }
    }

    pub fn root(&self) -> Option<&Element> {
        self.children.iter().find_map(|n| if let Node::Element(e) = n { Some(e) } else { None })
    }

    pub fn root_mut(&mut self) -> Option<&mut Element> {
        self.children.iter_mut().find_map(|n| if let Node::Element(e) = n { Some(e) } else { None })
    }

    /// Copies a parsed document. Namespace declarations are taken from the in-scope namespaces.
    pub fn from_roxmltree(doc: &roxmltree::Document) -> Document {
        let mut children = Vec::new();
        for n in doc.root().children() {
            if let Some(node) = convert(n, &BTreeMap::new()) {
                children.push(node);
            }
        }
        Document { children }
    }
}

fn in_scope(node: roxmltree::Node) -> BTreeMap<String, String> {
    node.namespaces()
        .filter(|n| n.name() != Some("xml"))
        .map(|n| (n.name().unwrap_or("").to_string(), n.uri().to_string()))
        .collect()
}

fn convert(node: roxmltree::Node, parent_scope: &BTreeMap<String, String>) -> Option<Node> {
    match node.node_type() {
        roxmltree::NodeType::Element => {
            let scope = in_scope(node);
            let mut declarations: Vec<(String, String)> =
                scope.iter().filter(|(p, u)| parent_scope.get(*p) != Some(u)).map(|(p, u)| (p.clone(), u.clone())).collect();
            if parent_scope.get("").is_some_and(|u| !u.is_empty()) && !scope.contains_key("") {
                declarations.push((String::new(), String::new()));
            }
            let tag = node.tag_name();
            let ns = tag.namespace().unwrap_or("").to_string();
            let prefix = if ns.is_empty() { String::new() } else { node.lookup_prefix(&ns).unwrap_or("").to_string() };
            let prefix = prefix_of(node, &ns).unwrap_or(prefix);
            let attributes = node
                .attributes()
                .map(|a| {
                    let ans = a.namespace().unwrap_or("").to_string();
                    let ap = if ans.is_empty() {
                        String::new()
                    } else if ans == XML_NS {
                        "xml".to_string()
                    } else {
                        scope.iter().find(|(p, u)| !p.is_empty() && **u == ans).map(|(p, _)| p.clone()).unwrap_or_default()
                    };
                    Attr { prefix: ap, local: a.name().to_string(), ns: ans, value: a.value().to_string() }
                })
                .collect();
            let children = node.children().filter_map(|c| convert(c, &scope)).collect();
            Some(Node::Element(Element { prefix, local: tag.name().to_string(), ns, declarations, attributes, children }))
        }
        roxmltree::NodeType::Text => Some(Node::Text(node.text().unwrap_or("").to_string())),
        roxmltree::NodeType::Comment => Some(Node::Comment(normalize_newlines(node.text().unwrap_or("")))),
        roxmltree::NodeType::PI => {
            let pi = node.pi()?;
            Some(Node::Pi { target: pi.target.to_string(), data: normalize_newlines(pi.value.unwrap_or("")) })
        }
        roxmltree::NodeType::Root => None,
    }
}

/// XML end-of-line handling, which roxmltree leaves out in comments and processing instructions.
fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// The prefix the element was written with: roxmltree keeps only the namespace, so the source
/// text of the start tag tells.
fn prefix_of(node: roxmltree::Node, ns: &str) -> Option<String> {
    let text = node.document().input_text();
    let start = node.range().start;
    let tag = text.get(start + 1..)?;
    let end = tag.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
    let qname = &tag[..end];
    match qname.split_once(':') {
        Some((p, _)) => Some(p.to_string()),
        None => {
            let _ = ns;
            Some(String::new())
        }
    }
}

/// Serializes `doc` as Saxon does with the output properties of the Java `XmlSupport`
/// (`encoding=UTF-8`, XML declaration, and `indent=yes` when `indent`).
pub fn serialize(doc: &Document, indent: bool) -> String {
    serialize_within(doc, indent, usize::MAX).expect("there is no limit")
}

/// [`serialize`], unless that takes more than `limit` bytes: a long name before many attributes makes the
/// indented text many times as large as the document.
pub fn serialize_within(doc: &Document, indent: bool, limit: usize) -> Option<String> {
    let mut w = Writer { out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), indent, limit, st: IndentState::new(), open_start_tag: false };
    let empty = BTreeMap::new();
    for n in &doc.children {
        w.node(n, &empty);
    }
    if indent && w.st.after_end_tag {
        w.out.push('\n');
    }
    (w.out.len() <= limit).then_some(w.out)
}

struct IndentState {
    level: usize,
    sameline: bool,
    after_start_tag: bool,
    after_end_tag: bool,
    pending: Option<String>,
    line: usize,
    column: usize,
}

impl IndentState {
    fn new() -> IndentState {
        IndentState { level: 0, sameline: false, after_start_tag: false, after_end_tag: true, pending: None, line: 0, column: 0 }
    }
}

struct Writer {
    out: String,
    indent: bool,
    /// Once there is more than this, nothing further is written.
    limit: usize,
    st: IndentState,
    open_start_tag: bool,
}

fn is_all_white(s: &str) -> bool {
    s.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

impl Writer {
    fn is_full(&self) -> bool {
        self.out.len() > self.limit
    }

    fn node(&mut self, node: &Node, parent_scope: &BTreeMap<String, String>) {
        if self.is_full() {
            return;
        }
        match node {
            Node::Element(e) => self.element(e, parent_scope),
            Node::Text(t) => self.characters(t),
            Node::Comment(c) => {
                self.before_markup();
                self.close_start_tag();
                self.out.push_str("<!--");
                self.out.push_str(c);
                self.out.push_str("-->");
            }
            Node::Pi { target, data } => {
                self.before_markup();
                self.close_start_tag();
                self.out.push_str("<?");
                self.out.push_str(target);
                if !data.is_empty() {
                    self.out.push(' ');
                    self.out.push_str(data);
                }
                self.out.push_str("?>");
            }
        }
    }

    /// `XMLIndenter.comment` and `processingInstruction`.
    fn before_markup(&mut self) {
        if !self.indent {
            return;
        }
        if self.st.after_end_tag {
            self.do_indent();
        } else {
            self.flush_pending();
        }
    }

    fn close_start_tag(&mut self) {
        if self.open_start_tag {
            self.out.push('>');
            self.open_start_tag = false;
        }
    }

    fn do_indent(&mut self) {
        self.st.pending = None;
        let mut spaces = (self.st.level * 3) as isize;
        if self.st.line > 0 {
            spaces -= self.st.column as isize;
            if spaces <= 0 {
                return;
            }
        }
        self.close_start_tag();
        if self.st.line == 0 {
            self.out.push('\n');
        }
        for _ in 0..spaces {
            self.out.push(' ');
        }
        self.st.sameline = false;
    }

    fn flush_pending(&mut self) {
        if let Some(ws) = self.st.pending.take() {
            self.close_start_tag();
            escape_text(&ws, &mut self.out);
        }
    }

    fn characters(&mut self, text: &str) {
        if self.indent {
            if is_all_white(text) {
                if self.st.pending.is_some() {
                    self.flush_pending();
                }
                self.st.pending = Some(text.to_string());
                return;
            }
            self.flush_pending();
            for c in text.chars() {
                if c == '\n' {
                    self.st.sameline = false;
                    self.st.line += 1;
                    self.st.column = 0;
                }
                self.st.column += 1;
            }
            self.st.after_start_tag = false;
            self.st.after_end_tag = false;
        }
        self.close_start_tag();
        escape_text(text, &mut self.out);
    }

    fn element(&mut self, e: &Element, parent_scope: &BTreeMap<String, String>) {
        // DOMSender.gatherNamespaces, then NamespaceDifferencer.
        let mut scope = parent_scope.clone();
        let mut delta: Vec<(String, String)> = Vec::new();
        delta.push((e.prefix.clone(), e.ns.clone()));
        delta.extend(e.declarations.iter().cloned());
        for a in &e.attributes {
            if !a.prefix.is_empty() {
                delta.push((a.prefix.clone(), a.ns.clone()));
            }
        }
        for (p, u) in delta {
            if p == "xml" {
                continue;
            }
            if u.is_empty() {
                scope.remove(&p);
            } else {
                scope.insert(p, u);
            }
        }
        let mut decls: Vec<(String, String)> =
            scope.iter().filter(|(p, u)| parent_scope.get(*p) != Some(*u)).map(|(p, u)| (p.clone(), u.clone())).collect();
        if parent_scope.get("").is_some_and(|u| !u.is_empty()) && !scope.contains_key("") {
            decls.push((String::new(), String::new()));
            decls.sort();
        }
        let mut attrs: Vec<&Attr> = e.attributes.iter().filter(|a| !(a.prefix.is_empty() && a.local == "xmlns") && a.prefix != "xmlns").collect();
        attrs.sort_by(|a, b| java_cmp(&a.qname(), &b.qname()));

        let mut attr_indent: Option<usize> = None;
        if self.indent {
            if self.st.after_start_tag || self.st.after_end_tag {
                self.do_indent();
            } else {
                self.flush_pending();
            }
            self.st.level += 1;
            self.st.sameline = true;
            self.st.after_start_tag = true;
            self.st.after_end_tag = false;
            self.st.line = 0;
            let mut len = 0usize;
            for (p, u) in &decls {
                len += if p.is_empty() { 9 + utf16_len(u) } else { utf16_len(p) + 10 + utf16_len(u) };
            }
            for a in &attrs {
                len += utf16_len(&a.local) + utf16_len(&a.value) + 4 + if a.prefix.is_empty() { 4 } else { utf16_len(&a.prefix) + 5 };
            }
            if len > 80 {
                attr_indent = Some((self.st.level - 1) * 3 + 2);
            }
        }
        self.close_start_tag();
        let name = e.qname();
        self.out.push('<');
        self.out.push_str(&name);
        let attr_indent = attr_indent.map(|i| i + utf16_len(&name));
        let mut first = true;
        let sep = |out: &mut String, first: &mut bool| {
            if *first {
                out.push(' ');
            } else if let Some(n) = attr_indent {
                out.push('\n');
                for _ in 0..n {
                    out.push(' ');
                }
            } else {
                out.push(' ');
            }
            *first = false;
        };
        for (p, u) in &decls {
            if self.is_full() {
                return;
            }
            sep(&mut self.out, &mut first);
            if p.is_empty() {
                self.out.push_str("xmlns=\"");
            } else {
                self.out.push_str("xmlns:");
                self.out.push_str(p);
                self.out.push_str("=\"");
            }
            escape_attr(u, &mut self.out);
            self.out.push('"');
        }
        for a in &attrs {
            if self.is_full() {
                return;
            }
            sep(&mut self.out, &mut first);
            self.out.push_str(&a.qname());
            self.out.push_str("=\"");
            escape_attr(&a.value, &mut self.out);
            self.out.push('"');
        }
        self.open_start_tag = true;

        for c in &e.children {
            self.node(c, &scope);
        }

        if self.indent {
            self.st.level -= 1;
            if self.st.after_end_tag && !self.st.sameline {
                self.do_indent();
            } else {
                self.flush_pending();
            }
        }
        if self.open_start_tag {
            self.out.push_str("/>");
            self.open_start_tag = false;
        } else {
            self.out.push_str("</");
            self.out.push_str(&name);
            self.out.push('>');
        }
        if self.indent {
            self.st.sameline = false;
            self.st.after_end_tag = true;
            self.st.after_start_tag = false;
            self.st.line = 0;
        }
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Java `String.compareTo`: by UTF-16 code units.
pub fn java_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn char_ref(c: char, out: &mut String) {
    out.push_str(&format!("&#x{:x};", c as u32));
}

fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' => out.push_str("&#xD;"),
            '\n' | '\t' => out.push(c),
            c if (c as u32) < 32 => char_ref(c, out),
            c if (127..160).contains(&(c as u32)) || c == '\u{2028}' => char_ref(c, out),
            c => out.push(c),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&#34;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            '\t' => out.push_str("&#x9;"),
            c if (c as u32) < 32 => char_ref(c, out),
            c if (127..160).contains(&(c as u32)) || c == '\u{2028}' => char_ref(c, out),
            c => out.push(c),
        }
    }
}

/// Parses and re-serializes XML as the Java `XmlSupport.decode` (as is) or `prettyPrint` (indented).
pub fn reserialize(bytes: &[u8], indent: bool) -> crate::Result<String> {
    let parsed = crate::xml::XmlDocument::parse(bytes)?;
    Ok(serialize(&Document::from_roxmltree(parsed.doc()), indent))
}

/// `FacturxService.prettyPrintXml`: the XML indented, as the editor's Format command shows it.
pub fn pretty_print_xml(bytes: &[u8]) -> crate::Result<String> {
    crate::document::require_xml_within_limit(bytes)?;
    reserialize(bytes, true).map_err(|e| crate::FaktError::Facturx(format!("Could not format XML: {e}")))
}
