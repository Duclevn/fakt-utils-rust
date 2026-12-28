//! The types XMP properties have: `SchemasDefinition` and `ValidatorsContainer` of veraPDF, with the predefined ones
//! of PDF/A-2 and PDF/A-3 (`data/xmp.tsv`).

use crate::xmp::{NS_PDFA_EXTENSION, Node};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

pub const NS_SCHEMA: &str = "http://www.aiim.org/pdfa/ns/schema#";
pub const NS_PROPERTY: &str = "http://www.aiim.org/pdfa/ns/property#";
pub const NS_TYPE: &str = "http://www.aiim.org/pdfa/ns/type#";
pub const NS_FIELD: &str = "http://www.aiim.org/pdfa/ns/field#";

type Fields = HashMap<String, String>;

/// A type without parts.
enum Simple {
    /// Text, and all that is text for veraPDF.
    Any,
    Matches(Regex),
    Date,
    LangAlt,
    XPath,
}

#[derive(Default)]
struct Predefined {
    namespaces: Vec<(&'static str, &'static str)>,
    properties: HashMap<(&'static str, &'static str), &'static str>,
    simple: HashMap<&'static str, Simple>,
    structures: HashMap<&'static str, (&'static str, Fields)>,
}

fn predefined() -> &'static Predefined {
    static ALL: OnceLock<Predefined> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Predefined::default();
        for line in include_str!("../data/xmp.tsv").lines() {
            let f: Vec<&'static str> = line.split('\t').collect();
            match f[0] {
                "N" => all.namespaces.push((f[1], f[2])),
                "P" => _ = all.properties.insert((f[1], f[2]), f[3]),
                "S" => {
                    let fields = f[3..].iter().filter_map(|x| x.split_once('=')).map(|(name, kind)| (name.to_string(), kind.to_string()));
                    all.structures.insert(f[1], (f[2], fields.collect()));
                }
                "M" if f[2] == "(?s)(^.*$)" => _ = all.simple.insert(f[1], Simple::Any),
                "M" => {
                    // Java's classes of characters are those of ASCII.
                    let pattern = f[2].replace("\\\\", "\\").replace("\\d", "0-9").replace("\\w", "A-Za-z0-9_");
                    let pattern = Regex::new(&format!(r"\A(?:{})\z", bracketed(&pattern))).expect("a pattern of the table");
                    all.simple.insert(f[1], Simple::Matches(pattern));
                }
                _ => {
                    let kind = match f[2] {
                        "DateTypeValidator" => Simple::Date,
                        "LangAltValidator" => Simple::LangAlt,
                        "XPathTypeValidator" => Simple::XPath,
                        _ => Simple::Any,
                    };
                    all.simple.insert(f[1], kind);
                }
            }
        }
        all
    })
}

/// Puts "0-9" that is in no class of characters into one.
fn bracketed(pattern: &str) -> String {
    let (mut out, mut is_in_class) = (String::new(), false);
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if !is_in_class && rest.starts_with("0-9") {
            out.push_str("[0-9]");
            rest = &rest[3..];
            continue;
        }
        is_in_class = c == '[' || is_in_class && c != ']';
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The namespaces with a prefix of their own.
pub fn namespaces() -> &'static [(&'static str, &'static str)] {
    &predefined().namespaces
}

/// `getSimplifiedType`.
fn simplified(kind: &str) -> String {
    static CHOICE: OnceLock<Regex> = OnceLock::new();
    let choice = CHOICE.get_or_init(|| Regex::new("(open |closed )?(choice |choice$)(of )?").expect("a constant"));
    let kind = kind.to_lowercase();
    let kind = choice.replace_all(&kind, "");
    let kind = kind.trim_matches(|c: char| c <= ' ');
    if kind.is_empty() {
        "text".into()
    } else if !kind.ends_with("lang alt") && ["bag", "alt", "seq"].iter().any(|a| kind.ends_with(a)) {
        format!("{kind} text")
    } else {
        kind.into()
    }
}

/// The kind of an array and the type of what is in it.
fn array(kind: &str) -> Option<(&str, &str)> {
    kind.split_once(' ').filter(|(array, _)| matches!(*array, "bag" | "alt" | "seq"))
}

#[derive(Clone)]
enum Own {
    /// `SimpleTypeEnum.TEXT`.
    Text,
    /// The parts are looked up in the container the type was first put in.
    Structure { ns: String, fields: std::rc::Rc<Fields>, container: usize },
}

/// `ValidatorsContainer`: the types of one schema.
struct Container {
    own: HashMap<String, Own>,
    /// The container that knows the types of the items of arrays.
    items: usize,
    /// The container whose copy of the predefined structures this one has.
    predefined: usize,
}

struct Definition {
    container: usize,
    properties: HashMap<String, String>,
}

type Definitions = HashMap<String, Definition>;

/// What the extension schemas of a package and of the main one define.
#[derive(Default)]
pub struct Schemas {
    containers: Vec<Container>,
    main: Definitions,
    current: Definitions,
}

impl Schemas {
    /// `main` is the extension schemas of the main package, for a package that is not that.
    pub fn new(own: Option<&Node>, main: Option<&Node>) -> Schemas {
        let mut all = Schemas::default();
        all.main = all.definitions(main, &Definitions::new());
        let inherited = std::mem::take(&mut all.main);
        all.current = all.definitions(own, &inherited);
        all.main = inherited;
        all
    }

    /// `createExtendedSchemasDefinition`.
    fn definitions(&mut self, schemas: Option<&Node>, inherited: &Definitions) -> Definitions {
        let mut out = Definitions::new();
        let Some(schemas) = schemas.filter(|s| s.is(NS_PDFA_EXTENSION, "schemas") && s.options.array) else { return out };
        for schema in &schemas.children {
            let last = |name: &str| schema.children.iter().rfind(|c| c.is(NS_SCHEMA, name));
            let last_array = |name: &str| schema.children.iter().rfind(|c| c.is(NS_SCHEMA, name) && c.options.array);
            let (Some(ns), Some(properties)) = (last("namespaceURI"), last_array("property")) else { continue };
            let id = self.containers.len();
            let container = match inherited.get(&ns.value).map(|d| &self.containers[d.container]) {
                Some(old) => Container { own: old.own.clone(), ..*old },
                None => Container { own: HashMap::new(), items: id, predefined: id },
            };
            self.containers.push(container);
            for kind in last_array("valueType").iter().flat_map(|v| &v.children) {
                self.register_type(id, kind);
            }
            let mut definition = Definition { container: id, properties: HashMap::new() };
            for property in &properties.children {
                let last = |name: &str| property.children.iter().rfind(|c| c.is(NS_PROPERTY, name));
                if let (Some(name), Some(kind)) = (last("name"), last("valueType"))
                    && self.knows(Some(id), &kind.value)
                {
                    definition.properties.entry(name.value.clone()).or_insert_with(|| kind.value.clone());
                }
            }
            out.insert(ns.value.clone(), definition);
        }
        out
    }

    fn register_type(&mut self, container: usize, kind: &Node) {
        let last = |name: &str| kind.children.iter().rfind(|c| c.is(NS_TYPE, name));
        let Some(name) = last("type") else { return };
        let mut fields = Fields::new();
        for field in kind.children.iter().rfind(|c| c.is(NS_TYPE, "field") && c.options.array).iter().flat_map(|f| &f.children) {
            let last = |name: &str| field.children.iter().rfind(|c| c.is(NS_FIELD, name));
            if let (Some(name), Some(kind)) = (last("name"), last("valueType")) {
                fields.insert(name.value.clone(), kind.value.clone());
            }
        }
        let own = match last("namespaceURI") {
            _ if fields.is_empty() => Own::Text,
            Some(ns) => Own::Structure { ns: ns.value.clone(), fields: fields.into(), container },
            None => return,
        };
        self.containers[container].own.insert(simplified(&name.value), own);
    }

    /// The container for the types a schema of this package names; none where it defines nothing.
    pub fn container(&self, ns: &str) -> Option<usize> {
        self.current.get(ns).map(|d| d.container)
    }

    /// `isKnownType`. Without a container only the simple types are known.
    pub fn knows(&self, container: Option<usize>, kind: &str) -> bool {
        const BASIC: [&str; 14] = [
            "date",
            "lang alt",
            "uri",
            "url",
            "xpath",
            "boolean",
            "integer",
            "real",
            "mimetype",
            "propername",
            "text",
            "agentname",
            "rational",
            "renditionclass",
        ];
        let kind = simplified(kind);
        let mut kind = kind.as_str();
        while let Some((_, item)) = array(kind) {
            kind = item;
        }
        match container {
            None => BASIC.contains(&kind),
            Some(id) => self.containers[id].own.contains_key(kind) || predefined().simple.contains_key(kind) || predefined().structures.contains_key(kind),
        }
    }

    fn defined<'a>(definitions: &'a Definitions, property: &Node) -> Option<(usize, &'a str)> {
        let definition = definitions.get(property.ns.as_deref()?)?;
        Some((definition.container, definition.properties.get(&property.name)?))
    }

    pub fn is_predefined(property: &Node) -> bool {
        predefined_type(property).is_some()
    }

    pub fn is_current(&self, property: &Node) -> bool {
        Self::defined(&self.current, property).is_some()
    }

    pub fn is_main(&self, property: &Node) -> bool {
        Self::defined(&self.main, property).is_some()
    }

    /// `getisValueTypeCorrect`: nothing for a property without a definition.
    pub fn is_type_correct(&self, property: &Node) -> Option<bool> {
        if let Some((container, kind)) = Self::defined(&self.current, property).or_else(|| Self::defined(&self.main, property)) {
            return Some(self.fits(Some(container), property, kind));
        }
        predefined_type(property).map(|kind| self.fits(None, property, kind))
    }

    /// `ValidatorsContainer.validate`. No container is the one of the predefined properties.
    fn fits(&self, container: Option<usize>, node: &Node, kind: &str) -> bool {
        let kind = simplified(kind);
        if kind == "any" {
            return true;
        }
        let own = container.map(|id| &self.containers[id]);
        if let Some((array, item)) = array(&kind) {
            let o = node.options;
            let is_array = match array {
                "bag" => o.is_bag(),
                "seq" => o.ordered && !o.alternate,
                _ => o.alternate,
            };
            return is_array && node.children.iter().all(|c| self.fits(own.map(|c| c.items), c, item));
        }
        let structure = |ns: &str, fields: &Fields, container: Option<usize>| {
            let fits = |c: &Node| c.ns.as_deref() == Some(ns) && fields.get(&c.name).is_some_and(|kind| self.fits(container, c, kind));
            node.options.structure && node.children.iter().all(fits)
        };
        match own.and_then(|c| c.own.get(&kind)) {
            Some(Own::Text) => return node.options.is_simple(),
            Some(Own::Structure { ns, fields, container }) => return structure(ns, fields, Some(*container)),
            None => {}
        }
        if let Some((ns, fields)) = predefined().structures.get(kind.as_str()) {
            return structure(ns, fields, own.map(|c| c.predefined));
        }
        match predefined().simple.get(kind.as_str()) {
            None => false,
            Some(Simple::LangAlt) => node.options.alt_text || node.children.is_empty() && node.options.alternate,
            Some(_) if !node.options.is_simple() => false,
            Some(Simple::Any) => true,
            Some(Simple::Matches(pattern)) => pattern.is_match(&node.value),
            Some(Simple::Date) => is_date(&node.value),
            Some(Simple::XPath) => crate::xpath1::is_valid(&node.value),
        }
    }
}

fn predefined_type(property: &Node) -> Option<&'static str> {
    predefined().properties.get(&(property.ns.as_deref()?, property.name.as_str())).copied()
}

/// `ISO8601Converter.parse`, which takes any number for a year, a month and the others.
fn is_date(text: &str) -> bool {
    fn number(rest: &mut &str) -> bool {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        *rest = &rest[digits..];
        digits > 0
    }
    /// Goes past `c`, or says that something else is there.
    fn next(rest: &mut &str, c: char) -> bool {
        match rest.strip_prefix(c) {
            Some(after) => {
                *rest = after;
                true
            }
            None => false,
        }
    }
    if text.is_empty() {
        return true;
    }
    let mut rest = text.strip_prefix('-').unwrap_or(text);
    for after in ['-', '-', 'T'] {
        if !number(&mut rest) {
            return false;
        }
        if rest.is_empty() {
            return true;
        }
        if !next(&mut rest, after) {
            return false;
        }
    }
    if !number(&mut rest) {
        return false;
    }
    if next(&mut rest, ':') {
        if !number(&mut rest) {
            return false;
        }
        if next(&mut rest, ':') && (!number(&mut rest) || next(&mut rest, '.') && !number(&mut rest)) {
            return false;
        }
    }
    if rest.is_empty() || rest == "Z" {
        return true;
    }
    (next(&mut rest, '+') || next(&mut rest, '-')) && number(&mut rest) && (rest.is_empty() || next(&mut rest, ':') && number(&mut rest) && rest.is_empty())
}
