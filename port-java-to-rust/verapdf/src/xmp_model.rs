//! The metadata streams as veraPDF's rules see them: `GFPDMetadata` and the `AXL…` classes of `org.verapdf.model`.

use crate::cos::Obj;
use crate::ctx::{Ctx, object_id};
use crate::engine::{self, NodeRef, Nodes};
use crate::expr::Val;
use crate::xmp::{Meta, NS_PDFA_ID, NS_XMP_MM, Node};
use crate::xmp_types::{NS_FIELD, NS_PROPERTY, NS_SCHEMA, NS_TYPE, Schemas};
use std::cell::OnceCell;
use std::rc::Rc;

/// `PDMetadata.isMetadataObject`.
pub fn is_metadata(o: &Obj) -> bool {
    o.is_stream() && o.name_key("Type").as_deref() == Some("Metadata") && o.name_key("Subtype").as_deref() == Some("XML")
}

/// The metadata of the document.
pub fn main_metadata(catalog: &Obj) -> Option<Obj> {
    Some(catalog.key("Metadata")).filter(is_metadata)
}

/// Reads a metadata stream.
pub fn parse(stream: &Obj) -> Option<Meta> {
    let data = crate::filters::decode_checked(&*stream.stream()?).ok()?;
    Meta::parse(&data).ok()
}

/// `is_main`: of the catalog.
pub fn metadata(stream: Obj, is_main: bool) -> NodeRef {
    Rc::new(Metadata { stream, is_main })
}

struct Metadata {
    stream: Obj,
    is_main: bool,
}

impl engine::Node for Metadata {
    fn kind(&self) -> &'static str {
        "PDMetadata"
    }
    fn id(&self) -> Option<String> {
        object_id(&self.stream, "PDMetadata")
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "Filter" => {
                let names: Vec<String> = crate::filters::names(&self.stream.key("Filter")).into_iter().flatten().collect();
                if names.is_empty() { Val::Null } else { names.join(" ").into() }
            }
            "isCatalogMetadata" => self.is_main.into(),
            _ => return None,
        })
    }
    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        match name {
            "XMPPackage" => vec![self.package(cx)],
            "stream" => vec![crate::model::cos(&self.stream.direct(), cx)],
            _ => Vec::new(),
        }
    }
}

impl Metadata {
    fn package(&self, cx: &Rc<Ctx>) -> NodeRef {
        // The extension schemas of the document's own metadata count for all others. Where that cannot be read, no
        // other is valid either.
        let main = || match main_metadata(&cx.catalog) {
            Some(main) => parse(&main).map(|m| m.extensions).ok_or(()),
            None => Ok(None),
        };
        let read = parse(&self.stream).and_then(|meta| {
            let main = if self.is_main { None } else { cx.schemas.get_or_init(main).as_ref().ok()?.as_ref() };
            let schemas = Schemas::new(meta.extensions.as_ref(), main);
            Some(Rc::new(Read { meta, schemas }))
        });
        Rc::new(Package { is_main: self.is_main, read })
    }
}

/// The extension schemas of the document's metadata, or that it cannot be read.
pub type MainSchemas = OnceCell<Result<Option<Node>, ()>>;

struct Read {
    meta: Meta,
    schemas: Schemas,
}

/// `AXLXMPPackage` and `AXLMainXMPPackage`.
struct Package {
    is_main: bool,
    read: Option<Rc<Read>>,
}

/// The value of an attribute in the header of a packet.
fn attribute(header: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = header[from..].find(name) {
        from += at + name.len();
        let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}');
        let value = header[from..].trim_start_matches(is_space).strip_prefix('=').map(|v| v.trim_start_matches(is_space));
        let quoted = value.and_then(|v| v.chars().next().filter(|c| matches!(c, '\'' | '"')).and_then(|q| v[1..].split_once(q)));
        if let Some((value, _)) = quoted {
            return Some(value.to_string());
        }
    }
    None
}

impl engine::Node for Package {
    fn kind(&self) -> &'static str {
        if self.is_main { "MainXMPPackage" } else { "XMPPackage" }
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let meta = self.read.as_ref().map(|r| &r.meta);
        Some(match name {
            "isSerializationValid" => meta.is_some().into(),
            "actualEncoding" => meta.and_then(|m| m.encoding.clone()).into(),
            "bytes" | "encoding" => meta.and_then(|m| attribute(m.packet_header.as_deref()?, name)).into(),
            "containsPDFAIdentification" => meta.is_some_and(|m| m.has_namespace(NS_PDFA_ID)).into(),
            _ => return None,
        })
    }
    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        let Some(read) = &self.read else { return Vec::new() };
        match name {
            "PDFAIdentification" if read.meta.has_namespace(NS_PDFA_ID) => vec![Rc::new(Identification(read.clone()))],
            "Properties" => {
                (0..read.meta.properties.len()).map(|at| -> NodeRef { Rc::new(Property { is_main: self.is_main, read: read.clone(), at }) }).collect()
            }
            "ExtensionSchemasContainers" => read.meta.extensions.iter().map(|node| Part::of(&CONTAINER, node, None, read)).collect(),
            _ => Vec::new(),
        }
    }
}

struct Identification(Rc<Read>);

impl engine::Node for Identification {
    fn kind(&self) -> &'static str {
        "PDFAIdentification"
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let meta = &self.0.meta;
        Some(match name {
            "part" => meta.part(NS_PDFA_ID).ok().flatten().map(i64::from).into(),
            "conformance" | "rev" => meta.simple(NS_PDFA_ID, name).ok().flatten().map(str::to_string).into(),
            _ => meta.property(NS_PDFA_ID, name.strip_suffix("Prefix")?).and_then(|p| p.prefix.clone()).into(),
        })
    }
}

/// `AXLXMPProperty`.
struct Property {
    is_main: bool,
    read: Rc<Read>,
    at: usize,
}

impl Property {
    fn node(&self) -> &Node {
        &self.read.meta.properties[self.at]
    }
}

impl engine::Node for Property {
    // The history has its events in Java, which no rule asks about.
    fn kind(&self) -> &'static str {
        match self.node() {
            n if n.is(NS_XMP_MM, "History") => "XMPMMHistoryProperty",
            n if n.is_language_alternative() => "XMPLangAlt",
            _ => "XMPProperty",
        }
    }
    fn id(&self) -> Option<String> {
        let n = self.node();
        let or_null = |s: &Option<String>| s.clone().unwrap_or_else(|| "null".into());
        Some(format!("{} - {}:{}", or_null(&n.ns), or_null(&n.prefix), n.name))
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let (node, schemas) = (self.node(), &self.read.schemas);
        Some(match name {
            "isPredefinedInXMP2005" => Schemas::is_predefined(node).into(),
            "isDefinedInCurrentPackage" => schemas.is_current(node).into(),
            "isDefinedInMainPackage" if self.is_main => schemas.is_current(node).into(),
            "isDefinedInMainPackage" => schemas.is_main(node).into(),
            "isValueTypeCorrect" => schemas.is_type_correct(node).into(),
            _ => return None,
        })
    }
}

/// One of the tables an extension schema is described with.
struct Table {
    kind: &'static str,
    ns: &'static str,
    fields: &'static [&'static str],
    /// The link to the rows of other tables, with the field they are in.
    links: &'static [(&'static str, &'static str, &'static Table)],
}

static CONTAINER: Table = Table { kind: "ExtensionSchemasContainer", ns: "", fields: &[], links: &[("ExtensionSchemaDefinitions", "", &DEFINITION)] };
static DEFINITION: Table = Table {
    kind: "ExtensionSchemaDefinition",
    ns: NS_SCHEMA,
    fields: &["namespaceURI", "prefix", "property", "schema", "valueType"],
    links: &[("ExtensionSchemaProperties", "property", &PROPERTY), ("ExtensionSchemaValueTypes", "valueType", &TYPE)],
};
static PROPERTY: Table = Table { kind: "ExtensionSchemaProperty", ns: NS_PROPERTY, fields: &["category", "description", "name", "valueType"], links: &[] };
static TYPE: Table = Table {
    kind: "ExtensionSchemaValueType",
    ns: NS_TYPE,
    fields: &["namespaceURI", "prefix", "field", "description", "type"],
    links: &[("ExtensionSchemaFields", "field", &FIELD)],
};
static FIELD: Table = Table { kind: "ExtensionSchemaField", ns: NS_FIELD, fields: &["description", "name", "valueType"], links: &[] };

/// A row of a [`Table`], or the container of them all.
struct Part {
    table: &'static Table,
    node: Node,
    /// The types known to the schema.
    container: Option<usize>,
    read: Rc<Read>,
}

impl Part {
    fn of(table: &'static Table, node: &Node, container: Option<usize>, read: &Rc<Read>) -> NodeRef {
        Rc::new(Part { table, node: node.clone(), container, read: read.clone() })
    }

    fn field(&self, name: &str) -> Option<&Node> {
        self.node.children.iter().find(|c| c.is(self.table.ns, name))
    }
}

impl engine::Node for Part {
    fn kind(&self) -> &'static str {
        self.table.kind
    }

    /// What is missing is right here, but has no prefix.
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let has_undefined = |c: &Node| c.ns.as_deref() != Some(self.table.ns) || !self.table.fields.contains(&c.name.as_str());
        match name {
            "prefix" => return Some(self.node.prefix.clone().into()),
            "isValidBag" => return Some(self.node.options.is_bag().into()),
            "containsUndefinedFields" => return Some(self.node.children.iter().any(has_undefined).into()),
            "category" => return Some(self.field("category").map(|c| c.value.clone()).into()),
            "isValueTypeDefined" => return Some(self.field("valueType").is_none_or(|v| self.read.schemas.knows(self.container, &v.value)).into()),
            _ => {}
        }
        if let Some(field) = name.strip_suffix("Prefix") {
            return Some(self.field(field).and_then(|f| f.prefix.clone()).into());
        }
        // "isNameValidText", "isNamespaceURIValidURI" and "isFieldValidSeq".
        let (field, kind) = name.strip_prefix("is")?.split_once("Valid")?;
        let field = field[..1].to_lowercase() + &field[1..];
        Some(self.field(&field).is_none_or(|f| if kind == "Seq" { f.options.ordered } else { f.options.is_simple() }).into())
    }

    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        let Some((_, field, table)) = self.table.links.iter().find(|(link, ..)| *link == name) else { return Vec::new() };
        let rows = if field.is_empty() { Some(&self.node) } else { self.field(field) };
        let Some(rows) = rows.filter(|r| r.options.array) else { return Vec::new() };
        let container = |row: &Node| match self.table.kind {
            "ExtensionSchemasContainer" => {
                row.children.iter().rev().filter(|c| c.is(NS_SCHEMA, "namespaceURI")).find_map(|c| self.read.schemas.container(&c.value))
            }
            _ => self.container,
        };
        rows.children.iter().map(|row| Part::of(table, row, container(row), &self.read)).collect()
    }
}
