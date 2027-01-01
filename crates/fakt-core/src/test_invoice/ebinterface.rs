//! Writes a test invoice as ebInterface 6.1, with what e-Rechnung.gv.at asks for beyond the schema:
//! `EbInterfaceWriter` of the Java core. Elements are appended in the order of the schema.

use super::{Adjustment, Company, TestInvoice, Totals, WHOLE_INVOICE};
use crate::decimal::Decimal;
use crate::dom::{self, Document, Element};

const PAYMENT_DAYS: i64 = 30;
/// The form of a federal order reference: the purchasing group, a colon and the buyer's own reference.
const ORDER_REFERENCE: &str = "Z01:TEST-REFERENCE";
/// The example numbers of the portal's documentation and of the IBAN registry. They belong to nobody.
const SUPPLIER_NUMBER: &str = "50012345";
const EXAMPLE_IBAN: &str = "AT611904300234573201";

/// An element in the namespace of its parent.
fn group<'e>(parent: &'e mut Element, name: &str) -> &'e mut Element {
    let element = Element::new(&parent.ns, name);
    parent.append(element)
}

fn text<'e>(parent: &'e mut Element, name: &str, value: &str) -> &'e mut Element {
    let element = group(parent, name);
    element.set_text_content(value);
    element
}

fn amount(parent: &mut Element, name: &str, value: &Decimal) {
    text(parent, name, &value.to_plain_string());
}

fn tax_item<'e>(parent: &'e mut Element, taxable: &Decimal, rate: &Decimal) -> &'e mut Element {
    let item = group(parent, "TaxItem");
    amount(item, "TaxableAmount", taxable);
    text(item, "TaxPercent", &rate.to_plain_string()).set_attribute("TaxCategoryCode", if rate.signum() == 0 { "Z" } else { "S" });
    item
}

fn adjustment<'e>(parent: &'e mut Element, change: &Adjustment, name: &str, base: &Decimal) -> &'e mut Element {
    let element = group(parent, name);
    amount(element, "BaseAmount", base);
    amount(element, "Amount", &change.amount);
    text(element, "Comment", if change.charge { "Freight service" } else { "Discount" });
    element
}

pub(super) fn write(invoice: &TestInvoice) -> String {
    let namespace = invoice.format.specification();
    let (country, credit) = (invoice.country, invoice.credit_note);
    let mut root = Element::new(namespace, "Invoice");
    root.declarations = vec![("".into(), root.ns.clone())];
    root.set_attribute("DocumentType", invoice.format.type_code(credit));
    root.set_attribute("GeneratingSystem", "Fakt-utils");
    root.set_attribute("InvoiceCurrency", country.currency());
    root.set_attribute("Language", "en");

    let day = invoice.issue_date.to_string();
    text(&mut root, "InvoiceNumber", &invoice.number);
    text(&mut root, "InvoiceDate", &day);
    if credit {
        let related = group(&mut root, "RelatedDocument");
        text(related, "InvoiceNumber", &invoice.preceding_number);
        text(related, "InvoiceDate", &invoice.preceding_date.map(|d| d.to_string()).unwrap_or_default());
        text(related, "DocumentType", invoice.format.type_code(false));
    }
    text(group(&mut root, "Delivery"), "Date", &day);
    let biller = group(&mut root, "Biller");
    text(biller, "VATIdentificationNumber", country.seller().vat_id);
    address(biller, invoice, &country.seller(), true);
    text(biller, "InvoiceRecipientsBillerID", SUPPLIER_NUMBER);
    let recipient = group(&mut root, "InvoiceRecipient");
    text(recipient, "VATIdentificationNumber", country.buyer().vat_id);
    text(group(recipient, "OrderReference"), "OrderID", ORDER_REFERENCE);
    address(recipient, invoice, &country.buyer(), false);

    let totals = invoice.totals();
    let lines = group(group(&mut root, "Details"), "ItemList");
    for index in 0..invoice.lines.len() {
        line(lines, invoice, index, &totals.line_amounts[index]);
    }
    invoice_adjustments(&mut root, invoice, &totals);
    let tax = group(&mut root, "Tax");
    for vat in &totals.vat {
        amount(tax_item(tax, &vat.taxable, &vat.rate), "TaxAmount", &vat.tax);
    }
    amount(&mut root, "TotalGrossAmount", &totals.total);
    amount(&mut root, "PayableAmount", &totals.due);
    let payment = group(&mut root, "PaymentMethod");
    if credit || totals.due.signum() == 0 {
        group(payment, "NoPayment");
    } else {
        let account = group(group(payment, "UniversalBankTransaction"), "BeneficiaryAccount");
        text(account, "IBAN", EXAMPLE_IBAN);
        text(account, "BankAccountOwner", country.seller().name);
        text(group(&mut root, "PaymentConditions"), "DueDate", &invoice.issue_date.plus_days(PAYMENT_DAYS).to_string());
    }
    dom::serialize(&Document::with_root(root), true)
}

fn address(parent: &mut Element, invoice: &TestInvoice, company: &Company, email: bool) {
    let address = group(parent, "Address");
    text(address, "Name", company.name);
    text(address, "Street", company.street);
    text(address, "Town", company.city);
    text(address, "ZIP", company.postal_code);
    text(address, "Country", invoice.country.label()).set_attribute("CountryCode", invoice.country.code());
    if email {
        text(address, "Email", "test@example.com");
    }
}

fn line(parent: &mut Element, invoice: &TestInvoice, index: usize, line_amount: &Decimal) {
    let line = &invoice.lines[index];
    let element = group(parent, "ListLineItem");
    text(element, "PositionNumber", &(index + 1).to_string());
    text(element, "Description", &line.description);
    text(element, "Quantity", &line.quantity.to_plain_string()).set_attribute("Unit", "C62");
    amount(element, "UnitPrice", &line.net_price);
    let own: Vec<_> = invoice.adjustments.iter().filter(|change| change.line == index as i32).collect();
    if !own.is_empty() {
        let changes = group(element, "ReductionAndSurchargeListLineItemDetails");
        for change in own {
            adjustment(changes, change, if change.charge { "SurchargeListLineItem" } else { "ReductionListLineItem" }, &line.amount());
        }
    }
    tax_item(element, line_amount, &line.vat_rate);
    amount(element, "LineItemAmount", line_amount);
}

fn invoice_adjustments(root: &mut Element, invoice: &TestInvoice, totals: &Totals) {
    let own: Vec<_> = invoice.adjustments.iter().filter(|change| change.line == WHOLE_INVOICE).collect();
    if own.is_empty() {
        return;
    }
    let changes = group(root, "ReductionAndSurchargeDetails");
    for change in own {
        let element = adjustment(changes, change, if change.charge { "Surcharge" } else { "Reduction" }, &totals.lines);
        tax_item(element, &change.amount, change.vat_rate.as_ref().expect("checked"));
    }
}
