//! ebInterface, the Austrian invoice format: `EbInterfaceSupport` of the Java core. It is an XML syntax of its own,
//! which DDD does not know. phive checks the schema. What e-Rechnung.gv.at, the portal of the Austrian public sector,
//! asks for beyond it is checked here, with warnings: an invoice to a company is valid without it.
//! See <https://www.erechnung.gv.at/erb/en_GB/tec_formats_ebinterface>.

use fakt_xpath::ast::ArithOp;
use fakt_xpath::{Atomic, Decimal};
use roxmltree::{Document, Node};

use crate::Severity;
use crate::analyze::PartyDetails;
use crate::document::InvoiceSummary;
use crate::identity::DocumentIdentity;
use crate::peppol::Party;
use crate::report::{ValidationLayer, ValidationReport};
use crate::validate::{Positions, element_path};

pub const SYNTAX: &str = "ebinterface";
/// The versions that the Austrian public sector accepts. The newer 6.2 is not among them.
pub(crate) const VERSIONS: [&str; 4] = ["4.3", "5.0", "6.0", "6.1"];
/// What the namespace of every version starts with.
pub(crate) const NAMESPACE: &str = "http://www.ebinterface.at/schema/";

const DOCUMENT_TYPES: [&str; 5] = ["Invoice", "InvoiceForAdvancePayment", "InvoiceForPartialDelivery", "FinalSettlement", "CreditMemo"];
/// Longer numbers are not read: nobody invoices them, and adding them up could take very long.
const MAX_NUMBER_LENGTH: usize = 40;
const MAX_LINES: usize = 999;
const MAX_DISCOUNTS: usize = 2;
const MAX_DELIVERY_DESCRIPTION: usize = 500;
/// Ten to the number of decimals that a divided quantity or price may have.
const MAX_DECIMALS: &str = "10000";

/// The ebInterface version of the document, such as `6.1`, or `None` for any other XML.
pub fn version(doc: &Document<'_>) -> Option<String> {
    let root = doc.root_element().tag_name();
    let (major, minor) = root.namespace()?.strip_prefix(NAMESPACE)?.strip_suffix('/')?.split_once('p')?;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (root.name() == "Invoice" && number(major) && number(minor)).then(|| format!("{major}.{minor}"))
}

/// The document's identity, or `None` for any other XML. An old version has no rule set here, so no VESID.
pub fn identity(doc: &Document<'_>) -> Option<DocumentIdentity> {
    let version = version(doc)?;
    let ves_id = if VERSIONS.contains(&version.as_str()) { format!("at.ebinterface:invoice:{version}") } else { String::new() };
    Some(DocumentIdentity { syntax_id: SYNTAX.into(), profile_name: format!("ebInterface {version}"), ves_id })
}

pub(crate) fn summarize(doc: &Document<'_>, identity: DocumentIdentity) -> InvoiceSummary {
    let root = Some(doc.root_element());
    InvoiceSummary {
        invoice_id: text(root, &["InvoiceNumber"]),
        type_code: attribute(root, "DocumentType"),
        issue_date: text(root, &["InvoiceDate"]),
        seller_name: text(root, &["Biller", "Address", "Name"]),
        buyer_name: text(root, &["InvoiceRecipient", "Address", "Name"]),
        currency: attribute(root, "InvoiceCurrency"),
        line_count: lines(doc).len(),
        tax_total: tax_total(root),
        grand_total: text(root, &["TotalGrossAmount"]),
        due_payable: text(root, &["PayableAmount"]),
        guideline_id: doc.root_element().tag_name().namespace().unwrap_or_default().into(),
        syntax_id: identity.syntax_id,
        profile_name: identity.profile_name,
        ves_id: identity.ves_id,
    }
}

pub(crate) fn party_details(doc: &Document<'_>, party: Party) -> PartyDetails {
    let element = child(Some(doc.root_element()), if party == Party::Seller { "Biller" } else { "InvoiceRecipient" });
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
pub(crate) fn add_public_sector_rules(report: &mut ValidationReport, doc: &Document<'_>) {
    let mut rules = Rules { report, positions: Positions::default(), root: doc.root_element(), lines: lines(doc) };
    rules.header();
    rules.orders();
    rules.line_values();
    rules.payment();
}

struct Rules<'r, 'a, 'd> {
    report: &'r mut ValidationReport,
    positions: Positions,
    root: Node<'a, 'd>,
    lines: Vec<Node<'a, 'd>>,
}

impl<'a, 'd> Rules<'_, 'a, 'd> {
    fn warn(&mut self, code: &str, element: Option<Node<'a, 'd>>, message: &str) {
        let location = element.map(|e| element_path(e, &mut self.positions)).unwrap_or_default();
        self.report.add(Severity::Warning, ValidationLayer::AtGov, code, message, &location);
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

fn lines<'a, 'd>(doc: &'a Document<'d>) -> Vec<Node<'a, 'd>> {
    children(child(Some(doc.root_element()), "Details"), "ItemList").flat_map(|list| children(Some(list), "ListLineItem")).collect()
}

pub(crate) fn children<'a, 'd: 'a>(parent: Option<Node<'a, 'd>>, name: &str) -> impl Iterator<Item = Node<'a, 'd>> {
    let namespace = parent.and_then(|p| p.tag_name().namespace());
    let nodes = parent.into_iter().flat_map(|p| p.children());
    nodes.filter(move |n| n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == namespace)
}

pub(crate) fn child<'a, 'd: 'a>(parent: Option<Node<'a, 'd>>, name: &str) -> Option<Node<'a, 'd>> {
    children(parent, name).next()
}

pub(crate) fn text(parent: Option<Node<'_, '_>>, path: &[&str]) -> String {
    crate::identity::text_content(path.iter().fold(parent, |element, name| child(element, name)))
}

/// Attributes are in the namespace of the format in version 4 and in none from version 5 on.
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
