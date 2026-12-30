//! What a validation found, made ready to show: short messages, the place of each in the text, the most
//! serious first. A large invoice can have ten thousand findings, so texts they share are kept once.

use fakt_core::Severity;
use fakt_core::report::{RULES_NOT_RUN_CODE, ValidationIssue, ValidationLayer, ValidationReport};
use fakt_editor::view::Ghost;
use fakt_editor::{Level, Mark};
use fakt_views::findings::{self, Groups, ValidationSet};
use fakt_views::validation::message;
use fakt_views::{Language, elements, ghosts};
use roxmltree::{Document, Node, NodeId};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Finding {
    /// Which of the report's it is.
    issue: usize,
    pub level: Level,
    pub set: ValidationSet,
    /// The validator's text on one line, without the rule ID in front.
    pub message: Arc<str>,
    /// The element's name in EN 16931, or its place such as `cac:Party › cbc:EndpointID`; "—" when the finding
    /// is about no element.
    pub element: Arc<str>,
    /// Its place in the text that was validated: the attribute, or the element's start tag. Of a missing
    /// element, where it belongs.
    pub range: Option<Range<usize>>,
    /// The line of that place, from 1.
    pub line: Option<usize>,
    /// The missing element it is about, such as `<cbc:EndpointID>`.
    pub missing: Option<Arc<str>>,
}

/// The findings of one validation set, one after the other among [`Findings::items`].
#[derive(Debug, Clone)]
pub struct Set {
    pub items: Range<usize>,
    pub group: findings::Group,
}

#[derive(Debug, Default, Clone)]
pub struct Findings {
    pub report: ValidationReport,
    /// Set by set, the sets with errors first; in each the errors, then the warnings, in the order the rules
    /// reported them.
    pub items: Vec<Finding>,
    pub sets: Vec<Set>,
    pub errors: usize,
    pub warnings: usize,
    /// The XML does not match its schema, so its business rules were not checked.
    pub rules_not_run: bool,
    /// What is missing, as the text shows it, with the reasons in `language`.
    pub ghosts: Vec<Ghost>,
    pub language: Language,
}

impl Findings {
    /// `text` is the text `report` is about. `None` soon after `stop` says so.
    pub fn new(report: ValidationReport, text: &str, lang: Language, stop: &dyn Fn() -> bool) -> Option<Findings> {
        let mut texts = Texts::default();
        let mut lines = vec![0usize];
        lines.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: u32::MAX, ..Default::default() };
        let parsed = Document::parse_with_options(text, options);
        let mut places = parsed.as_ref().ok().map(Places::new);
        let broken = parsed.as_ref().err().map(|e| broken_at(text, &lines, e.pos()));
        let source = ghosts::Source::new(text);

        let groups = Groups::new(&report);
        let mut found = Findings {
            errors: report.blocking_count(),
            warnings: report.warning_count(),
            rules_not_run: report.issues().iter().any(|i| i.code == RULES_NOT_RUN_CODE),
            ghosts: what_is_missing(&source, &groups, &report, lang),
            language: lang,
            items: Vec::with_capacity(groups.actionable.len()),
            ..Findings::default()
        };
        for group in groups.visible(None) {
            let from = found.items.len();
            for &i in &group.indices {
                if stop() {
                    return None;
                }
                let issue = &report.issues()[i];
                let missing = source.find(issue);
                let range = match &missing {
                    Some(m) => Some(m.offset..m.offset),
                    None if Target::of(issue).is_none() => broken.clone().filter(|_| issue.layer == ValidationLayer::Xml),
                    None => places.as_mut().and_then(|p| p.range(&issue.location, Target::of(issue)?.attribute.as_deref())),
                };
                found.items.push(Finding {
                    issue: i,
                    level: if issue.severity == Severity::Warning { Level::Warning } else { Level::Error },
                    set: group.set,
                    line: match &missing {
                        Some(m) => Some(m.line_before),
                        None => range.as_ref().map(|r| lines.partition_point(|s| *s <= r.start)),
                    },
                    range,
                    message: texts.keep(&clean_message(&issue.code, &message(lang, issue))),
                    element: texts.keep(&source.column(lang, issue)),
                    missing: missing.map(|m| texts.keep(&m.tag)),
                });
            }
            found.sets.push(Set { items: from..found.items.len(), group: group.clone() });
        }
        found.report = report;
        Some(found)
    }

    /// What the validator said of finding `i`.
    pub fn issue(&self, i: usize) -> &ValidationIssue {
        &self.report.issues()[self.items[i].issue]
    }

    /// The places of the findings, for the editor to show and move with the text. What is missing has none
    /// to be marked.
    pub fn marks(&self) -> Vec<Mark> {
        let there = self.items.iter().enumerate().filter(|(_, f)| f.missing.is_none());
        there.filter_map(|(id, f)| Some(Mark { range: f.range.clone()?, level: f.level, id })).collect()
    }

    /// Says what the app itself wrote, and the names of the elements, in another language. `text` is the one that
    /// was validated.
    pub fn translate(&mut self, lang: Language, text: &str) {
        let mut texts = Texts::default();
        for finding in &mut self.items {
            let issue = &self.report.issues()[finding.issue];
            finding.message = texts.keep(&clean_message(&issue.code, &message(lang, issue)));
            if let Some(element) = elements::column_in(self.language, lang, &finding.element) {
                finding.element = texts.keep(&element);
            }
        }
        self.ghosts = what_is_missing(&ghosts::Source::new(text), &Groups::new(&self.report), &self.report, lang);
        self.language = lang;
    }
}

fn what_is_missing(source: &ghosts::Source, groups: &Groups, report: &ValidationReport, lang: Language) -> Vec<Ghost> {
    let of = |g: ghosts::Ghost| Ghost {
        line: g.missing.line_before,
        indent: g.missing.indent,
        tag: g.missing.tag,
        reason: g.reason,
        level: if g.warning { Level::Warning } else { Level::Error },
        scope: g.missing.scope,
    };
    source.lines(lang, groups.actionable.iter().map(|i| &report.issues()[*i])).into_iter().map(of).collect()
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
    attribute: Option<String>,
}

impl Target {
    fn of(issue: &ValidationIssue) -> Option<Target> {
        let path = issue.location.trim();
        if !path.starts_with('/') {
            return None;
        }
        let (mut is_element, mut attribute) = (false, None);
        for step in steps(path) {
            match step.name.strip_prefix('@') {
                Some(name) => attribute = Some(name.to_string()),
                None => is_element = true,
            }
        }
        is_element.then(|| Target { attribute: attribute.or_else(|| only_attribute(&issue.details.test)) })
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
    /// The namespace, where the step names it in a predicate instead of by a prefix.
    namespace: Option<&'a str>,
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
            let (name, predicates) = step.split_once('[').unwrap_or((step, ""));
            let mut found = Step { name: name.trim(), namespace: None, index: 1, end };
            // `*:Name[namespace-uri()='urn:x'][2]`: the last number is the place.
            for predicate in predicates.split('[').map(|p| p.trim().trim_end_matches(']').trim()) {
                if let Ok(index) = predicate.parse() {
                    found.index = index;
                } else if let Some(uri) = predicate.strip_prefix("namespace-uri()").and_then(|p| p.trim_start().strip_prefix('=')) {
                    found.namespace = Some(uri.trim().trim_matches(['\'', '"']));
                }
            }
            return Some(found);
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
            Some("*") => step.namespace,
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
        let has_namespace = prefix.is_some_and(|p| p != "*" || step.namespace.is_some());
        let exact = if has_namespace { nth(Name::In(namespace)) } else { None };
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

    fn found(report: ValidationReport, text: &str) -> Findings {
        Findings::new(report, text, Language::En, &|| false).unwrap()
    }

    #[test]
    fn findings_have_their_place_and_the_serious_ones_come_first() {
        let f = found(
            report(&[
                (Severity::Warning, "W", "[W]- careful", "/:Invoice[1]/c:ID[2]", ""),
                (Severity::Info, "I", "note", "x.xml", ""),
                (Severity::Fatal, "BR-1", "BR-1: a\n  b", "/other:Invoice[1]/c:ID[1]", "@schemeID = 'a' or @schemeID"),
                (Severity::Error, "E", "gone", "/:Invoice[1]/c:Name[1]", ""),
                (Severity::Error, "E", "no place", "x.xml", ""),
            ]),
            TEXT,
        );
        let seen: Vec<_> =
            f.items.iter().enumerate().map(|(i, x)| (&*f.issue(i).code, &*x.message, x.line, x.range.clone().map(|r| &TEXT[r]), &*x.element)).collect();
        assert_eq!(
            seen,
            [
                ("BR-1", "a b", Some(2), Some("schemeID='x>y'"), "BT-1 Invoice number · @schemeID"),
                ("E", "gone", None, None, "Invoice \u{203a} c:Name"),
                ("E", "no place", None, None, "—"),
                ("W", "careful", Some(3), Some("<c:ID"), "BT-1 Invoice number"),
            ]
        );
        assert_eq!((f.errors, f.warnings, f.sets.len()), (3, 1, 1));
        assert_eq!(f.marks().iter().map(|m| m.id).collect::<Vec<_>>(), [0, 3]);
    }

    #[test]
    fn sets_with_errors_come_first_and_a_missing_element_has_a_line_of_its_own() {
        let mut r = ValidationReport::new();
        r.add(Severity::Warning, ValidationLayer::Input, "I", "odd", "");
        r.add(Severity::Error, ValidationLayer::Phive, "BR-04", "An Invoice shall have an Invoice type code (BT-3).", "/Invoice[1]");
        r.add(Severity::Error, ValidationLayer::FrCtc, "F", "bad", "/Invoice[1]/cbc:ID[1]");
        r.add(Severity::Warning, ValidationLayer::Phive, "P", "bad", "/Invoice[1]/cbc:ID[1]");
        let text = "<Invoice xmlns:cbc='c'>\n  <cbc:ID>1</cbc:ID>\n  <cbc:IssueDate/>\n  <cbc:Note/>\n</Invoice>";
        let f = found(r, text);
        let seen: Vec<_> = f.items.iter().enumerate().map(|(i, x)| (&*f.issue(i).code, x.line, x.missing.as_deref())).collect();
        assert_eq!(seen, [("BR-04", Some(4), Some("<cbc:InvoiceTypeCode>")), ("P", Some(2), None), ("F", Some(2), None), ("I", None, None)]);
        assert_eq!(f.sets.iter().map(|s| (s.items.clone(), s.group.errors, s.group.warnings)).collect::<Vec<_>>(), [(0..2, 1, 1), (2..3, 1, 0), (3..4, 0, 1)]);
        assert_eq!(f.marks().iter().map(|m| m.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!((f.ghosts.len(), f.ghosts[0].line, &*f.ghosts[0].tag), (1, 4, "<cbc:InvoiceTypeCode>"));
        let mut french = f.clone();
        french.translate(Language::Fr, text);
        assert!(french.ghosts[0].reason != f.ghosts[0].reason && french.ghosts[0].line == 4);
        assert_eq!([&*f.items[0].element, &*french.items[0].element], ["BT-3 Invoice type code", "BT-3 Code de type de facture"]);
        french.translate(Language::En, text);
        assert_eq!([&f.items[0].element, &f.ghosts[0].reason.as_str().into()], [&french.items[0].element, &french.ghosts[0].reason.as_str().into()]);
    }

    /// A line is one of the file, however it is shown. Java's editor writes XML anew, with the root element
    /// behind the declaration, and then counts one less; `tools/line-parity` compares the two.
    #[test]
    fn lines_are_those_of_the_file() {
        let issues = [(Severity::Error, "A", "bad", "/:Invoice[1]", ""), (Severity::Error, "B", "bad", "/:Invoice[1]/c:ID[1]", "")];
        let long = format!("<c:Note>{}</c:Note>", "x".repeat(5000));
        for (between, lines) in [("\r\n", [2, 4]), ("\n", [2, 4]), ("", [1, 3]), ("\n\n<!-- a\nb -->\n", [5, 7])] {
            let text = format!("<?xml version='1.0'?>{between}<Invoice xmlns='urn:i' xmlns:c='urn:c'>\n{long}\n<c:ID>1</c:ID>\n</Invoice>");
            let f = found(report(&issues), &text);
            assert_eq!(f.items.iter().map(|i| i.line.unwrap()).collect::<Vec<_>>(), lines);
            let buffer = fakt_editor::buffer::Buffer::new(text, usize::MAX);
            for item in &f.items {
                assert_eq!(buffer.line_column(item.range.as_ref().unwrap().start).0, item.line.unwrap(), "the status line says the same");
            }
        }
    }

    #[test]
    fn broken_xml_is_marked_where_the_parser_stopped() {
        let check = |text: &str| found(fakt_core::validate::validate_xml(text.as_bytes(), "x.xml", Default::default(), ""), text);
        let text = "<a>\r\n  é<b></c>\r\n</a>";
        let f = check(text);
        assert_eq!((f.errors, &*f.issue(0).code, f.items[0].line), (1, "XML-MALFORMED", Some(2)));
        let at = &text[f.items[0].range.clone().unwrap()];
        assert!(at.ends_with("</c>") || at == "c>" || at == ">", "{at:?}");
        for text in ["", "<", "<a", "<a>\n\n\n", "é<"] {
            assert_eq!(check(text).errors, 1, "{text:?}");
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
        assert_eq!(s, [("*:a", 2), ("b", 3), ("@c", 1)]);
        // Of elements with one name in two namespaces.
        let text = "<r xmlns:x='urn:x'><x:a/><a/><x:a/></r>";
        let doc = Document::parse(text).unwrap();
        let at = |path: &str| Places::new(&doc).range(path, None).map(|r| r.start);
        assert_eq!(at("/r[1]/*:a[namespace-uri()='urn:x'][2]"), text.rfind("<x:a"));
        assert_eq!(at("/r[1]/*:a[namespace-uri()='urn:x'][1]"), text.find("<x:a"));
    }
}
