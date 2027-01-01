//! The invoice formats of one country that are neither CII nor UBL (`NationalFormat` of the Java core): what the app
//! reads from them, and the checks that the country's portal makes beyond the schema. DDD does not know them and phive
//! brings the schemas only, so the checks are written here, from what the portal publishes.

use fakt_xpath::Decimal;
use java_compat::Date;
use roxmltree::{Document, Node};

use crate::Severity;
use crate::analyze::PartyDetails;
use crate::document::InvoiceSummary;
use crate::identity::DocumentIdentity;
use crate::peppol::Party;
use crate::report::{ValidationLayer, ValidationReport};
use crate::validate::{Positions, element_path};

mod ebinterface;
mod fatturapa;
mod ksef;

pub(crate) use ksef::{due as ksef_due, paid as ksef_paid};

/// Longer numbers are not read: nobody invoices them, and adding them up could take very long.
const MAX_NUMBER_LENGTH: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NationalFormat {
    /// Austria.
    EbInterface,
    /// Italy.
    FatturaPa,
    /// Poland.
    Ksef,
}

/// The code and text of a finding.
pub(crate) struct Finding {
    pub code: &'static str,
    pub message: String,
}

impl NationalFormat {
    const ALL: [NationalFormat; 3] = [Self::EbInterface, Self::FatturaPa, Self::Ksef];

    /// The format of the document, or `None` for any other XML.
    pub fn of(doc: &Document<'_>) -> Option<NationalFormat> {
        let root = doc.root_element();
        Self::ALL.into_iter().find(|format| match format {
            Self::EbInterface => ebinterface::version(root).is_some(),
            Self::FatturaPa => fatturapa::matches(root),
            Self::Ksef => ksef::matches(root),
        })
    }

    /// The format that [`InvoiceSummary::syntax_id`] names.
    pub fn of_syntax(syntax_id: &str) -> Option<NationalFormat> {
        Self::ALL.into_iter().find(|format| format.syntax() == syntax_id)
    }

    fn syntax(self) -> &'static str {
        match self {
            Self::EbInterface => ebinterface::SYNTAX,
            Self::FatturaPa => fatturapa::SYNTAX,
            Self::Ksef => ksef::SYNTAX,
        }
    }

    /// The prefix of the elements of a national format in the location of a finding. The namespaces name the version.
    pub(crate) fn prefix(namespace: &str) -> Option<&'static str> {
        [(ebinterface::NAMESPACE, "eb"), (ksef::NAMESPACE, "fa"), (fatturapa::NAMESPACES, "p")]
            .into_iter()
            .find_map(|(family, prefix)| namespace.starts_with(family).then_some(prefix))
    }

    /// Where the findings of [`Self::add_rules`] belong.
    pub(crate) fn layer(self) -> ValidationLayer {
        match self {
            Self::EbInterface => ValidationLayer::AtGov,
            Self::FatturaPa => ValidationLayer::ItSdi,
            Self::Ksef => ValidationLayer::PlKsef,
        }
    }

    /// With the name of the document's version, such as `ebInterface 6.1`, and no VESID when that has no rule set here.
    pub fn identity(self, doc: &Document<'_>) -> DocumentIdentity {
        let root = doc.root_element();
        let (profile_name, ves_id) = match self {
            Self::EbInterface => {
                let version = ebinterface::version(root).unwrap_or_default();
                (format!("ebInterface {version}"), ebinterface::ves_id(&version))
            }
            Self::FatturaPa => (fatturapa::profile_name(root), fatturapa::ves_id(root)),
            Self::Ksef => (ksef::profile_name(root), ksef::ves_id(root)),
        };
        DocumentIdentity { syntax_id: self.syntax().into(), profile_name, ves_id }
    }

    pub(crate) fn summarize(self, doc: &Document<'_>, identity: DocumentIdentity) -> InvoiceSummary {
        let root = doc.root_element();
        match self {
            Self::EbInterface => ebinterface::summarize(root, identity),
            Self::FatturaPa => fatturapa::summarize(root, identity),
            Self::Ksef => ksef::summarize(root, identity),
        }
    }

    pub(crate) fn party_details(self, doc: &Document<'_>, party: Party) -> PartyDetails {
        let root = doc.root_element();
        match self {
            Self::EbInterface => ebinterface::party_details(root, party),
            Self::FatturaPa => fatturapa::party_details(root, party),
            Self::Ksef => ksef::party_details(root, party),
        }
    }

    /// For a version without a rule set here.
    pub(crate) fn unsupported(self, profile_name: &str) -> Finding {
        match self {
            Self::EbInterface => ebinterface::unsupported(profile_name),
            Self::FatturaPa => fatturapa::unsupported(profile_name),
            Self::Ksef => ksef::unsupported(profile_name),
        }
    }

    /// Whether the schema has releases of its own to choose from, which the document does not name: the namespace of
    /// FatturaPA stays the same from schema 1.2 to 1.2.4.
    pub(crate) fn has_schema_releases(self) -> bool {
        self == Self::FatturaPa
    }

    /// Adds what the portal checks beyond the schema, for a document that meets the schema. `xml` is the file.
    pub(crate) fn add_rules(self, report: &mut ValidationReport, doc: &Document<'_>, xml: &[u8]) {
        let root = doc.root_element();
        let findings = Findings { report, layer: self.layer(), positions: Positions::default() };
        match self {
            Self::EbInterface => ebinterface::add_rules(findings, root),
            Self::FatturaPa => fatturapa::add_rules(findings, root),
            Self::Ksef => ksef::add_rules(findings, root, xml),
        }
    }

    /// Says what was checked.
    pub(crate) fn scope(self, profile_name: &str) -> Finding {
        match self {
            Self::EbInterface => ebinterface::scope(profile_name),
            Self::FatturaPa => fatturapa::scope(profile_name),
            Self::Ksef => ksef::scope(profile_name),
        }
    }
}

/// Where one run of the portal's checks on a document writes to.
struct Findings<'r> {
    report: &'r mut ValidationReport,
    layer: ValidationLayer,
    positions: Positions,
}

impl Findings<'_> {
    fn add(&mut self, severity: Severity, code: &str, element: Option<Node<'_, '_>>, message: &str) {
        let location = element.map(|e| element_path(e, &mut self.positions)).unwrap_or_default();
        self.report.add(severity, self.layer, code, message, &location);
    }

    fn error(&mut self, code: &str, element: Option<Node<'_, '_>>, message: &str) {
        self.add(Severity::Error, code, element, message);
    }

    fn warn(&mut self, code: &str, element: Option<Node<'_, '_>>, message: &str) {
        self.add(Severity::Warning, code, element, message);
    }
}

/// The child elements of that name, in the namespace of their parent or, as in FatturaPA, in none.
pub(crate) fn children<'a, 'd: 'a>(parent: Option<Node<'a, 'd>>, name: &str) -> impl Iterator<Item = Node<'a, 'd>> {
    let of_parent = parent.and_then(|p| p.tag_name().namespace());
    let nodes = parent.into_iter().flat_map(|p| p.children());
    nodes.filter(move |n| n.is_element() && n.tag_name().name() == name && (n.tag_name().namespace().is_none() || n.tag_name().namespace() == of_parent))
}

pub(crate) fn child<'a, 'd: 'a>(parent: Option<Node<'a, 'd>>, name: &str) -> Option<Node<'a, 'd>> {
    children(parent, name).next()
}

pub(crate) fn at<'a, 'd: 'a>(parent: Option<Node<'a, 'd>>, path: &[&str]) -> Option<Node<'a, 'd>> {
    path.iter().fold(parent, |element, name| child(element, name))
}

pub(crate) fn text(parent: Option<Node<'_, '_>>, path: &[&str]) -> String {
    crate::identity::text_content(at(parent, path))
}

/// Attributes are in the namespace of the format in ebInterface 4 and in none elsewhere.
pub(crate) fn attribute(element: Option<Node<'_, '_>>, name: &str) -> String {
    let Some(element) = element else { return String::new() };
    let plain = element.attributes().find(|a| a.namespace().is_none() && a.name() == name).map(|a| a.value()).filter(|v| !v.is_empty());
    let own = || element.tag_name().namespace().and_then(|ns| element.attribute((ns, name)));
    java_compat::strip(plain.or_else(own).unwrap_or_default()).to_string()
}

/// A plain number of the document, or `None`: an exponent or a very long number is no amount.
fn decimal(value: &str) -> Option<Decimal> {
    is_number(value).then(|| Decimal::parse(value))?
}

pub(crate) fn is_number(value: &str) -> bool {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.') && digits.bytes().filter(|b| *b == b'.').count() <= 1;
    value.len() <= MAX_NUMBER_LENGTH && plain && !digits.trim_matches('.').is_empty()
}

fn number(value: &str) -> Decimal {
    Decimal::parse(value).expect("a number")
}

/// The sum of the values that are numbers, or `None` when none is.
fn sum(values: impl Iterator<Item = String>) -> Option<Decimal> {
    values.filter_map(|v| decimal(&v)).reduce(|sum, n| sum + n)
}

fn plain(value: Option<Decimal>) -> String {
    value.map(|v| v.to_plain_string()).unwrap_or_default()
}

/// The day of an XML date, whose time zone does not count.
pub(crate) fn day(value: &str) -> Option<Date> {
    value.get(..10).filter(|day| day.bytes().all(|b| b.is_ascii_digit() || b == b'-')).and_then(Date::parse)
}

/// A portal that refuses an invoice dated after the day it arrives will take it on its date, so this can wait.
fn in_future(date: &str) -> bool {
    let (year, month, today) = crate::registry::reference_date();
    day(date).is_some_and(|day| (day.year, day.month, day.day) > (year.into(), month.into(), today.into()))
}
