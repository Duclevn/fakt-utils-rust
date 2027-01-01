//! Reading schema documents into components.

use std::collections::HashMap;
use std::rc::Rc;

use crate::XS;
use crate::datatypes::{Builtin, Facets, WhiteSpace};

#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("schema '{0}' is not well-formed: {1}")]
    Xml(String, roxmltree::Error),
    #[error("schema '{name}': {msg}")]
    Invalid { name: String, msg: String },
}

pub type QName = (Rc<str>, Rc<str>);

pub fn qn(ns: &str, local: &str) -> QName {
    (Rc::from(ns), Rc::from(local))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(pub usize);

#[derive(Debug, Clone, PartialEq)]
pub enum TypeRef {
    Named(QName),
    Id(TypeId),
}

#[derive(Debug)]
pub struct ElementDecl {
    pub name: QName,
    pub type_ref: Option<TypeRef>,
    pub nillable: bool,
    pub block: String,
    pub fixed: Option<String>,
    /// What an element without content stands for.
    pub default: Option<String>,
    pub is_abstract: bool,
}

#[derive(Debug, Clone)]
pub enum ElemRef {
    Global(QName),
    Local(Rc<ElementDecl>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum NsConstraint {
    Any,
    Other(Rc<str>),
    List(Vec<Rc<str>>),
}

impl NsConstraint {
    pub fn allows(&self, ns: &str) -> bool {
        match self {
            NsConstraint::Any => true,
            NsConstraint::Other(t) => !ns.is_empty() && ns != &**t,
            NsConstraint::List(l) => l.iter().any(|x| &**x == ns),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Process {
    Strict,
    Lax,
    Skip,
}

#[derive(Debug, Clone)]
pub enum Term {
    Element(ElemRef),
    Group(QName),
    Sequence(Vec<Particle>),
    Choice(Vec<Particle>),
    All(Vec<Particle>),
    Any(NsConstraint, Process),
}

#[derive(Debug, Clone)]
pub struct Particle {
    pub min: u32,
    /// `None` means unbounded.
    pub max: Option<u32>,
    pub term: Term,
}

#[derive(Debug, Clone)]
pub struct AttrUse {
    pub name: QName,
    pub type_ref: Option<TypeRef>,
    pub required: bool,
    pub prohibited: bool,
    pub fixed: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Content {
    Empty,
    Simple(Option<TypeRef>),
    Elements(Particle, bool),
}

#[derive(Debug, Clone)]
pub enum Variety {
    Atomic(Builtin),
    List(Option<TypeRef>),
    Union(Vec<TypeRef>),
}

#[derive(Debug, Clone)]
pub struct SimpleType {
    pub name: Option<QName>,
    pub base: Option<TypeRef>,
    /// Set when the type is a built-in; derived types resolve it from their base.
    pub variety: Option<Variety>,
    pub facets: Facets,
}

#[derive(Debug, Clone)]
pub struct ComplexType {
    pub name: Option<QName>,
    /// Base for simple content and derivations; resolved when the set is built.
    pub base: Option<TypeRef>,
    pub derivation: Derivation,
    pub content: Content,
    pub attrs: Vec<AttrUse>,
    pub any_attr: Option<(NsConstraint, Process)>,
    #[allow(dead_code)]
    pub is_abstract: bool,
    pub mixed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derivation {
    None,
    Extension,
    Restriction,
}

#[derive(Debug, Clone)]
pub enum TypeDef {
    Simple(SimpleType),
    Complex(ComplexType),
}

/// A set of schema documents, read once and used for any number of validations.
#[derive(Debug, Default)]
pub struct SchemaSet {
    pub(crate) types: Vec<TypeDef>,
    pub(crate) type_names: HashMap<QName, TypeId>,
    pub(crate) elements: HashMap<QName, Rc<ElementDecl>>,
    pub(crate) attributes: HashMap<QName, AttrUse>,
    pub(crate) groups: HashMap<QName, Particle>,
    pub(crate) attr_groups: HashMap<QName, (Vec<AttrUse>, Option<(NsConstraint, Process)>)>,
    pub(crate) any_type: Option<TypeId>,
}

struct Ctx<'a> {
    name: &'a str,
    target: Rc<str>,
    qualified_elements: bool,
    qualified_attributes: bool,
}

fn xs<'a, 'i>(n: roxmltree::Node<'a, 'i>, local: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(XS) && n.tag_name().name() == local
}

fn xs_children<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(XS) && c.tag_name().name() != "annotation")
}

/// The name that errors give a type without one: the names around it, from the inside out (`genAnonTypeName` of Xerces).
fn anonymous_name(n: roxmltree::Node<'_, '_>) -> QName {
    let names = n.ancestors().skip(1).filter(|a| !xs(*a, "schema")).filter_map(|a| a.attribute("name"));
    qn("", &format!("#AnonType_{}", names.collect::<String>()))
}

impl SchemaSet {
    /// Builds a set from schema documents given as (name, text). Imports are matched by namespace
    /// among the documents given; includes by file name.
    pub fn from_sources(sources: &[(String, String)]) -> Result<Self, SchemaError> {
        let mut set = SchemaSet::default();
        set.add_builtins();
        let docs: Vec<(String, roxmltree::Document<'_>)> = sources
            .iter()
            .map(|(n, t)| {
                roxmltree::Document::parse_with_options(t, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
                    .map(|d| (n.clone(), d))
                    .map_err(|e| SchemaError::Xml(n.clone(), e))
            })
            .collect::<Result<_, _>>()?;
        let by_file: HashMap<String, usize> = docs.iter().enumerate().map(|(i, (n, _))| (file_name(n), i)).collect();
        let mut done = vec![false; docs.len()];
        for i in 0..docs.len() {
            set.read_doc(&docs, i, None, &by_file, &mut done)?;
        }
        set.check_facets()?;
        // Group declarations may follow their uses, even in another schema.
        for p in set.groups.values() {
            set.check_groups(p, &mut Vec::new())?;
        }
        for t in &set.types {
            if let TypeDef::Complex(ComplexType { content: Content::Elements(p, _), .. }) = t {
                set.check_groups(p, &mut Vec::new())?;
            }
        }
        Ok(set)
    }

    fn check_groups(&self, p: &Particle, stack: &mut Vec<QName>) -> Result<(), SchemaError> {
        match &p.term {
            Term::Group(q) => {
                let error = |msg| SchemaError::Invalid { name: q.0.to_string(), msg: format!("{msg} group {}", q.1) };
                if stack.contains(q) {
                    return Err(error("circular"));
                }
                stack.push(q.clone());
                self.check_groups(self.groups.get(q).ok_or_else(|| error("unknown"))?, stack)?;
                stack.pop();
            }
            Term::Choice(v) | Term::Sequence(v) | Term::All(v) => {
                for p in v {
                    self.check_groups(p, stack)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn read_doc(
        &mut self,
        docs: &[(String, roxmltree::Document<'_>)],
        i: usize,
        chameleon: Option<Rc<str>>,
        by_file: &HashMap<String, usize>,
        done: &mut Vec<bool>,
    ) -> Result<(), SchemaError> {
        if done[i] && chameleon.is_none() {
            return Ok(());
        }
        done[i] = true;
        let (name, doc) = &docs[i];
        let root = doc.root_element();
        let target: Rc<str> = match root.attribute("targetNamespace") {
            Some(t) => Rc::from(t),
            None => chameleon.clone().unwrap_or_else(|| Rc::from("")),
        };
        let ctx = Ctx {
            name,
            target: target.clone(),
            qualified_elements: root.attribute("elementFormDefault") == Some("qualified"),
            qualified_attributes: root.attribute("attributeFormDefault") == Some("qualified"),
        };
        for c in xs_children(root) {
            match c.tag_name().name() {
                "include" | "redefine" => {
                    let loc = c.attribute("schemaLocation").unwrap_or_default();
                    match by_file.get(&file_name(loc)) {
                        Some(j) => self.read_doc(docs, *j, Some(target.clone()), by_file, done)?,
                        None => return Err(SchemaError::Invalid { name: name.clone(), msg: format!("included schema '{loc}' was not supplied") }),
                    }
                }
                "import" | "notation" => {}
                "element" => {
                    let d = Rc::new(self.element_decl(c, &ctx, true)?);
                    self.elements.insert(d.name.clone(), d);
                }
                "attribute" => {
                    let a = self.attr_use(c, &ctx, true)?;
                    self.attributes.insert(a.name.clone(), a);
                }
                "complexType" => {
                    let qn = qn(&target, c.attribute("name").unwrap_or_default());
                    let t = self.complex_type(c, &ctx, Some(qn.clone()))?;
                    let id = self.push(TypeDef::Complex(t));
                    self.type_names.insert(qn, id);
                }
                "simpleType" => {
                    let qn = qn(&target, c.attribute("name").unwrap_or_default());
                    let t = self.simple_type(c, &ctx, Some(qn.clone()))?;
                    let id = self.push(TypeDef::Simple(t));
                    self.type_names.insert(qn, id);
                }
                "group" => {
                    let qn = qn(&target, c.attribute("name").unwrap_or_default());
                    let inner = xs_children(c).next().ok_or_else(|| self.err(&ctx, "empty group"))?;
                    let p = self.particle(inner, &ctx)?;
                    self.groups.insert(qn, p);
                }
                "attributeGroup" => {
                    let qn = qn(&target, c.attribute("name").unwrap_or_default());
                    let (attrs, any) = self.attributes_of(c, &ctx)?;
                    self.attr_groups.insert(qn, (attrs, any));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Refuses the facets that are not compared here as Java does, which no schema of an invoice has: a new one
    /// that needs them says so when it is loaded, and not by a wrong verdict.
    fn check_facets(&self) -> Result<(), SchemaError> {
        use Builtin::*;
        for t in &self.types {
            let TypeDef::Simple(st) = t else { continue };
            let f = &st.facets;
            let has_bounds = f.min_inclusive.is_some() || f.max_inclusive.is_some() || f.min_exclusive.is_some() || f.max_exclusive.is_some();
            let mut base = st;
            let builtin = loop {
                match (&base.variety, base.base.as_ref().and_then(|b| self.lookup(b))) {
                    (Some(Variety::Atomic(b)), _) => break Some(*b),
                    (None, Some((_, TypeDef::Simple(parent)))) => base = parent,
                    _ => break None,
                }
            };
            let is_by_value = matches!(
                builtin,
                Some(Base64Binary | HexBinary | Boolean | Date | Time | DateTime | Duration | GYear | GYearMonth | GMonth | GMonthDay | GDay)
            );
            if has_bounds && !builtin.is_some_and(|b| b.is_numeric() || b.is_instant()) || f.enumeration.is_some() && is_by_value {
                let name = st.name.as_ref().map_or("?", |n| &*n.1).to_string();
                return Err(SchemaError::Invalid { name, msg: "a facet that is not supported for this type".into() });
            }
        }
        Ok(())
    }

    fn err(&self, ctx: &Ctx<'_>, msg: &str) -> SchemaError {
        SchemaError::Invalid { name: ctx.name.to_string(), msg: msg.to_string() }
    }

    fn push(&mut self, t: TypeDef) -> TypeId {
        self.types.push(t);
        TypeId(self.types.len() - 1)
    }

    fn add_builtins(&mut self) {
        for b in Builtin::ALL {
            let st = SimpleType { name: Some(qn(XS, b.name())), base: None, variety: Some(Variety::Atomic(*b)), facets: Facets::default() };
            let id = self.push(TypeDef::Simple(st));
            self.type_names.insert(qn(XS, b.name()), id);
        }
        let any = ComplexType {
            name: Some(qn(XS, "anyType")),
            base: None,
            derivation: Derivation::None,
            content: Content::Elements(Particle { min: 0, max: None, term: Term::Any(NsConstraint::Any, Process::Lax) }, true),
            attrs: vec![],
            any_attr: Some((NsConstraint::Any, Process::Lax)),
            is_abstract: false,
            mixed: true,
        };
        let id = self.push(TypeDef::Complex(any));
        self.type_names.insert(qn(XS, "anyType"), id);
        self.any_type = Some(id);
    }

    fn resolve_qname(&self, node: roxmltree::Node<'_, '_>, value: &str, ctx: &Ctx<'_>) -> Result<QName, SchemaError> {
        let (prefix, local) = value.split_once(':').unwrap_or(("", value));
        let ns = node.lookup_namespace_uri(if prefix.is_empty() { None } else { Some(prefix) });
        match ns {
            Some(n) => Ok(qn(n, local)),
            None if prefix.is_empty() => Ok(qn("", local)),
            None => Err(self.err(ctx, &format!("undeclared prefix in '{value}'"))),
        }
    }

    fn type_attr(&self, n: roxmltree::Node<'_, '_>, attr: &str, ctx: &Ctx<'_>) -> Result<Option<TypeRef>, SchemaError> {
        match n.attribute(attr) {
            Some(v) => Ok(Some(TypeRef::Named(self.resolve_qname(n, v, ctx)?))),
            None => Ok(None),
        }
    }

    fn element_decl(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>, global: bool) -> Result<ElementDecl, SchemaError> {
        let local = n.attribute("name").unwrap_or_default();
        let qualified = global || n.attribute("form").map(|f| f == "qualified").unwrap_or(ctx.qualified_elements);
        let name = qn(if qualified { &ctx.target } else { "" }, local);
        let mut type_ref = self.type_attr(n, "type", ctx)?;
        for c in xs_children(n) {
            match c.tag_name().name() {
                "complexType" => {
                    let t = self.complex_type(c, ctx, None)?;
                    type_ref = Some(TypeRef::Id(self.push(TypeDef::Complex(t))));
                }
                "simpleType" => {
                    let t = self.simple_type(c, ctx, None)?;
                    type_ref = Some(TypeRef::Id(self.push(TypeDef::Simple(t))));
                }
                _ => {}
            }
        }
        if type_ref.is_none() {
            if let Some(sg) = n.attribute("substitutionGroup") {
                // The type defaults to the head's; resolved later through the head.
                let head = self.resolve_qname(n, sg, ctx)?;
                if let Some(h) = self.elements.get(&head) {
                    type_ref = h.type_ref.clone();
                }
            }
        }
        Ok(ElementDecl {
            name,
            type_ref,
            block: n.attribute("block").or_else(|| n.document().root_element().attribute("blockDefault")).unwrap_or_default().into(),
            nillable: matches!(n.attribute("nillable"), Some("true" | "1")),
            fixed: n.attribute("fixed").map(str::to_string),
            default: n.attribute("default").map(str::to_string),
            is_abstract: matches!(n.attribute("abstract"), Some("true" | "1")),
        })
    }

    fn particle(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>) -> Result<Particle, SchemaError> {
        let occurs = |key| n.attribute(key).unwrap_or("1").trim_ascii().parse::<u32>().map_err(|_| self.err(ctx, &format!("invalid {key}")));
        let min = occurs("minOccurs")?;
        let max = if n.attribute("maxOccurs") == Some("unbounded") { None } else { Some(occurs("maxOccurs")?) };
        let term = match n.tag_name().name() {
            "element" => {
                if let Some(r) = n.attribute("ref") {
                    Term::Element(ElemRef::Global(self.resolve_qname(n, r, ctx)?))
                } else {
                    Term::Element(ElemRef::Local(Rc::new(self.element_decl(n, ctx, false)?)))
                }
            }
            "sequence" | "choice" | "all" => {
                let mut parts = Vec::new();
                for c in xs_children(n) {
                    parts.push(self.particle(c, ctx)?);
                }
                match n.tag_name().name() {
                    "sequence" => Term::Sequence(parts),
                    "choice" => Term::Choice(parts),
                    _ => Term::All(parts),
                }
            }
            "any" => {
                let ns = match n.attribute("namespace").unwrap_or("##any") {
                    "##any" => NsConstraint::Any,
                    "##other" => NsConstraint::Other(ctx.target.clone()),
                    list => NsConstraint::List(
                        list.split_ascii_whitespace()
                            .map(|t| match t {
                                "##targetNamespace" => ctx.target.clone(),
                                "##local" => Rc::from(""),
                                o => Rc::from(o),
                            })
                            .collect(),
                    ),
                };
                let process = match n.attribute("processContents").unwrap_or("strict") {
                    "lax" => Process::Lax,
                    "skip" => Process::Skip,
                    _ => Process::Strict,
                };
                Term::Any(ns, process)
            }
            "group" => {
                let r = n.attribute("ref").ok_or_else(|| self.err(ctx, "group without ref"))?;
                let q = self.resolve_qname(n, r, ctx)?;
                Term::Group(q)
            }
            other => return Err(self.err(ctx, &format!("unsupported particle xs:{other}"))),
        };
        Ok(Particle { min, max, term })
    }

    fn attr_use(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>, global: bool) -> Result<AttrUse, SchemaError> {
        if let Some(r) = n.attribute("ref") {
            let q = self.resolve_qname(n, r, ctx)?;
            let mut a = self.attributes.get(&q).cloned().unwrap_or(AttrUse { name: q, type_ref: None, required: false, prohibited: false, fixed: None });
            a.required = n.attribute("use") == Some("required");
            a.prohibited = n.attribute("use") == Some("prohibited");
            if let Some(f) = n.attribute("fixed") {
                a.fixed = Some(f.to_string());
            }
            return Ok(a);
        }
        let local = n.attribute("name").unwrap_or_default();
        let qualified = global || n.attribute("form").map(|f| f == "qualified").unwrap_or(ctx.qualified_attributes);
        let name = qn(if qualified { &ctx.target } else { "" }, local);
        let mut type_ref = self.type_attr(n, "type", ctx)?;
        if let Some(st) = xs_children(n).find(|c| xs(*c, "simpleType")) {
            let t = self.simple_type(st, ctx, None)?;
            type_ref = Some(TypeRef::Id(self.push(TypeDef::Simple(t))));
        }
        Ok(AttrUse {
            name,
            type_ref,
            required: n.attribute("use") == Some("required"),
            prohibited: n.attribute("use") == Some("prohibited"),
            fixed: n.attribute("fixed").map(str::to_string),
        })
    }

    fn attributes_of(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>) -> Result<(Vec<AttrUse>, Option<(NsConstraint, Process)>), SchemaError> {
        let mut attrs = Vec::new();
        let mut any = None;
        for c in xs_children(n) {
            match c.tag_name().name() {
                "attribute" => attrs.push(self.attr_use(c, ctx, false)?),
                "attributeGroup" => {
                    let r = c.attribute("ref").unwrap_or_default();
                    let q = self.resolve_qname(c, r, ctx)?;
                    let (a, an) = self.attr_groups.get(&q).cloned().ok_or_else(|| self.err(ctx, &format!("unknown attribute group {r}")))?;
                    attrs.extend(a);
                    if an.is_some() {
                        any = an;
                    }
                }
                "anyAttribute" => {
                    let ns = match c.attribute("namespace").unwrap_or("##any") {
                        "##any" => NsConstraint::Any,
                        "##other" => NsConstraint::Other(ctx.target.clone()),
                        l => NsConstraint::List(
                            l.split_ascii_whitespace()
                                .map(|t| {
                                    if t == "##targetNamespace" {
                                        ctx.target.clone()
                                    } else if t == "##local" {
                                        Rc::from("")
                                    } else {
                                        Rc::from(t)
                                    }
                                })
                                .collect(),
                        ),
                    };
                    let p = match c.attribute("processContents").unwrap_or("strict") {
                        "lax" => Process::Lax,
                        "skip" => Process::Skip,
                        _ => Process::Strict,
                    };
                    any = Some((ns, p));
                }
                _ => {}
            }
        }
        Ok((attrs, any))
    }

    fn complex_type(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>, name: Option<QName>) -> Result<ComplexType, SchemaError> {
        let name = name.or_else(|| Some(anonymous_name(n)));
        let mixed = n.attribute("mixed") == Some("true");
        let mut t = ComplexType {
            name,
            base: None,
            derivation: Derivation::None,
            content: Content::Empty,
            attrs: vec![],
            any_attr: None,
            is_abstract: matches!(n.attribute("abstract"), Some("true" | "1")),
            mixed,
        };
        for c in xs_children(n) {
            match c.tag_name().name() {
                "simpleContent" | "complexContent" => {
                    let simple = c.tag_name().name() == "simpleContent";
                    let d = xs_children(c).next().ok_or_else(|| self.err(ctx, "empty content model"))?;
                    t.derivation = if d.tag_name().name() == "extension" { Derivation::Extension } else { Derivation::Restriction };
                    t.base = self.type_attr(d, "base", ctx)?;
                    let (attrs, any) = self.attributes_of(d, ctx)?;
                    t.attrs = attrs;
                    t.any_attr = any;
                    if simple {
                        // Facets of a restriction of simple content become an anonymous simple type.
                        let has_facets = xs_children(d).any(|f| crate::datatypes::FACET_NAMES.contains(&f.tag_name().name()) || xs(f, "simpleType"));
                        if t.derivation == Derivation::Restriction && has_facets {
                            let st = self.simple_type_restriction(d, ctx, Some(anonymous_name(c)))?;
                            t.content = Content::Simple(Some(TypeRef::Id(self.push(TypeDef::Simple(st)))));
                        } else {
                            t.content = Content::Simple(None); // taken from the base when resolved
                        }
                    } else {
                        let mixed = mixed || c.attribute("mixed") == Some("true");
                        let p = match xs_children(d).find(|x| matches!(x.tag_name().name(), "sequence" | "choice" | "all" | "group")) {
                            Some(x) => Some(self.particle(x, ctx)?),
                            None => None,
                        };
                        t.content = match p {
                            Some(p) => Content::Elements(p, mixed),
                            None => Content::Empty,
                        };
                        t.mixed = mixed;
                    }
                }
                "sequence" | "choice" | "all" | "group" => {
                    t.content = Content::Elements(self.particle(c, ctx)?, mixed);
                }
                _ => {}
            }
        }
        if t.derivation == Derivation::None {
            let (attrs, any) = self.attributes_of(n, ctx)?;
            t.attrs = attrs;
            t.any_attr = any;
        }
        Ok(t)
    }

    fn simple_type(&mut self, n: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>, name: Option<QName>) -> Result<SimpleType, SchemaError> {
        let name = name.or_else(|| Some(anonymous_name(n)));
        let d = xs_children(n).next().ok_or_else(|| self.err(ctx, "empty simple type"))?;
        match d.tag_name().name() {
            "restriction" => self.simple_type_restriction(d, ctx, name),
            "list" => {
                let mut item = self.type_attr(d, "itemType", ctx)?;
                if let Some(st) = xs_children(d).find(|c| xs(*c, "simpleType")) {
                    let t = self.simple_type(st, ctx, None)?;
                    item = Some(TypeRef::Id(self.push(TypeDef::Simple(t))));
                }
                Ok(SimpleType {
                    name,
                    base: None,
                    variety: Some(Variety::List(item)),
                    facets: Facets { white_space: Some(WhiteSpace::Collapse), ..Default::default() },
                })
            }
            "union" => {
                let mut members = Vec::new();
                if let Some(m) = d.attribute("memberTypes") {
                    for t in m.split_ascii_whitespace() {
                        members.push(TypeRef::Named(self.resolve_qname(d, t, ctx)?));
                    }
                }
                for st in xs_children(d).filter(|c| xs(*c, "simpleType")) {
                    let t = self.simple_type(st, ctx, None)?;
                    members.push(TypeRef::Id(self.push(TypeDef::Simple(t))));
                }
                Ok(SimpleType { name, base: None, variety: Some(Variety::Union(members)), facets: Facets::default() })
            }
            other => Err(self.err(ctx, &format!("unsupported simple type derivation xs:{other}"))),
        }
    }

    fn simple_type_restriction(&mut self, d: roxmltree::Node<'_, '_>, ctx: &Ctx<'_>, name: Option<QName>) -> Result<SimpleType, SchemaError> {
        let mut base = self.type_attr(d, "base", ctx)?;
        if let Some(st) = xs_children(d).find(|c| xs(*c, "simpleType")) {
            let t = self.simple_type(st, ctx, None)?;
            base = Some(TypeRef::Id(self.push(TypeDef::Simple(t))));
        }
        let mut facets = Facets::default();
        for f in xs_children(d) {
            let v = f.attribute("value").unwrap_or_default();
            facets.add(f.tag_name().name(), v).map_err(|m| self.err(ctx, &m))?;
        }
        Ok(SimpleType { name, base, variety: None, facets })
    }

    pub(crate) fn derived(&self, mut id: TypeId, declared: TypeId, block: &str) -> bool {
        for _ in 0..self.types.len() {
            if id == declared {
                return true;
            }
            let (base, method) = match &self.types[id.0] {
                TypeDef::Complex(t) => (t.base.as_ref(), t.derivation),
                TypeDef::Simple(t) => (t.base.as_ref(), Derivation::Restriction),
            };
            if block
                .split_ascii_whitespace()
                .any(|b| b == "#all" || (b == "extension" && method == Derivation::Extension) || (b == "restriction" && method != Derivation::Extension))
            {
                return false;
            }
            if let Some(r) = base {
                let Some((parent, _)) = self.lookup(r) else { return false };
                id = parent;
            } else {
                use Builtin::*;
                let parent = match &self.types[id.0] {
                    TypeDef::Complex(_) | TypeDef::Simple(SimpleType { variety: Some(Variety::Atomic(AnySimpleType)), .. }) => {
                        return Some(declared) == self.any_type;
                    }
                    TypeDef::Simple(SimpleType { variety: Some(Variety::Atomic(b)), .. }) => match b {
                        NormalizedString => String,
                        Token => NormalizedString,
                        Language | Name | NmToken => Token,
                        NCName => Name,
                        Id | IdRef | Entity => NCName,
                        Integer => Decimal,
                        Long | NonNegativeInteger | NonPositiveInteger => Integer,
                        Int => Long,
                        Short => Int,
                        Byte => Short,
                        NegativeInteger => NonPositiveInteger,
                        PositiveInteger | UnsignedLong => NonNegativeInteger,
                        UnsignedInt => UnsignedLong,
                        UnsignedShort => UnsignedInt,
                        UnsignedByte => UnsignedShort,
                        _ => AnySimpleType,
                    },
                    _ => AnySimpleType,
                };
                id = self.type_names[&qn(XS, parent.name())];
            }
        }
        false
    }

    pub(crate) fn lookup(&self, r: &TypeRef) -> Option<(TypeId, &TypeDef)> {
        let id = match r {
            TypeRef::Id(i) => *i,
            TypeRef::Named(q) => *self.type_names.get(q)?,
        };
        Some((id, &self.types[id.0]))
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}
