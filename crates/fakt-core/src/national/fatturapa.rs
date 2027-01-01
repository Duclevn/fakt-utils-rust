//! FatturaPA, the Italian XML invoice format, and the checks of the Sistema di Interscambio (SdI), through which every
//! domestic invoice goes (`FatturaPaSupport` of the Java core).
//!
//! The checks follow "Elenco dei controlli effettuati sul file fattura", version 2.1, and the technical specifications,
//! version 1.10 (both read on 2027-01-01, in force from 2027-01-11), and keep their error codes. They are errors: the
//! SdI refuses such a file, and the invoice then counts as not issued. Left out are the checks that need a register
//! (tax numbers, recipient codes, duplicates) and those of the file name and its signature.

use std::collections::{BTreeMap, HashMap, HashSet};

use fakt_xpath::ast::ArithOp;
use fakt_xpath::{Atomic, Round};
use java_compat::Decimal;
use roxmltree::Node;

use super::{Finding, Findings, at, attribute, child, children, day, in_future, is_number, plain, sum, text};
use crate::Severity;
use crate::analyze::PartyDetails;
use crate::document::InvoiceSummary;
use crate::identity::DocumentIdentity;
use crate::peppol::Party;

pub(super) const SYNTAX: &str = "fatturapa";
const NAMESPACE: &str = "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2";
/// What the namespaces of the ordinary and the simplified invoice start with.
pub(super) const NAMESPACES: &str = "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/";
const ORDINARY: &str = "FatturaElettronica";
const SIMPLIFIED: &str = "FatturaElettronicaSemplificata";

const SELF_INVOICES: [&str; 6] = ["TD16", "TD17", "TD18", "TD19", "TD20", "TD29"];
const BUYER_NEEDS_VAT_NUMBER: [&str; 9] = ["TD16", "TD17", "TD18", "TD19", "TD20", "TD22", "TD23", "TD28", "TD29"];
const FOREIGN_SELLER: [&str; 4] = ["TD17", "TD18", "TD19", "TD28"];
const RETIRED_NATURES: [&str; 3] = ["N2", "N3", "N6"];

pub(super) fn matches(root: Node<'_, '_>) -> bool {
    match root.tag_name().name() {
        ORDINARY => root.tag_name().namespace() == Some(NAMESPACE) || old_version(root).is_some(),
        name => name == SIMPLIFIED,
    }
}

fn old_version<'a>(root: Node<'a, '_>) -> Option<&'a str> {
    root.tag_name().namespace()?.strip_prefix("http://www.fatturapa.gov.it/sdi/fatturapa/v").filter(|v| ["1.0", "1.1"].contains(v))
}

pub(super) fn profile_name(root: Node<'_, '_>) -> String {
    if root.tag_name().name() == SIMPLIFIED {
        return "FatturaPA simplified invoice".into();
    }
    format!("FatturaPA {}", old_version(root).unwrap_or("1.2"))
}

pub(super) fn ves_id(root: Node<'_, '_>) -> String {
    let supported = root.tag_name().name() == ORDINARY && root.tag_name().namespace() == Some(NAMESPACE);
    if supported { crate::registry::latest_ves_id("it.fatturapa", "invoice") } else { String::new() }
}

pub(super) fn unsupported(profile_name: &str) -> Finding {
    let message = format!("{profile_name} is not supported. Fakt-utils checks the ordinary FatturaPA invoice, format 1.2.");
    Finding { code: "FATTURAPA-VERSION", message }
}

pub(super) fn scope(profile_name: &str) -> Finding {
    let message = format!(
        "Checked: the {profile_name} schema and the checks of the Sistema di Interscambio (SdI) that need no register. Tax numbers, recipient codes and duplicates were not looked up."
    );
    Finding { code: "FATTURAPA-SCOPE", message }
}

/// A file may hold several invoices of one seller to one buyer. This is the first one.
pub(super) fn summarize(root: Node<'_, '_>, identity: DocumentIdentity) -> InvoiceSummary {
    let root = Some(root);
    let header = child(root, "FatturaElettronicaHeader");
    let body = child(root, "FatturaElettronicaBody");
    let general = at(body, &["DatiGenerali", "DatiGeneraliDocumento"]);
    let taxes = recaps(body).into_iter().map(|recap| text(Some(recap), &["Imposta"]));
    let payments = children(body, "DatiPagamento").flat_map(|payment| children(Some(payment), "DettaglioPagamento"));
    InvoiceSummary {
        invoice_id: text(general, &["Numero"]),
        type_code: text(general, &["TipoDocumento"]),
        issue_date: text(general, &["Data"]),
        seller_name: name(child(header, "CedentePrestatore")),
        buyer_name: name(child(header, "CessionarioCommittente")),
        currency: text(general, &["Divisa"]),
        line_count: lines(body).len(),
        tax_total: plain(sum(taxes)),
        grand_total: text(general, &["ImportoTotaleDocumento"]),
        due_payable: plain(sum(payments.map(|payment| text(Some(payment), &["ImportoPagamento"])))),
        guideline_id: root.and_then(|r| r.tag_name().namespace()).unwrap_or_default().into(),
        syntax_id: identity.syntax_id,
        profile_name: identity.profile_name,
        ves_id: identity.ves_id,
    }
}

fn name(party: Option<Node<'_, '_>>) -> String {
    let name = at(party, &["DatiAnagrafici", "Anagrafica"]);
    let company = text(name, &["Denominazione"]);
    if company.is_empty() { java_compat::strip(&format!("{} {}", text(name, &["Nome"]), text(name, &["Cognome"]))).into() } else { company }
}

pub(super) fn party_details(root: Node<'_, '_>, party: Party) -> PartyDetails {
    let element = at(Some(root), &["FatturaElettronicaHeader", if party == Party::Seller { "CedentePrestatore" } else { "CessionarioCommittente" }]);
    PartyDetails::new(party, &vat_number(element), &text(element, &["DatiAnagrafici", "CodiceFiscale"]), &text(element, &["Sede", "Nazione"]))
}

fn vat_number(party: Option<Node<'_, '_>>) -> String {
    let number = at(party, &["DatiAnagrafici", "IdFiscaleIVA"]);
    text(number, &["IdPaese"]) + &text(number, &["IdCodice"])
}

fn country(party: Option<Node<'_, '_>>) -> String {
    text(party, &["DatiAnagrafici", "IdFiscaleIVA", "IdPaese"])
}

fn lines<'a, 'd>(body: Option<Node<'a, 'd>>) -> Vec<Node<'a, 'd>> {
    children(child(body, "DatiBeniServizi"), "DettaglioLinee").collect()
}

fn recaps<'a, 'd>(body: Option<Node<'a, 'd>>) -> Vec<Node<'a, 'd>> {
    children(child(body, "DatiBeniServizi"), "DatiRiepilogo").collect()
}

fn general<'a, 'd: 'a>(body: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    at(Some(body), &["DatiGenerali", "DatiGeneraliDocumento"])
}

pub(super) fn add_rules(findings: Findings<'_>, root: Node<'_, '_>) {
    let bodies: Vec<_> = children(Some(root), "FatturaElettronicaBody").collect();
    let header = child(Some(root), "FatturaElettronicaHeader");
    let (seller, buyer) = (child(header, "CedentePrestatore"), child(header, "CessionarioCommittente"));
    let mut rules = Rules { findings, root, header, seller, buyer };
    rules.transmission();
    rules.tax_numbers();
    for body in &bodies {
        rules.document(*body);
        rules.parties(*body);
        rules.line_values(*body);
        rules.recapitulation(*body);
    }
    rules.lot(&bodies);
}

struct Rules<'r, 'a, 'd> {
    findings: Findings<'r>,
    root: Node<'a, 'd>,
    header: Option<Node<'a, 'd>>,
    seller: Option<Node<'a, 'd>>,
    buyer: Option<Node<'a, 'd>>,
}

impl<'a, 'd> Rules<'_, 'a, 'd> {
    fn error(&mut self, code: &str, element: Option<Node<'a, 'd>>, message: &str) {
        self.findings.error(code, element, message);
    }

    fn transmission(&mut self) {
        let transmission = child(self.header, "DatiTrasmissione");
        let recipient = child(transmission, "CodiceDestinatario");
        let format = text(transmission, &["FormatoTrasmissione"]);
        let code = text(recipient, &[]);
        if format != attribute(Some(self.root), "versione") {
            let m = "FormatoTrasmissione and the attribute versione differ.";
            self.error("SDI-00428", child(transmission, "FormatoTrasmissione"), m);
        }
        let public_sector = format == "FPA12";
        if code.len() == if public_sector { 7 } else { 6 } {
            let m = "CodiceDestinatario has 6 characters in an invoice to a public body (FPA12) and 7 in any other invoice (FPR12).";
            self.error("SDI-00427", recipient, m);
        }
        if code == "XXXXXXX" && country(self.buyer) == "IT" {
            self.error("SDI-00313", recipient, "The recipient code XXXXXXX is for buyers outside Italy.");
        }
        if is_sdi_mailbox(&text(transmission, &["PECDestinatario"])) {
            self.error("SDI-00330", child(transmission, "PECDestinatario"), "PECDestinatario is a mailbox of the SdI, not of the buyer.");
        }
    }

    /// The SdI looks the numbers up. A number with a wrong check digit is in no register, but the list of checks does
    /// not say so, which makes this a warning.
    fn tax_numbers(&mut self) {
        let representative = child(self.header, "RappresentanteFiscale");
        for (code, party) in [("SDI-00301", self.seller), ("SDI-00303", representative), ("SDI-00305", self.buyer)] {
            let number = at(party, &["DatiAnagrafici", "IdFiscaleIVA", "IdCodice"]);
            if number.is_some() && country(party) == "IT" && !has_check_digit(&text(number, &[])) {
                let m = "The Italian VAT number has a wrong length or check digit. The SdI refuses numbers that are not registered.";
                self.findings.warn(code, number, m);
            }
        }
    }

    fn document(&mut self, body: Node<'a, 'd>) {
        let general = general(body);
        let date = child(general, "Data");
        if in_future(&text(date, &[])) {
            self.findings.warn("SDI-00403", date, "The invoice date is in the future. The SdI refuses the file until that day.");
        }
        if !text(general, &["Numero"]).bytes().any(|b| b.is_ascii_digit()) {
            self.error("SDI-00425", child(general, "Numero"), "The invoice number has no digit.");
        }
        if text(general, &["TipoDocumento"]) == "TD04"
            && let Some(issued) = day(&text(date, &[]))
        {
            for related in children(child(Some(body), "DatiGenerali"), "DatiFattureCollegate").map(Some) {
                if day(&text(related, &["Data"])).is_some_and(|original| issued.epoch_day() < original.epoch_day()) {
                    self.error("SDI-00418", child(related, "Data"), "The credit note is older than the invoice it refers to.");
                }
            }
        }
        self.adjustments("SDI-00437", general);
        let withholding = child(general, "DatiRitenuta").is_some();
        for fund in children(general, "DatiCassaPrevidenziale") {
            self.rate(fund);
            self.nature("SDI-00413", "SDI-00414", fund, false);
            if !withholding && text(Some(fund), &["Ritenuta"]) == "SI" {
                let m = "The welfare fund contribution is subject to withholding tax, but DatiRitenuta is missing.";
                self.error("SDI-00415", Some(fund), m);
            }
        }
        let withheld = lines(Some(body)).into_iter().find(|line| text(Some(*line), &["Ritenuta"]) == "SI");
        if !withholding && withheld.is_some() {
            self.error("SDI-00411", withheld, "A line is subject to withholding tax, but DatiRitenuta is missing.");
        }
    }

    fn parties(&mut self, body: Node<'a, 'd>) {
        let kind = child(general(body), "TipoDocumento");
        let code = text(kind, &[]);
        let (seller, buyer) = (vat_number(self.seller), vat_number(self.buyer));
        if buyer.is_empty() && text(self.buyer, &["DatiAnagrafici", "CodiceFiscale"]).is_empty() {
            self.error("SDI-00417", self.buyer, "The buyer needs a VAT number (IdFiscaleIVA) or a tax code (CodiceFiscale).");
        } else if buyer.is_empty() && BUYER_NEEDS_VAT_NUMBER.contains(&code.as_str()) {
            let m = format!("The document type {code} needs the VAT number of the buyer (IdFiscaleIVA).");
            self.error("SDI-00475", self.buyer, &m);
        }
        if SELF_INVOICES.contains(&code.as_str()) && seller == buyer {
            self.error("SDI-00471", kind, &format!("With the document type {code} the seller and the buyer must differ."));
        }
        // With a tax code alone, the SdI looks up the VAT number that belongs to it.
        if code == "TD21" && !buyer.is_empty() && seller != buyer {
            self.error("SDI-00472", kind, "With the document type TD21 the seller and the buyer must be the same.");
        }
        let italian = country(self.seller) == "IT";
        if italian && FOREIGN_SELLER.contains(&code.as_str()) {
            self.error("SDI-00473", kind, &format!("The document type {code} needs a seller outside Italy."));
        } else if !italian && code == "TD29" {
            self.error("SDI-00473", kind, "The document type TD29 needs an Italian seller.");
        }
        if !italian && !buyer.is_empty() && country(self.buyer) != "IT" {
            self.error("SDI-00476", kind, "The seller or the buyer must be Italian.");
        }
    }

    fn line_values(&mut self, body: Node<'a, 'd>) {
        let kind = text(general(body), &["TipoDocumento"]);
        for line in lines(Some(body)) {
            self.rate(line);
            self.nature("SDI-00400", "SDI-00401", line, kind == "TD16");
            self.adjustments("SDI-00438", Some(line));
            if kind == "TD21" && number(line, "AliquotaIVA").signum() == 0 {
                self.error("SDI-00474", Some(line), "The document type TD21 allows no line with a VAT rate of zero.");
            }
            let expected = line_total(line);
            if (expected.clone() + -exact(line, "PrezzoTotale")).abs().compare(&super::number("0.01")).is_gt() {
                let expected = cents(expected);
                let m = format!("PrezzoTotale should be {expected} (unit price with its discounts and surcharges, times quantity).");
                self.error("SDI-00423", child(Some(line), "PrezzoTotale"), &m);
            }
        }
    }

    /// 00419 (fewer summaries than VAT rates) is left out: 00443 then reports the rate that is missing.
    fn recapitulation(&mut self, body: Node<'a, 'd>) {
        let general = general(body);
        let integration = text(general, &["TipoDocumento"]) == "TD16";
        // By rate: the first summary with it, and how far all of them are from the lines.
        let mut summaries: BTreeMap<Decimal, (Node<'a, 'd>, Decimal)> = BTreeMap::new();
        let mut natures = HashSet::new();
        for recap in recaps(Some(body)) {
            self.rate(recap);
            self.nature("SDI-00429", "SDI-00430", recap, integration);
            let nature = text(Some(recap), &["Natura"]);
            if text(Some(recap), &["EsigibilitaIVA"]) == "S" && nature.starts_with("N6") {
                let m = "Split payment (EsigibilitaIVA S) cannot be combined with reverse charge (Natura N6).";
                self.error("SDI-00420", Some(recap), m);
            }
            natures.insert(nature);
            let (rate, taxable) = (number(recap, "AliquotaIVA"), number(recap, "ImponibileImporto"));
            let tax = rate.multiply(&taxable).move_point_left(2).set_scale_half_up(2);
            if is_above(&tax.subtract(&number(recap, "Imposta")), "0.01") {
                let m = format!("Imposta should be {tax} (VAT rate times ImponibileImporto).");
                self.error("SDI-00421", child(Some(recap), "Imposta"), &m);
            }
            let difference = &mut summaries.entry(rate).or_insert((recap, Decimal::ZERO)).1;
            *difference = difference.add(&taxable).subtract(&number(recap, "Arrotondamento"));
        }
        let funds = children(general, "DatiCassaPrevidenziale").map(|fund| (fund, "ImportoContributoCassa"));
        let mut missing_rates: Vec<(String, Node<'a, 'd>)> = Vec::new();
        let mut missing_natures: Vec<(String, Node<'a, 'd>)> = Vec::new();
        for (element, amount) in funds.chain(lines(Some(body)).into_iter().map(|line| (line, "PrezzoTotale"))) {
            let rate = number(element, "AliquotaIVA");
            match summaries.get_mut(&rate) {
                Some((_, difference)) => *difference = difference.subtract(&number(element, amount)),
                None if missing_rates.iter().any(|(known, _)| *known == rate.to_plain_string()) => {}
                None => missing_rates.push((rate.to_plain_string(), element)),
            }
            let nature = text(Some(element), &["Natura"]);
            if !nature.is_empty() && !natures.contains(&nature) && !missing_natures.iter().any(|(known, _)| *known == nature) {
                missing_natures.push((nature, element));
            }
        }
        for (rate, element) in missing_rates {
            self.error("SDI-00443", child(Some(element), "AliquotaIVA"), &format!("No DatiRiepilogo has the VAT rate {rate}."));
        }
        for (nature, element) in missing_natures {
            self.error("SDI-00444", child(Some(element), "Natura"), &format!("No DatiRiepilogo has the Natura {nature}."));
        }
        for (rate, (recap, difference)) in summaries {
            if is_above(&difference, "1") {
                let by = shown(if difference.signum() < 0 { difference.negate() } else { difference });
                let m = format!("ImponibileImporto at the VAT rate {rate} differs by {by} from the lines.");
                self.error("SDI-00422", child(Some(recap), "ImponibileImporto"), &m);
            }
        }
    }

    fn rate(&mut self, element: Node<'a, 'd>) {
        let rate = number(element, "AliquotaIVA");
        if rate.signum() > 0 && rate < Decimal::new(1, 0) {
            self.error("SDI-00424", child(Some(element), "AliquotaIVA"), "The VAT rate is not a percentage. Write 22.00, not 0.22.");
        }
    }

    /// Natura says why no VAT is charged. Only the integration of a reverse charge invoice, TD16, has both.
    fn nature(&mut self, missing: &str, unexpected: &str, element: Node<'a, 'd>, integration: bool) {
        let natura = child(Some(element), "Natura");
        let nature = text(natura, &[]);
        let zero = number(element, "AliquotaIVA").signum() == 0;
        if zero && nature.is_empty() {
            self.error(missing, Some(element), "A VAT rate of zero needs Natura, the reason.");
        } else if !zero && !nature.is_empty() && !integration {
            self.error(unexpected, natura, "Natura is only for a VAT rate of zero.");
        }
        if RETIRED_NATURES.contains(&nature.as_str()) {
            let m = format!("Natura {nature} is no longer accepted. Use a detailed code, such as {nature}.1.");
            self.error("SDI-00445", natura, &m);
        }
    }

    fn adjustments(&mut self, code: &str, parent: Option<Node<'a, 'd>>) {
        for change in children(parent, "ScontoMaggiorazione").map(Some) {
            if child(change, "Percentuale").is_none() && child(change, "Importo").is_none() {
                self.error(code, change, "The discount or surcharge has neither Percentuale nor Importo.");
            }
        }
    }

    /// With Art73 the same number may return in the year, but not on the same day.
    fn lot(&mut self, bodies: &[Node<'a, 'd>]) {
        if bodies.len() < 2 {
            return;
        }
        let m = format!("The file holds {} invoices. The Overview shows the first one.", bodies.len());
        self.findings.add(Severity::Info, "SDI-LOT", Some(self.root), &m);
        let mut seen: HashMap<String, u32> = HashMap::new();
        for body in bodies {
            for whole_date in [true, false] {
                *seen.entry(key(*body, whole_date)).or_default() += 1;
            }
        }
        for body in bodies {
            let general = general(*body);
            if seen[&key(*body, text(general, &["Art73"]) == "SI")] > 1 {
                self.error("SDI-00409", child(general, "Numero"), "Two invoices of the file have the same number.");
            }
        }
    }
}

/// What tells an invoice of a file from the others: its year or day, its number, and whether it is a credit note.
fn key(body: Node<'_, '_>, whole_date: bool) -> String {
    let general = general(body);
    let date = text(general, &["Data"]);
    let credit = if text(general, &["TipoDocumento"]) == "TD04" { " credit " } else { " " };
    format!("{}{credit}{}", if whole_date { &date } else { date.get(..4).unwrap_or(&date) }, text(general, &["Numero"]))
}

fn is_sdi_mailbox(address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    let number = address.strip_prefix("sdi").and_then(|a| a.strip_suffix("@pec.fatturapa.it"));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn has_check_digit(number: &str) -> bool {
    let is_number = number.len() == 11 && number.bytes().all(|b| b.is_ascii_digit());
    let digits = number.bytes().enumerate().map(|(index, b)| u32::from(b.wrapping_sub(b'0')) * (1 + index as u32 % 2));
    is_number && digits.map(|digit| digit / 10 + digit % 10).sum::<u32>() % 10 == 0
}

/// The amount of a document that meets the schema; an optional one that is not there counts as zero.
fn number(parent: Node<'_, '_>, name: &str) -> Decimal {
    Some(text(Some(parent), &[name])).filter(|t| is_number(t)).and_then(|t| t.parse().ok()).unwrap_or(Decimal::ZERO)
}

fn exact(parent: Node<'_, '_>, name: &str) -> fakt_xpath::Decimal {
    super::decimal(&text(Some(parent), &[name])).unwrap_or_else(|| super::number("0"))
}

/// Discounts and surcharges change the unit price one after the other; an amount goes before a percentage.
fn line_total(line: Node<'_, '_>) -> fakt_xpath::Decimal {
    let mut price = exact(line, "PrezzoUnitario");
    for change in children(Some(line), "ScontoMaggiorazione") {
        let amount = if child(Some(change), "Importo").is_some() {
            exact(change, "Importo")
        } else {
            product(product(price.clone(), exact(change, "Percentuale")), super::number("0.01"))
        };
        let is_discount = text(Some(change), &["Tipo"]) == "SC";
        price = to_34_digits(price + if is_discount { -amount } else { amount });
    }
    if child(Some(line), "Quantita").is_none() { price } else { product(price, exact(line, "Quantita")) }
}

fn product(one: fakt_xpath::Decimal, other: fakt_xpath::Decimal) -> fakt_xpath::Decimal {
    match one.arithmetic(ArithOp::Mul, other) {
        Ok(Atomic::Dec(result)) => to_34_digits(result),
        _ => unreachable!("nothing is divided here"),
    }
}

/// Rounds half to even to the 34 digits of Java's `MathContext.DECIMAL128`.
fn to_34_digits(value: fakt_xpath::Decimal) -> fakt_xpath::Decimal {
    let text = value.to_plain_string();
    let (whole, decimals) = text.trim_start_matches('-').split_once('.').unwrap_or((text.trim_start_matches('-'), ""));
    let whole = whole.trim_start_matches('0').len();
    let digits = if whole > 0 { whole + decimals.len() } else { decimals.trim_start_matches('0').len() };
    if digits <= 34 { value } else { value.round(decimals.len() as i64 - (digits as i64 - 34), Round::Even) }
}

/// Half a cent goes away from zero.
fn cents(value: fakt_xpath::Decimal) -> String {
    let is_negative = value.signum() < 0;
    let rounded: Decimal = value.abs().round(2, Round::Nearest).to_plain_string().parse().unwrap_or(Decimal::ZERO);
    shown(if is_negative { rounded.negate() } else { rounded })
}

fn is_above(amount: &Decimal, limit: &str) -> bool {
    let limit: Decimal = limit.parse().expect("a number");
    *amount > limit || *amount < limit.negate()
}

fn shown(amount: Decimal) -> String {
    amount.set_scale_half_up(2).to_plain_string()
}
