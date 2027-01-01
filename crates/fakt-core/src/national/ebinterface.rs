//! ebInterface, the Austrian invoice format: `EbInterfaceSupport` of the Java core. It is an XML syntax of its own,
//! which DDD does not know. phive checks the schema. What e-Rechnung.gv.at, the portal of the Austrian public sector,
//! asks for beyond it is checked here, with warnings: an invoice to a company is valid without it.
//! See <https://www.erechnung.gv.at/erb/en_GB/tec_formats_ebinterface>.

use fakt_xpath::Atomic;
use fakt_xpath::ast::ArithOp;
use roxmltree::Node;

use super::{Finding, Findings, attribute, child, children, decimal, number, text};
use crate::analyze::PartyDetails;
use crate::document::InvoiceSummary;
use crate::identity::DocumentIdentity;
use crate::peppol::Party;

pub(super) const SYNTAX: &str = "ebinterface";
/// The versions that the Austrian public sector accepts. The newer 6.2 is not among them.
const VERSIONS: [&str; 4] = ["4.3", "5.0", "6.0", "6.1"];
/// What the namespace of every version starts with.
pub(super) const NAMESPACE: &str = "http://www.ebinterface.at/schema/";

const DOCUMENT_TYPES: [&str; 5] = ["Invoice", "InvoiceForAdvancePayment", "InvoiceForPartialDelivery", "FinalSettlement", "CreditMemo"];
const MAX_LINES: usize = 999;
const MAX_DISCOUNTS: usize = 2;
const MAX_DELIVERY_DESCRIPTION: usize = 500;
/// Ten to the number of decimals that a divided quantity or price may have.
const MAX_DECIMALS: &str = "10000";

/// The ebInterface version of the document, such as `6.1`, or `None` for any other XML.
pub(super) fn version(root: Node<'_, '_>) -> Option<String> {
    let name = root.tag_name();
    let (major, minor) = name.namespace()?.strip_prefix(NAMESPACE)?.strip_suffix('/')?.split_once('p')?;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (name.name() == "Invoice" && number(major) && number(minor)).then(|| format!("{major}.{minor}"))
}

/// An old version has no rule set here, so no VESID.
pub(super) fn ves_id(version: &str) -> String {
    if VERSIONS.contains(&version) { format!("at.ebinterface:invoice:{version}") } else { String::new() }
}

pub(super) fn unsupported(profile_name: &str) -> Finding {
    let message = format!("{profile_name} is not supported. e-Rechnung.gv.at accepts the versions {}.", VERSIONS.join(", "));
    Finding { code: "EBINTERFACE-VERSION", message }
}

pub(super) fn scope(profile_name: &str) -> Finding {
    let message = format!("Checked: the {profile_name} schema and the content rules of e-Rechnung.gv.at. The amounts were not recalculated.");
    Finding { code: "EBINTERFACE-SCOPE", message }
}

pub(super) fn summarize(root: Node<'_, '_>, identity: DocumentIdentity) -> InvoiceSummary {
    let root = Some(root);
    InvoiceSummary {
        invoice_id: text(root, &["InvoiceNumber"]),
        type_code: attribute(root, "DocumentType"),
        issue_date: text(root, &["InvoiceDate"]),
        seller_name: text(root, &["Biller", "Address", "Name"]),
        buyer_name: text(root, &["InvoiceRecipient", "Address", "Name"]),
        currency: attribute(root, "InvoiceCurrency"),
        line_count: lines(root).len(),
        tax_total: tax_total(root),
        grand_total: text(root, &["TotalGrossAmount"]),
        due_payable: text(root, &["PayableAmount"]),
        guideline_id: root.and_then(|r| r.tag_name().namespace()).unwrap_or_default().into(),
        syntax_id: identity.syntax_id,
        profile_name: identity.profile_name,
        ves_id: identity.ves_id,
    }
}

pub(super) fn party_details(root: Node<'_, '_>, party: Party) -> PartyDetails {
    let element = child(Some(root), if party == Party::Seller { "Biller" } else { "InvoiceRecipient" });
    let country = child(child(element, "Address"), "Country");
    PartyDetails::new(party, &text(element, &["VATIdentificationNumber"]), "", &attribute(country, "CountryCode"))
}

/// ebInterface states the tax per rate only: `Tax/TaxItem`, and `Tax/VAT/VATItem` in version 4.
fn tax_total(root: Option<Node<'_, '_>>) -> String {
    let tax = child(root, "Tax");
    let items = children(tax, "TaxItem").chain(children(child(tax, "VAT"), "VATItem"));
    let amounts = items.filter_map(|item| {
        let amount = text(Some(item), &["TaxAmount"]);
        decimal(&if amount.is_empty() { text(Some(item), &["Amount"]) } else { amount })
    });
    amounts.reduce(|sum, amount| sum + amount).map(|sum| sum.to_plain_string()).unwrap_or_default()
}

/// Adds a warning for each rule of e-Rechnung.gv.at that an invoice with a valid schema breaks.
pub(super) fn add_rules(findings: Findings<'_>, root: Node<'_, '_>) {
    let mut rules = Rules { findings, root, lines: lines(Some(root)) };
    rules.header();
    rules.orders();
    rules.line_values();
    rules.payment();
}

struct Rules<'r, 'a, 'd> {
    findings: Findings<'r>,
    root: Node<'a, 'd>,
    lines: Vec<Node<'a, 'd>>,
}

impl<'a, 'd> Rules<'_, 'a, 'd> {
    fn warn(&mut self, code: &str, element: Option<Node<'a, 'd>>, message: &str) {
        self.findings.warn(code, element, message);
    }

    fn header(&mut self) {
        let root = Some(self.root);
        let kind = attribute(root, "DocumentType");
        if !DOCUMENT_TYPES.contains(&kind.as_str()) {
            let m = format!(
                "The document type {kind} is not accepted. Use Invoice, InvoiceForAdvancePayment, InvoiceForPartialDelivery, FinalSettlement or CreditMemo."
            );
            self.warn("AT-GOV-DOCUMENT-TYPE", root, &m);
        }
        let biller = child(root, "Biller");
        if text(biller, &["InvoiceRecipientsBillerID"]).is_empty() {
            self.warn("AT-GOV-SUPPLIER-NUMBER", biller, "The supplier number (InvoiceRecipientsBillerID) is missing.");
        }
        if text(biller, &["Address", "Email"]).is_empty() && text(biller, &["Contact", "Email"]).is_empty() {
            self.warn("AT-GOV-EMAIL", biller, "An email address of the biller is missing.");
        }
        let mut deliveries: Vec<_> = children(root, "Delivery").collect();
        let every_line = self.lines.iter().all(|line| child(Some(*line), "Delivery").is_some());
        if deliveries.is_empty() && !every_line {
            self.warn("AT-GOV-DELIVERY", root, "The delivery date or service period is missing.");
        }
        deliveries.extend(self.lines.iter().flat_map(|line| children(Some(*line), "Delivery")));
        for delivery in deliveries {
            // Java counts UTF-16 units.
            if text(Some(delivery), &["Description"]).encode_utf16().count() > MAX_DELIVERY_DESCRIPTION {
                let description = child(Some(delivery), "Description");
                self.warn("AT-GOV-DELIVERY-TEXT", description, "The delivery description is longer than 500 characters.");
            }
        }
    }

    fn orders(&mut self) {
        const POSITION: &str =
            "A 10-digit federal order number needs the number of the order position in every line (InvoiceRecipientsOrderReference/OrderPositionNumber).";
        let recipient = child(Some(self.root), "InvoiceRecipient");
        let order = text(recipient, &["OrderReference", "OrderID"]);
        if order.is_empty() {
            self.warn("AT-GOV-ORDER", recipient, "The order reference (OrderReference/OrderID) is missing.");
            return;
        }
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let federal_order_number = order.len() == 10 && digits(&order);
        for line in self.lines.clone() {
            let Some(reference) = child(Some(line), "InvoiceRecipientsOrderReference") else {
                if federal_order_number {
                    self.warn("AT-GOV-ORDER-POSITION", Some(line), POSITION);
                }
                continue;
            };
            if text(Some(reference), &["OrderID"]) != order {
                let m = "The line names another order than the invoice. An invoice may refer to one order only.";
                self.warn("AT-GOV-ONE-ORDER", Some(reference), m);
            }
            if federal_order_number && !digits(&text(Some(reference), &["OrderPositionNumber"])) {
                self.warn("AT-GOV-ORDER-POSITION", Some(reference), POSITION);
            }
        }
    }

    fn line_values(&mut self) {
        let details = child(Some(self.root), "Details");
        if self.lines.len() > MAX_LINES || children(details, "BelowTheLineItem").count() > MAX_LINES {
            self.warn("AT-GOV-LINES", details, "The invoice has more than 999 lines.");
        }
        for line in self.lines.clone().into_iter().map(Some) {
            let price = child(line, "UnitPrice");
            let base = attribute(price, "BaseQuantity");
            if !base.is_empty() && !divides(&text(line, &["Quantity"]), &base) && !divides(&text(line, &["UnitPrice"]), &base) {
                let m = "Neither the quantity nor the unit price divided by BaseQuantity has at most 4 decimals.";
                self.warn("AT-GOV-BASE-QUANTITY", price, m);
            }
        }
    }

    fn payment(&mut self) {
        let root = Some(self.root);
        let conditions = child(root, "PaymentConditions");
        let discounts: Vec<_> = children(conditions, "Discount").collect();
        for discount in &discounts {
            let percentage = decimal(&text(Some(*discount), &["Percentage"]));
            if percentage.is_some_and(|p| p.signum() <= 0 || p.compare(&number("100")).is_ge()) {
                self.warn("AT-GOV-DISCOUNT", Some(*discount), "A cash discount must be above 0 % and below 100 %.");
            }
        }
        if discounts.len() > MAX_DISCOUNTS {
            self.warn("AT-GOV-DISCOUNTS", conditions, "The invoice has more than 2 cash discounts.");
        }

        let sign = decimal(&text(root, &["PayableAmount"])).map_or(0, |payable| payable.signum());
        // A credit note with a negative amount is an invoice, and the other way round.
        let credit_note = if attribute(root, "DocumentType") == "CreditMemo" { sign >= 0 } else { sign < 0 };
        let Some(method) = child(root, "PaymentMethod") else {
            if !credit_note {
                self.warn("AT-GOV-PAYMENT", root, "The payment method is missing.");
            }
            return;
        };
        let method = Some(method);
        if child(method, "NoPayment").is_some() && !credit_note && sign != 0 {
            self.warn("AT-GOV-NO-PAYMENT", method, "NoPayment is for credit notes and invoices with nothing to pay.");
        }
        if child(method, "PaymentCard").is_some() || child(method, "OtherPayment").is_some() {
            let m = "PaymentCard and OtherPayment are not accepted. Use UniversalBankTransaction or SEPADirectDebit.";
            self.warn("AT-GOV-PAYMENT-METHOD", method, m);
        }
        if let Some(transfer) = child(method, "UniversalBankTransaction") {
            let accounts: Vec<_> = children(Some(transfer), "BeneficiaryAccount").collect();
            if accounts.len() != 1 {
                self.warn("AT-GOV-ACCOUNT", Some(transfer), "A bank transfer needs exactly one BeneficiaryAccount.");
            }
            for account in accounts {
                if text(Some(account), &["IBAN"]).is_empty() {
                    self.warn("AT-GOV-IBAN", Some(account), "The IBAN of the account is missing.");
                }
            }
        }
        if let Some(debit) = child(method, "SEPADirectDebit") {
            let mut missing = vec!["Type", "IBAN", "BankAccountOwner", "CreditorID", "MandateReference", "DebitCollectionDate"];
            missing.retain(|name| text(Some(debit), &[name]).is_empty());
            if !missing.is_empty() {
                self.warn("AT-GOV-DIRECT-DEBIT", Some(debit), &format!("The SEPA direct debit lacks {}.", missing.join(", ")));
            }
        }
    }
}

/// Whether the quotient of two numbers of the document has at most four decimals.
fn divides(value: &str, base: &str) -> bool {
    let (Some(dividend), Some(divisor)) = (decimal(value), decimal(base)) else { return false };
    let shifted = dividend.arithmetic(ArithOp::Mul, number(MAX_DECIMALS));
    let Ok(Atomic::Dec(shifted)) = shifted else { return false };
    // A division by zero is an error.
    matches!(shifted.arithmetic(ArithOp::Mod, divisor), Ok(Atomic::Dec(rest)) if rest.is_zero())
}

fn lines<'a, 'd>(root: Option<Node<'a, 'd>>) -> Vec<Node<'a, 'd>> {
    children(child(root, "Details"), "ItemList").flat_map(|list| children(Some(list), "ListLineItem")).collect()
}
