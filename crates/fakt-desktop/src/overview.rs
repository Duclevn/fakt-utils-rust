//! `InvoiceOverview`: the Overview column beside the document, section by section, with the words
//! of the Java card (invoice, amounts, seller, buyer, format and profile).

use fakt_core::analyze::PartyDetails;
use fakt_core::document::InvoiceSummary;
use fakt_core::peppol::{EndpointCandidate, EndpointState, Party};
use serde_json::{Value, json};

const NOT_AVAILABLE: &str = "Not available";

/// `InvoiceTypeCodes.NAMES`: UNCL1001 invoice and credit note type codes.
const TYPE_NAMES: &[(&str, &str)] = &[
    ("71", "Request for payment"),
    ("80", "Debit note related to goods or services"),
    ("82", "Metered services invoice"),
    ("84", "Debit note related to financial adjustments"),
    ("102", "Tax notification"),
    ("218", "Final payment request based on completion of work"),
    ("219", "Payment request for completed units"),
    ("326", "Partial invoice"),
    ("331", "Commercial invoice which includes a packing list"),
    ("380", "Commercial invoice"),
    ("382", "Commission note"),
    ("383", "Debit note"),
    ("384", "Corrected invoice"),
    ("386", "Prepayment invoice"),
    ("388", "Tax invoice"),
    ("389", "Self-billed invoice"),
    ("393", "Factored invoice"),
    ("395", "Consignment invoice"),
    ("553", "Forwarder's invoice discrepancy report"),
    ("575", "Insurer's invoice"),
    ("623", "Forwarder's invoice"),
    ("751", "Invoice information for accounting purposes"),
    ("780", "Freight invoice"),
    ("817", "Claim notification"),
    ("870", "Consular invoice"),
    ("875", "Partial construction invoice"),
    ("876", "Partial final construction invoice"),
    ("877", "Final construction invoice"),
    ("81", "Credit note related to goods or services"),
    ("83", "Credit note related to financial adjustments"),
    ("381", "Credit note"),
    ("396", "Factored credit note"),
    ("532", "Forwarder's credit note"),
    ("261", "Self billed credit note"),
    ("527", "Self billed debit note"),
];

/// `InvoiceTypeCodes.display`: "380 (Commercial invoice)", or the code alone.
pub fn type_display(code: &str) -> String {
    let c = code.trim();
    match TYPE_NAMES.iter().find(|(k, _)| *k == c) {
        _ if c.is_empty() => String::new(),
        Some((_, n)) => format!("{c} ({n})"),
        None => c.to_string(),
    }
}

fn dash(v: &str) -> String {
    if v.trim().is_empty() { "—".into() } else { v.trim().to_string() }
}

/// `InvoiceOverview.isoDate`: 20180305 reads 2018-03-05.
pub fn iso_date(v: &str) -> String {
    let d = v.trim();
    if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { v.to_string() }
}

/// `DesktopUi.amountLabel`.
fn amount(v: &str, currency: &str) -> String {
    let value = dash(v);
    if currency.trim().is_empty() || value == "—" { value } else { format!("{value} {currency}") }
}

/// `DesktopUi.syntaxLabel`.
pub fn syntax_label(id: &str) -> String {
    match dash(id).to_lowercase().as_str() {
        "cii" => "UN/CEFACT CII".into(),
        "ubl" => "OASIS UBL".into(),
        "cdar" => "UN/CEFACT CDAR".into(),
        "—" => "—".into(),
        _ => id.to_string(),
    }
}

/// `InvoiceOverview.formatDisplay`.
fn format_display(name: &str) -> String {
    dash(name)
}

fn row(label: &str, value: String) -> Value {
    json!({ "label": label, "value": value })
}
fn row_with(label: &str, value: String, strong: bool, hint: &str) -> Value {
    json!({ "label": label, "value": value, "strong": strong, "hint": hint })
}

/// `InvoiceOverview.countryDisplay`: "Germany (DE)", or the code as the invoice gives it.
fn country_display(code: &str) -> String {
    match crate::code_lists::country_name(code) {
        Some(n) => format!("{n} ({})", code.trim().to_uppercase()),
        None => code.trim().to_string(),
    }
}

fn scheme_display(c: &EndpointCandidate) -> String {
    if c.scheme.trim().is_empty() {
        return NOT_AVAILABLE.into();
    }
    if c.scheme_name.trim().is_empty() { c.scheme.trim().to_string() } else { format!("{} ({})", c.scheme.trim(), c.scheme_name.trim()) }
}

/// `InvoiceOverview.lookupTarget`: (enabled, participant ID, reason).
pub fn lookup_target(endpoint: Option<&EndpointCandidate>) -> (bool, String, String) {
    let Some(c) = endpoint else { return (false, String::new(), "No Endpoint ID (electronic address) is declared in the invoice.".into()) };
    if c.eligible() {
        return (true, c.participant_id.as_ref().map(|p| p.display_value()).unwrap_or_default(), String::new());
    }
    let reason = match c.state {
        EndpointState::InvalidScheme => format!("Endpoint ID uses scheme {}, which Peppol does not list, so it cannot be looked up.", c.scheme),
        EndpointState::Missing if c.scheme.trim().is_empty() => "No Endpoint ID (electronic address) is declared in the invoice.".into(),
        EndpointState::Missing => "The Endpoint ID (electronic address) in the invoice is empty.".into(),
        EndpointState::Email => "Endpoint ID is an email address, not a Peppol participant ID.".into(),
        EndpointState::MissingScheme => "Endpoint ID has no schemeID, so its type cannot be determined.".into(),
        EndpointState::NonRegistrable => "This electronic-address scheme cannot be registered in Peppol SML/SMP.".into(),
        EndpointState::InvalidValue => "Endpoint ID does not match the Peppol participant identifier format.".into(),
        EndpointState::Eligible => String::new(),
    };
    (false, String::new(), reason)
}

/// `InvoiceOverview.partyRows`.
pub fn party_rows(party: Party, summary: &InvoiceSummary, endpoint: Option<&EndpointCandidate>, details: &PartyDetails) -> Vec<Value> {
    let seller = party == Party::Seller;
    let name = if seller { &summary.seller_name } else { &summary.buyer_name };
    let mut rows = vec![row("Company name", if name.trim().is_empty() { NOT_AVAILABLE.into() } else { name.trim().to_string() })];
    if !details.vat_id.is_empty() {
        rows.push(row_with("VAT ID", details.vat_id.clone(), false, if seller { "Seller VAT identifier (BT-31)" } else { "Buyer VAT identifier (BT-48)" }));
    } else if !details.tax_registration_id.is_empty() {
        rows.push(row_with("Tax number", details.tax_registration_id.clone(), false, if seller { "Seller tax registration identifier (BT-32)" } else { "Buyer tax registration identifier" }));
    }
    if !details.country_code.is_empty() {
        rows.push(row_with("Country", country_display(&details.country_code), false, if seller { "Seller country code (BT-40)" } else { "Buyer country code (BT-55)" }));
    }
    let address = if seller { "Seller electronic address (BT-34)" } else { "Buyer electronic address (BT-49)" };
    match endpoint {
        Some(c) if c.eligible() => rows.push(row_with("Participant ID", c.participant_id.as_ref().map(|p| p.display_value()).unwrap_or_default(), false, &format!("{}\n{address}", scheme_display(c)))),
        Some(c) if !c.address.trim().is_empty() => rows.push(row_with(
            "Endpoint ID",
            c.address.trim().to_string(),
            false,
            &if c.scheme.trim().is_empty() { address.to_string() } else { format!("schemeID {}\n{address}", scheme_display(c)) },
        )),
        _ => rows.push(row_with("Participant ID", NOT_AVAILABLE.into(), false, address)),
    }
    rows
}

/// The whole Overview: its sections with their rows, and each party's lookup or Directory search.
pub fn overview(summary: &InvoiceSummary, format_name: &str, endpoints: &[EndpointCandidate], parties: &[PartyDetails]) -> Value {
    let invoice = vec![
        row_with("Invoice number", dash(&summary.invoice_id), false, ""),
        row("Type code", type_display(&summary.type_code)),
        row("Issue date", dash(&iso_date(&summary.issue_date))),
        row("Line items", summary.line_count.to_string()),
        row("Currency", dash(&summary.currency)),
    ]
    .into_iter()
    .filter(|r| r["label"] != "Type code" || !r["value"].as_str().unwrap_or("").is_empty())
    .collect::<Vec<_>>();
    let amounts = vec![
        row_with("Amount due", amount(&summary.due_payable, &summary.currency), true, ""),
        row("Grand total", amount(&summary.grand_total, &summary.currency)),
        row("Tax total", amount(&summary.tax_total, &summary.currency)),
    ];
    let party = |p: Party| {
        let endpoint = endpoints.iter().find(|c| c.party == p);
        let details = parties.iter().find(|d| d.party == p).cloned().unwrap_or_else(|| PartyDetails::empty(p));
        let (enabled, identifier, reason) = lookup_target(endpoint);
        let name = if p == Party::Seller { &summary.seller_name } else { &summary.buyer_name };
        let search = crate::peppol_view::directory_search_name(enabled, name);
        json!({
            "party": p.label(),
            "rows": party_rows(p, summary, endpoint, &details),
            "lookup": enabled,
            "identifier": identifier,
            "reason": reason,
            "searchName": search,
            // InvoiceOverview.isInvoiceProblem: an electronic address the invoice gives wrong reads as a warning.
            "warning": endpoint.is_some_and(|c| matches!(c.state, EndpointState::MissingScheme | EndpointState::InvalidScheme | EndpointState::InvalidValue)),
        })
    };
    let format = vec![
        row("Format", format_display(format_name)),
        row("XML syntax", syntax_label(&summary.syntax_id)),
        row("Profile", dash(&summary.profile_name)),
        row("Guideline", dash(&summary.guideline_id)),
        row("VESID", dash(&summary.ves_id)),
    ];
    json!({ "invoice": invoice, "amounts": amounts, "seller": party(Party::Seller), "buyer": party(Party::Buyer), "format": format })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_type_codes_dates_and_syntaxes_as_the_java_card() {
        assert_eq!("380 (Commercial invoice)", type_display(" 380 "));
        assert_eq!("999", type_display("999"));
        assert_eq!("", type_display(""));
        assert_eq!("2018-03-05", iso_date("20180305"));
        assert_eq!("2018-03-05", iso_date("2018-03-05"));
        assert_eq!("UN/CEFACT CII", syntax_label("cii"));
        assert_eq!("OASIS UBL", syntax_label("ubl"));
        assert_eq!("529.87 EUR", amount("529.87", "EUR"));
        assert_eq!("—", amount("", "EUR"));
    }
}
