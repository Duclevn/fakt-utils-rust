//! The pages of an ebInterface invoice, versions 4.3 to 6.1 (`EbInterfacePages`).

use helger_phlox::decimal::Decimal;
use helger_phlox::format::Locale;
use helger_phlox::model::{Kind, Obj};
use roxmltree::{Document, Node};

use super::labels::Renamed;
use super::national::*;
use crate::ebinterface::{attribute, child, children, text};

const FLAGS: [&str; 6] = ["IsDuplicate", "ManualProcessing", "ConsolidatorPayable", "DiscountFlag", "SuppressZero", "NoPayment"];

/// The invoice as the pages are drawn from it, and the layout's labels that say something else for it.
pub(super) fn read(doc: &Document<'_>, profile_name: &str, locale: Locale) -> (Obj, Renamed) {
    let mut pages = Pages {
        root: Some(doc.root_element()),
        xml: PageReader::new(PageTexts::new(locale, "at"), &FLAGS),
        invoice: Obj::new_invoice(),
        labels: Renamed::new(),
    };
    pages.read(profile_name);
    (pages.invoice, pages.labels)
}

struct Pages<'a> {
    root: Element<'a>,
    xml: PageReader,
    invoice: Obj,
    labels: Renamed,
}

impl<'a> Pages<'a> {
    fn read(&mut self, profile_name: &str) {
        let root = self.root;
        self.invoice.set("kind", "INVOICE");
        self.invoice.set("number", self.xml.text(root, "InvoiceNumber"));
        self.invoice.set_opt("issueDate", self.xml.date(root, "InvoiceDate"));
        let kind = self.xml.attribute(root, "DocumentType");
        self.invoice.set("typeCode", self.document_type(kind));
        self.invoice.set("currency", self.xml.attribute(root, "InvoiceCurrency"));
        self.invoice.obj_mut("processControl").set("specificationIdentifier", profile_name);
        self.earlier_documents();
        self.party("seller", child(root, "Biller"));
        self.party("buyer", child(root, "InvoiceRecipient"));
        self.delivery(child(root, "Delivery"));
        self.lines();
        self.adjustments(child(root, "ReductionAndSurchargeDetails"));
        self.taxes(child(root, "Tax"));
        self.totals();
        self.payment();
        note(&mut self.invoice, "", self.xml.text(root, "Comment"));
        for description in ["HeaderDescription", "FooterDescription"] {
            note(&mut self.invoice, "", self.xml.text(child(root, "Details"), description));
        }
        if let Some(root) = root {
            self.xml.notes(&mut self.invoice, root);
        }
    }

    fn document_type(&self, kind: String) -> String {
        self.xml.texts.meaning("DocumentType", &kind).map_or(kind, String::from)
    }

    /// The rest of an element in one text.
    fn rest(&mut self, element: Element<'_>) -> String {
        listed(&self.xml.rest(element))
    }

    fn day(&mut self, parent: Element<'_>, name: &str) -> String {
        let day = self.xml.date(parent, name);
        self.xml.texts.date(day)
    }

    fn earlier_documents(&mut self) {
        for name in ["CancelledOriginalDocument", "RelatedDocument"] {
            for document in children(self.root, name).map(Some) {
                let number = self.xml.text(document, "InvoiceNumber");
                let day = self.day(document, "InvoiceDate");
                let kind = self.xml.text(document, "DocumentType");
                let said = dotted([number, day, self.document_type(kind), self.rest(document)]);
                terms(&mut self.invoice, vec![Entry { name: self.xml.texts.field(name), value: said }]);
            }
        }
    }

    // ---- Parties ----

    fn party(&mut self, role: &'static str, party: Element<'a>) {
        let mut result = Obj::new(if role == "seller" { Kind::Seller } else { Kind::Buyer });
        result.set("vatIdentifier", self.xml.text(party, "VATIdentificationNumber"));
        let address = child(party, "Address");
        result.set("name", self.xml.text(address, "Name"));
        result.set_opt("tradingName", some(self.xml.text(address, "TradingName")));
        result.set_opt("postalAddress", self.address(address));
        result.set_opt("contact", self.contact(party));
        let order = if role == "seller" { "salesOrderReference" } else { "purchaseOrderReference" };
        let reference = child(party, "OrderReference");
        if reference.is_some() {
            let said = self.order(reference);
            self.invoice.set(order, said);
        }

        // What is left of the address and contact goes by its own names, like the rest of the party.
        let mut more = Vec::new();
        for number in children(party, "FurtherIdentification").map(Some) {
            let kind = self.xml.attribute(number, "IdentificationType");
            let name = some(kind).unwrap_or_else(|| self.xml.texts.field("FurtherIdentification"));
            more.push(Entry { name, value: self.xml.own(number) });
        }
        more.extend(self.xml.rest(address));
        more.extend(self.xml.rest(child(party, "Contact")));
        more.extend(self.xml.rest(party));
        terms(&mut result, more);
        self.invoice.set(role, result);
    }

    fn address(&mut self, address: Element<'_>) -> Option<Obj> {
        address?;
        let mut result = Obj::new(Kind::PostalAddress);
        let po_box = self.xml.text(address, "POBox");
        let country = child(address, "Country");
        let code = self.xml.attribute(country, "CountryCode");
        let name = self.xml.own(country);
        result.set_opt("line1", some(self.xml.text(address, "Street")));
        result.set_opt("line2", some(po_box).map(|number| format!("{} {number}", self.xml.texts.field("POBox"))));
        result.set("city", self.xml.text(address, "Town"));
        result.set("postCode", self.xml.text(address, "ZIP"));
        result.set("countryCode", some(code).unwrap_or(name));
        Some(result)
    }

    /// Version 4 keeps the contact in the address, as a name only.
    fn contact(&mut self, party: Element<'_>) -> Option<Obj> {
        let (address, contact) = (child(party, "Address"), child(party, "Contact"));
        let name = if contact.is_none() {
            self.xml.text(address, "Contact")
        } else {
            joined(" ", [self.xml.text(contact, "Salutation"), self.xml.text(contact, "Name")])
        };
        let source = contact.or(address);
        let mut result = Obj::new(Kind::Contact);
        result.set_opt("name", some(name));
        result.set_opt("telephone", some(self.xml.text(source, "Phone")));
        result.set_opt("email", some(self.xml.text(source, "Email")));
        (!result.none_of(&["name", "telephone", "email"])).then_some(result)
    }

    /// The number of an order with its date and all else it says.
    fn order(&mut self, reference: Element<'_>) -> String {
        dotted([self.xml.text(reference, "OrderID"), self.day(reference, "ReferenceDate"), self.rest(reference)])
    }

    fn period(&mut self, delivery: Element<'_>) -> Option<Obj> {
        let period = child(delivery, "Period");
        period?;
        let mut result = Obj::new(Kind::InvoicingPeriod);
        result.set_opt("startDate", self.xml.date(period, "FromDate"));
        result.set_opt("endDate", self.xml.date(period, "ToDate"));
        Some(result)
    }

    fn delivery(&mut self, delivery: Element<'_>) {
        if delivery.is_none() {
            return;
        }
        self.invoice.set_opt("deliveryNoteReference", some(self.xml.text(delivery, "DeliveryID")));
        let period = self.period(delivery);
        self.invoice.set_opt("invoicingPeriod", period);
        let address = child(delivery, "Address");
        let mut information = Obj::new(Kind::DeliveryInformation);
        information.set_opt("actualDeliveryDate", self.xml.date(delivery, "Date"));
        information.set_opt("partyName", some(self.xml.text(address, "Name")));
        information.set_opt("postalAddress", self.address(address));
        if !information.delivery_is_empty() {
            self.invoice.set("deliveryInformation", information);
        }
        let mut left = self.xml.rest(address);
        left.extend(self.xml.rest(delivery));
        note(&mut self.invoice, &self.xml.texts.field("Delivery"), listed(&left));
    }

    // ---- Lines ----

    fn lines(&mut self) {
        let mut index = 0;
        for list in children(child(self.root, "Details"), "ItemList").map(Some) {
            note(&mut self.invoice, "", self.xml.text(list, "HeaderDescription"));
            for item in children(list, "ListLineItem") {
                index += 1;
                let position = some(self.xml.text(Some(item), "PositionNumber"));
                let line = self.line(Some(item), position.unwrap_or_else(|| index.to_string()));
                self.invoice.push("lines", line);
            }
            note(&mut self.invoice, "", self.xml.text(list, "FooterDescription"));
        }
    }

    fn line(&mut self, element: Element<'_>, position: String) -> Obj {
        let mut line = Obj::new(Kind::InvoiceLine);
        line.set("id", position);
        let mut item = Obj::new(Kind::Item);
        let mut descriptions: Vec<_> = children(element, "Description").filter_map(|d| some(self.xml.own(Some(d)))).collect();
        if !descriptions.is_empty() {
            item.set("name", descriptions.remove(0));
            item.set_opt("description", some(descriptions.join(" · ")));
        }
        self.article_numbers(&mut item, element);
        line.set_opt("quantity", self.xml.number(element, "Quantity"));
        let unit = some(self.xml.attribute(child(element, "Quantity"), "Unit"));
        line.set_opt("quantityUnit", unit.clone());
        let mut price = Obj::new(Kind::PriceDetails);
        price.set_opt("netPrice", self.xml.number(element, "UnitPrice"));
        if let Some(base) = decimal(&attribute(child(element, "UnitPrice"), "BaseQuantity")) {
            self.xml.attribute(child(element, "UnitPrice"), "BaseQuantity");
            price.set("baseQuantity", base);
            price.set_opt("baseQuantityUnit", unit);
        }
        line.set("price", price);
        let net = self.xml.number(element, "LineItemAmount");
        line.set_opt("netAmount", net.clone());
        line.set("lineVat", self.vat(element, net.as_ref()));

        let changes = child(element, "ReductionAndSurchargeListLineItemDetails");
        for (name, kind, list) in [("ReductionListLineItem", Kind::LineAllowance, "allowances"), ("SurchargeListLineItem", Kind::LineCharge, "charges")] {
            for change in children(changes, name).map(Some) {
                let mut result = self.change(change, kind);
                result.set_opt("reason", self.reason(change));
                line.push(list, result);
            }
        }
        for tax in children(changes, "OtherVATableTaxListLineItem").map(Some) {
            let mut charge = self.other_tax(tax, Kind::LineCharge);
            charge.set_opt("nonVatTaxTypeCode", some(self.xml.text(tax, "TaxID")));
            charge.set_opt("reason", self.reason(tax));
            line.push("charges", charge);
        }
        if let Some(period) = self.period(child(element, "Delivery")) {
            line.set("period", period);
        }
        for name in ["InvoiceRecipientsOrderReference", "BillersOrderReference"] {
            let order = child(element, name);
            if order.is_some() {
                let value = self.order(order);
                attributes(&mut item, vec![Entry { name: self.xml.texts.field(name), value }]);
            }
        }
        let inner = children(child(element, "AdditionalInformation"), "Classification");
        for class in children(element, "Classification").chain(inner).map(Some) {
            let mut classification = Obj::new(Kind::ItemClassification);
            classification.set("code", self.xml.own(class));
            classification.set_opt("listID", some(self.xml.attribute(class, "ClassificationSchema")));
            item.push("classifications", classification);
        }
        for information in children(element, "AdditionalInformation").map(Some) {
            // From 5.0 on each is a value with a key, before that one element holds fields of its own.
            let entries = match some(self.xml.attribute(information, "Key")) {
                Some(name) => vec![Entry { name, value: self.xml.own(information) }],
                None => self.xml.rest(information),
            };
            attributes(&mut item, entries);
        }
        attributes(&mut item, self.xml.rest(element));
        line.set("item", item);
        line
    }

    fn article_numbers(&mut self, item: &mut Obj, line: Element<'_>) {
        for number in children(line, "ArticleNumber").map(Some) {
            let kind = self.xml.attribute(number, "ArticleNumberType");
            let value = self.xml.own(number);
            match kind.as_str() {
                "BillersArticleNumber" if !item.has("sellerItemID") => item.set("sellerItemID", value),
                "InvoiceRecipientsArticleNumber" if !item.has("buyerItemID") => item.set("buyerItemID", value),
                _ => {
                    let name = self.xml.texts.field(if kind.is_empty() { "ArticleNumber" } else { &kind });
                    attributes(item, vec![Entry { name, value }]);
                }
            }
        }
    }

    /// `TaxItem`, or in version 4 a rate or a reason for none.
    fn vat(&mut self, element: Element<'_>, amount: Option<&Decimal>) -> Obj {
        let mut vat = Obj::new(Kind::LineVat);
        let tax = child(element, "TaxItem");
        let (parent, rate, category) = if tax.is_some() { (tax, "TaxPercent", "TaxCategoryCode") } else { (element, "VATRate", "TaxCode") };
        if let (Some(taxable), Some(amount)) = (decimal(&text(tax, &["TaxableAmount"])), amount)
            && taxable.compare(amount).is_eq()
        {
            self.xml.number(tax, "TaxableAmount");
        }
        vat.set_opt("rate", self.xml.number(parent, rate));
        vat.set_opt("categoryCode", some(self.xml.attribute(child(parent, rate), category)));
        vat
    }

    /// A reduction or surcharge, without its VAT and reason.
    fn change(&mut self, change: Element<'_>, kind: Kind) -> Obj {
        let mut result = Obj::new(kind);
        let (base, percent) = (self.xml.number(change, "BaseAmount"), self.xml.number(change, "Percentage"));
        let amount = self.xml.number(change, "Amount").or_else(|| Some(percent_of(base.as_ref()?, percent.as_ref()?)));
        result.set_opt("baseAmount", base);
        result.set_opt("percentage", percent);
        result.set_opt("amount", amount);
        result
    }

    /// Says why, with all that is left of the change, so it comes last.
    fn reason(&mut self, change: Element<'_>) -> Option<String> {
        some(dotted([self.xml.text(change, "Comment"), self.rest(change)]))
    }

    /// A tax that is charged like a surcharge, without its code and reason.
    fn other_tax(&mut self, tax: Element<'_>, kind: Kind) -> Obj {
        let mut result = Obj::new(kind);
        for (field, name, old) in [("baseAmount", "TaxableAmount", "BaseAmount"), ("percentage", "TaxPercent", "Percentage"), ("amount", "TaxAmount", "Amount")]
        {
            let number = self.xml.number(tax, name).or_else(|| self.xml.number(tax, old));
            result.set_opt(field, number);
        }
        result
    }

    // ---- Allowances, charges and taxes ----

    fn adjustments(&mut self, details: Element<'_>) {
        for (name, kind, list) in [
            ("Reduction", Kind::DocumentAllowance, "documentAllowances"),
            ("Surcharge", Kind::DocumentCharge, "documentCharges"),
            ("OtherVATableTax", Kind::DocumentCharge, "documentCharges"),
        ] {
            for change in children(details, name).map(Some) {
                let is_tax = name == "OtherVATableTax";
                let has_vat = !is_tax || child(change, "VATRate").is_some();
                let vat = has_vat.then(|| self.vat(change, decimal(&text(change, &["BaseAmount"])).as_ref()));
                let mut result = if is_tax { self.other_tax(change, kind) } else { self.change(change, kind) };
                if let Some(vat) = vat {
                    result.set_opt("vatRate", vat.dec("rate").cloned());
                    result.set_opt("vatCategoryCode", vat.str("categoryCode"));
                }
                if is_tax {
                    result.set_opt("nonVatTaxCode", some(self.xml.text(change, "TaxID")));
                }
                result.set_opt("reason", self.reason(change));
                self.invoice.push(list, result);
            }
        }
    }

    fn taxes(&mut self, tax: Element<'_>) {
        let items: Vec<Node> = children(tax, "TaxItem").chain(children(child(tax, "VAT"), "VATItem")).collect();
        for item in &items {
            let is_old = item.tag_name().name() == "VATItem";
            let [taxable, amount, rate, code] =
                if is_old { ["TaxedAmount", "Amount", "VATRate", "TaxCode"] } else { ["TaxableAmount", "TaxAmount", "TaxPercent", "TaxCategoryCode"] };
            let item = Some(*item);
            let category = self.xml.attribute(child(item, rate), code);
            let mut breakdown = Obj::new(Kind::VatBreakdown);
            breakdown.set_opt("taxableAmount", self.xml.number(item, taxable));
            breakdown.set_opt("taxAmount", self.xml.number(item, amount));
            breakdown.set_opt("rate", self.xml.number(item, rate));
            breakdown.set("categoryCode", some(category).unwrap_or_else(|| self.xml.texts.common("vat")));
            let accounting = child(item, "AccountingCurrencyAmount");
            // One amount has a row of its own; several are listed with the rate they belong to.
            if accounting.is_some() && items.len() == 1 {
                let amount = self.xml.number(item, "AccountingCurrencyAmount");
                self.invoice.obj_mut("documentTotals").set_opt("taxTotalAccountingCurrency", amount);
                self.invoice.set("vatAccountingCurrency", self.xml.attribute(accounting, "Currency"));
            }
            let reason = dotted([self.xml.text(item, "Comment"), self.xml.text(item, "TaxExemption"), self.rest(item)]);
            breakdown.set_opt("exemptionReason", some(reason));
            self.invoice.push("vatBreakdowns", breakdown);
        }
        for other in children(tax, "OtherTax").map(Some) {
            let mut charge = Obj::new(Kind::ThirdPartyCharge);
            let amount = self.xml.number(other, "TaxAmount").or_else(|| self.xml.number(other, "Amount"));
            charge.set_opt("amount", amount);
            charge.set_opt("specification", self.reason(other));
            self.invoice.obj_mut("documentTotals").push("thirdPartyCharges", charge);
            self.labels.insert("BG-34", self.xml.texts.field("OtherTax"));
        }
    }

    fn totals(&mut self) {
        let root = self.root;
        let inv = &self.invoice;
        let lines = sum(inv.list("lines"), "netAmount");
        let reductions = sum(inv.list("documentAllowances"), "amount").filter(|n| !n.is_zero());
        let surcharges = sum(inv.list("documentCharges"), "amount").filter(|n| !n.is_zero());
        let taxable = sum(inv.list("vatBreakdowns"), "taxableAmount").or_else(|| {
            let less = minus(lines.as_ref()?, reductions.as_ref().unwrap_or(&zero()));
            Some(plus(&less, surcharges.as_ref().unwrap_or(&zero())))
        });
        let tax = sum(inv.list("vatBreakdowns"), "taxAmount");
        let currency = inv.str("currency").unwrap_or_default().to_string();
        let totals = self.invoice.obj_mut("documentTotals");
        totals.set_opt("lineNetTotal", lines);
        totals.set_opt("allowanceTotal", reductions);
        totals.set_opt("chargeTotal", surcharges);
        totals.set_opt("taxExclusiveTotal", taxable);
        totals.set_opt("taxTotal", tax);
        totals.set_opt("taxInclusiveTotal", self.xml.number(root, "TotalGrossAmount"));
        totals.set_opt("roundingAmount", self.xml.number(root, "RoundingAmount"));
        totals.set_opt("payableAmount", self.xml.number(root, "PayableAmount"));
        let mut paid = self.xml.number(root, "PrepaidAmount");

        // Amounts below the line change what is to be paid and not the total: less as a payment does, more as a charge.
        let below = self.xml.texts.field("BelowTheLineItem");
        for item in children(child(root, "Details"), "BelowTheLineItem").map(Some) {
            let amount = self.xml.number(item, "LineItemAmount");
            let said = dotted([self.xml.text(item, "Description"), self.xml.texts.money(amount.as_ref(), &currency), self.rest(item)]);
            note(&mut self.invoice, &below, said);
            let Some(amount) = amount.filter(|a| !a.is_zero()) else { continue };
            let has = |parent, name, label: String| if child(parent, name).is_some() { label } else { String::new() };
            if amount.is_negative() {
                let label = has(root, "PrepaidAmount", self.xml.texts.common("paid"));
                self.labels.insert("app.paid", joined(" + ", [label, below.clone()]));
                paid = Some(minus(&paid.unwrap_or_else(zero), &amount));
            } else {
                let label = has(child(root, "Tax"), "OtherTax", self.xml.texts.field("OtherTax"));
                self.labels.insert("BG-34", joined(" + ", [label, below.clone()]));
                let mut charge = Obj::new(Kind::ThirdPartyCharge);
                charge.set("amount", amount);
                self.invoice.obj_mut("documentTotals").push("thirdPartyCharges", charge);
            }
        }
        self.invoice.obj_mut("documentTotals").set_opt("prepaidAmount", paid);
    }

    // ---- Payment ----

    fn payment(&mut self) {
        let method = child(self.root, "PaymentMethod");
        if method.is_some() {
            let mut payment = Obj::new(Kind::PaymentInstructions);
            self.means(&mut payment, method);
            payment.set_opt("paymentMeansText", some(self.xml.text(method, "Comment")));
            terms(&mut payment, self.xml.rest(method));
            self.invoice.set("paymentInstructions", payment);
        }
        let conditions = child(self.root, "PaymentConditions");
        if conditions.is_some() {
            self.invoice.set_opt("paymentDueDate", self.xml.date(conditions, "DueDate"));
            let mut result = Obj::new(Kind::PaymentTerms);
            let mut more = Vec::new();
            for discount in children(conditions, "Discount").map(Some) {
                let mut early = Obj::new(Kind::EarlyPaymentDiscount);
                early.set_opt("endDate", self.xml.date(discount, "PaymentDate"));
                early.set_opt("percentage", self.xml.number(discount, "Percentage"));
                early.set_opt("amount", self.xml.number(discount, "Amount"));
                result.push("earlyDiscounts", early);
                more.extend(self.xml.rest(discount));
            }
            let comment = self.xml.text(conditions, "Comment");
            more.extend(self.xml.rest(conditions));
            result.set_opt("text", some(joined("\n", [comment, listed(&more)])));
            self.invoice.push("paymentTerms", result);
        }
    }

    fn means(&mut self, payment: &mut Obj, method: Element<'_>) {
        let [transfer, sepa, card] = ["UniversalBankTransaction", "SEPADirectDebit", "PaymentCard"].map(|name| child(method, name));
        if transfer.is_some() {
            payment.set("paymentMeansCode", "30");
            payment.set_opt("remittanceInformation", some(self.xml.text(transfer, "PaymentReference")));
            for account in children(transfer, "BeneficiaryAccount").map(Some) {
                let mut credit = Obj::new(Kind::CreditTransfer);
                let iban = some(self.xml.text(account, "IBAN"));
                credit.set("accountIdentifier", iban.unwrap_or_else(|| self.xml.text(account, "BankAccountNr")));
                credit.set_opt("accountName", some(self.xml.text(account, "BankAccountOwner")));
                credit.set_opt("serviceProviderID", some(self.xml.text(account, "BIC")));
                payment.push("creditTransfers", credit);
                terms(payment, self.xml.rest(account));
            }
            terms(payment, self.xml.rest(transfer));
        } else if sepa.is_some() {
            payment.set("paymentMeansCode", "59");
            let mut debit = Obj::new(Kind::DirectDebit);
            debit.set_opt("mandateReferenceID", some(self.xml.text(sepa, "MandateReference")));
            debit.set_opt("bankAssignedCreditorID", some(self.xml.text(sepa, "CreditorID")));
            debit.set_opt("debitedAccountID", some(self.xml.text(sepa, "IBAN")));
            payment.set("directDebit", debit);
            terms(payment, self.xml.rest(sepa));
        } else if card.is_some() {
            payment.set("paymentMeansCode", "48");
            let mut paid_with = Obj::new(Kind::PaymentCard);
            paid_with.set("pan", self.xml.text(card, "PrimaryAccountNumber"));
            paid_with.set_opt("holderName", some(self.xml.text(card, "CardHolderName")));
            payment.set("paymentCard", paid_with);
        } else {
            for name in ["NoPayment", "DirectDebit", "OtherPayment"] {
                if let Some(other) = child(method, name) {
                    self.xml.leave_out(other);
                    payment.set("paymentMeansCode", self.xml.texts.field(name));
                }
            }
        }
    }
}
