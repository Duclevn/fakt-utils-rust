//! The structured invoice of KSeF, the Polish national e-invoicing system, in its logical structures FA(3) and FA(2),
//! and the checks KSeF makes when it takes a file (`KsefSupport` of the Java core).
//!
//! The checks follow "Weryfikacja faktury" of the Ministry of Finance
//! (<https://github.com/CIRFMF/ksef-docs/blob/main/faktury/weryfikacja-faktury.md>, as of 2026-04-09). Left out are
//! duplicates, permissions and the transfer itself, which only KSeF can check.

use fakt_xpath::Decimal;
use roxmltree::Node;

use super::{Finding, Findings, at, attribute, child, children, decimal, in_future, number, plain, sum, text};
use crate::analyze::PartyDetails;
use crate::document::InvoiceSummary;
use crate::identity::DocumentIdentity;
use crate::peppol::Party;

pub(super) const SYNTAX: &str = "ksef";
/// What the namespace of every structure starts with.
pub(super) const NAMESPACE: &str = "http://crd.gov.pl/wzor/";
const FA3: &str = "http://crd.gov.pl/wzor/2025/06/25/13775/";
const FA2: &str = "http://crd.gov.pl/wzor/2023/06/29/12648/";

const NIP_WEIGHTS: [u32; 9] = [6, 5, 7, 2, 3, 4, 5, 6, 7];
const MAX_BYTES: usize = 1_000_000;
const MAX_BYTES_WITH_ATTACHMENT: usize = 3_000_000;

pub(super) fn matches(root: Node<'_, '_>) -> bool {
    root.tag_name().name() == "Faktura" && root.tag_name().namespace().is_some_and(|ns| ns.starts_with(NAMESPACE))
}

/// The header names the structure, as `FA (3)`.
pub(super) fn profile_name(root: Node<'_, '_>) -> String {
    let form = attribute(at(Some(root), &["Naglowek", "KodFormularza"]), "kodSystemowy").replace(' ', "");
    if form.is_empty() { "KSeF".into() } else { format!("KSeF {form}") }
}

pub(super) fn ves_id(root: Node<'_, '_>) -> String {
    match root.tag_name().namespace() {
        Some(FA3) => "pl.ksef:ksef:3.0.0".into(),
        Some(FA2) => "pl.ksef:ksef:2.0.0".into(),
        _ => String::new(),
    }
}

pub(super) fn unsupported(profile_name: &str) -> Finding {
    let message = format!("{profile_name} is not supported. Fakt-utils checks the structures FA(3) and FA(2).");
    Finding { code: "KSEF-VERSION", message }
}

pub(super) fn scope(profile_name: &str) -> Finding {
    let message = format!("Checked: the {profile_name} schema and what KSeF checks in the file itself. The amounts were not recalculated.");
    Finding { code: "KSEF-SCOPE", message }
}

pub(super) fn summarize(root: Node<'_, '_>, identity: DocumentIdentity) -> InvoiceSummary {
    let root = Some(root);
    let invoice = child(root, "Fa");
    let vat = ["P_14_1", "P_14_2", "P_14_3", "P_14_4", "P_14_5"].into_iter().map(|name| text(invoice, &[name]));
    InvoiceSummary {
        invoice_id: text(invoice, &["P_2"]),
        type_code: text(invoice, &["RodzajFaktury"]),
        issue_date: text(invoice, &["P_1"]),
        seller_name: text(root, &["Podmiot1", "DaneIdentyfikacyjne", "Nazwa"]),
        buyer_name: text(root, &["Podmiot2", "DaneIdentyfikacyjne", "Nazwa"]),
        currency: text(invoice, &["KodWaluty"]),
        line_count: children(invoice, "FaWiersz").count(),
        tax_total: plain(sum(vat)),
        grand_total: text(invoice, &["P_15"]),
        due_payable: plain(due(invoice)),
        guideline_id: root.and_then(|r| r.tag_name().namespace()).unwrap_or_default().into(),
        syntax_id: identity.syntax_id,
        profile_name: identity.profile_name,
        ves_id: identity.ves_id,
    }
}

/// What is to be paid before any payment: the amount of the settlement, or else the total.
fn payable(invoice: Option<Node<'_, '_>>) -> Option<Decimal> {
    let settlement = child(invoice, "Rozliczenie");
    if child(settlement, "DoRozliczenia").is_some() {
        return Some(number("0"));
    }
    decimal(&text(settlement, &["DoZaplaty"])).or_else(|| decimal(&text(invoice, &["P_15"])))
}

/// What the invoice says was paid already.
pub(crate) fn paid(invoice: Option<Node<'_, '_>>) -> Option<Decimal> {
    let payment = child(invoice, "Platnosc");
    if text(payment, &["Zaplacono"]) == "1" || text(payment, &["ZnacznikZaplatyCzesciowej"]) == "2" {
        return payable(invoice);
    }
    sum(children(payment, "ZaplataCzesciowa").map(|part| text(Some(part), &["KwotaZaplatyCzesciowej"])))
}

/// What is left to be paid, or `None` when the invoice states no total.
pub(crate) fn due(invoice: Option<Node<'_, '_>>) -> Option<Decimal> {
    let payable = payable(invoice)?;
    let due = match paid(invoice) {
        Some(paid) => payable + -paid,
        None => payable,
    };
    Some(if due.is_zero() { number("0") } else { due })
}

pub(super) fn party_details(root: Node<'_, '_>, party: Party) -> PartyDetails {
    let element = child(Some(root), if party == Party::Seller { "Podmiot1" } else { "Podmiot2" });
    let numbers = child(element, "DaneIdentyfikacyjne");
    let nip = text(numbers, &["NIP"]);
    let vat = if nip.is_empty() { text(numbers, &["KodUE"]) + &text(numbers, &["NrVatUE"]) } else { nip };
    PartyDetails::new(party, &vat, &text(numbers, &["NrID"]), &text(element, &["Adres", "KodKraju"]))
}

pub(super) fn add_rules(mut findings: Findings<'_>, root: Node<'_, '_>, xml: &[u8]) {
    file(&mut findings, root, xml);
    content(&mut findings, root);
    let date = at(Some(root), &["Fa", "P_1"]);
    if in_future(&text(date, &[])) {
        findings.warn("KSEF-DATE", date, "The invoice date is in the future. KSeF refuses the file until that day.");
    }
    tax_numbers(&mut findings, root);
}

fn file(findings: &mut Findings<'_>, root: Node<'_, '_>, xml: &[u8]) {
    let encoding = crate::xml::named_encoding(root.document().input_text());
    if xml.starts_with(b"\xEF\xBB\xBF") || encoding.is_some_and(|name| name != "utf-8") {
        findings.error("KSEF-ENCODING", Some(root), "KSeF takes UTF-8 without a byte order mark only.");
    }
    let attachment = child(Some(root), "Zalacznik").is_some();
    if xml.len() > if attachment { MAX_BYTES_WITH_ATTACHMENT } else { MAX_BYTES } {
        findings.warn("KSEF-SIZE", Some(root), "The file is larger than KSeF usually takes: 1 MB, or 3 MB with an attachment.");
    }
    if root.tag_name().namespace() != Some(FA3) {
        findings.warn("KSEF-OLD-STRUCTURE", Some(root), "KSeF takes new invoices in the structure FA(3) only, since 2026-02-01.");
    }
}

/// Looks for processing instructions and for the characters XML 1.0 discourages, each reported once.
fn content(findings: &mut Findings<'_>, root: Node<'_, '_>) {
    let owner = |n: Node<'_, '_>| if n.is_element() { Some(n.id()) } else { n.parent_element().map(|p| p.id()) };
    let (mut instruction, mut character) = (false, false);
    for node in root.document().descendants() {
        let owner = owner(node).and_then(|id| root.document().get_node(id)).or(Some(root));
        if !instruction && node.is_pi() {
            instruction = true;
            findings.error("KSEF-INSTRUCTION", owner, "KSeF takes no XML processing instructions.");
        }
        if !character && has_discouraged_character(node) {
            character = true;
            findings.error("KSEF-CHARACTER", owner, "The text holds a control character that KSeF does not take.");
        }
        if instruction && character {
            break;
        }
    }
}

fn has_discouraged_character(node: Node<'_, '_>) -> bool {
    if node.is_element() {
        return node.attributes().any(|a| is_discouraged(a.value())) || node.namespaces().any(|ns| is_discouraged(ns.uri()));
    }
    let text = node.pi().map_or_else(|| node.text(), |pi| pi.value);
    text.is_some_and(is_discouraged)
}

fn is_discouraged(text: &str) -> bool {
    text.chars().any(|c| match u32::from(c) {
        0x7F..=0x84 | 0x86..=0x9F | 0xFDD0..=0xFDEF => true,
        c => c > 0xFFFF && c & 0xFFFE == 0xFFFE,
    })
}

fn tax_numbers(findings: &mut Findings<'_>, root: Node<'_, '_>) {
    for party in ["Podmiot1", "Podmiot2", "Podmiot3", "PodmiotUpowazniony"] {
        for element in children(Some(root), party) {
            let numbers = child(Some(element), "DaneIdentyfikacyjne");
            let nip = child(numbers, "NIP");
            if nip.is_some() && !has_check_digit(&text(nip, &[])) {
                findings.error("KSEF-NIP", nip, "The NIP has a wrong check digit.");
            }
            // The internal identifier of a unit: the NIP of its company, a hyphen and five digits.
            let unit = child(numbers, "IDWew");
            if unit.is_some() && !has_check_digit(text(unit, &[]).split('-').next().unwrap_or_default()) {
                findings.error("KSEF-NIP", unit, "The NIP in the internal identifier has a wrong check digit.");
            }
        }
    }
}

fn has_check_digit(nip: &str) -> bool {
    let digits: Vec<u32> = nip.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits.iter().zip(NIP_WEIGHTS).map(|(digit, weight)| digit * weight).sum();
    nip.len() == 10 && digits.len() == 10 && sum % 11 == digits[9]
}
