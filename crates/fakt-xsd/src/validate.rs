//! Validating a document against a [`SchemaSet`], with Xerces' wording.

use std::collections::HashSet;
use std::rc::Rc;

use roxmltree::Node;

use crate::XSI;
use crate::datatypes::{self, Builtin, WhiteSpace};
use crate::model::*;

/// One validation error, at the line and column where the element or attribute starts.
#[derive(Debug, Clone, PartialEq)]
pub struct XsdError {
    pub line: u32,
    pub column: u32,
    pub message: String,
    /// The element the error is about, as Xerces' current element node names it.
    pub node: roxmltree::NodeId,
}

#[derive(Clone)]
enum Matched {
    Decl(Rc<ElementDecl>),
    Wild(Process),
}

struct Failure {
    pos: usize,
    expected: Vec<String>,
    /// The children matched on the way to the furthest failure.
    matched: Vec<(usize, Matched)>,
}

struct Validator<'s, 'd> {
    set: &'s SchemaSet,
    doc: &'d roxmltree::Document<'d>,
    errors: Vec<XsdError>,
    /// The place an error was last reported at, as an offset, a line and a column. The next is mostly
    /// further on, so the text is gone through once and not once for each error.
    last: (usize, u32, u32),
    stop: &'s dyn Fn() -> bool,
    stopped: bool,
    ids: HashSet<String>,
    /// What refers to an ID, which can follow.
    id_refs: Vec<String>,
    /// The text of the element that began last, if it holds a value. Xerces takes it for the value of every element
    /// around that one.
    last_text: String,
}

impl SchemaSet {
    /// Validates `doc` and returns every error found, in document order.
    pub fn validate(&self, doc: &roxmltree::Document<'_>) -> Vec<XsdError> {
        self.validate_until(doc, &|| false).unwrap_or_default()
    }

    /// [`SchemaSet::validate`] that gives up, without a result, soon after `stop` says so.
    pub fn validate_until(&self, doc: &roxmltree::Document<'_>, stop: &dyn Fn() -> bool) -> Option<Vec<XsdError>> {
        let mut v = Validator {
            set: self,
            doc,
            errors: Vec::new(),
            last: (0, 1, 1),
            stop,
            stopped: false,
            ids: HashSet::new(),
            id_refs: Vec::new(),
            last_text: String::new(),
        };
        let root = doc.root_element();
        let decl = v.global(root);
        if decl.is_none() && root.attribute((XSI, "type")).is_none() {
            v.error(root, format!("cvc-elt.1.a: Cannot find the declaration of element '{}'.", display(root)));
        }
        v.element(root, decl.as_deref());
        for id in std::mem::take(&mut v.id_refs) {
            if !v.ids.contains(&id) {
                v.error(root, format!("cvc-id.1: There is no ID/IDREF binding for IDREF '{id}'."));
            }
        }
        (!v.stopped).then_some(v.errors)
    }
}

fn display(n: Node<'_, '_>) -> String {
    let local = n.tag_name().name();
    match n.tag_name().namespace() {
        Some(ns) => match n.lookup_prefix(ns) {
            Some(p) if !p.is_empty() => format!("{p}:{local}"),
            _ => local.to_string(),
        },
        None => local.to_string(),
    }
}

/// The element's name as written in the document (`prefix:local`).
fn raw_name(doc: &roxmltree::Document<'_>, n: Node<'_, '_>) -> String {
    let text = &doc.input_text()[n.range().start..];
    let text = text.strip_prefix('<').unwrap_or(text);
    let end = text.find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/').unwrap_or(text.len());
    text[..end].to_string()
}

fn xerces_qname(ns: &str, local: &str) -> String {
    if ns.is_empty() { local.to_string() } else { format!("\"{ns}\":{local}") }
}

/// In the order of their names as written, in which Xerces finds them in a DOM.
fn attributes<'a, 'd: 'a>(n: Node<'a, 'd>) -> Vec<roxmltree::Attribute<'a, 'd>> {
    let mut all: Vec<_> = n.attributes().collect();
    all.sort_by_key(|a| &n.document().input_text()[a.range_qname()]);
    all
}

/// The name as it is written, prefix and all.
fn attr_display(a: &roxmltree::Attribute<'_, '_>, owner: Node<'_, '_>) -> String {
    owner.document().input_text()[a.range_qname()].to_string()
}

impl<'s, 'd> Validator<'s, 'd> {
    fn error(&mut self, n: Node<'_, '_>, message: String) {
        let at = n.range().start;
        if at < self.last.0 {
            self.last = (0, 1, 1);
        }
        let (mut line, mut column) = (self.last.1, self.last.2);
        for c in self.doc.input_text()[self.last.0..at].chars() {
            (line, column) = if c == '\n' { (line + 1, 1) } else { (line, column + 1) };
        }
        self.last = (at, line, column);
        self.errors.push(XsdError { line, column, message, node: n.id() });
    }

    fn type_name(&self, r: &TypeRef) -> String {
        match self.set.lookup(r) {
            Some((_, TypeDef::Simple(SimpleType { name: Some(q), .. }))) | Some((_, TypeDef::Complex(ComplexType { name: Some(q), .. }))) => q.1.to_string(),
            Some((id, _)) => format!("#AnonType_{}", id.0),
            None => "?".into(),
        }
    }

    /// The global declaration of the element's name.
    fn global(&self, n: Node<'_, '_>) -> Option<Rc<ElementDecl>> {
        self.set.elements.get(&name_of(n)).cloned()
    }

    /// Validates an element, by any type when it has no declaration (`handleStartElement` and `processElementContent`).
    fn element(&mut self, n: Node<'d, 'd>, decl: Option<&ElementDecl>) {
        self.stopped = self.stopped || (self.stop)();
        if self.stopped {
            return;
        }
        let any_type = self.set.any_type.expect("a built-in type");
        let mut id = any_type;
        if let Some(declared) = decl.and_then(|d| d.type_ref.as_ref()) {
            match self.set.lookup(declared) {
                Some((declared, _)) => id = declared,
                None => {
                    self.error(n, format!("src-resolve: Cannot resolve the type of element '{}'.", display(n)));
                    return;
                }
            }
        }
        if let Some(raw) = n.attribute((XSI, "type")) {
            let t = raw.trim_ascii();
            let (prefix, local) = t.split_once(':').map_or((None, t), |(p, l)| (Some(p), l));
            let ns = n.lookup_namespace_uri(prefix);
            let found = self.set.type_names.get(&qn(ns.unwrap_or(""), local)).copied();
            match found.filter(|_| Builtin::QName.lexical_ok(t) && (prefix.is_none() || ns.is_some())) {
                None => self.error(n, format!("cvc-elt.4.2: Cannot resolve '{t}' to a type definition for element '{}'.", display(n))),
                Some(actual) => {
                    if let Some(decl) = decl
                        && !self.set.derived(actual, id, &decl.block)
                    {
                        self.error(n, format!("cvc-elt.4.3: Type '{t}' is not validly derived from the type definition of element '{}'.", display(n)));
                    }
                    id = actual;
                }
            }
        }
        if decl.is_some_and(|d| d.is_abstract) {
            self.error(n, format!("cvc-elt.2: The value of {{abstract}} in the element declaration for '{}' must be false.", display(n)));
        }
        let type_ref = TypeRef::Id(id);
        let def = &self.set.types[id.0];
        if matches!(def, TypeDef::Complex(t) if t.is_abstract) {
            self.error(n, format!("cvc-type.2: The type definition cannot be abstract for element '{}'.", display(n)));
        }
        let mut nil = false;
        if let (Some(decl), Some(value)) = (decl, n.attribute((XSI, "nil"))) {
            if !decl.nillable {
                self.error(n, format!("cvc-elt.3.1: Attribute 'http://www.w3.org/2001/XMLSchema-instance,nil' must not appear on element '{}', because the {{nillable}} property of '{}' is false.", display(n), display(n)));
            } else {
                nil = matches!(value.trim_ascii(), "true" | "1");
                if nil && decl.fixed.is_some() {
                    self.error(n, format!("cvc-elt.3.2.2: Element '{}' has a fixed value.", display(n)));
                }
            }
        }
        for a in attributes(n).iter().filter(|a| a.namespace() == Some(XSI)) {
            let valid = match a.name() {
                "nil" => Builtin::Boolean.lexical_ok(a.value().trim_ascii()),
                "schemaLocation" => a.value().split_ascii_whitespace().all(|v| Builtin::AnyUri.lexical_ok(v)),
                "noNamespaceSchemaLocation" => Builtin::AnyUri.lexical_ok(&datatypes::normalize(a.value(), WhiteSpace::Collapse)),
                // Of the type above, and of the others with the rest of the attributes.
                _ => true,
            };
            if !valid {
                self.error(
                    n,
                    format!(
                        "cvc-attribute.3: The value '{}' of attribute '{}' on element '{}' is not valid with respect to its type.",
                        a.value(),
                        attr_display(a, n),
                        display(n)
                    ),
                );
            }
        }
        // What an empty element stands for.
        let value = decl.and_then(|d| d.fixed.as_deref().or(d.default.as_deref()));
        let is_empty = !n.children().any(|c| c.is_element() || !text(c).is_empty());
        let has_elements = n.children().any(|c| c.is_element());
        let holds_value = decl.is_some_and(|d| d.fixed.is_some())
            || match def {
                TypeDef::Simple(_) => true,
                TypeDef::Complex(_) => matches!(self.effective(&type_ref).2, Content::Simple(_)),
            };
        self.last_text = if holds_value && !has_elements { text_of(n) } else { String::new() };
        let mut content = match value {
            Some(value) if is_empty && !nil => value.to_string(),
            _ => self.last_text.clone(),
        };
        if nil && !is_empty {
            self.error(n, format!("cvc-elt.3.2.1: Element '{}' cannot have character or element information item [children], because 'http://www.w3.org/2001/XMLSchema-instance,nil' is specified.", display(n)));
        }
        let mut is_valid = false;
        match def {
            TypeDef::Simple(_) => {
                for a in attributes(n).iter().filter(|a| !is_xsi(a)) {
                    self.error(n, format!("cvc-type.3.1.1: Element '{}' is a simple type, so it cannot have attributes, excepting those whose namespace name is identical to 'http://www.w3.org/2001/XMLSchema-instance' and whose [local name] is one of 'type', 'nil', 'schemaLocation' or 'noNamespaceSchemaLocation'. However, the attribute, '{}' was found.", display(n), attr_display(a, n)));
                }
                if has_elements {
                    self.lax_children(n);
                    content.clone_from(&self.last_text);
                    self.error(
                        n,
                        format!("cvc-type.3.1.2: Element '{}' is a simple type, so it must have no element information item [children].", display(n)),
                    );
                }
                if !nil {
                    match self.check_value(n, &content, &type_ref) {
                        Ok(()) => is_valid = true,
                        Err(e) => {
                            self.error(n, e);
                            self.error(n, format!("cvc-type.3.1.3: The value '{content}' of element '{}' is not valid.", display(n)));
                        }
                    }
                }
            }
            TypeDef::Complex(_) => is_valid = self.complex(n, &type_ref, nil, &content),
        }
        if let Some(fixed) = decl.and_then(|d| d.fixed.as_deref())
            && is_valid
            && !self.is_same_value(&content, fixed, &type_ref)
        {
            self.error(
                n,
                format!("cvc-elt.5.2.2.2.2: The value '{content}' of element '{}' does not match the {{value constraint}} value '{fixed}'.", display(n)),
            );
        }
    }

    fn is_same_value(&self, a: &str, b: &str, r: &TypeRef) -> bool {
        let (a, b) = (self.normalized_for(a, r), self.normalized_for(b, r));
        a == b
            || match self.primitive(r) {
                Some(p) if p.is_numeric() => datatypes::compare_numbers(&a, &b) == Some(std::cmp::Ordering::Equal),
                Some(Builtin::Boolean) => matches!(a.as_str(), "true" | "1") == matches!(b.as_str(), "true" | "1"),
                _ => false,
            }
    }

    /// Checks a value of the document: besides [`Self::check_simple`], what it says about the rest of the document.
    fn check_value(&mut self, n: Node<'_, '_>, raw: &str, r: &TypeRef) -> Result<(), String> {
        self.check_simple(raw, r)?;
        let v = self.normalized_for(raw, r);
        match self.primitive(r) {
            Some(Builtin::Id) => {
                if !self.ids.insert(v.clone()) {
                    return Err(format!("cvc-id.2: There are multiple occurrences of ID value '{v}'."));
                }
            }
            Some(Builtin::IdRef | Builtin::IdRefs) => {
                let new: Vec<String> = v.split(' ').filter(|id| !self.id_refs.iter().any(|old| old == id)).map(str::to_string).collect();
                self.id_refs.extend(new);
            }
            Some(Builtin::QName) => {
                if let Some((prefix, _)) = v.split_once(':')
                    && !matches!(prefix, "xml" | "xmlns")
                    && n.lookup_namespace_uri(Some(prefix)).is_none()
                {
                    return Err(format!("UndeclaredPrefix: Cannot resolve '{v}' as a QName: the prefix '{prefix}' is not declared."));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The attribute uses, attribute wildcard and content of a complex type, following its bases.
    fn effective(&self, r: &TypeRef) -> (Vec<AttrUse>, Option<(NsConstraint, Process)>, Content) {
        let Some((_, TypeDef::Complex(t))) = self.set.lookup(r) else {
            // A simple type used as the base of simple content.
            return (vec![], None, Content::Simple(Some(r.clone())));
        };
        let base = t.base.as_ref().map(|b| self.effective(b));
        match (t.derivation, base) {
            (Derivation::None, _) | (_, None) => (t.attrs.clone(), t.any_attr.clone(), t.content.clone()),
            (Derivation::Extension, Some((mut attrs, any, content))) => {
                for a in &t.attrs {
                    attrs.retain(|x| x.name != a.name);
                    attrs.push(a.clone());
                }
                let any = t.any_attr.clone().or(any);
                let content = match (&t.content, content) {
                    (Content::Simple(None), base) => base,
                    (Content::Simple(Some(s)), _) => Content::Simple(Some(s.clone())),
                    (Content::Elements(p, m), Content::Elements(bp, _)) => {
                        Content::Elements(Particle { min: 1, max: Some(1), term: Term::Sequence(vec![bp, p.clone()]) }, *m)
                    }
                    (Content::Empty, base) => base,
                    (own, _) => own.clone(),
                };
                (attrs, any, content)
            }
            (Derivation::Restriction, Some((mut attrs, any, content))) => {
                for a in &t.attrs {
                    attrs.retain(|x| x.name != a.name);
                    if !a.prohibited {
                        attrs.push(a.clone());
                    }
                }
                let any = if t.any_attr.is_some() { t.any_attr.clone() } else { any.filter(|_| false) };
                let content = match &t.content {
                    Content::Simple(None) => content,
                    other => other.clone(),
                };
                (attrs, any, content)
            }
        }
    }

    /// Whether it has a value of its own, and that is valid.
    fn complex(&mut self, n: Node<'d, 'd>, r: &TypeRef, nil: bool, text: &str) -> bool {
        let (attrs, any_attr, content) = self.effective(r);
        // Attributes.
        for a in attributes(n) {
            let ns = a.namespace().unwrap_or("");
            if is_xsi(&a) {
                continue;
            }
            let q = qn(ns, a.name());
            match attrs.iter().find(|u| u.name == q && !u.prohibited) {
                Some(u) => {
                    if let Some(t) = &u.type_ref {
                        if let Err(e) = self.check_value(n, a.value(), t) {
                            self.bad_attribute(n, &a, t, e);
                            continue;
                        }
                    }
                    if let Some(f) = &u.fixed {
                        if match &u.type_ref {
                            Some(t) => !self.is_same_value(a.value(), f, t),
                            None => a.value() != f,
                        } {
                            self.error(n, format!("cvc-complex-type.3.1: Value '{}' of attribute '{}' of element '{}' is not valid with respect to the corresponding attribute use. Attribute '{}' has a fixed value of '{f}'.", a.value(), attr_display(&a, n), display(n), attr_display(&a, n)));
                        }
                    }
                }
                None => {
                    let allowed = any_attr.as_ref().is_some_and(|(c, _)| c.allows(ns));
                    if !allowed {
                        self.error(
                            n,
                            format!("cvc-complex-type.3.2.2: Attribute '{}' is not allowed to appear in element '{}'.", attr_display(&a, n), display(n)),
                        );
                    } else if let Some((_, process @ (Process::Strict | Process::Lax))) = &any_attr {
                        let set = self.set;
                        match set.attributes.get(&q) {
                            Some(g) => {
                                if let Some(t) = &g.type_ref
                                    && let Err(e) = self.check_value(n, a.value(), t)
                                {
                                    self.bad_attribute(n, &a, t, e);
                                }
                            }
                            None if *process == Process::Strict => {
                                self.error(
                                    n,
                                    format!(
                                        "cvc-complex-type.3.2.2: Attribute '{}' is not allowed to appear in element '{}'.",
                                        attr_display(&a, n),
                                        display(n)
                                    ),
                                );
                            }
                            None => {}
                        }
                    }
                }
            }
        }
        for u in attrs.iter().filter(|u| u.required) {
            if n.attribute((&*u.name.0, &*u.name.1)).is_none() && !(u.name.0.is_empty() && n.attribute(&*u.name.1).is_some()) {
                let (ns, name) = (&u.name.0, &u.name.1);
                let space = if ns.is_empty() { String::new() } else { format!(" belonging to namespace '{ns}',") };
                self.error(n, format!("cvc-complex-type.4: Attribute '{name}'{space} must appear on element '{}'.", display(n)));
            }
        }
        if nil {
            return false;
        }
        // Content.
        match content {
            Content::Empty => {
                // Xerces counts any character data here, white space included.
                if n.children().any(|c| c.is_element() || !self::text(c).is_empty()) {
                    self.lax_children(n);
                    self.error(n, format!("cvc-complex-type.2.1: Element '{}' must have no character or element information item [children], because the type's content type is empty.", display(n)));
                }
            }
            Content::Simple(st) => {
                let has_elements = n.children().any(|c| c.is_element());
                let mut text = text.to_string();
                if has_elements {
                    self.lax_children(n);
                    text.clone_from(&self.last_text);
                    self.error(n, format!("cvc-complex-type.2.2: Element '{}' must have no element [children], and the value must be valid.", display(n)));
                }
                let result = st.map_or(Ok(()), |st| self.check_value(n, &text, &st));
                if let Err(e) = result {
                    self.error(n, e);
                    self.error(n, format!("cvc-complex-type.2.2: Element '{}' must have no element [children], and the value must be valid.", display(n)));
                    return false;
                }
                return !has_elements;
            }
            Content::Elements(p, mixed) => {
                let kids: Vec<Node<'d, 'd>> = n.children().filter(|c| c.is_element()).collect();
                let mut matched: Vec<(usize, Matched)> = Vec::new();
                let mut frontier = Failure { pos: 0, expected: Vec::new(), matched: Vec::new() };
                let end = self.match_particle(&p, &kids, 0, &mut matched, &mut frontier);
                let pos = match end {
                    Some(pos) => pos,
                    None => frontier.pos,
                };
                let failed = end.is_none() || pos < kids.len();
                if !failed {
                    for (i, m) in matched {
                        self.matched_child(kids[i], m);
                    }
                    self.stray_text(n, mixed);
                    return false;
                }
                let at = if end.is_none() { frontier.pos } else { pos.max(frontier.pos) };
                let expected = if frontier.pos == at { dedup(frontier.expected.clone()) } else { Vec::new() };
                let before: Vec<(usize, Matched)> = if end.is_none() { frontier.matched.clone() } else { matched };
                // Xerces reports in document order: the children before the failure, the content
                // error, then the remaining children against their global declarations.
                for (i, m) in before.into_iter().filter(|(i, _)| *i < at) {
                    self.matched_child(kids[i], m);
                }
                if at < kids.len() {
                    let k = kids[at];
                    // Xerces wraps a qualified name in braces and writes a name in no namespace bare.
                    let shown = match k.tag_name().namespace().unwrap_or("") {
                        "" => k.tag_name().name().to_string(),
                        ns => format!("{{{}}}", xerces_qname(ns, k.tag_name().name())),
                    };
                    if expected.is_empty() {
                        // Xerces names the element as written here, prefix and all.
                        let raw = raw_name(self.doc, k);
                        self.error(
                            k,
                            format!(
                                "cvc-complex-type.2.4.d: Invalid content was found starting with element '{raw}'. No child element is expected at this point."
                            ),
                        );
                    } else {
                        self.error(
                            k,
                            format!(
                                "cvc-complex-type.2.4.a: Invalid content was found starting with element '{shown}'. One of '{{{}}}' is expected.",
                                expected.join(", ")
                            ),
                        );
                    }
                    // Xerces (XSDFACM.findMatchingDecl): after the error, each remaining child is
                    // checked against the declaration of that name in this content model, or else its
                    // global declaration.
                    for k in kids.iter().skip(at) {
                        let q = qn(k.tag_name().namespace().unwrap_or(""), k.tag_name().name());
                        match self.decl_in(&p, &q) {
                            Some(d) => self.element(*k, Some(&d)),
                            None => self.lax(*k),
                        }
                    }
                    self.stray_text(n, mixed);
                } else {
                    self.stray_text(n, mixed);
                    self.error(
                        n,
                        format!(
                            "cvc-complex-type.2.4.b: The content of element '{}' is not complete. One of '{{{}}}' is expected.",
                            display(n),
                            expected.join(", ")
                        ),
                    );
                }
            }
        }
        false
    }

    fn bad_attribute(&mut self, n: Node<'_, '_>, a: &roxmltree::Attribute<'_, '_>, r: &TypeRef, why: String) {
        self.error(n, why);
        let (value, name, type_name) = (a.value(), attr_display(a, n), self.type_name(r));
        self.error(
            n,
            format!(
                "cvc-attribute.3: The value '{value}' of attribute '{name}' on element '{}' is not valid with respect to its type, '{type_name}'.",
                display(n)
            ),
        );
    }

    /// Xerces reports it after the children.
    fn stray_text(&mut self, n: Node<'_, '_>, mixed: bool) {
        if !mixed && n.children().any(|c| !text(c).trim_ascii().is_empty()) {
            self.error(
                n,
                format!("cvc-complex-type.2.3: Element '{}' cannot have character [children], because the type's content type is element-only.", display(n)),
            );
        }
    }

    fn matched_child(&mut self, k: Node<'d, 'd>, m: Matched) {
        match m {
            Matched::Decl(d) => self.element(k, Some(&d)),
            Matched::Wild(Process::Skip) => {}
            Matched::Wild(process) => {
                if process == Process::Strict && self.global(k).is_none() && k.attribute((XSI, "type")).is_none() {
                    self.error(
                        k,
                        format!("cvc-complex-type.2.4.c: The matching wildcard is strict, but no declaration can be found for element '{}'.", display(k)),
                    );
                }
                self.lax(k);
            }
        }
    }

    /// The declaration of the element named `q` anywhere in a content model.
    fn decl_in(&self, p: &Particle, q: &QName) -> Option<Rc<ElementDecl>> {
        match &p.term {
            Term::Element(r) => {
                if &self.element_name_of(r) == q {
                    self.decl_of(r)
                } else {
                    None
                }
            }
            Term::Sequence(v) | Term::Choice(v) | Term::All(v) => v.iter().find_map(|c| self.decl_in(c, q)),
            Term::Group(group) => self.decl_in(&self.set.groups[group], q),
            Term::Any(..) => None,
        }
    }

    /// Validates an element by its global declaration, or as anything if it has none.
    fn lax(&mut self, k: Node<'d, 'd>) {
        let decl = self.global(k);
        self.element(k, decl.as_deref());
    }

    fn lax_children(&mut self, n: Node<'d, 'd>) {
        for k in n.children().filter(|c| c.is_element()) {
            self.lax(k);
        }
    }

    fn element_name_of(&self, r: &ElemRef) -> QName {
        match r {
            ElemRef::Global(q) => q.clone(),
            ElemRef::Local(d) => d.name.clone(),
        }
    }

    fn decl_of(&self, r: &ElemRef) -> Option<Rc<ElementDecl>> {
        match r {
            ElemRef::Global(q) => self.set.elements.get(q).cloned(),
            ElemRef::Local(d) => Some(d.clone()),
        }
    }

    fn note(&self, frontier: &mut Failure, pos: usize, what: String, out: &[(usize, Matched)]) {
        if pos > frontier.pos || frontier.expected.is_empty() {
            frontier.pos = pos;
            frontier.expected = vec![what];
            frontier.matched = out.to_vec();
        } else if pos == frontier.pos {
            frontier.expected.push(what);
            if out.len() > frontier.matched.len() {
                frontier.matched = out.to_vec();
            }
        }
    }

    fn nullable(&self, p: &Particle) -> bool {
        p.min == 0
            || match &p.term {
                Term::Sequence(ps) | Term::All(ps) => ps.iter().all(|x| self.nullable(x)),
                Term::Group(q) => self.nullable(&self.set.groups[q]),
                Term::Choice(ps) => ps.iter().any(|x| self.nullable(x)),
                _ => false,
            }
    }

    /// Matches one occurrence of a term; `None` when it cannot match here.
    fn match_term(&self, t: &Term, kids: &[Node<'d, 'd>], pos: usize, out: &mut Vec<(usize, Matched)>, frontier: &mut Failure) -> Option<usize> {
        match t {
            Term::Element(r) => {
                let name = self.element_name_of(r);
                if let Some(k) = kids.get(pos) {
                    if k.tag_name().name() == &*name.1 && k.tag_name().namespace().unwrap_or("") == &*name.0 {
                        if let Some(d) = self.decl_of(r) {
                            out.push((pos, Matched::Decl(d)));
                            return Some(pos + 1);
                        }
                    }
                }
                self.note(frontier, pos, xerces_qname(&name.0, &name.1), out);
                None
            }
            Term::Group(q) => self.match_term(&self.set.groups[q].term, kids, pos, out, frontier),
            Term::Any(c, process) => {
                if let Some(k) = kids.get(pos) {
                    if c.allows(k.tag_name().namespace().unwrap_or("")) {
                        out.push((pos, Matched::Wild(*process)));
                        return Some(pos + 1);
                    }
                }
                let wc = match c {
                    NsConstraint::Any => "WC[##any]".to_string(),
                    NsConstraint::Other(t) => format!("WC[##other:\"{t}\"]"),
                    NsConstraint::List(l) => format!("WC[{}]", l.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(", ")),
                };
                self.note(frontier, pos, wc, out);
                None
            }
            Term::Sequence(ps) => {
                let mut cur = pos;
                let mark = out.len();
                for p in ps {
                    match self.match_particle(p, kids, cur, out, frontier) {
                        Some(n) => cur = n,
                        None => {
                            out.truncate(mark);
                            return None;
                        }
                    }
                }
                Some(cur)
            }
            Term::Choice(ps) => {
                let mut empty_ok = false;
                for p in ps {
                    let mark = out.len();
                    match self.match_particle(p, kids, pos, out, frontier) {
                        Some(n) if n > pos => return Some(n),
                        Some(_) => {
                            out.truncate(mark);
                            empty_ok = true;
                        }
                        None => out.truncate(mark),
                    }
                }
                if empty_ok { Some(pos) } else { None }
            }
            Term::All(ps) => {
                let mut used = vec![false; ps.len()];
                let mut cur = pos;
                'outer: loop {
                    for (i, p) in ps.iter().enumerate() {
                        if used[i] {
                            continue;
                        }
                        let mark = out.len();
                        if let Some(n) = self.match_term(&p.term, kids, cur, out, frontier) {
                            if n > cur {
                                used[i] = true;
                                cur = n;
                                continue 'outer;
                            }
                        }
                        out.truncate(mark);
                    }
                    break;
                }
                for (i, p) in ps.iter().enumerate() {
                    if !used[i] && p.min > 0 {
                        return None;
                    }
                }
                Some(cur)
            }
        }
    }

    /// Matches a particle with its occurrence bounds, greedily (schemas are deterministic).
    fn match_particle(&self, p: &Particle, kids: &[Node<'d, 'd>], pos: usize, out: &mut Vec<(usize, Matched)>, frontier: &mut Failure) -> Option<usize> {
        let mut cur = pos;
        let mut count = 0u32;
        while p.max.is_none_or(|m| count < m) {
            let mark = out.len();
            match self.match_term(&p.term, kids, cur, out, frontier) {
                Some(n) if n > cur => {
                    cur = n;
                    count += 1;
                }
                Some(_) => {
                    out.truncate(mark);
                    // The term matched nothing: it is satisfied as often as needed.
                    count = count.max(p.min);
                    break;
                }
                None => {
                    out.truncate(mark);
                    break;
                }
            }
        }
        if count < p.min && !self.nullable(&Particle { min: 1, max: Some(1), term: p.term.clone() }) {
            return None;
        }
        Some(cur)
    }

    fn normalized_for(&self, v: &str, r: &TypeRef) -> String {
        datatypes::normalize(v, self.white_space(r))
    }

    fn white_space(&self, r: &TypeRef) -> WhiteSpace {
        let mut cur = Some(r.clone());
        let mut guard = 0;
        while let Some(t) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            match self.set.lookup(&t) {
                Some((_, TypeDef::Simple(st))) => {
                    if let Some(ws) = st.facets.white_space {
                        return ws;
                    }
                    match &st.variety {
                        Some(Variety::Atomic(b)) => return b.white_space(),
                        Some(_) => return WhiteSpace::Collapse,
                        None => cur = st.base.clone(),
                    }
                }
                Some((_, TypeDef::Complex(_))) => match self.effective(&t).2 {
                    Content::Simple(Some(s)) => cur = Some(s),
                    _ => return WhiteSpace::Preserve,
                },
                None => return WhiteSpace::Preserve,
            }
        }
        WhiteSpace::Preserve
    }

    /// The built-in type at the root of a simple type's derivation.
    fn primitive(&self, r: &TypeRef) -> Option<Builtin> {
        let mut cur = Some(r.clone());
        let mut guard = 0;
        while let Some(t) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            match self.set.lookup(&t)? {
                (_, TypeDef::Simple(st)) => match &st.variety {
                    Some(Variety::Atomic(b)) => return Some(*b),
                    Some(_) => return None,
                    None => cur = st.base.clone(),
                },
                (_, TypeDef::Complex(_)) => match self.effective(&t).2 {
                    Content::Simple(Some(s)) => cur = Some(s),
                    _ => return None,
                },
            }
        }
        None
    }

    /// Checks a value against a simple type: the base first, then this type's own facets.
    fn check_simple(&self, raw: &str, r: &TypeRef) -> Result<(), String> {
        self.check_step(raw, r, r, raw.trim_matches([' ', '\t', '\n', '\r']))
    }

    /// [`Self::check_simple`] for `r`, the type `of` or one that it restricts. The errors name `of`, and the value as it
    /// is `shown`.
    fn check_step(&self, raw: &str, r: &TypeRef, of: &TypeRef, shown: &str) -> Result<(), String> {
        let Some((_, def)) = self.set.lookup(r) else { return Err(format!("src-resolve: Cannot resolve type {r:?}.")) };
        let st = match def {
            TypeDef::Simple(st) => st,
            TypeDef::Complex(_) => {
                return match self.effective(r).2 {
                    Content::Simple(Some(s)) => self.check_step(raw, &s, if r == of { &s } else { of }, shown),
                    _ => Ok(()),
                };
            }
        };
        let ws = self.white_space(r);
        let v = datatypes::normalize(raw, ws);
        match &st.variety {
            Some(Variety::Atomic(b)) => {
                if !b.lexical_ok(&v) {
                    let tn = self.type_name(of);
                    // The kinds of integer are one type to Xerces, with bounds.
                    return Err(match b.beyond(&v) {
                        Some((facet, bound)) => bound_error(facet, &v, bound, &tn),
                        None if b.is_integer() => format!("cvc-datatype-valid.1.2.1: '{shown}' is not a valid value for 'integer'."),
                        None if b.white_space() == WhiteSpace::Collapse => {
                            format!("cvc-datatype-valid.1.2.1: '{shown}' is not a valid value for '{}'.", b.name())
                        }
                        None => format!("cvc-datatype-valid.1.2.1: '{v}' is not a valid value for '{}'.", b.name()),
                    });
                }
            }
            Some(Variety::List(item)) => {
                if let Some(item) = item {
                    for tok in v.split(' ').filter(|t| !t.is_empty()) {
                        self.check_simple(tok, item)?;
                    }
                }
            }
            Some(Variety::Union(members)) => {
                if !members.iter().any(|m| self.check_simple(&v, m).is_ok()) {
                    return Err(format!("cvc-datatype-valid.1.2.3: '{v}' is not a valid value of union type '{}'.", self.type_name(r)));
                }
            }
            None => {
                if let Some(b) = &st.base {
                    self.check_step(&v, b, of, shown)?;
                }
            }
        }
        self.check_facets(&v, st, r, of)
    }

    fn check_facets(&self, v: &str, st: &SimpleType, r: &TypeRef, of: &TypeRef) -> Result<(), String> {
        let f = &st.facets;
        let tn = self.type_name(of);
        let prim = self.primitive(r);
        let number = |v: &str| prim.map_or_else(|| v.to_string(), |p| datatypes::canonical(p, v));
        if let Some(en) = &f.enumeration {
            let ok = if prim.is_some_and(Builtin::is_numeric) {
                en.iter().any(|e| datatypes::compare_numbers(e, v) == Some(std::cmp::Ordering::Equal))
            } else {
                en.iter().any(|e| e == v)
            };
            if !ok {
                return Err(format!(
                    "cvc-enumeration-valid: Value '{v}' is not facet-valid with respect to enumeration '[{}]'. It must be a value from the enumeration.",
                    en.iter().map(|e| number(e)).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        for (alts, re) in &f.patterns {
            if !re.is_match(v) {
                return Err(format!("cvc-pattern-valid: Value '{v}' is not facet-valid with respect to pattern '{}' for type '{tn}'.", alts.join("|")));
            }
        }
        let len = match prim {
            Some(b) if b.length_in_octets() => datatypes::octet_length(b, v),
            Some(Builtin::NmTokens | Builtin::IdRefs) => v.split(' ').count(),
            // As Java's strings are counted.
            _ => v.encode_utf16().count(),
        };
        // A name is as long as its prefix, which means nothing, so that every length is right.
        let counts = prim != Some(Builtin::QName);
        if let Some(l) = f.length {
            if counts && len != l {
                return Err(format!("cvc-length-valid: Value '{v}' with length = '{len}' is not facet-valid with respect to length '{l}' for type '{tn}'."));
            }
        }
        if let Some(l) = f.min_length {
            if counts && len < l {
                return Err(format!(
                    "cvc-minLength-valid: Value '{v}' with length = '{len}' is not facet-valid with respect to minLength '{l}' for type '{tn}'."
                ));
            }
        }
        if let Some(l) = f.max_length {
            if counts && len > l {
                return Err(format!(
                    "cvc-maxLength-valid: Value '{v}' with length = '{len}' is not facet-valid with respect to maxLength '{l}' for type '{tn}'."
                ));
            }
        }
        let cmp = |bound: &str| -> Option<std::cmp::Ordering> { datatypes::compare_numbers(v, bound) };
        use std::cmp::Ordering::*;
        if let Some(b) = &f.min_inclusive {
            if !matches!(cmp(b), Some(Greater | Equal)) {
                return Err(bound_error("minInclusive", v, &number(b), &tn));
            }
        }
        if let Some(b) = &f.max_inclusive {
            if !matches!(cmp(b), Some(Less | Equal)) {
                return Err(bound_error("maxInclusive", v, &number(b), &tn));
            }
        }
        if let Some(b) = &f.min_exclusive {
            if !matches!(cmp(b), Some(Greater)) {
                return Err(bound_error("minExclusive", v, &number(b), &tn));
            }
        }
        if let Some(b) = &f.max_exclusive {
            if !matches!(cmp(b), Some(Less)) {
                return Err(bound_error("maxExclusive", v, &number(b), &tn));
            }
        }
        if f.total_digits.is_some() || f.fraction_digits.is_some() {
            let (total, frac) = datatypes::digits(v);
            if let Some(t) = f.total_digits {
                if total > t {
                    return Err(format!(
                        "cvc-totalDigits-valid: Value '{v}' has {total} total digits, but the number of total digits has been limited to {t}."
                    ));
                }
            }
            if let Some(fd) = f.fraction_digits {
                if frac > fd {
                    return Err(format!(
                        "cvc-fractionDigits-valid: Value '{v}' has {frac} fraction digits, but the number of fraction digits has been limited to {fd}."
                    ));
                }
            }
        }
        Ok(())
    }
}

fn bound_error(facet: &str, v: &str, bound: &str, tn: &str) -> String {
    format!("cvc-{facet}-valid: Value '{v}' is not facet-valid with respect to {facet} '{bound}' for type '{tn}'.")
}

fn name_of(n: Node<'_, '_>) -> QName {
    qn(n.tag_name().namespace().unwrap_or(""), n.tag_name().name())
}

/// The attributes that belong to the validator itself.
fn is_xsi(a: &roxmltree::Attribute<'_, '_>) -> bool {
    a.namespace() == Some(XSI) && matches!(a.name(), "type" | "nil" | "schemaLocation" | "noNamespaceSchemaLocation")
}

fn text<'a>(n: Node<'a, '_>) -> &'a str {
    if n.is_text() { n.text().unwrap_or("") } else { "" }
}

fn text_of(n: Node<'_, '_>) -> String {
    n.children().map(text).collect()
}

fn dedup(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}
