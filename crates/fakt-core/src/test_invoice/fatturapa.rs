//! Writes a test invoice as a FatturaPA invoice between companies (FPR12), or as its credit note (TD04):
//! `FatturaPaWriter` of the Java core.

use super::xml::{amount, group, text};
use super::{Adjustment, Company, PAYMENT_DAYS, TestInvoice, VatTotal, WHOLE_INVOICE};
use crate::decimal::Decimal;
use crate::dom::{self, Document, Element};

/// The example of the IBAN registry. It belongs to nobody.
const EXAMPLE_IBAN: &str = "IT60X0542811101000000123456";
const FORMAT: &str = "FPR12";

pub(super) fn write(invoice: &TestInvoice) -> String {
    let mut root = Element::new(invoice.format.specification(), "p:FatturaElettronica");
    root.declarations = vec![("p".into(), root.ns.clone())];
    root.set_attribute("versione", FORMAT);
    header(group(&mut root, "FatturaElettronicaHeader"), invoice);
    let body = group(&mut root, "FatturaElettronicaBody");
    general(group(body, "DatiGenerali"), invoice);
    let totals = invoice.totals();
    let goods = group(body, "DatiBeniServizi");
    for (index, total) in totals.line_amounts.iter().enumerate() {
        line(goods, invoice, index, total);
    }
    let whole = invoice.adjustments.iter().filter(|change| change.line == WHOLE_INVOICE);
    for (index, change) in whole.enumerate() {
        whole_invoice(goods, invoice.lines.len() + index + 1, change);
    }
    for vat in &totals.vat {
        recapitulation(goods, vat);
    }
    if !invoice.credit_note && totals.due.signum() > 0 {
        let terms = group(body, "DatiPagamento");
        text(terms, "CondizioniPagamento", "TP02");
        let payment = group(terms, "DettaglioPagamento");
        text(payment, "ModalitaPagamento", "MP05");
        text(payment, "DataScadenzaPagamento", &invoice.issue_date.plus_days(PAYMENT_DAYS).to_string());
        amount(payment, "ImportoPagamento", &totals.due);
        text(payment, "IBAN", EXAMPLE_IBAN);
    }
    dom::serialize(&Document::with_root(root), true)
}

fn header(header: &mut Element, invoice: &TestInvoice) {
    let (seller, buyer) = (invoice.country.seller(), invoice.country.buyer());
    let transmission = group(header, "DatiTrasmissione");
    tax_number(transmission, "IdTrasmittente", invoice, &seller);
    text(transmission, "ProgressivoInvio", "00001");
    text(transmission, "FormatoTrasmissione", FORMAT);
    // The code for a buyer whose channel is not known.
    text(transmission, "CodiceDestinatario", "0000000");
    party(group(header, "CedentePrestatore"), invoice, &seller, true);
    party(group(header, "CessionarioCommittente"), invoice, &buyer, false);
}

fn tax_number(parent: &mut Element, name: &str, invoice: &TestInvoice, company: &Company) {
    let number = group(parent, name);
    text(number, "IdPaese", invoice.country.code());
    text(number, "IdCodice", company.legal_id);
}

fn party(party: &mut Element, invoice: &TestInvoice, company: &Company, is_seller: bool) {
    let details = group(party, "DatiAnagrafici");
    tax_number(details, "IdFiscaleIVA", invoice, company);
    text(details, "CodiceFiscale", company.legal_id);
    text(group(details, "Anagrafica"), "Denominazione", company.name);
    if is_seller {
        text(details, "RegimeFiscale", "RF01");
    }
    let address = group(party, "Sede");
    text(address, "Indirizzo", company.street);
    text(address, "CAP", company.postal_code);
    text(address, "Comune", company.city);
    text(address, "Provincia", company.region);
    text(address, "Nazione", invoice.country.code());
}

fn general(general: &mut Element, invoice: &TestInvoice) {
    let document = group(general, "DatiGeneraliDocumento");
    text(document, "TipoDocumento", invoice.format.type_code(invoice.credit_note));
    text(document, "Divisa", invoice.country.currency());
    text(document, "Data", &invoice.issue_date.to_string());
    text(document, "Numero", &invoice.number);
    amount(document, "ImportoTotaleDocumento", &invoice.totals().total);
    if invoice.credit_note {
        let related = group(general, "DatiFattureCollegate");
        text(related, "IdDocumento", &invoice.preceding_number);
        text(related, "Data", &invoice.preceding_date.map(|d| d.to_string()).unwrap_or_default());
    }
}

fn line(goods: &mut Element, invoice: &TestInvoice, index: usize, total: &Decimal) {
    let line = &invoice.lines[index];
    let element = group(goods, "DettaglioLinee");
    text(element, "NumeroLinea", &(index + 1).to_string());
    text(element, "Descrizione", &line.description);
    amount(element, "Quantita", &two_decimals(line.quantity));
    text(element, "UnitaMisura", "PZ");
    amount(element, "PrezzoUnitario", &two_decimals(line.net_price));
    for change in invoice.adjustments.iter().filter(|change| change.line == index as i32) {
        let adjustment = group(element, "ScontoMaggiorazione");
        text(adjustment, "Tipo", if change.charge { "MG" } else { "SC" });
        // It changes the unit price, so the amount of the whole line is spread over the quantity.
        amount(adjustment, "Importo", &divided(&change.amount, &line.quantity));
    }
    amount(element, "PrezzoTotale", total);
    rate(element, &line.vat_rate);
}

/// ScontoMaggiorazione of the whole document would leave the taxable amount as it is, so this is a line.
fn whole_invoice(goods: &mut Element, number: usize, change: &Adjustment) {
    let element = group(goods, "DettaglioLinee");
    text(element, "NumeroLinea", &number.to_string());
    text(element, "TipoCessionePrestazione", if change.charge { "AC" } else { "SC" });
    text(element, "Descrizione", if change.charge { "Freight service" } else { "Discount" });
    amount(element, "PrezzoUnitario", &change.signed());
    amount(element, "PrezzoTotale", &change.signed());
    rate(element, change.vat_rate.as_ref().expect("checked"));
}

fn recapitulation(goods: &mut Element, vat: &VatTotal) {
    let element = group(goods, "DatiRiepilogo");
    rate(element, &vat.rate);
    amount(element, "ImponibileImporto", &vat.taxable);
    amount(element, "Imposta", &vat.tax);
    if vat.rate.signum() == 0 {
        text(element, "RiferimentoNormativo", "Operazione esente (test)");
    } else {
        text(element, "EsigibilitaIVA", "I");
    }
}

/// A rate of zero needs its reason; N4 is exempt.
fn rate(parent: &mut Element, rate: &Decimal) {
    amount(parent, "AliquotaIVA", &rate.set_scale_half_up(2));
    if rate.signum() == 0 {
        text(parent, "Natura", "N4");
    }
}

fn two_decimals(value: Decimal) -> Decimal {
    if value.scale() < 2 { value.set_scale_half_up(2) } else { value }
}

/// With eight decimals, half up. Both are above zero.
fn divided(amount: &Decimal, quantity: &Decimal) -> Decimal {
    let dividend = amount.unscaled() * 10i128.pow(8 + quantity.scale());
    let divisor = quantity.unscaled() * 10i128.pow(amount.scale());
    Decimal::new((dividend * 2 + divisor) / (divisor * 2), 8)
}
