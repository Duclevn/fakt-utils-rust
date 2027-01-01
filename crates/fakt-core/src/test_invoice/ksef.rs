//! Writes a test invoice in the structure FA(3) of KSeF: `KsefWriter` of the Java core. Poland has no credit note: a
//! correcting invoice (KOR) states the difference, here the whole invoice with the sign turned around.

use super::xml::{amount, group, text};
use super::{Adjustment, Company, PAYMENT_DAYS, TestInvoice, WHOLE_INVOICE, dec};
use crate::date::Date;
use crate::decimal::Decimal;
use crate::dom::{self, Document, Element};

/// The example of the IBAN registry, without its country. It belongs to nobody.
const EXAMPLE_ACCOUNT: &str = "61109010140000071219812874";
/// Each rate with the fields of its net and its VAT amount, in the order of the schema.
const NET_FIELDS: [(&str, &str, Option<&str>); 4] =
    [("23", "P_13_1", Some("P_14_1")), ("8", "P_13_2", Some("P_14_2")), ("5", "P_13_3", Some("P_14_3")), ("0", "P_13_6_1", None)];

pub(super) fn write(invoice: &TestInvoice) -> String {
    let mut root = Element::new(invoice.format.specification(), "Faktura");
    root.declarations = vec![("".into(), root.ns.clone())];
    let heading = group(&mut root, "Naglowek");
    let form = text(heading, "KodFormularza", "FA");
    form.set_attribute("kodSystemowy", "FA (3)");
    form.set_attribute("wersjaSchemy", "1-0E");
    text(heading, "WariantFormularza", "3");
    // The schema takes no earlier day of creation.
    let first = Date::new(2025, 9, 1).expect("a date");
    let created = if invoice.issue_date.epoch_day() < first.epoch_day() { first } else { invoice.issue_date };
    text(heading, "DataWytworzeniaFa", &format!("{created}T00:00:00Z"));
    text(heading, "SystemInfo", "Fakt-utils");
    party(group(&mut root, "Podmiot1"), invoice, &invoice.country.seller());
    let buyer = group(&mut root, "Podmiot2");
    party(buyer, invoice, &invoice.country.buyer());
    // Neither a unit of a local authority nor a member of a VAT group.
    text(buyer, "JST", "2");
    text(buyer, "GV", "2");
    Body { invoice, line_number: 0 }.write(group(&mut root, "Fa"));
    dom::serialize(&Document::with_root(root), true)
}

fn party(party: &mut Element, invoice: &TestInvoice, company: &Company) {
    let numbers = group(party, "DaneIdentyfikacyjne");
    text(numbers, "NIP", company.legal_id);
    text(numbers, "Nazwa", company.name);
    let address = group(party, "Adres");
    text(address, "KodKraju", invoice.country.code());
    text(address, "AdresL1", company.street);
    text(address, "AdresL2", &format!("{} {}", company.postal_code, company.city));
}

struct Body<'a> {
    invoice: &'a TestInvoice,
    line_number: usize,
}

impl Body<'_> {
    fn write(mut self, body: &mut Element) {
        let invoice = self.invoice;
        let (totals, day) = (invoice.totals(), invoice.issue_date.to_string());
        text(body, "KodWaluty", invoice.country.currency());
        text(body, "P_1", &day);
        text(body, "P_2", &invoice.number);
        if !invoice.credit_note {
            text(body, "P_6", &day);
        }
        for (rate, net, tax) in NET_FIELDS {
            for vat in totals.vat.iter().filter(|vat| vat.rate == dec(rate)) {
                amount(body, net, &self.signed(vat.taxable));
                if let Some(tax) = tax {
                    amount(body, tax, &self.signed(vat.tax));
                }
            }
        }
        amount(body, "P_15", &self.signed(totals.total));
        notes(group(body, "Adnotacje"));
        text(body, "RodzajFaktury", invoice.format.type_code(invoice.credit_note));
        if invoice.credit_note {
            text(body, "PrzyczynaKorekty", "Korekta testowa");
            let corrected = group(body, "DaneFaKorygowanej");
            text(corrected, "DataWystFaKorygowanej", &invoice.preceding_date.map(|d| d.to_string()).unwrap_or_default());
            text(corrected, "NrFaKorygowanej", &invoice.preceding_number);
            // The invoice it corrects was issued outside KSeF, so it has no KSeF number.
            text(corrected, "NrKSeFN", "1");
        }
        for index in 0..invoice.lines.len() {
            self.line(body, index);
        }
        for change in invoice.adjustments.iter().filter(|change| change.line == WHOLE_INVOICE) {
            self.extra_line(body, change, change.vat_rate.as_ref().expect("checked"));
        }
        if !invoice.credit_note && totals.due.signum() > 0 {
            let payment = group(body, "Platnosc");
            text(group(payment, "TerminPlatnosci"), "Termin", &invoice.issue_date.plus_days(PAYMENT_DAYS).to_string());
            text(payment, "FormaPlatnosci", "6");
            text(group(payment, "RachunekBankowy"), "NrRB", EXAMPLE_ACCOUNT);
        }
    }

    /// A line has a field for discounts, but none for charges, which become lines of their own.
    fn line(&mut self, body: &mut Element, index: usize) {
        let line = &self.invoice.lines[index];
        let own = || self.invoice.adjustments.iter().filter(|change| change.line == index as i32);
        let discount = own().filter(|change| !change.charge).fold(Decimal::ZERO, |sum, change| sum.add(&change.amount));
        let charges: Vec<_> = own().filter(|change| change.charge).collect();
        let element = self.numbered(body, &line.description, line.quantity);
        amount(element, "P_9A", &line.net_price);
        if discount.signum() > 0 {
            amount(element, "P_10", &self.signed(discount));
        }
        amount(element, "P_11", &self.signed(line.amount().subtract(&discount)));
        text(element, "P_12", &rate(&line.vat_rate));
        for change in charges {
            self.extra_line(body, change, &line.vat_rate);
        }
    }

    fn extra_line(&mut self, body: &mut Element, change: &Adjustment, vat_rate: &Decimal) {
        let element = self.numbered(body, if change.charge { "Freight service" } else { "Discount" }, Decimal::new(1, 0));
        amount(element, "P_9A", &change.signed());
        amount(element, "P_11", &self.signed(change.signed()));
        text(element, "P_12", &rate(vat_rate));
    }

    fn numbered<'e>(&mut self, body: &'e mut Element, description: &str, quantity: Decimal) -> &'e mut Element {
        self.line_number += 1;
        let element = group(body, "FaWiersz");
        text(element, "NrWierszaFa", &self.line_number.to_string());
        text(element, "P_7", description);
        text(element, "P_8A", "szt.");
        amount(element, "P_8B", &self.signed(quantity));
        element
    }

    fn signed(&self, value: Decimal) -> Decimal {
        if self.invoice.credit_note { value.negate() } else { value }
    }
}

/// None of the special procedures applies: no cash accounting, self-billing, reverse charge, exemption or margin.
fn notes(notes: &mut Element) {
    for name in ["P_16", "P_17", "P_18", "P_18A"] {
        text(notes, name, "2");
    }
    text(group(notes, "Zwolnienie"), "P_19N", "1");
    text(group(notes, "NoweSrodkiTransportu"), "P_22N", "1");
    text(notes, "P_23", "2");
    text(group(notes, "PMarzy"), "P_PMarzyN", "1");
}

/// 0 KR is the rate of zero within Poland.
fn rate(rate: &Decimal) -> String {
    if rate.signum() == 0 { "0 KR".into() } else { rate.to_plain_string() }
}
