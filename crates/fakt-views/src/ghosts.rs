//! Missing-element placement in the exact text seen by validation.
//! Lines are one-based, offsets are UTF-8 bytes. No changes to editor text are needed.
use crate::{
    Language, core_messages,
    elements::{self, Path, Syntax, Term, local},
    validation,
};
use fakt_core::ValidationIssue;
use regex::Regex;
use std::{
    collections::HashMap,
    ops::RangeInclusive,
    sync::{LazyLock, OnceLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub term: &'static Term,
    pub line_before: usize,
    pub offset: usize,
    pub indent: usize,
    pub tag: String,
    pub parent_name: String,
    pub element_name: String,
    /// Inclusive lines of the deepest existing ancestor, unless it is the root.
    pub scope: Option<RangeInclusive<usize>>,
}

impl Missing {
    pub fn short_path(&self) -> String {
        format!("{} / {}", self.parent_name, self.element_name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ghost {
    pub missing: Missing,
    pub reason: String,
    pub warning: bool,
}

/// Reuse one source across all findings in a validation run. The tree is built on demand.
pub struct Source<'a> {
    xml: &'a str,
    tree: OnceLock<Tree<'a>>,
}

impl<'a> Source<'a> {
    pub fn new(xml: &'a str) -> Self {
        Self {
            xml,
            tree: OnceLock::new(),
        }
    }

    /// Only a named term implies absence. An XPath alone describes an existing target.
    pub fn find(&self, issue: &ValidationIssue) -> Option<Missing> {
        self.place(
            elements::named(&issue.code, &issue.message)?,
            &issue.location,
        )
    }

    pub fn place(&self, term: &'static Term, location: &str) -> Option<Missing> {
        let tree = self.tree.get_or_init(|| Tree::parse(self.xml));
        let root = tree.nodes.first()?;
        let syntax = match root.name {
            "Invoice" => Syntax::Invoice,
            "CreditNote" => Syntax::CreditNote,
            "CrossIndustryInvoice" => Syntax::Cii,
            _ => return None,
        };
        let steps: Vec<_> = term
            .path(syntax)?
            .trim_start_matches('/')
            .split('/')
            .collect();
        if local(steps[0]) != root.name {
            return None;
        }
        // A validator may point at the second line's item. Start there only
        // when its depth and local name agree with an ancestor on this path.
        let (mut current, depth) = tree
            .locate(location)
            .filter(|(id, depth)| {
                *depth > 0
                    && *depth + 1 < steps.len()
                    && local(steps[*depth]) == tree.nodes[*id].name
            })
            .unwrap_or((0, 0));
        for &step in &steps[depth + 1..] {
            match tree.child(current, local(step), 1) {
                Some(child) => current = child,
                None => return Some(tree.missing(term, syntax, current, step)),
            }
        }
        None
    }

    /// The Element column, including missing terms even on findings without an XPath.
    pub fn column(&self, issue: &ValidationIssue) -> String {
        let named = elements::named(&issue.code, &issue.message);
        named
            .and_then(|term| self.place(term, &issue.location))
            .map_or_else(|| elements::column_for(issue, named), |m| m.term.label())
    }

    /// One ghost per (line, tag), preserving first occurrence of each rule and set.
    pub fn lines<'i>(
        &self,
        lang: Language,
        issues: impl IntoIterator<Item = &'i ValidationIssue>,
    ) -> Vec<Ghost> {
        struct Place<'i> {
            missing: Missing,
            rules: Vec<&'i str>,
            sets: Vec<&'static str>,
            warning: bool,
        }
        let mut places = Vec::new();
        let mut index = HashMap::new();
        for issue in issues {
            let Some(missing) = self.find(issue) else {
                continue;
            };
            let key = (missing.line_before, missing.tag.clone());
            let i = *index.entry(key).or_insert_with(|| {
                places.push(Place {
                    missing,
                    rules: Vec::new(),
                    sets: Vec::new(),
                    warning: true,
                });
                places.len() - 1
            });
            let place = &mut places[i];
            place.warning &= issue.warning();
            let set = validation::validation_set_label(lang, issue.layer);
            if !place.rules.contains(&issue.code.as_str()) {
                place.rules.push(&issue.code);
            }
            if !place.sets.contains(&set) {
                place.sets.push(set);
            }
        }
        places
            .into_iter()
            .map(|p| Ghost {
                reason: core_messages::format(
                    lang,
                    "xml.missing",
                    &[
                        &p.missing.term.label(),
                        &p.rules.join(", "),
                        &p.sets.join(", "),
                    ],
                ),
                missing: p.missing,
                warning: p.warning,
            })
            .collect()
    }
}

struct Node<'a> {
    name: &'a str,
    start: usize,
    tag_end: usize,
    end: usize,
    children: Vec<usize>,
}

struct Tree<'a> {
    xml: &'a str,
    nodes: Vec<Node<'a>>,
    starts: Vec<usize>,
    // Avoid scanning every earlier InvoiceLine for each finding near the
    // end of a large invoice. Small families need only the ordered list.
    large_families: HashMap<usize, HashMap<&'a str, Vec<usize>>>,
}

impl<'a> Tree<'a> {
    // MissingElementFinder accepts unfinished documents and unbound prefixes.
    // Use indices rather than recursive nodes even on deeply nested input.
    fn parse(xml: &'a str) -> Self {
        let mut nodes: Vec<Node<'a>> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut cursor = 0;
        while let Some(delta) = xml[cursor..].find('<') {
            let start = cursor + delta;
            let tail = &xml[start + 1..];
            let skip = if tail.starts_with("!--") {
                Some((3, "-->"))
            } else if tail.starts_with("![CDATA[") {
                Some((8, "]]>"))
            } else if tail.starts_with('?') {
                Some((1, "?>"))
            } else if tail.starts_with('!') || tail.starts_with('/') {
                Some((1, ">"))
            } else {
                None
            };
            if let Some((prefix, terminator)) = skip {
                cursor = tail[prefix..].find(terminator).map_or(xml.len(), |offset| {
                    start + 1 + prefix + offset + terminator.len()
                });
                if tail.starts_with('/') {
                    if let Some(id) = open.pop() {
                        nodes[id].end = cursor;
                    }
                }
                continue;
            }
            let Some(length) = tail.find(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')
            else {
                break;
            };
            let name = local(&tail[..length]);
            let Some(end) = tag_end(xml, start + 1 + length) else {
                break;
            };
            let id = nodes.len();
            if let Some(&parent) = open.last() {
                nodes[parent].children.push(id);
            } else if id != 0 {
                break;
            }
            nodes.push(Node {
                name,
                start,
                tag_end: end,
                end,
                children: Vec::new(),
            });
            if xml.as_bytes()[end - 2] != b'/' {
                open.push(id);
            }
            cursor = end;
        }
        let starts = std::iter::once(0)
            .chain(xml.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let mut large_families = HashMap::new();
        for (id, node) in nodes.iter().enumerate() {
            if node.children.len() > 64 {
                let mut by_name = HashMap::new();
                for &child in &node.children {
                    by_name
                        .entry(nodes[child].name)
                        .or_insert_with(Vec::new)
                        .push(child);
                }
                large_families.insert(id, by_name);
            }
        }
        Self {
            xml,
            nodes,
            starts,
            large_families,
        }
    }

    fn child(&self, parent: usize, name: &str, position: usize) -> Option<usize> {
        let index = position.checked_sub(1)?;
        if let Some(by_name) = self.large_families.get(&parent) {
            return by_name.get(name)?.get(index).copied();
        }
        self.nodes[parent]
            .children
            .iter()
            .copied()
            .filter(|&i| self.nodes[i].name == name)
            .nth(index)
    }

    fn locate(&self, location: &str) -> Option<(usize, usize)> {
        let path = Path::parse(location)?;
        let (first, rest) = path.steps.split_first()?;
        if local(first.name) != self.nodes[0].name || first.position != 1 {
            return None;
        }
        let mut current = 0;
        for step in rest {
            current = self.child(current, local(step.name), step.position)?;
        }
        Some((current, rest.len()))
    }

    fn line(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset)
    }

    fn indent(&self, node: &Node<'_>) -> usize {
        let start = self.starts[self.line(node.start) - 1];
        self.xml[start..]
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count()
    }

    fn missing(&self, term: &'static Term, syntax: Syntax, parent: usize, step: &str) -> Missing {
        let ancestor = &self.nodes[parent];
        let order = elements::order(syntax, ancestor.name);
        let rank = |name: &str| order.iter().position(|v| v == name);
        let wanted = rank(local(step));
        let mut previous = None;
        let mut next = None;
        for &child in &ancestor.children {
            let node = &self.nodes[child];
            if wanted.is_some_and(|w| rank(node.name).is_some_and(|r| r > w)) {
                next = Some(node);
                break;
            }
            previous = Some(node);
        }
        let after = previous.map_or(ancestor.tag_end, |p| p.end);
        let line_before = self.line(after) + 1;
        let indent = next
            .or(previous)
            .map_or_else(|| self.indent(ancestor) + 2, |n| self.indent(n));
        let root = &self.nodes[0];
        Missing {
            term,
            line_before,
            indent,
            offset: self
                .starts
                .get(line_before - 1)
                .copied()
                .unwrap_or(self.xml.len()),
            tag: qualify(&self.xml[root.start..root.tag_end], step),
            parent_name: ancestor.name.into(),
            element_name: local(step).into(),
            scope: (parent != 0).then(|| self.line(ancestor.start)..=self.line(ancestor.end - 1)),
        }
    }
}

fn tag_end(xml: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (i, b) in xml.as_bytes()[from..].iter().copied().enumerate() {
        match quote {
            Some(q) if q == b => quote = None,
            None if b == b'\'' || b == b'"' => quote = Some(b),
            None if b == b'>' => return Some(from + i + 1),
            _ => {}
        }
    }
    None
}

fn qualify(root: &str, step: &str) -> String {
    static NS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"xmlns(?::([A-Za-z_][\w.-]*))?\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap()
    });
    let Some((prefix, name)) = step.split_once(':') else {
        return format!("<{step}>");
    };
    let uri = match prefix {
        "ram" => {
            "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100"
        }
        "rsm" => "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100",
        "udt" => "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100",
        "cac" => "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2",
        "cbc" => "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2",
        _ => return format!("<{step}>"),
    };
    for capture in NS.captures_iter(root) {
        if capture
            .get(2)
            .or_else(|| capture.get(3))
            .is_some_and(|m| m.as_str() == uri)
        {
            return match capture.get(1) {
                Some(p) => format!("<{}:{name}>", p.as_str()),
                None => format!("<{name}>"),
            };
        }
    }
    format!("<{step}>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_core::{Severity, ValidationLayer};

    fn issue(code: &str, location: &str) -> ValidationIssue {
        ValidationIssue::new(Severity::Error, ValidationLayer::FrCtc, code, "", location)
    }

    #[test]
    fn cii_order_scope_custom_prefix_and_unicode_offset() {
        let xml = r#"<CrossIndustryInvoice xmlns:a="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
<SupplyChainTradeTransaction>
<ApplicableHeaderTradeAgreement>
  <a:SellerTradeParty>
    <a:Name>Été 🎄</a:Name>
    <a:PostalTradeAddress/>
    <a:SpecifiedTaxRegistration/>
  </a:SellerTradeParty>
</ApplicableHeaderTradeAgreement>
</SupplyChainTradeTransaction>
</CrossIndustryInvoice>"#;
        let source = Source::new(xml);
        let m = source
            .find(&issue("BR-FR-13_BT-34", "/CrossIndustryInvoice"))
            .unwrap();
        assert_eq!(m.tag, "<a:URIUniversalCommunication>");
        assert_eq!(
            m.short_path(),
            "SellerTradeParty / URIUniversalCommunication"
        );
        assert_eq!((m.line_before, m.indent, m.scope), (7, 4, Some(4..=8)));
        assert!(xml[m.offset..].starts_with("    <a:Specified"));
        assert!(source.find(&issue("BT-27", "")).is_none());
        let root = source.find(&issue("BT-1", "")).unwrap();
        assert_eq!((root.line_before, root.scope), (2, None));
    }

    #[test]
    fn a_large_invoice_counts_only_siblings_with_the_same_local_name() {
        let xml = format!(
            "<Invoice>\n{}<InvoiceLine>\n<Item/>\n</InvoiceLine></Invoice>",
            "<Note/><InvoiceLine><Item><Name/></Item></InvoiceLine>\n".repeat(1000)
        );
        let source = Source::new(&xml);
        assert!(
            source
                .find(&issue("BT-153", "/Invoice/InvoiceLine[1000]"))
                .is_none()
        );
        let m = source
            .find(&issue("BT-153", "/Invoice/InvoiceLine[1001]"))
            .unwrap();
        assert_eq!(m.line_before, 1004);
        assert_eq!(m.tag, "<cbc:Name>");
    }

    #[test]
    fn second_line_is_independent_and_incomplete_xml_is_usable() {
        let xml = "<?xml version='1.0'?><Invoice>\r\n<InvoiceLine><Item><Name/></Item></InvoiceLine>\r\n\
            <!-- <InvoiceLine/> --><InvoiceLine>\r\n  <Item attr='>'>\r\n    <Description><![CDATA[<Name/>]]></Description>\r\n</Item>\r\n<unfinished";
        let source = Source::new(xml);
        assert!(source.find(&issue("BT-153", "")).is_none());
        let i = issue("BT-153", "/:Invoice[1]/cac:InvoiceLine[2]/cac:Item");
        let m = source.find(&i).unwrap();
        assert_eq!(m.tag, "<cbc:Name>");
        assert_eq!((m.line_before, m.indent, m.scope), (6, 4, Some(4..=6)));
        assert!(xml[m.offset..].starts_with("</Item>"));
    }

    #[test]
    fn credit_note_and_single_ghost_per_place() {
        let xml = "<CreditNote>\n<AccountingSupplierParty>\n  <Party>\n    <PartyName/>\n  </Party>\n</AccountingSupplierParty>\n</CreditNote>";
        let source = Source::new(xml);
        assert!(source.find(&issue("BT-11", "")).is_none());
        let a = issue("BT-34", "");
        let mut b = issue("R020", "/CreditNote");
        b.message = "Seller electronic address MUST be provided".into();
        b.layer = ValidationLayer::Phive;
        b.severity = Severity::Warning;
        assert!(source.lines(Language::En, [&b])[0].warning);
        let ghosts = source.lines(Language::En, [&a, &b, &a]);
        assert_eq!(ghosts.len(), 1);
        let ghost = &ghosts[0];
        assert!(!ghost.warning);
        assert_eq!(
            ghost.reason,
            "Missing: BT-34 Seller electronic address · BT-34, R020 · FR CTC, Invoice profile rules"
        );
        assert_eq!(ghost.missing.line_before, 4);
        assert_eq!(ghost.missing.tag, "<cbc:EndpointID>");
        assert_eq!(source.column(&a), "BT-34 Seller electronic address");
    }

    #[test]
    fn empty_parent_eof_and_default_namespace() {
        let xml = "<Invoice xmlns='urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2'/>";
        let m = Source::new(xml).find(&issue("BT-1", "")).unwrap();
        assert_eq!(m.tag, "<ID>");
        assert_eq!((m.line_before, m.offset, m.indent), (2, xml.len(), 2));
        for xml in ["", "<other/>", "<Invoice", "<Invoice x='oops>", "<!--"] {
            assert!(Source::new(xml).find(&issue("BT-1", "")).is_none());
        }
    }
}
