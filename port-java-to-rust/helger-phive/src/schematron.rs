//! Loads ISO-skeleton compiled Schematron stylesheets and runs them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use fakt_xpath::ast::{Expr, PathStart, SequenceType};
use fakt_xpath::eval::{Evaluator, Focus, Host, convert_to_type};
use fakt_xpath::value::{Atomic, Item, Seq, XNode};
use fakt_xpath::{Namespaces, XPathError, parse};

const XSL: &str = "http://www.w3.org/1999/XSL/Transform";
const SVRL: &str = "http://purl.oclc.org/dsdl/svrl";

#[derive(Debug, thiserror::Error)]
pub enum SchematronError {
    #[error("the rule stylesheet is not well-formed XML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("unsupported construct in the rule stylesheet: {0}")]
    Unsupported(String),
    #[error("in expression '{expr}': {source}")]
    XPath { expr: String, source: XPathError },
    #[error("while running rule '{context}' ({id}): {source}")]
    Runtime { context: String, id: String, source: XPathError },
    #[error("stopped before its end")]
    Stopped,
}

fn required_test<'a>(n: roxmltree::Node<'a, '_>) -> Result<&'a str, SchematronError> {
    n.attribute("test").ok_or_else(|| SchematronError::Unsupported("missing test expression".into()))
}

fn xp(expr: &str, ns: &Namespaces) -> Result<Expr, SchematronError> {
    parse(expr, ns).map_err(|source| SchematronError::XPath { expr: expr.to_string(), source })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    FailedAssert,
    SuccessfulReport,
}

/// One `svrl:failed-assert` or `svrl:successful-report`.
#[derive(Debug, Clone, PartialEq)]
pub struct SvrlFinding {
    pub kind: FindingKind,
    pub id: Option<String>,
    pub flag: Option<String>,
    pub role: Option<String>,
    pub location: String,
    pub test: String,
    pub text: String,
    pub pattern: String,
}

#[derive(Debug)]
enum TextPart {
    Lit(String),
    ValueOf(Expr),
}

#[derive(Debug)]
struct Check {
    kind: FindingKind,
    test: Expr,
    /// The `test` attribute of the SVRL element: an attribute value template.
    test_text: Vec<TextPart>,
    attrs: Vec<(String, Vec<TextPart>)>,
    location: bool,
    text: Vec<TextPart>,
}

#[derive(Debug)]
enum Op {
    Var(Rc<str>, VarValue),
    Check(Box<Check>),
    Apply { select: Option<Expr>, mode: Option<String> },
    Choose(Vec<(Option<Expr>, Vec<Op>)>),
    Sequence(Expr),
    ValueOf(Expr),
    Text(String),
}

#[derive(Debug)]
enum VarValue {
    Select(Expr, Option<SequenceType>),
    /// A body of instructions; without `as` it builds a temporary tree, read here as its string value.
    Body(Vec<Op>, Option<SequenceType>),
}

#[derive(Debug)]
struct Template {
    /// The match pattern as written; matched node by node like an XSLT processor does.
    pattern: Expr,
    /// Local name the pattern's last step requires, used to index templates. `None` = any.
    index_names: Option<Vec<Rc<str>>>,
    priority: f64,
    context: String,
    body: Vec<Op>,
}

#[derive(Debug)]
struct Function {
    params: Vec<(Rc<str>, Option<SequenceType>)>,
    result: Option<SequenceType>,
    body: Vec<Op>,
}

#[derive(Debug)]
struct Key {
    pattern: Expr,
    use_: Expr,
}

/// A pattern run from the root template: `<svrl:active-pattern id="…"/>` then apply-templates in its mode.
#[derive(Debug)]
struct PatternRun {
    id: String,
    mode: String,
}

/// A compiled Schematron, read from the XSLT that phive-rules ships.
#[derive(Debug)]
pub struct CompiledSchematron {
    pub title: String,
    ns: Namespaces,
    globals: Vec<(Rc<str>, VarValue)>,
    functions: HashMap<(String, String, usize), Function>,
    keys: HashMap<String, Key>,
    patterns: Vec<PatternRun>,
    modes: HashMap<String, Vec<Template>>,
    /// The text of each document the rules open with `document('…')`, such as the Factur-X code
    /// lists. A validation parses them for its own run and drops them with it.
    documents: HashMap<String, String>,
}

fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() })
}

fn attr<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    n.attribute(name)
}

fn is_xsl(n: &roxmltree::Node<'_, '_>, local: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(XSL) && n.tag_name().name() == local
}

fn is_svrl(n: &roxmltree::Node<'_, '_>, local: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(SVRL) && n.tag_name().name() == local
}

fn parse_seq_type(t: &str, ns: &Namespaces) -> Result<SequenceType, SchematronError> {
    // Reuse the XPath parser: `() instance of T` parses T as a sequence type.
    match xp(&format!("() instance of {t}"), ns)? {
        Expr::InstanceOf(_, st) => Ok(st),
        _ => Err(SchematronError::Unsupported(format!("type '{t}'"))),
    }
}

/// Turns a match pattern into an expression selecting every node it matches.
fn pattern_to_selection(e: Expr) -> Expr {
    match e {
        Expr::Union(a, b) => Expr::Union(Box::new(pattern_to_selection(*a)), Box::new(pattern_to_selection(*b))),
        Expr::Path(PathStart::Relative, steps) => Expr::Path(PathStart::RootDescendants, steps),
        // A bare name or kind test parses as a one-step relative path; anything else is kept.
        other => other,
    }
}

impl CompiledSchematron {
    /// Loads a stylesheet that opens no other documents.
    pub fn load(xslt: &str) -> Result<Self, SchematronError> {
        Self::load_with_resolver(xslt, &|_| None)
    }

    /// Loads a stylesheet; `resolve` returns the content of a document it opens with
    /// `document('name')`, relative to the stylesheet.
    pub fn load_with_resolver(xslt: &str, resolve: &dyn Fn(&str) -> Option<String>) -> Result<Self, SchematronError> {
        let mut documents = HashMap::new();
        for name in document_references(xslt) {
            let Some(text) = resolve(&name) else {
                return Err(SchematronError::Unsupported(format!("the rules open '{name}', which was not supplied")));
            };
            documents.insert(name, text);
        }
        let mut cs = Self::load_inner(xslt)?;
        cs.documents = documents;
        Ok(cs)
    }

    fn load_inner(xslt: &str) -> Result<Self, SchematronError> {
        let doc = parse_xml(xslt)?;
        let root = doc.root_element();
        let mut ns = Namespaces::new();
        for n in root.namespaces() {
            if let Some(p) = n.name() {
                ns.bind(p, n.uri());
            }
        }
        let mut cs = CompiledSchematron {
            title: String::new(),
            ns,
            globals: Vec::new(),
            functions: HashMap::new(),
            keys: HashMap::new(),
            patterns: Vec::new(),
            modes: HashMap::new(),
            documents: HashMap::new(),
        };
        for child in root.children().filter(|c| c.is_element()) {
            if is_xsl(&child, "variable") || is_xsl(&child, "param") {
                let name = attr(child, "name").unwrap_or_default();
                let v = cs.var_value(child)?;
                cs.globals.push((Rc::from(name), v));
            } else if is_xsl(&child, "function") {
                let name = attr(child, "name").unwrap_or_default();
                let (prefix, local) = name.split_once(':').ok_or_else(|| SchematronError::Unsupported(format!("function without prefix {name}")))?;
                let uri = cs.ns.resolve(prefix).map_err(|source| SchematronError::XPath { expr: name.into(), source })?;
                let mut params = Vec::new();
                let mut body_nodes = Vec::new();
                for c in child.children().filter(|c| c.is_element()) {
                    if is_xsl(&c, "param") {
                        let t = attr(c, "as").map(|t| parse_seq_type(t, &cs.ns)).transpose()?;
                        params.push((Rc::from(attr(c, "name").unwrap_or_default()), t));
                    } else {
                        body_nodes.push(c);
                    }
                }
                let result = attr(child, "as").map(|t| parse_seq_type(t, &cs.ns)).transpose()?;
                let mut body = Vec::new();
                for c in body_nodes {
                    cs.compile_op(c, &mut body)?;
                }
                cs.functions.insert((uri.to_string(), local.to_string(), params.len()), Function { params, result, body });
            } else if is_xsl(&child, "key") {
                let pattern = pattern_to_selection(xp(attr(child, "match").unwrap_or_default(), &cs.ns)?);
                let use_ = xp(attr(child, "use").unwrap_or_default(), &cs.ns)?;
                cs.keys.insert(attr(child, "name").unwrap_or_default().to_string(), Key { pattern, use_ });
            } else if is_xsl(&child, "template") {
                cs.template(child)?;
            }
        }
        if cs.patterns.is_empty() {
            return Err(SchematronError::Unsupported("no root template with patterns".into()));
        }
        for pattern in &cs.patterns {
            if !cs.modes.contains_key(&pattern.mode) {
                return Err(SchematronError::Unsupported(format!("no templates for mode '{}'", pattern.mode)));
            }
        }
        // Highest priority first; among equal priorities the later template wins.
        for list in cs.modes.values_mut() {
            list.reverse();
            list.sort_by(|a, b| b.priority.partial_cmp(&a.priority).unwrap_or(std::cmp::Ordering::Equal));
        }
        Ok(cs)
    }

    fn template(&mut self, t: roxmltree::Node<'_, '_>) -> Result<(), SchematronError> {
        let Some(m) = attr(t, "match") else { return Ok(()) };
        let mode = attr(t, "mode");
        if m == "/" && mode.is_none() {
            return self.root_template(t);
        }
        let Some(mode) = mode else { return Ok(()) };
        // Location helpers are implemented natively.
        if mode.starts_with("schematron-") || mode == "generate-id-from-path" || mode == "generate-id-2" {
            return Ok(());
        }
        let priority = attr(t, "priority").unwrap_or("0").parse::<f64>().map_err(|_| SchematronError::Unsupported("invalid template priority".into()))?;
        if !priority.is_finite() {
            return Err(SchematronError::Unsupported("non-finite template priority".into()));
        }
        let pattern = without_brackets(xp(m, &self.ns)?);
        let index_names = last_step_names(&pattern);
        let mut body = Vec::new();
        let mut context = m.to_string();
        for c in t.children().filter(|c| c.is_element()) {
            if is_svrl(&c, "fired-rule") {
                context = attr(c, "context").unwrap_or(m).to_string();
                continue;
            }
            self.compile_op(c, &mut body)?;
        }
        self.modes.entry(mode.to_string()).or_default().push(Template { pattern, index_names, priority, context, body });
        Ok(())
    }

    fn root_template(&mut self, t: roxmltree::Node<'_, '_>) -> Result<(), SchematronError> {
        let out = t.children().find(|c| is_svrl(c, "schematron-output"));
        let Some(out) = out else { return Err(SchematronError::Unsupported("root template without svrl:schematron-output".into())) };
        self.title = attr(out, "title").unwrap_or_default().to_string();
        let mut last_id = String::new();
        for c in out.children().filter(|c| c.is_element()) {
            if is_svrl(&c, "active-pattern") {
                last_id = c
                    .children()
                    .find(|a| is_xsl(a, "attribute") && attr(*a, "name") == Some("id"))
                    .and_then(|a| a.text())
                    .or_else(|| attr(c, "id"))
                    .unwrap_or_default()
                    .to_string();
            } else if is_xsl(&c, "apply-templates") {
                if let Some(mode) = attr(c, "mode") {
                    self.patterns.push(PatternRun { id: last_id.clone(), mode: mode.to_string() });
                }
            }
        }
        Ok(())
    }

    fn text_parts(&self, n: roxmltree::Node<'_, '_>) -> Result<Vec<TextPart>, SchematronError> {
        let mut parts = Vec::new();
        for c in n.children() {
            if c.is_text() {
                let t = c.text().unwrap_or_default();
                // XSLT strips whitespace-only text nodes from the stylesheet.
                if !t.trim_ascii().is_empty() {
                    parts.push(TextPart::Lit(t.to_string()));
                }
            } else if is_xsl(&c, "text") {
                parts.push(TextPart::Lit(c.text().unwrap_or_default().to_string()));
            } else if is_xsl(&c, "value-of") {
                parts.push(TextPart::ValueOf(xp(attr(c, "select").unwrap_or("''"), &self.ns)?));
            } else if c.is_element() {
                // Inline markup such as svrl:diagnostic-reference or xhtml: keep its text.
                parts.extend(self.text_parts(c)?);
            }
        }
        Ok(parts)
    }

    fn var_value(&self, n: roxmltree::Node<'_, '_>) -> Result<VarValue, SchematronError> {
        let as_type = attr(n, "as").map(|t| parse_seq_type(t, &self.ns)).transpose()?;
        if let Some(sel) = attr(n, "select") {
            return Ok(VarValue::Select(xp(sel, &self.ns)?, as_type));
        }
        let mut body = Vec::new();
        for c in n.children() {
            if c.is_text() {
                let t = c.text().unwrap_or_default();
                if !t.trim_ascii().is_empty() {
                    body.push(Op::Text(t.to_string()));
                }
            } else if c.is_element() {
                self.compile_op(c, &mut body)?;
            }
        }
        Ok(VarValue::Body(body, as_type))
    }

    fn check(&self, kind: FindingKind, test: &str, svrl: roxmltree::Node<'_, '_>) -> Result<Check, SchematronError> {
        let mut attrs = Vec::new();
        let mut location = false;
        let mut text = Vec::new();
        for c in svrl.children().filter(|c| c.is_element()) {
            if is_xsl(&c, "attribute") {
                let name = attr(c, "name").unwrap_or_default().to_string();
                if name == "location" {
                    location = true;
                } else {
                    attrs.push((name, self.text_parts(c)?));
                }
            } else if is_svrl(&c, "text") {
                text = self.text_parts(c)?;
            }
        }
        let mut test_text = vec![TextPart::Lit(test.to_string())];
        for a in svrl.attributes() {
            if a.name() == "test" {
                test_text = self.avt(a.value())?;
            } else {
                attrs.push((a.name().to_string(), self.avt(a.value())?));
            }
        }
        Ok(Check { kind, test: xp(test, &self.ns)?, test_text, attrs, location, text })
    }

    /// An attribute value template: `{expr}` parts are evaluated, `{{` and `}}` stand for braces.
    fn avt(&self, v: &str) -> Result<Vec<TextPart>, SchematronError> {
        let mut parts = Vec::new();
        let mut lit = String::new();
        let mut chars = v.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            match c {
                '{' if chars.peek().map(|p| p.1) == Some('{') => {
                    chars.next();
                    lit.push('{');
                }
                '}' if chars.peek().map(|p| p.1) == Some('}') => {
                    chars.next();
                    lit.push('}');
                }
                '{' => {
                    let rest = &v[i + 1..];
                    let end = avt_expr_end(rest).ok_or_else(|| SchematronError::Unsupported(format!("attribute value template '{v}'")))?;
                    if !lit.is_empty() {
                        parts.push(TextPart::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(TextPart::ValueOf(xp(&rest[..end], &self.ns)?));
                    for _ in 0..rest[..=end].chars().count() {
                        chars.next();
                    }
                }
                c => lit.push(c),
            }
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(TextPart::Lit(lit));
        }
        Ok(parts)
    }

    fn compile_op(&self, c: roxmltree::Node<'_, '_>, out: &mut Vec<Op>) -> Result<(), SchematronError> {
        if is_xsl(&c, "variable") || is_xsl(&c, "param") {
            out.push(Op::Var(Rc::from(attr(c, "name").unwrap_or_default()), self.var_value(c)?));
        } else if is_xsl(&c, "choose") {
            // Compiled assert: <xsl:when test="T"/><xsl:otherwise><svrl:failed-assert .../></xsl:otherwise>
            let whens: Vec<_> = c.children().filter(|x| x.is_element()).collect();
            if whens.len() == 2 && is_xsl(&whens[0], "when") && whens[0].children().all(|x| !x.is_element()) && is_xsl(&whens[1], "otherwise") {
                if let Some(fa) = whens[1].children().find(|x| is_svrl(x, "failed-assert")) {
                    let test = required_test(whens[0])?;
                    out.push(Op::Check(Box::new(self.check(FindingKind::FailedAssert, test, fa)?)));
                    return Ok(());
                }
            }
            let mut branches = Vec::new();
            for w in whens {
                let test = if is_xsl(&w, "when") { Some(xp(required_test(w)?, &self.ns)?) } else { None };
                let mut body = Vec::new();
                for x in w.children().filter(|x| x.is_element()) {
                    self.compile_op(x, &mut body)?;
                }
                branches.push((test, body));
            }
            out.push(Op::Choose(branches));
        } else if is_xsl(&c, "if") {
            let test = required_test(c)?;
            if let Some(sr) = c.children().find(|x| is_svrl(x, "successful-report")) {
                out.push(Op::Check(Box::new(self.check(FindingKind::SuccessfulReport, test, sr)?)));
            } else {
                let mut body = Vec::new();
                for x in c.children().filter(|x| x.is_element()) {
                    self.compile_op(x, &mut body)?;
                }
                out.push(Op::Choose(vec![(Some(xp(test, &self.ns)?), body)]));
            }
        } else if is_xsl(&c, "apply-templates") {
            let select = attr(c, "select").map(|s| xp(s, &self.ns)).transpose()?;
            out.push(Op::Apply { select, mode: attr(c, "mode").map(str::to_string) });
        } else if is_xsl(&c, "sequence") {
            out.push(Op::Sequence(xp(attr(c, "select").unwrap_or("()"), &self.ns)?));
        } else if is_xsl(&c, "value-of") {
            out.push(Op::ValueOf(xp(attr(c, "select").unwrap_or("''"), &self.ns)?));
        } else if is_xsl(&c, "text") {
            out.push(Op::Text(c.text().unwrap_or_default().to_string()));
        } else if is_svrl(&c, "failed-assert") || is_svrl(&c, "successful-report") {
            return Err(SchematronError::Unsupported("unguarded SVRL finding".into()));
        } else if c.tag_name().namespace() == Some(XSL) {
            return Err(SchematronError::Unsupported(format!("xsl:{}", c.tag_name().name())));
        }
        // svrl:fired-rule and other literal result elements produce no findings.
        Ok(())
    }

    /// Validates `doc` and returns every failed assert and successful report, in SVRL order.
    pub fn validate<'d>(&self, doc: &'d roxmltree::Document<'d>, document_uri: &str) -> Result<Vec<SvrlFinding>, SchematronError> {
        self.validate_until(doc, document_uri, &|| false)
    }

    /// [`Self::validate`] that ends with [`SchematronError::Stopped`] soon after `stop` says so. It is asked
    /// before every rule step.
    pub fn validate_until<'d>(
        &self,
        doc: &'d roxmltree::Document<'d>,
        document_uri: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<SvrlFinding>, SchematronError> {
        let documents = self.documents.iter().map(|(name, text)| Ok((name.as_str(), parse_xml(text)?))).collect::<Result<HashMap<_, _>, roxmltree::Error>>()?;
        let host = RunHost {
            program: self,
            documents: &documents,
            globals: RefCell::new(HashMap::new()),
            in_progress: RefCell::new(HashSet::new()),
            keys: RefCell::new(HashMap::new()),
        };
        let mut ev = Evaluator::new(doc, &host);
        ev.document_uri = Rc::from(document_uri);
        let mut run = Run {
            program: self,
            index: HashMap::new(),
            findings: Vec::new(),
            pattern: String::new(),
            selections: SelectionCache::default(),
            stop,
            _d: std::marker::PhantomData,
        };
        let root = ev.root;
        for p in &self.patterns {
            run.pattern = p.id.clone();
            run.apply(&mut ev, &[Item::Node(root)], &p.mode)?;
        }
        Ok(run.findings)
    }
}

/// Builds the location path the ISO skeleton writes (`schematron-get-full-path`).
pub fn full_path(n: XNode<'_>) -> String {
    let mut segs = Vec::new();
    let mut el = if n.is_attribute() {
        Some(n.node)
    } else if n.node.is_element() {
        Some(n.node)
    } else {
        n.node.parent_element()
    };
    while let Some(e) = el {
        if !e.is_element() {
            break;
        }
        let ns = e.tag_name().namespace().unwrap_or("");
        let local = e.tag_name().name();
        let mut s = String::from("/");
        if ns.is_empty() {
            s.push_str(&XNode::new(e).name());
        } else {
            s.push_str(&format!("*:{local}[namespace-uri()='{ns}']"));
        }
        let preceding =
            e.prev_siblings().skip(1).filter(|p| p.is_element() && p.tag_name().name() == local && p.tag_name().namespace().unwrap_or("") == ns).count();
        s.push_str(&format!("[{}]", preceding + 1));
        segs.push(s);
        el = e.parent_element();
    }
    segs.reverse();
    let mut out = segs.concat();
    if let Some(a) = n.attribute() {
        match a.namespace() {
            None | Some("") => out.push_str(&format!("/@{}", n.name())),
            Some(uri) => out.push_str(&format!("/@*[local-name()='{}' and namespace-uri()='{uri}']", a.name())),
        }
    }
    out
}

struct Run<'p, 'd> {
    program: &'p CompiledSchematron,
    /// Per mode: template indexes by the local name their last step needs, and those that take any node.
    index: HashMap<String, (HashMap<Rc<str>, Vec<usize>>, Vec<usize>)>,
    findings: Vec<SvrlFinding>,
    pattern: String,
    /// Patterns that cannot be matched step by step, evaluated once per document.
    selections: SelectionCache,
    stop: &'p dyn Fn() -> bool,
    _d: std::marker::PhantomData<&'d ()>,
}

/// Node sets of patterns matched by evaluating them as a whole, keyed by the pattern's address.
#[derive(Default)]
struct SelectionCache(RefCell<HashMap<usize, Rc<HashSet<(usize, usize)>>>>);

impl<'p, 'd> Run<'p, 'd> {
    fn build_index(&mut self, mode: &str) {
        if self.index.contains_key(mode) {
            return;
        }
        let mut by_name: HashMap<Rc<str>, Vec<usize>> = HashMap::new();
        let mut any = Vec::new();
        if let Some(templates) = self.program.modes.get(mode) {
            for (i, t) in templates.iter().enumerate() {
                match &t.index_names {
                    Some(names) => {
                        for n in names {
                            by_name.entry(n.clone()).or_default().push(i);
                        }
                    }
                    None => any.push(i),
                }
            }
        }
        self.index.insert(mode.to_string(), (by_name, any));
    }

    /// The template that applies to `n`: the first by priority whose pattern matches.
    fn find_template(&self, ev: &mut Evaluator<'d, '_>, n: XNode<'d>, mode: &str) -> Result<Option<usize>, XPathError> {
        let (by_name, any) = &self.index[mode];
        let named: &[usize] = by_name.get(n.local_name()).map(Vec::as_slice).unwrap_or(&[]);
        let templates = &self.program.modes[mode];
        // Merge the two ascending lists so templates are tried in priority order.
        let (mut a, mut b) = (0, 0);
        while a < named.len() || b < any.len() {
            let i = if b >= any.len() || (a < named.len() && named[a] < any[b]) {
                a += 1;
                named[a - 1]
            } else {
                b += 1;
                any[b - 1]
            };
            match pattern_matches(ev, &templates[i].pattern, n, &self.selections) {
                Ok(true) => return Ok(Some(i)),
                // Not an error of the invoice: Saxon would have an answer.
                Err(e @ XPathError::Unsupported(_)) => return Err(e),
                // An error means no match, as Saxon's `Pattern.matchesItem` has it: other rules still say what is wrong.
                Ok(false) | Err(_) => {}
            }
        }
        Ok(None)
    }

    fn apply(&mut self, ev: &mut Evaluator<'d, '_>, nodes: &[Item<'d>], mode: &str) -> Result<(), SchematronError> {
        self.build_index(mode);
        for item in nodes {
            let Item::Node(n) = item else { continue };
            if (self.stop)() {
                return Err(SchematronError::Stopped);
            }
            let found = self.find_template(ev, *n, mode);
            match found.map_err(|source| SchematronError::Runtime { context: "match".into(), id: mode.into(), source })? {
                Some(i) => {
                    let t = &self.program.modes[mode][i];
                    let saved_vars = ev.vars.len();
                    let saved_current = ev.current.replace(Item::Node(*n));
                    let r = self.exec(ev, &t.body, *n, mode, &t.context);
                    ev.vars.truncate(saved_vars);
                    ev.current = saved_current;
                    r?;
                }
                None => {
                    // Built-in rule: text is dropped; elements and the root recurse into @*|*.
                    if n.is_attribute() || n.node.is_text() || n.node.is_comment() || n.node.is_pi() {
                        continue;
                    }
                    let children: Vec<Item<'d>> = (0..n.node.attributes().len())
                        .map(|a| Item::Node(XNode { node: n.node, attr: Some(a) }))
                        .chain(n.node.children().filter(|c| c.is_element()).map(|c| Item::Node(XNode::new(c))))
                        .collect();
                    self.apply(ev, &children, mode)?;
                }
            }
        }
        Ok(())
    }

    fn exec(&mut self, ev: &mut Evaluator<'d, '_>, body: &[Op], n: XNode<'d>, mode: &str, context: &str) -> Result<(), SchematronError> {
        let focus = Focus::node(n);
        let rt = |id: &str, source: XPathError| SchematronError::Runtime { context: context.to_string(), id: id.to_string(), source };
        for op in body {
            if (self.stop)() {
                return Err(SchematronError::Stopped);
            }
            match op {
                Op::Var(name, v) => match eval_var(ev, v, &focus) {
                    Ok(value) => ev.push_var(name.clone(), value),
                    Err(error) => ev.push_failed_var(name.clone(), error),
                },
                Op::Check(c) => {
                    let id = c.attrs.iter().find(|(k, _)| k == "id").map(|(_, v)| text_value(ev, v, &focus)).transpose().map_err(|e| rt("id", e))?;
                    let rule = id.as_deref().unwrap_or_default();
                    let ok = ev.eval_bool(&c.test, &focus).map_err(|e| rt(rule, e))?;
                    let fires = match c.kind {
                        FindingKind::FailedAssert => !ok,
                        FindingKind::SuccessfulReport => ok,
                    };
                    if fires {
                        let mut get = |key: &str| -> Result<Option<String>, SchematronError> {
                            match c.attrs.iter().find(|(k, _)| k == key) {
                                None => Ok(None),
                                Some((_, v)) => Ok(Some(text_value(ev, v, &focus).map_err(|e| rt(rule, e))?)),
                            }
                        };
                        let flag = get("flag")?;
                        let role = get("role")?;
                        let text = text_value(ev, &c.text, &focus).map_err(|e| rt(rule, e))?;
                        let test = text_value(ev, &c.test_text, &focus).map_err(|e| rt(rule, e))?;
                        self.findings.push(SvrlFinding {
                            kind: c.kind,
                            id,
                            flag,
                            role,
                            location: if c.location { full_path(n) } else { String::new() },
                            test,
                            text,
                            pattern: self.pattern.clone(),
                        });
                    }
                }
                Op::Apply { select, mode: m } => {
                    let sel = match select {
                        Some(s) => ev.eval(s, &focus).map_err(|e| rt("apply-templates", e))?,
                        None => n.node.children().filter(|c| c.is_element() || c.is_text()).map(|c| Item::Node(XNode::new(c))).collect(),
                    };
                    let m = m.as_deref().unwrap_or(mode);
                    if m == mode || self.program.modes.contains_key(m) {
                        self.apply(ev, &sel, m)?;
                    }
                }
                Op::Choose(branches) => {
                    for (test, b) in branches {
                        let take = match test {
                            None => true,
                            Some(t) => ev.eval_bool(t, &focus).map_err(|e| rt("choose", e))?,
                        };
                        if take {
                            self.exec(ev, b, n, mode, context)?;
                            break;
                        }
                    }
                }
                Op::Sequence(e) | Op::ValueOf(e) => {
                    ev.eval(e, &focus).map_err(|e| rt("select", e))?;
                }
                Op::Text(_) => {}
            }
        }
        Ok(())
    }
}

fn text_value<'d>(ev: &mut Evaluator<'d, '_>, parts: &[TextPart], focus: &Focus<'d>) -> Result<String, XPathError> {
    let mut s = String::new();
    for p in parts {
        match p {
            TextPart::Lit(t) => s.push_str(t),
            TextPart::ValueOf(e) => {
                let v = ev.eval(e, focus)?;
                s.push_str(&v.iter().map(|i| i.string_value()).collect::<Vec<_>>().join(" "));
            }
        }
    }
    Ok(s)
}

fn eval_var<'d>(ev: &mut Evaluator<'d, '_>, v: &VarValue, focus: &Focus<'d>) -> Result<Seq<'d>, XPathError> {
    match v {
        VarValue::Select(e, t) => {
            let r = ev.eval(e, focus)?;
            match t {
                Some(t) => convert_to_type(r, t),
                None => Ok(r),
            }
        }
        VarValue::Body(body, t) => {
            let saved = ev.vars.len();
            let mut items = Vec::new();
            let r = exec_function(ev, body, focus, &mut items);
            ev.vars.truncate(saved);
            r?;
            match t {
                Some(t) => convert_to_type(items, t),
                None => {
                    let s: String = items.iter().map(|i| i.string_value()).collect();
                    Ok(vec![Item::Atomic(Atomic::Untyped(Rc::from(s.as_str())))])
                }
            }
        }
    }
}

/// Runs a function body: variables in scope, then the items it produces.
fn exec_function<'d>(ev: &mut Evaluator<'d, '_>, body: &[Op], focus: &Focus<'d>, out: &mut Seq<'d>) -> Result<(), XPathError> {
    for op in body {
        match op {
            Op::Var(name, v) => match eval_var(ev, v, focus) {
                Ok(value) => ev.push_var(name.clone(), value),
                Err(error) => ev.push_failed_var(name.clone(), error),
            },
            Op::Sequence(e) => out.extend(ev.eval(e, focus)?),
            // value-of and text construct text nodes, which atomize to untypedAtomic.
            Op::ValueOf(e) => {
                let v = ev.eval(e, focus)?;
                let s = v.iter().map(|i| i.string_value()).collect::<Vec<_>>().join(" ");
                out.push(Item::Atomic(Atomic::Untyped(Rc::from(s.as_str()))));
            }
            Op::Text(t) => out.push(Item::Atomic(Atomic::Untyped(Rc::from(t.as_str())))),
            Op::Choose(branches) => {
                for (test, b) in branches {
                    let take = match test {
                        None => true,
                        Some(t) => ev.eval_bool(t, focus)?,
                    };
                    if take {
                        exec_function(ev, b, focus, out)?;
                        break;
                    }
                }
            }
            Op::Check(_) | Op::Apply { .. } => return Err(XPathError::Unsupported("templates inside xsl:function".into())),
        }
    }
    Ok(())
}

struct RunHost<'p, 'd> {
    program: &'p CompiledSchematron,
    /// The program's documents, parsed for this run.
    documents: &'d HashMap<&'d str, roxmltree::Document<'d>>,
    globals: RefCell<HashMap<String, Rc<Seq<'d>>>>,
    in_progress: RefCell<HashSet<String>>,
    keys: RefCell<HashMap<String, Rc<HashMap<String, Vec<XNode<'d>>>>>>,
}

impl<'d> Host<'d> for RunHost<'_, 'd> {
    fn global(&self, ev: &mut Evaluator<'d, '_>, name: &str) -> Option<Result<Rc<Seq<'d>>, XPathError>> {
        if let Some(v) = self.globals.borrow().get(name) {
            return Some(Ok(v.clone()));
        }
        let (_, def) = self.program.globals.iter().rev().find(|(n, _)| &**n == name)?;
        if !self.in_progress.borrow_mut().insert(name.to_string()) {
            return Some(Err(XPathError::Dynamic(format!("circular global variable ${name}"))));
        }
        let saved = std::mem::take(&mut ev.vars);
        let saved_current = ev.current.take();
        let root = Focus::node(ev.root);
        let r = eval_var(ev, def, &root);
        ev.vars = saved;
        ev.current = saved_current;
        self.in_progress.borrow_mut().remove(name);
        Some(r.map(|v| {
            let v = Rc::new(v);
            self.globals.borrow_mut().insert(name.to_string(), v.clone());
            v
        }))
    }

    fn function(&self, ev: &mut Evaluator<'d, '_>, focus: &Focus<'d>, ns: &str, local: &str, args: Vec<Seq<'d>>) -> Option<Result<Seq<'d>, XPathError>> {
        if ns == fakt_xpath::FN_NS && local == "key" {
            return Some(self.key(ev, args));
        }
        if ns == fakt_xpath::FN_NS && (local == "document" || local == "doc") && args.len() == 1 {
            let mut out = Vec::new();
            for a in &args[0] {
                let name = a.string_value();
                match self.documents.get(name.as_str()) {
                    Some(d) => out.push(Item::Node(XNode::new(d.root()))),
                    None => return Some(Err(XPathError::Dynamic(format!("document '{name}' is not available")))),
                }
            }
            return Some(Ok(out));
        }
        let f = self.program.functions.get(&(ns.to_string(), local.to_string(), args.len()))?;
        Some((|| {
            let saved = std::mem::take(&mut ev.vars);
            let mut result = (|| {
                for ((name, t), v) in f.params.iter().zip(args) {
                    let v = match t {
                        Some(t) => convert_to_type(v, t)?,
                        None => v,
                    };
                    ev.push_var(name.clone(), v);
                }
                let mut out = Vec::new();
                exec_function(ev, &f.body, focus, &mut out)?;
                Ok(out)
            })();
            ev.vars = saved;
            if let (Ok(v), Some(t)) = (&result, &f.result) {
                result = convert_to_type(v.clone(), t);
            }
            result
        })())
    }
}

impl<'d> RunHost<'_, 'd> {
    fn key(&self, ev: &mut Evaluator<'d, '_>, args: Vec<Seq<'d>>) -> Result<Seq<'d>, XPathError> {
        if args.len() < 2 {
            return Err(XPathError::Unsupported("key() needs two arguments".into()));
        }
        let name = args[0].first().map(|i| i.string_value()).unwrap_or_default();
        let index = if let Some(ix) = self.keys.borrow().get(&name) {
            ix.clone()
        } else {
            let k = self.program.keys.get(&name).ok_or_else(|| XPathError::Dynamic(format!("unknown key {name}")))?;
            let root = Focus::node(ev.root);
            let mut ix: HashMap<String, Vec<XNode<'d>>> = HashMap::new();
            for n in fakt_xpath::eval::nodes_of(ev.eval(&k.pattern, &root)?)? {
                for v in ev.eval(&k.use_, &Focus::node(n))? {
                    ix.entry(v.string_value()).or_default().push(n);
                }
            }
            let ix = Rc::new(ix);
            self.keys.borrow_mut().insert(name, ix.clone());
            ix
        };
        let mut out: Vec<XNode<'d>> = Vec::new();
        for v in &args[1] {
            if let Some(nodes) = index.get(&v.string_value()) {
                out.extend(nodes.iter().copied());
            }
        }
        fakt_xpath::eval::sort_dedup(&mut out);
        Ok(out.into_iter().map(Item::Node).collect())
    }
}

/// Writes out the bracketed unions of a match pattern: `(a|b)/c` is `a/c | b/c`. Left as parsed, a
/// bracketed step is matched as a selection from the document root, and `(a|b)` alone selects nothing there:
/// its rules would never run.
fn without_brackets(e: Expr) -> Expr {
    use fakt_xpath::ast::Step;
    match e {
        Expr::Seq(mut v) if v.len() == 1 => without_brackets(v.remove(0)),
        Expr::Union(a, b) => Expr::Union(Box::new(without_brackets(*a)), Box::new(without_brackets(*b))),
        Expr::Path(PathStart::Relative, mut steps) => {
            if !matches!(steps.first(), Some(Step::Filter { preds, .. }) if preds.is_empty()) {
                return Expr::Path(PathStart::Relative, steps);
            }
            let Step::Filter { primary, .. } = steps.remove(0) else { unreachable!() };
            followed_by(without_brackets(*primary), &steps)
        }
        other => other,
    }
}

/// `head/steps`, for each path of the union `head`.
fn followed_by(head: Expr, steps: &[fakt_xpath::ast::Step]) -> Expr {
    use fakt_xpath::ast::Step;
    match head {
        _ if steps.is_empty() => head,
        Expr::Union(a, b) => Expr::Union(Box::new(followed_by(*a, steps)), Box::new(followed_by(*b, steps))),
        Expr::Path(start, mut first) => {
            first.extend_from_slice(steps);
            Expr::Path(start, first)
        }
        other => {
            let mut all = vec![Step::Filter { primary: Box::new(other), preds: Vec::new() }];
            all.extend_from_slice(steps);
            Expr::Path(PathStart::Relative, all)
        }
    }
}

/// Local names the last step of a pattern requires, or `None` if it can match any name.
fn last_step_names(p: &Expr) -> Option<Vec<Rc<str>>> {
    use fakt_xpath::ast::{NodeTest, Step};
    match p {
        Expr::Union(a, b) => {
            let mut x = last_step_names(a)?;
            x.extend(last_step_names(b)?);
            Some(x)
        }
        Expr::Path(_, steps) => match steps.last() {
            Some(Step::Axis { test: NodeTest::Name(nt), .. }) => nt.local.clone().map(|l| vec![l]),
            Some(Step::Axis { test: NodeTest::Element(Some(nt)) | NodeTest::Attribute(Some(nt)), .. }) => nt.local.clone().map(|l| vec![l]),
            _ => None,
        },
        _ => None,
    }
}

/// XSLT pattern matching, from the last step back to the first. Predicates run only for the nodes being
/// tested, as in an XSLT processor, so an error in one rule's predicate cannot affect unrelated nodes.
fn pattern_matches<'d>(ev: &mut Evaluator<'d, '_>, p: &Expr, n: XNode<'d>, cache: &SelectionCache) -> Result<bool, XPathError> {
    use fakt_xpath::ast::{Axis, NodeTest, Step};
    match p {
        Expr::Union(a, b) => Ok(pattern_matches(ev, a, n, cache)? || pattern_matches(ev, b, n, cache)?),
        Expr::Path(start, steps) => {
            // Only the unfiltered descendant-or-self::node() inserted for //
            // can be reduced to an ancestor walk without evaluating a test.
            if steps.iter().all(|s| match s {
                Step::Axis { axis: Axis::Child | Axis::Attribute, .. } => true,
                Step::Axis { axis: Axis::DescendantOrSelf, test: NodeTest::AnyNode, preds } => preds.is_empty(),
                _ => false,
            }) {
                match_steps(ev, *start, steps, n)
            } else {
                selection_contains(ev, p, n, cache)
            }
        }
        Expr::ContextItem => Ok(true),
        _ => selection_contains(ev, p, n, cache),
    }
}

fn selection_contains<'d>(ev: &mut Evaluator<'d, '_>, p: &Expr, n: XNode<'d>, cache: &SelectionCache) -> Result<bool, XPathError> {
    let key = p as *const Expr as usize;
    let cached = cache.0.borrow().get(&key).cloned();
    let set = match cached {
        Some(s) => s,
        None => {
            let sel = pattern_to_selection(p.clone());
            let root = Focus::node(ev.root);
            let nodes = fakt_xpath::eval::nodes_of(ev.eval(&sel, &root)?)?;
            let s = Rc::new(nodes.iter().map(|n| n.order_key()).collect::<HashSet<_>>());
            cache.0.borrow_mut().insert(key, s.clone());
            s
        }
    };
    Ok(set.contains(&n.order_key()))
}

fn match_steps<'d>(ev: &mut Evaluator<'d, '_>, start: PathStart, steps: &[fakt_xpath::ast::Step], n: XNode<'d>) -> Result<bool, XPathError> {
    use fakt_xpath::ast::{Axis, Step};
    let Some((last, rest)) = steps.split_last() else {
        return Ok(match start {
            PathStart::Root => n.node.parent().is_none() && !n.is_attribute(),
            PathStart::RootDescendants | PathStart::Relative => true,
        });
    };
    let Step::Axis { axis, test, preds } = last else { unreachable!() };
    if *axis == Axis::DescendantOrSelf {
        // `a//b`: some ancestor-or-self of the current node must match what precedes.
        let mut cur = Some(n);
        while let Some(c) = cur {
            if match_steps(ev, start, rest, c)? {
                return Ok(true);
            }
            cur = c.parent();
        }
        return Ok(false);
    }
    if !fakt_xpath::eval::node_test(&n, test, *axis) || (*axis == Axis::Attribute) != n.is_attribute() {
        return Ok(false);
    }
    // A node reached by the child axis must have a parent, the root itself is never a child.
    let Some(parent) = n.parent() else { return Ok(false) };
    if !preds.is_empty() && !predicates_hold(ev, parent, *axis, test, preds, n)? {
        return Ok(false);
    }
    match (rest.is_empty(), start) {
        (true, PathStart::Relative) | (true, PathStart::RootDescendants) => Ok(true),
        (true, PathStart::Root) => Ok(parent.node.parent().is_none() && !parent.is_attribute()),
        (false, _) => match_steps(ev, start, rest, parent),
    }
}

fn predicates_hold<'d>(
    ev: &mut Evaluator<'d, '_>,
    parent: XNode<'d>,
    axis: fakt_xpath::ast::Axis,
    test: &fakt_xpath::ast::NodeTest,
    preds: &[Expr],
    n: XNode<'d>,
) -> Result<bool, XPathError> {
    // First try each predicate on the node alone; fall back to positions when one yields a number.
    let lone = Focus::node(n);
    let mut positional = false;
    for p in preds {
        let v = ev.eval(p, &lone)?;
        if v.len() == 1 && matches!(&v[0], Item::Atomic(a) if a.is_numeric()) {
            positional = true;
            break;
        }
        if !fakt_xpath::ebv(&v)? {
            return Ok(false);
        }
    }
    if !positional {
        return Ok(true);
    }
    let step = fakt_xpath::ast::Step::Axis { axis, test: test.clone(), preds: preds.to_vec() };
    let e = Expr::Path(PathStart::Relative, vec![step]);
    let sel = ev.eval(&e, &Focus::node(parent))?;
    Ok(sel.iter().any(|i| matches!(i, Item::Node(x) if *x == n)))
}

/// The literal names passed to `document()` or `doc()` anywhere in the stylesheet.
fn document_references(xslt: &str) -> Vec<String> {
    let mut out = Vec::new();
    for func in ["document(", "doc("] {
        let mut rest = xslt;
        while let Some(i) = rest.find(func) {
            let before = rest[..i].chars().last();
            rest = &rest[i + func.len()..];
            if before.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == ':') {
                continue;
            }
            let t = rest.trim_start();
            let Some(q) = t.chars().next().filter(|c| *c == '\'' || *c == '"') else { continue };
            if let Some(end) = t[1..].find(q) {
                let name = t[1..1 + end].to_string();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// The end of an attribute value template's expression: its closing `}`, skipping string literals.
fn avt_expr_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '}') => return Some(i),
            _ => {}
        }
    }
    None
}
