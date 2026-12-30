//! Peppol PINT invoices, which exist in UBL only and are not based on EN 16931: `PintSpecification` and
//! `PintAeVisualization` of the Java core. Only those of the United Arab Emirates (PINT AE) have rules here.

use helger_phlox::model::Obj;
use roxmltree::{Document, Node};

use crate::visualize::Labels;

const PINT: &str = "urn:peppol:pint:";
const UAE_BILLING: &str = "urn:peppol:pint:billing-1@ae-1";
const UAE_SELF_BILLING: &str = "urn:peppol:pint:selfbilling-1@ae-1";

const TRANSACTION_TYPE: &str = "BTAE-02";
const REGISTRATION_TYPE: &str = "BTAE-15";

/// The specification (BT-24) of a UBL invoice or credit note, without the space around it, or empty.
pub fn specification(doc: &Document<'_>) -> String {
    text(child(Some(doc.root_element()), "CustomizationID"))
}

pub fn is_pint(specification: &str) -> bool {
    specification.starts_with(PINT)
}

/// Whether the specification is PINT AE, the format of the United Arab Emirates.
pub fn is_united_arab_emirates(specification: &str) -> bool {
    matches!(specification, UAE_BILLING | UAE_SELF_BILLING)
}

pub fn is_self_billing(specification: &str) -> bool {
    specification.strip_prefix(PINT).is_some_and(|rest| rest.starts_with("selfbilling-"))
}

/// Adds what phlox does not know: the transaction types (BTAE-02) and the kind of each party's legal
/// registration (BTAE-15, BTAE-16). Their names are the `ae...` texts of the labels.
/// Code lists: https://docs.peppol.eu/poac/ae/pint-ae/bis/
pub(crate) fn add_uae_terms(doc: &Document<'_>, invoice: &mut Obj, labels: &Labels) {
    let root = Some(doc.root_element());
    let types = transaction_types(&text(child(root, "ProfileExecutionID")), labels);
    if !types.is_empty() {
        invoice.add_term(TRANSACTION_TYPE, types);
    }
    for (party, name) in [("seller", "AccountingSupplierParty"), ("buyer", "AccountingCustomerParty")] {
        let mut companies = children(root, name);
        for next in ["Party", "PartyLegalEntity", "CompanyID"] {
            companies = companies.into_iter().flat_map(|n| children(Some(n), next)).collect();
        }
        if let Some(kind) = registration_type(&companies, labels)
            && invoice.obj(party).is_some()
        {
            invoice.obj_mut(party).add_term(REGISTRATION_TYPE, kind);
        }
    }
}

/// The names of the positions set to 1; empty when none is, and the value itself when it is not such a code.
fn transaction_types(code: &str, labels: &Labels) -> String {
    if code.len() != 8 || !code.bytes().all(|b| matches!(b, b'0' | b'1')) {
        return code.to_string();
    }
    let set = code.match_indices('1').map(|(position, _)| labels.text(&format!("ae.transaction.{position}")).unwrap_or_default());
    set.collect::<Vec<_>>().join(", ")
}

/// The kind of registration with its authority or, for a passport, the issuing country. Of several identifiers the
/// first that states either counts.
fn registration_type(companies: &[Node<'_, '_>], labels: &Labels) -> Option<String> {
    let attribute = |name| companies.iter().find_map(|c| c.attribute(name)).map_or("", strip);
    let (code, authority) = (attribute("schemeAgencyID"), attribute("schemeAgencyName"));
    if code.is_empty() {
        return None;
    }
    let name = labels.text(&format!("ae.registration.{code}")).unwrap_or(code);
    Some(if authority.is_empty() { name.to_string() } else { format!("{name} · {authority}") })
}

fn children<'a, 'd>(parent: Option<Node<'a, 'd>>, local: &str) -> Vec<Node<'a, 'd>> {
    parent.iter().flat_map(|p| p.children()).filter(|c| c.is_element() && c.tag_name().name() == local).collect()
}

fn child<'a, 'd>(parent: Option<Node<'a, 'd>>, local: &str) -> Option<Node<'a, 'd>> {
    children(parent, local).first().copied()
}

fn text(n: Option<Node<'_, '_>>) -> String {
    let all: String = n.iter().flat_map(|n| n.descendants()).filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
    strip(&all).to_string()
}

fn strip(s: &str) -> &str {
    s.trim_matches(java_compat::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visualize::Locale;

    const ENGLISH: fn() -> Labels = || Labels::new(Locale::EnGb, true, true);

    #[test]
    fn names_the_transaction_types() {
        let types = |code| transaction_types(code, &ENGLISH());
        assert_eq!(types("00001010"), "Continuous supply, E-commerce");
        assert_eq!(types("10000001"), "Free trade zone, Exports");
        assert_eq!(transaction_types("10000001", &Labels::new(Locale::De, true, true)), "Freihandelszone, Ausfuhren");
        assert_eq!(types("00000000"), "");
        for odd in ["", "0000101", "000010100", "0000102x", "Exports"] {
            assert_eq!(types(odd), odd);
        }
    }

    #[test]
    fn names_the_kind_of_registration() {
        let kind = |attributes: &str| {
            let xml = format!("<CompanyID {attributes}>1</CompanyID>");
            registration_type(&[Document::parse(&xml).unwrap().root_element()], &ENGLISH())
        };
        assert_eq!(kind(r#"schemeAgencyID="TL" schemeAgencyName=" Office ""#).unwrap(), "Commercial/Trade license · Office");
        assert_eq!(kind(r#"schemeAgencyID="EID""#).unwrap(), "Emirates ID");
        assert_eq!(kind(r#"schemeAgencyID="PAS" schemeAgencyName="GB""#).unwrap(), "Passport · GB");
        assert_eq!(kind(r#"schemeAgencyID="CD""#).unwrap(), "Cabinet decision");
        assert_eq!(kind(r#"schemeAgencyID="XY""#).unwrap(), "XY");
        assert_eq!(kind(r#"schemeAgencyName="GB""#), None);
    }

    #[test]
    fn knows_the_specifications() {
        assert!(is_united_arab_emirates(UAE_BILLING) && !is_self_billing(UAE_BILLING));
        assert!(is_united_arab_emirates(UAE_SELF_BILLING) && is_self_billing(UAE_SELF_BILLING));
        for other in ["urn:peppol:pint:billing-1@ae-2", "urn:peppol:pint:billing-1@sg-1", "urn:peppol:pint:billing-1@ae-1#x"] {
            assert!(is_pint(other) && !is_united_arab_emirates(other));
        }
        assert!(!is_pint("urn:cen.eu:en16931:2017"));
    }
}
