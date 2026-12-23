//! What a validation found, made ready to show: short messages, the place of each in the text, the most
//! serious first. A large invoice can have ten thousand findings, so texts they share are kept once.

use fakt_core::Severity;
use fakt_core::registry::RuleSetVersions;
use fakt_core::report::{RULES_NOT_RUN_CODE, ValidationIssue, ValidationLayer, ValidationReport};
use fakt_editor::{Level, Mark};
use roxmltree::{Document, Node, NodeId};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    /// The rule's ID.
    pub code: Arc<str>,
    /// The validator's text on one line, without the rule ID in front.
    pub message: Arc<str>,
    /// `cac:Party › cbc:EndpointID › @schemeID`; empty when the finding is about no element.
    pub element: Arc<str>,
    /// Its place in the text that was validated: the attribute, or the element's start tag.
    pub range: Option<Range<usize>>,
    /// The line of that place, from 1.
    pub line: Option<usize>,
    pub layer: ValidationLayer,
    /// The validator's own text.
    pub original: Arc<str>,
    pub location: Arc<str>,
    /// [`Finding::location`], or in words what the finding is about when that is no element.
    pub context: Arc<str>,
    pub artefact: Arc<str>,
    pub test: Arc<str>,
    pub source: Arc<str>,
    pub role: Arc<str>,
    pub guidance: Arc<str>,
}

#[derive(Debug, Default)]
pub struct Findings {
    /// Errors, then warnings; each in the order the rules reported them.
    pub items: Vec<Finding>,
    pub errors: usize,
    pub warnings: usize,
    /// The rule set the invoice was checked with; empty when none applied.
    pub rules: String,
    /// The XML does not match its schema, so its business rules were not checked.
    pub rules_not_run: bool,
}

impl Findings {
    /// `text` is the text `report` is about. `None` soon after `stop` says so.
    pub fn new(report: &ValidationReport, text: &str, stop: &dyn Fn() -> bool) -> Option<Findings> {
        let mut texts = Texts::default();
        let mut lines = vec![0usize];
        lines.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: u32::MAX, ..Default::default() };
        let parsed = Document::parse_with_options(text, options);
        let mut places = parsed.as_ref().ok().map(Places::new);
        let broken = parsed.as_ref().err().map(|e| broken_at(text, &lines, e.pos()));

        let mut findings = Findings {
            rules: RuleSetVersions::of(report).map(|r| r.used_name()).unwrap_or_default(),
            rules_not_run: report.issues().iter().any(|i| i.code == RULES_NOT_RUN_CODE),
            ..Findings::default()
        };
        for level in [Level::Error, Level::Warning] {
            for issue in report.issues() {
                if stop() {
                    return None;
                }
                let of = match issue.severity {
                    Severity::Error | Severity::Fatal => Level::Error,
                    Severity::Warning => Level::Warning,
                    // Notes about the run itself, not about the invoice.
                    Severity::Info | Severity::Ok => continue,
                };
                if of != level {
                    continue;
                }
                let target = Target::of(issue);
                let range = match (&target, &mut places) {
                    (Some(t), Some(places)) => places.range(&issue.location, t.attribute.as_deref()),
                    (None, _) if issue.layer == ValidationLayer::Xml => broken.clone(),
                    _ => None,
                };
                let element = target.map(|t| t.breadcrumb()).unwrap_or_default();
                let role = if issue.details.role.to_ascii_lowercase().starts_with("fatal") { "ERROR" } else { &issue.details.role };
                findings.items.push(Finding {
                    level,
                    line: range.as_ref().map(|r| lines.partition_point(|s| *s <= r.start)),
                    range,
                    code: texts.keep(&issue.code),
                    message: texts.keep(&clean_message(&issue.code, &issue.message)),
                    element: texts.keep(&element),
                    layer: issue.layer,
                    original: texts.keep(&issue.message),
                    context: texts.keep(&issue.display_location()),
                    location: texts.keep(&issue.location),
                    artefact: texts.keep(&issue.artefact),
                    test: texts.keep(&issue.details.test),
                    source: texts.keep(&issue.details.source_location),
                    role: texts.keep(role),
                    guidance: texts.keep(&issue.guidance),
                });
            }
            match level {
                Level::Error => findings.errors = findings.items.len(),
                Level::Warning => findings.warnings = findings.items.len() - findings.errors,
            }
        }
        findings.items.shrink_to_fit();
        Some(findings)
    }

    /// The places of the findings, for the editor to show and move with the text.
    pub fn marks(&self) -> Vec<Mark> {
        self.items.iter().enumerate().filter_map(|(id, f)| Some(Mark { range: f.range.clone()?, level: f.level, id })).collect()
    }
}

impl Finding {
    /// Which part of the checking it comes from, as the Java app names it.
    pub fn set(&self) -> &'static str {
        use ValidationLayer::*;
        match self.layer {
            Input | Xml => "Input & XML structure",
            Ddd => "Invoice profile detection",
            Phive => "Invoice profile rules",
            FrCtc | FrRfeXsd | FrRfeProfile | FrRfe | FrRfeExtended | FrRfeWarning => "FR CTC",
            Kaltblut | Mustang => "Factur-X PDF container",
            Save => "Save operation",
        }
    }

    /// The finding with everything the validator said, for the clipboard.
    pub fn to_text(&self) -> String {
        let severity = match self.level {
            Level::Error => "Error",
            Level::Warning => "Warning",
        };
        let mut text = format!("[{severity}] {} / {}", self.layer.display_label(), self.code);
        for (label, value) in [
            ("Validation set", self.set()),
            ("Description", &self.original),
            ("Element / context", &self.context),
            ("Raw location", &self.location),
            ("Rule artefact", &self.artefact),
            ("Validator test", &self.test),
            ("Source document", &self.source),
            ("Validator flag / role", &self.role),
            ("Expected / allowed values", &self.guidance),
        ] {
            if !value.trim().is_empty() {
                text += &format!("\n{label}: {value}");
            }
        }
        text
    }
}

/// Equal texts, once.
#[derive(Default)]
struct Texts(HashSet<Arc<str>>);

impl Texts {
    fn keep(&mut self, text: &str) -> Arc<str> {
        if let Some(kept) = self.0.get(text) {
            return kept.clone();
        }
        let kept: Arc<str> = text.into();
        self.0.insert(kept.clone());
        kept
    }
}

/// One line, without a leading `[rule]-` or `rule :` that only repeats the rule ID beside it.
fn clean_message(code: &str, message: &str) -> String {
    let code = code.trim();
    let mut message = message.trim();
    if !code.is_empty()
        && let Some(rest) = message.strip_prefix('[').and_then(|m| m.strip_prefix(code)).and_then(|m| m.strip_prefix(']'))
    {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('-').unwrap_or(rest).trim_start();
        if !rest.is_empty() {
            message = rest;
        }
    }
    let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((lead, rest)) = message.split_once(": ")
        && !code.is_empty()
        && !rest.is_empty()
        && lead.starts_with(|c: char| c.is_ascii_alphabetic())
        && lead.trim_end().bytes().all(|b| b.is_ascii_alphanumeric() || b"_-/".contains(&b))
    {
        let id = |s: &str| s.trim().replace('/', "_").to_uppercase();
        let (lead, code) = (id(lead), id(code));
        if lead == code || code.starts_with(&format!("{lead}_")) || lead.starts_with(&format!("{code}_")) {
            return rest.to_string();
        }
    }
    message
}

/// What a finding with an XPath is about.
struct Target {
    /// The last steps of the path, as the validator wrote them.
    crumbs: Vec<String>,
    attribute: Option<String>,
}

impl Target {
    fn of(issue: &ValidationIssue) -> Option<Target> {
        let path = issue.location.trim();
        if !path.starts_with('/') {
            return None;
        }
        let (mut crumbs, mut attribute) = (vec![], None);
        for step in steps(path) {
            if let Some(name) = step.name.strip_prefix('@') {
                attribute = Some(name.to_string());
            } else {
                crumbs.push(step.name.trim_start_matches("*:").trim_start_matches(':').to_string());
            }
        }
        if crumbs.is_empty() {
            return None;
        }
        crumbs.drain(..crumbs.len().saturating_sub(2));
        let attribute = attribute.or_else(|| only_attribute(&issue.details.test));
        Some(Target { crumbs, attribute })
    }

    fn breadcrumb(&self) -> String {
        let attribute = self.attribute.as_ref().map(|a| format!("@{a}"));
        self.crumbs.iter().cloned().chain(attribute).collect::<Vec<_>>().join(" \u{203a} ")
    }
}

/// The one attribute a validator's test looks at (`@schemeID` in a code list check), if it is only one.
fn only_attribute(test: &str) -> Option<String> {
    let mut found: Option<&str> = None;
    for (i, _) in test.match_indices('@') {
        let rest = &test[i + 1..];
        let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || b"_.-".contains(b)).count();
        let name = &rest[..len];
        if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            continue;
        }
        if found.is_some_and(|f| f != name) {
            return None;
        }
        found = Some(name);
    }
    found.map(str::to_string)
}

struct Step<'a> {
    name: &'a str,
    /// From 1.
    index: usize,
    /// Where the step ends in its path.
    end: usize,
}

/// The steps of a path like `/ubl:Invoice[1]/cbc:ID[1]/@schemeID`. A `/` inside `[ ]` is no step.
fn steps(path: &str) -> impl Iterator<Item = Step<'_>> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            if from >= path.len() {
                return None;
            }
            let mut depth = 0;
            let end = path[from..].bytes().position(|b| {
                depth += (b == b'[') as i32 - (b == b']') as i32;
                b == b'/' && depth <= 0
            });
            let end = end.map_or(path.len(), |k| from + k);
            let step = &path[from..end];
            from = end + 1;
            if step.trim().is_empty() {
                continue;
            }
            let (name, predicate) = step.split_once('[').unwrap_or((step, "1"));
            return Some(Step { name: name.trim(), index: predicate.trim_end_matches(']').parse().unwrap_or(1), end });
        }
    })
}

/// Finds the elements that paths name. Findings of one invoice share most of their paths, so what a
/// path's beginning led to is kept.
struct Places<'a, 'd> {
    doc: &'a Document<'d>,
    known: HashMap<String, Option<NodeId>>,
    /// The child elements of a parent by namespace and name, and by name alone, each list in the text's order.
    children: HashMap<NodeId, HashMap<(Name<'a>, &'a str), Vec<NodeId>>>,
}

#[derive(PartialEq, Eq, Hash)]
enum Name<'a> {
    In(Option<&'a str>),
    Any,
}

impl<'a, 'd> Places<'a, 'd> {
    fn new(doc: &'a Document<'d>) -> Self {
        Places { doc, known: HashMap::new(), children: HashMap::new() }
    }

    fn element(&mut self, path: &str) -> Option<Node<'a, 'd>> {
        let mut node = self.doc.root();
        for step in steps(path) {
            if step.name.starts_with('@') || step.name.contains('(') {
                break;
            }
            let so_far = &path[..step.end];
            let next = match self.known.get(so_far) {
                Some(known) => *known,
                None => {
                    let found = self.child(node, &step).map(|n| n.id());
                    self.known.insert(so_far.to_string(), found);
                    found
                }
            };
            node = self.doc.get_node(next?)?;
        }
        node.is_element().then_some(node)
    }

    fn range(&mut self, path: &str, attribute: Option<&str>) -> Option<Range<usize>> {
        let node = self.element(path.trim())?;
        let local = attribute.map(|a| a.rsplit(':').next().unwrap_or(a));
        if let Some(a) = local.and_then(|name| node.attributes().find(|a| a.name() == name)) {
            return Some(a.range());
        }
        let start = node.range().start;
        Some(start..start + start_tag(&self.doc.input_text()[start..]))
    }

    /// The child of `node` a step names: by its namespace, or by its name alone when the validator wrote a
    /// prefix the document does not use.
    fn child(&mut self, node: Node<'a, 'd>, step: &Step) -> Option<Node<'a, 'd>> {
        let doc = self.doc;
        let (prefix, local) = step.name.split_once(':').map_or((None, step.name), |(p, l)| (Some(p), l));
        let scope = if node.is_root() { doc.root_element() } else { node };
        let namespace = match prefix {
            Some("") => scope.lookup_namespace_uri(None).or_else(|| doc.root_element().tag_name().namespace()),
            Some(p) => scope.lookup_namespace_uri(Some(p)),
            None => None,
        };
        let children = self.children.entry(node.id()).or_insert_with(|| {
            let mut names: HashMap<_, Vec<NodeId>> = HashMap::new();
            for c in node.children().filter(Node::is_element) {
                let name = c.tag_name();
                names.entry((Name::In(name.namespace()), name.name())).or_default().push(c.id());
                names.entry((Name::Any, name.name())).or_default().push(c.id());
            }
            names
        });
        let nth = |name: Name| children.get(&(name, local))?.get(step.index.max(1) - 1).copied();
        let exact = prefix.and_then(|_| nth(Name::In(namespace)));
        doc.get_node(exact.or_else(|| nth(Name::Any))?)
    }
}

/// The length of the start tag `text` begins with, or of its first line when it goes over several.
fn start_tag(text: &str) -> usize {
    let mut quote = None;
    for (i, b) in text.bytes().enumerate() {
        match (quote, b) {
            (_, b'\r' | b'\n') => return i,
            (Some(q), b) if q == b => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return i + 1,
            _ => {}
        }
    }
    text.len()
}

/// The rest of the line where the parser stopped.
fn broken_at(text: &str, lines: &[usize], at: roxmltree::TextPos) -> Range<usize> {
    let row = (at.row as usize).clamp(1, lines.len());
    let from = lines[row - 1];
    let line = text[from..].split('\n').next().unwrap_or("").trim_end_matches('\r');
    let start = line.char_indices().nth((at.col as usize).saturating_sub(1)).map_or(line.len(), |(i, _)| i);
    // A long line would be marked to its end, far out of sight.
    let end = line[start..].char_indices().nth(80).map_or(line.len(), |(i, _)| start + i);
    from + start..from + end
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_core::report::IssueDetails;

    fn report(issues: &[(Severity, &str, &str, &str, &str)]) -> ValidationReport {
        let mut r = ValidationReport::new();
        for (severity, code, message, location, test) in issues {
            let details = IssueDetails { test: test.to_string(), role: "FATAL_ERROR".into(), ..IssueDetails::default() };
            r.add_full(*severity, ValidationLayer::Phive, code, message, location, "rules.xslt", details);
        }
        r
    }

    const TEXT: &str = "<Invoice xmlns='urn:i' xmlns:c='urn:c'>\r\n  <c:ID schemeID='x>y'>1</c:ID>\r\n  <c:ID\r\n    a='1'>2</c:ID>\r\n</Invoice>";

    #[test]
    fn findings_have_their_place_and_the_serious_ones_come_first() {
        let f = Findings::new(
            &report(&[
                (Severity::Warning, "W", "[W]- careful", "/:Invoice[1]/c:ID[2]", ""),
                (Severity::Info, "I", "note", "x.xml", ""),
                (Severity::Fatal, "BR-1", "BR-1: a\n  b", "/other:Invoice[1]/c:ID[1]", "@schemeID = 'a' or @schemeID"),
                (Severity::Error, "E", "gone", "/:Invoice[1]/c:Name[1]", ""),
                (Severity::Error, "E", "no place", "x.xml", ""),
            ]),
            TEXT,
            &|| false,
        )
        .unwrap();
        let seen: Vec<_> = f.items.iter().map(|i| (&*i.code, &*i.message, i.line, i.range.clone().map(|r| &TEXT[r]), &*i.element)).collect();
        assert_eq!(
            seen,
            [
                ("BR-1", "a b", Some(2), Some("schemeID='x>y'"), "other:Invoice \u{203a} c:ID \u{203a} @schemeID"),
                ("E", "gone", None, None, "Invoice \u{203a} c:Name"),
                ("E", "no place", None, None, ""),
                ("W", "careful", Some(3), Some("<c:ID"), "Invoice \u{203a} c:ID"),
            ]
        );
        assert_eq!((f.errors, f.warnings), (3, 1));
        assert_eq!(f.marks().iter().map(|m| m.id).collect::<Vec<_>>(), [0, 3]);
        let copied = f.items[0].to_text();
        assert!(copied.starts_with("[Error] PHIVE / BR-1\n") && copied.contains("Description: BR-1: a\n  b\n") && copied.ends_with("flag / role: ERROR"), "{copied}");
    }

    #[test]
    fn broken_xml_is_marked_where_the_parser_stopped() {
        let text = "<a>\r\n  é<b></c>\r\n</a>";
        let report = fakt_core::validate::validate_xml(text.as_bytes(), "x.xml", Default::default(), "");
        let f = Findings::new(&report, text, &|| false).unwrap();
        assert_eq!((f.errors, &*f.items[0].code, f.items[0].line), (1, "XML-MALFORMED", Some(2)));
        let at = &text[f.items[0].range.clone().unwrap()];
        assert!(at.ends_with("</c>") || at == "c>" || at == ">", "{at:?}");
        for text in ["", "<", "<a", "<a>\n\n\n", "é<"] {
            let report = fakt_core::validate::validate_xml(text.as_bytes(), "x.xml", Default::default(), "");
            assert_eq!(Findings::new(&report, text, &|| false).unwrap().errors, 1, "{text:?}");
        }
    }

    #[test]
    fn messages_lose_the_repeated_rule_id() {
        assert_eq!(clean_message("BR-01", "[BR-01]-An invoice\n shall"), "An invoice shall");
        assert_eq!(clean_message("PEPPOL-EN16931-R010", "Buyer: must"), "Buyer: must");
        assert_eq!(clean_message("BR-FR-05_BT-22", "BR-FR-05/BT-22 : Le motif"), "Le motif");
        assert_eq!(clean_message("X", "[X]"), "[X]");
        assert_eq!(clean_message("", "a : b"), "a : b");
    }

    #[test]
    fn a_step_may_hold_a_path() {
        let s: Vec<_> = steps("/*:a[namespace-uri()='http://x/y'][2]//b[3]/@c").map(|s| (s.name, s.index)).collect();
        assert_eq!(s, [("*:a", 1), ("b", 3), ("@c", 1)]);
    }
}
