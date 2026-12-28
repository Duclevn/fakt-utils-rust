//! UBL 2.1 invoice or credit note to CII D16B: a port of `UBL21InvoiceToCIID16BConverter`,
//! `UBL21CreditNoteToCIID16BConverter` and `AbstractToCIID16BConverter` of en16931-ubl2cii 3.0.1.
//!
//! The Java converter reads the UBL into JAXB objects and fills CII JAXB objects; here the UBL is
//! read through [`X`] and the CII is built as a [`crate::dom`] tree in the converter's own order,
//! which [`super::jaxb::write`] puts in schema order as JAXB does.

use std::collections::HashSet;

use super::codes;
use super::jaxb::text_element;
use super::jaxb_in::{X, encode_base64};
use crate::date::Date;
use crate::dom::{Attr, Element, Node};
use fakt_xpath::Decimal;

pub const RSM: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
pub const RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
pub const UDT: &str = "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100";
pub const QDT: &str = "urn:un:unece:uncefact:data:standard:QualifiedDataType:100";

/// The namespaces JAXB declares on the CII root, in its order.
pub const NAMESPACES: &[(&str, &str)] = &[("qdt", QDT), ("rsm", RSM), ("udt", UDT), ("ram", RAM)];

fn ram(local: &str) -> Element {
    Element::new(RAM, &format!("ram:{local}"))
}

fn rsm(local: &str) -> Element {
    Element::new(RSM, &format!("rsm:{local}"))
}

/// JAXB's `setX (value)` of a single property: replaces what was there.
fn set(parent: &mut Element, child: Element) {
    let q = child.qname();
    if let Some(i) = parent.children.iter().position(|n| matches!(n, Node::Element(e) if e.qname() == q)) {
        parent.children[i] = Node::Element(child);
    } else {
        parent.children.push(Node::Element(child));
    }
}

/// JAXB's `addX (value)` of a list property.
fn add(parent: &mut Element, child: Element) {
    parent.children.push(Node::Element(child));
}

/// A `ram:` element with this text value.
fn val(local: &str, value: &str) -> Element {
    text_element(RAM, &format!("ram:{local}"), value)
}

fn set_val(parent: &mut Element, local: &str, value: &str) {
    set(parent, val(local, value));
}

fn not_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

fn attr(e: &mut Element, name: &str, value: &str) {
    e.attributes.push(Attr::plain(name, value));
}

fn decimal_text(d: &Decimal) -> String {
    d.to_plain_string()
}

fn date_string(d: &Date) -> String {
    format!("{}{:04}{:02}{:02}", if d.year < 0 { "-" } else { "" }, d.year.abs(), d.month, d.day)
}

/// `convertFormattedDateTime`: a `qdt:FormattedDateTimeType`.
fn formatted_date_time(local: &str, d: Option<Date>) -> Option<Element> {
    let d = d?;
    let mut e = ram(local);
    let mut s = text_element(QDT, "qdt:DateTimeString", &date_string(&d));
    attr(&mut s, "format", "102");
    add(&mut e, s);
    Some(e)
}

/// `convertDateTime`: a `udt:DateTimeType`.
fn date_time(local: &str, d: Option<Date>) -> Option<Element> {
    let d = d?;
    let mut e = ram(local);
    let mut s = text_element(UDT, "udt:DateTimeString", &date_string(&d));
    attr(&mut s, "format", "102");
    add(&mut e, s);
    Some(e)
}

/// `convertDate`: a `udt:DateType`.
fn date(local: &str, d: Option<Date>) -> Option<Element> {
    let d = d?;
    let mut e = ram(local);
    let mut s = text_element(UDT, "udt:DateString", &date_string(&d));
    attr(&mut s, "format", "102");
    add(&mut e, s);
    Some(e)
}

/// `convertID`: the value and the scheme identifier.
fn id(local: &str, x: X) -> Option<Element> {
    x.element()?;
    let mut e = ram(local);
    if let Some(s) = x.attr("schemeID") {
        attr(&mut e, "schemeID", &s);
    }
    if let Some(v) = x.norm() {
        e.children.push(Node::Text(v));
    }
    Some(e)
}

/// `convertAmount`: the value without trailing zeros, and the currency where asked.
fn amount(local: &str, x: X, with_currency: bool) -> Option<Element> {
    x.element()?;
    let mut e = ram(local);
    if with_currency && let Some(c) = x.attr("currencyID") {
        attr(&mut e, "currencyID", &c);
    }
    if let Some(v) = x.dec() {
        e.children.push(Node::Text(v.plain()));
    }
    Some(e)
}

/// A decimal value as it was read, as `setX (BigDecimal)` writes it.
fn decimal_val(local: &str, d: &Decimal) -> Element {
    val(local, &decimal_text(d))
}

/// `convertGrossPriceAmount`.
fn gross_price_amount(base: X, net: X, discount: X) -> Option<Element> {
    if base.is_some() {
        return amount("ChargeAmount", base, false);
    }
    let (n, d) = (net.dec()?, discount.dec()?);
    Some(val("ChargeAmount", &(n + d).plain()))
}

/// `convertNote`: BT-21 from a `#code#` prefix, BT-22.
fn note(local: &str, x: X) -> Option<Element> {
    let value = x.text()?;
    let mut e = ram(local);
    let mut content: &str = &value;
    if value.encode_utf16().count() >= 3
        && value.starts_with('#')
        && let Some(end) = value[1..].find('#').map(|i| i + 1)
        && end > 1
    {
        set_val(&mut e, "SubjectCode", &value[1..end]);
        content = &value[end + 1..];
    }
    add(&mut e, val("Content", content));
    Some(e)
}

/// `convertAddress`.
fn address(local: &str, x: X) -> Option<Element> {
    x.element()?;
    let mut e = ram(local);
    if let Some(v) = not_empty(&x.c("StreetName").text()) {
        set_val(&mut e, "LineOne", v);
    }
    if let Some(v) = not_empty(&x.c("AdditionalStreetName").text()) {
        set_val(&mut e, "LineTwo", v);
    }
    if x.has("AddressLine")
        && let Some(v) = not_empty(&x.c("AddressLine").c("Line").text())
    {
        set_val(&mut e, "LineThree", v);
    }
    if let Some(v) = not_empty(&x.c("CityName").text()) {
        set_val(&mut e, "CityName", v);
    }
    if let Some(v) = not_empty(&x.c("PostalZone").text()) {
        set_val(&mut e, "PostcodeCode", v);
    }
    if x.c("CountrySubentity").is_some() {
        let v = x.c("CountrySubentity").text();
        let mut s = ram("CountrySubDivisionName");
        if let Some(v) = v {
            s.children.push(Node::Text(v));
        }
        add(&mut e, s);
    }
    if x.c("Country").is_some()
        && let Some(v) = not_empty(&x.c("Country").c("IdentificationCode").norm())
    {
        set_val(&mut e, "CountryID", v);
    }
    Some(e)
}

/// `convertParty`.
fn party(local: &str, x: X) -> Option<Element> {
    x.element()?;
    let mut tpt = ram(local);
    for pid in x.all("PartyIdentification") {
        let idx = pid.c("ID");
        if idx.is_some() && idx.attr("schemeID").as_deref() == Some(codes::CREDITOR_REFERENCE_SCHEME_ID) {
            continue;
        }
        if idx.is_some() {
            let scheme = idx.attr("schemeID");
            let id_e = id(if scheme.as_deref().is_some_and(|s| !s.is_empty()) { "GlobalID" } else { "ID" }, idx).expect("present");
            add(&mut tpt, id_e);
        }
    }
    if x.has("PartyLegalEntity") {
        let legal = x.c("PartyLegalEntity");
        let mut has_registration_name = false;
        if let Some(v) = not_empty(&legal.c("RegistrationName").text()) {
            set_val(&mut tpt, "Name", v);
            has_registration_name = true;
        }
        let mut lot = ram("SpecifiedLegalOrganization");
        let mut use_lot = false;
        if x.has("PartyName") {
            let name = x.c("PartyName").c("Name").text();
            if has_registration_name {
                if let Some(v) = not_empty(&name) {
                    set_val(&mut lot, "TradingBusinessName", v);
                    use_lot = true;
                }
            } else if let Some(v) = not_empty(&name) {
                set_val(&mut tpt, "Name", v);
            }
        }
        if let Some(e) = id("ID", legal.c("CompanyID")) {
            set(&mut lot, e);
            use_lot = true;
        }
        if let Some(e) = address("PostalTradeAddress", legal.c("RegistrationAddress")) {
            set(&mut lot, e);
            use_lot = true;
        }
        if use_lot {
            set(&mut tpt, lot);
        }
        if let Some(v) = not_empty(&legal.c("CompanyLegalForm").text()) {
            add(&mut tpt, val("Description", v));
        }
    } else if x.has("PartyName")
        && let Some(v) = not_empty(&x.c("PartyName").c("Name").text())
    {
        set_val(&mut tpt, "Name", v);
    }
    if let Some(e) = address("PostalTradeAddress", x.c("PostalAddress")) {
        set(&mut tpt, e);
    }
    if x.c("EndpointID").is_some() {
        let mut uct = ram("URIUniversalCommunication");
        if let Some(e) = id("URIID", x.c("EndpointID")) {
            set(&mut uct, e);
        }
        add(&mut tpt, uct);
    }
    for pts in x.all("PartyTaxScheme") {
        if pts.c("CompanyID").norm().is_some() {
            let mut reg = ram("SpecifiedTaxRegistration");
            let mut id_e = id("ID", pts.c("CompanyID")).expect("present");
            if pts.c("TaxScheme").is_some()
                && let Some(code) = codes::tax_scheme_from_ubl_en2017(pts.c("TaxScheme").c("ID").norm().as_deref())
            {
                id_e.attributes.retain(|a| a.local != "schemeID");
                attr(&mut id_e, "schemeID", code);
            }
            set(&mut reg, id_e);
            add(&mut tpt, reg);
        }
    }
    let contact = x.c("Contact");
    if contact.is_some() {
        let mut tct = ram("DefinedTradeContact");
        let mut use_contact = false;
        if let Some(v) = not_empty(&contact.c("Name").text()) {
            set_val(&mut tct, "PersonName", v);
            use_contact = true;
        }
        if let Some(v) = not_empty(&contact.c("Telephone").text()) {
            let mut phone = ram("TelephoneUniversalCommunication");
            set_val(&mut phone, "CompleteNumber", v);
            set(&mut tct, phone);
            use_contact = true;
        }
        if let Some(v) = not_empty(&contact.c("ElectronicMail").text()) {
            let mut email = ram("EmailURIUniversalCommunication");
            set_val(&mut email, "URIID", v);
            set(&mut tct, email);
            use_contact = true;
        }
        if use_contact {
            add(&mut tpt, tct);
        }
    }
    Some(tpt)
}

/// `convertAdditionalReferencedDocument`.
fn additional_referenced_document(local: &str, x: X) -> Element {
    let mut e = ram(local);
    if let Some(v) = not_empty(&x.c("ID").norm()) {
        set_val(&mut e, "IssuerAssignedID", v);
    }
    if x.c("ID").is_some()
        && let Some(v) = not_empty(&x.c("ID").attr("schemeID"))
    {
        set_val(&mut e, "ReferenceTypeCode", v);
    }
    let type_code = x.c("DocumentTypeCode").norm();
    if codes::is_valid_document_reference_type_code(type_code.as_deref()) {
        set_val(&mut e, "TypeCode", type_code.as_deref().unwrap_or(""));
    } else {
        set_val(&mut e, "TypeCode", codes::DOCUMENT_TYPE_CODE_SUPPORTING_DOCUMENT);
    }
    if x.c("IssueDate").is_some()
        && let Some(f) = formatted_date_time("FormattedIssueDateTime", x.c("IssueDate").date())
    {
        set(&mut e, f);
    } else if x.c("IssueDate").is_some() {
        // setFormattedIssueDateTime (null) where the date cannot be read.
        e.children.retain(|n| !matches!(n, Node::Element(c) if c.local == "FormattedIssueDateTime"));
    }
    for desc in x.all("DocumentDescription") {
        let mut t = ram("Name");
        if let Some(l) = not_empty(&desc.attr_token("languageID")) {
            attr(&mut t, "languageID", l);
        }
        if let Some(l) = not_empty(&desc.attr("languageLocaleID")) {
            attr(&mut t, "languageLocaleID", l);
        }
        if let Some(v) = not_empty(&desc.text()) {
            t.children.push(Node::Text(v.to_string()));
        }
        add(&mut e, t);
    }
    let attachment = x.c("Attachment");
    if attachment.is_some() {
        let ext = attachment.c("ExternalReference");
        if ext.is_some()
            && ext.c("URI").is_some()
            && let Some(v) = not_empty(&ext.c("URI").norm())
        {
            set_val(&mut e, "URIID", v);
        }
        let bin = attachment.c("EmbeddedDocumentBinaryObject");
        if bin.is_some() {
            let mut b = ram("AttachmentBinaryObject");
            if let Some(m) = not_empty(&bin.attr("mimeCode")) {
                attr(&mut b, "mimeCode", m);
            }
            if let Some(bytes) = bin.base64() {
                b.children.push(Node::Text(encode_base64(&bytes)));
            }
            if let Some(f) = not_empty(&bin.attr_raw("filename")) {
                attr(&mut b, "filename", f);
            }
            add(&mut e, b);
        }
    }
    e
}

/// `createApplicableHeaderTradeDelivery`.
fn header_trade_delivery(delivery: X) -> Element {
    let mut ret = ram("ApplicableHeaderTradeDelivery");
    if delivery.is_some() {
        let location = delivery.c("DeliveryLocation");
        let mut ship_to = ram("ShipToTradeParty");
        let mut use_ship_to = false;
        if location.is_some() {
            let lid = location.c("ID");
            if lid.is_some() {
                let global = not_empty(&lid.attr("schemeID")).is_some();
                add(&mut ship_to, id(if global { "GlobalID" } else { "ID" }, lid).expect("present"));
                use_ship_to = true;
            }
            if let Some(a) = address("PostalTradeAddress", location.c("Address")) {
                set(&mut ship_to, a);
                use_ship_to = true;
            }
        }
        let dp = delivery.c("DeliveryParty");
        if dp.is_some()
            && dp.has("PartyName")
            && let Some(v) = not_empty(&dp.c("PartyName").c("Name").text())
        {
            set_val(&mut ship_to, "Name", v);
            use_ship_to = true;
        }
        if use_ship_to {
            set(&mut ret, ship_to);
        }
        if delivery.c("ActualDeliveryDate").is_some() {
            let mut event = ram("ActualDeliverySupplyChainEvent");
            if let Some(d) = date_time("OccurrenceDateTime", delivery.c("ActualDeliveryDate").date()) {
                set(&mut event, d);
            }
            set(&mut ret, event);
        }
    }
    ret
}

/// `convertApplicableTradeTax`.
fn applicable_trade_tax(subtotal: X) -> Element {
    let category = subtotal.c("TaxCategory");
    let scheme = category.c("TaxScheme");
    let mut ret = ram("ApplicableTradeTax");
    if scheme.is_some()
        && let Some(v) = not_empty(&scheme.c("ID").norm())
    {
        set_val(&mut ret, "TypeCode", v);
    }
    if let Some(v) = not_empty(&category.c("ID").norm()) {
        set_val(&mut ret, "CategoryCode", v);
    }
    if let Some(a) = amount("CalculatedAmount", subtotal.c("TaxAmount"), false) {
        add(&mut ret, a);
    }
    if let Some(a) = amount("BasisAmount", subtotal.c("TaxableAmount"), false) {
        add(&mut ret, a);
    }
    if let Some(p) = category.c("Percent").dec() {
        set(&mut ret, decimal_val("RateApplicablePercent", &p));
    }
    if category.has("TaxExemptionReason")
        && let Some(v) = not_empty(&category.c("TaxExemptionReason").text())
    {
        set_val(&mut ret, "ExemptionReason", v);
    }
    if let Some(v) = not_empty(&category.c("TaxExemptionReasonCode").norm()) {
        set_val(&mut ret, "ExemptionReasonCode", v);
    }
    ret
}

/// `convertSpecifiedTradeAllowanceCharge`.
fn trade_allowance_charge(local: &str, ac: X) -> Element {
    let mut ret = ram(local);
    let mut indicator = ram("ChargeIndicator");
    let charge = ac.c("ChargeIndicator").boolean().unwrap_or(false);
    add(&mut indicator, text_element(UDT, "udt:Indicator", if charge { "true" } else { "false" }));
    set(&mut ret, indicator);
    if let Some(a) = amount("ActualAmount", ac.c("Amount"), false) {
        add(&mut ret, a);
    }
    if let Some(v) = not_empty(&ac.c("AllowanceChargeReasonCode").norm()) {
        set_val(&mut ret, "ReasonCode", v);
    }
    if ac.has("AllowanceChargeReason") {
        let mut r = ram("Reason");
        if let Some(v) = ac.c("AllowanceChargeReason").text() {
            r.children.push(Node::Text(v));
        }
        set(&mut ret, r);
    }
    if let Some(p) = ac.c("MultiplierFactorNumeric").dec() {
        set(&mut ret, decimal_val("CalculationPercent", &p));
    }
    if let Some(b) = ac.c("BaseAmount").dec() {
        set(&mut ret, decimal_val("BasisAmount", &b));
    }
    if ac.has("TaxCategory") {
        let category = ac.c("TaxCategory");
        let scheme = category.c("TaxScheme");
        let mut tax = ram("CategoryTradeTax");
        if scheme.is_some()
            && let Some(v) = not_empty(&scheme.c("ID").norm())
        {
            set_val(&mut tax, "TypeCode", v);
        }
        if let Some(v) = not_empty(&category.c("ID").norm()) {
            set_val(&mut tax, "CategoryCode", v);
        }
        if let Some(p) = category.c("Percent").dec() {
            set(&mut tax, decimal_val("RateApplicablePercent", &p));
        }
        add(&mut ret, tax);
    }
    ret
}

/// `convertSpecifiedTradePaymentTerms`.
fn payment_terms(terms: X, means: X, invoice_due_date: Option<Option<Date>>) -> Element {
    let mut ret = ram("SpecifiedTradePaymentTerms");
    for n in terms.all("Note") {
        let mut d = ram("Description");
        if let Some(v) = n.text() {
            d.children.push(Node::Text(v));
        }
        add(&mut ret, d);
    }
    match invoice_due_date {
        Some(due) => {
            if let Some(d) = date_time("DueDateDateTime", due) {
                set(&mut ret, d);
            }
        }
        None => {
            if means.is_some()
                && means.c("PaymentDueDate").is_some()
                && let Some(d) = date_time("DueDateDateTime", means.c("PaymentDueDate").date())
            {
                set(&mut ret, d);
            }
        }
    }
    ret
}

/// `createSpecifiedTradeSettlementHeaderMonetarySummation`.
fn header_monetary_summation(total: X, tax_totals: &[X], tax_currency: Option<&str>) -> Element {
    let mut ret = ram("SpecifiedTradeSettlementHeaderMonetarySummation");
    if total.is_some() {
        for (from, to) in [
            ("LineExtensionAmount", "LineTotalAmount"),
            ("ChargeTotalAmount", "ChargeTotalAmount"),
            ("AllowanceTotalAmount", "AllowanceTotalAmount"),
            ("TaxExclusiveAmount", "TaxBasisTotalAmount"),
        ] {
            if let Some(a) = amount(to, total.c(from), false) {
                add(&mut ret, a);
            }
        }
    }
    let mut used: HashSet<Option<String>> = HashSet::new();
    for t in tax_totals {
        let currency = t.attr("currencyID");
        let is_bt111 = tax_currency.is_some() && tax_currency.map(str::to_string) == currency;
        if let Some(v) = t.dec()
            && (v.signum() != 0 || is_bt111)
            && used.insert(currency.clone())
            && let Some(a) = amount("TaxTotalAmount", *t, true)
        {
            add(&mut ret, a);
        }
    }
    if total.is_some() {
        for (from, to) in [
            ("PayableRoundingAmount", "RoundingAmount"),
            ("TaxInclusiveAmount", "GrandTotalAmount"),
            ("PrepaidAmount", "TotalPrepaidAmount"),
            ("PayableAmount", "DuePayableAmount"),
        ] {
            if let Some(a) = amount(to, total.c(from), false) {
                add(&mut ret, a);
            }
        }
    }
    ret
}

fn line_item(line: X, credit: bool) -> Result<Element, String> {
    // en16931-ubl2cii reads both without asking whether they are there.
    let quantity_name = if credit { "CreditedQuantity" } else { "InvoicedQuantity" };
    for name in ["Item", quantity_name] {
        if line.c(name).is_none() {
            return Err(format!("line '{}' has no {name}", line.c("ID").norm().unwrap_or_default()));
        }
    }
    let mut ret = ram("IncludedSupplyChainTradeLineItem");
    let mut dld = ram("AssociatedDocumentLineDocument");
    if let Some(v) = line.c("ID").norm() {
        set_val(&mut dld, "LineID", &v);
    }
    for n in line.all("Note") {
        if let Some(e) = note("IncludedNote", n) {
            add(&mut dld, e);
        }
    }
    set(&mut ret, dld);

    let mut tpt = ram("SpecifiedTradeProduct");
    let item = line.c("Item");
    if item.c("StandardItemIdentification").is_some() {
        match id("GlobalID", item.c("StandardItemIdentification").c("ID")) {
            Some(e) => set(&mut tpt, e),
            None => tpt.children.retain(|n| !matches!(n, Node::Element(c) if c.local == "GlobalID")),
        }
    }
    for (from, to) in [("SellersItemIdentification", "SellerAssignedID"), ("BuyersItemIdentification", "BuyerAssignedID")] {
        if item.c(from).is_some()
            && let Some(v) = item.c(from).c("ID").norm()
        {
            set_val(&mut tpt, to, &v);
        }
    }
    {
        let mut name = ram("Name");
        let v = item.c("Name").text();
        if let Some(v) = v {
            name.children.push(Node::Text(v));
            add(&mut tpt, name);
        }
    }
    if item.has("Description")
        && let Some(v) = item.c("Description").text()
    {
        set_val(&mut tpt, "Description", &v);
    }
    for prop in item.all("AdditionalItemProperty") {
        let mut pct = ram("ApplicableProductCharacteristic");
        if let Some(v) = prop.c("Name").text() {
            add(&mut pct, val("Description", &v));
        }
        if let Some(v) = prop.c("Value").text() {
            add(&mut pct, val("Value", &v));
        }
        add(&mut tpt, pct);
    }
    for cc in item.all("CommodityClassification") {
        let code = cc.c("ItemClassificationCode");
        if code.is_none() {
            continue;
        }
        let mut pc = ram("DesignatedProductClassification");
        let mut ct = ram("ClassCode");
        if let Some(v) = not_empty(&code.attr("listID")) {
            attr(&mut ct, "listID", v);
        }
        if let Some(v) = not_empty(&code.attr("listVersionID")) {
            attr(&mut ct, "listVersionID", v);
        }
        if let Some(v) = not_empty(&code.norm()) {
            ct.children.push(Node::Text(v.to_string()));
        }
        set(&mut pc, ct);
        add(&mut tpt, pc);
    }
    if item.c("OriginCountry").is_some() {
        let mut tc = ram("OriginTradeCountry");
        if let Some(v) = not_empty(&item.c("OriginCountry").c("IdentificationCode").norm()) {
            set_val(&mut tc, "ID", v);
        }
        set(&mut tpt, tc);
    }
    set(&mut ret, tpt);

    let mut order_ref: Option<Element> = None;
    if line.has("OrderLineReference")
        && let Some(v) = not_empty(&line.c("OrderLineReference").c("LineID").norm())
    {
        let mut r = ram("BuyerOrderReferencedDocument");
        set_val(&mut r, "LineID", v);
        order_ref = Some(r);
    }
    let mut net_price: Option<Element> = None;
    let mut gross_price: Option<Element> = None;
    let price = line.c("Price");
    if price.is_some() {
        if price.c("PriceAmount").is_some() {
            let mut np = ram("NetPriceProductTradePrice");
            add(&mut np, amount("ChargeAmount", price.c("PriceAmount"), false).expect("present"));
            net_price = Some(np);
        }
        let quantity = |q: X| {
            let mut bq = ram("BasisQuantity");
            if let Some(u) = q.attr("unitCode") {
                attr(&mut bq, "unitCode", &u);
            }
            if let Some(v) = q.dec() {
                bq.children.push(Node::Text(decimal_text(&v)));
            }
            bq
        };
        if price.has("AllowanceCharge") {
            let pac = price.c("AllowanceCharge");
            let mut gp = ram("GrossPriceProductTradePrice");
            if let Some(a) = gross_price_amount(pac.c("BaseAmount"), price.c("PriceAmount"), pac.c("Amount")) {
                add(&mut gp, a);
            }
            if pac.c("Amount").is_some() {
                let mut gac = ram("AppliedTradeAllowanceCharge");
                let mut ind = ram("ChargeIndicator");
                add(&mut ind, text_element(UDT, "udt:Indicator", "false"));
                set(&mut gac, ind);
                add(&mut gac, amount("ActualAmount", pac.c("Amount"), false).expect("present"));
                add(&mut gp, gac);
            }
            if price.c("BaseQuantity").is_some() {
                set(&mut gp, quantity(price.c("BaseQuantity")));
            }
            gross_price = Some(gp);
        } else if let Some(np) = net_price.as_mut()
            && price.c("BaseQuantity").is_some()
        {
            set(np, quantity(price.c("BaseQuantity")));
        }
    }
    let mut lta = ram("SpecifiedLineTradeAgreement");
    if let Some(r) = order_ref {
        set(&mut lta, r);
    }
    if let Some(g) = gross_price {
        set(&mut lta, g);
    }
    if let Some(n) = net_price {
        set(&mut lta, n);
    }
    set(&mut ret, lta);

    let mut ltd = ram("SpecifiedLineTradeDelivery");
    let q = line.c(quantity_name);
    let mut bq = ram("BilledQuantity");
    if let Some(u) = q.attr("unitCode") {
        attr(&mut bq, "unitCode", &u);
    }
    if let Some(v) = q.dec() {
        bq.children.push(Node::Text(decimal_text(&v)));
    }
    set(&mut ltd, bq);
    set(&mut ret, ltd);

    let mut lts = ram("SpecifiedLineTradeSettlement");
    for cat in item.all("ClassifiedTaxCategory") {
        let scheme = cat.c("TaxScheme");
        let mut tax = ram("ApplicableTradeTax");
        if scheme.is_some()
            && let Some(v) = not_empty(&scheme.c("ID").norm())
        {
            set_val(&mut tax, "TypeCode", v);
        }
        if let Some(v) = not_empty(&cat.c("ID").norm()) {
            set_val(&mut tax, "CategoryCode", v);
        }
        if let Some(p) = cat.c("Percent").dec() {
            set(&mut tax, decimal_val("RateApplicablePercent", &p));
        }
        add(&mut lts, tax);
    }
    if line.has("InvoicePeriod") {
        let period = line.c("InvoicePeriod");
        let mut spt = ram("BillingSpecifiedPeriod");
        if period.c("StartDate").is_some()
            && let Some(d) = date_time("StartDateTime", period.c("StartDate").date())
        {
            set(&mut spt, d);
        }
        if period.c("EndDate").is_some()
            && let Some(d) = date_time("EndDateTime", period.c("EndDate").date())
        {
            set(&mut spt, d);
        }
        set(&mut lts, spt);
    }
    for r in line.all("DocumentReference") {
        add(&mut lts, additional_referenced_document("AdditionalReferencedDocument", r));
    }
    for ac in line.all("AllowanceCharge") {
        add(&mut lts, trade_allowance_charge("SpecifiedTradeAllowanceCharge", ac));
    }
    let mut sum = ram("SpecifiedTradeSettlementLineMonetarySummation");
    if let Some(a) = amount("LineTotalAmount", line.c("LineExtensionAmount"), false) {
        add(&mut sum, a);
    }
    if let Some(v) = line.c("AccountingCost").text() {
        let mut acc = ram("ReceivableSpecifiedTradeAccountingAccount");
        set_val(&mut acc, "ID", &v);
        add(&mut lts, acc);
    }
    set(&mut lts, sum);
    set(&mut ret, lts);
    Ok(ret)
}

fn header_trade_settlement(doc: X, credit: bool) -> Element {
    let mut ret = ram("ApplicableHeaderTradeSettlement");
    let means = if doc.has("PaymentMeans") { doc.c("PaymentMeans") } else { X::none() };
    if means.is_some()
        && means.has("PaymentID")
        && let Some(v) = not_empty(&means.c("PaymentID").norm())
    {
        add(&mut ret, val("PaymentReference", v));
    }
    let document_currency = doc.c("DocumentCurrencyCode").norm();
    if let Some(v) = not_empty(&document_currency) {
        set_val(&mut ret, "InvoiceCurrencyCode", v);
    }
    let mut tax_currency: Option<String> = None;
    if let Some(v) = not_empty(&doc.c("TaxCurrencyCode").norm())
        && Some(v) != document_currency.as_deref()
    {
        set_val(&mut ret, "TaxCurrencyCode", v);
        tax_currency = Some(v.to_string());
    }
    if let Some(p) = party("PayeeTradeParty", doc.c("PayeeParty")) {
        set(&mut ret, p);
    }
    for pm in doc.all("PaymentMeans") {
        let mut cpm = ram("SpecifiedTradeSettlementPaymentMeans");
        if let Some(v) = not_empty(&pm.c("PaymentMeansCode").norm()) {
            set_val(&mut cpm, "TypeCode", v);
        }
        if pm.c("PaymentMeansCode").is_some()
            && let Some(v) = not_empty(&pm.c("PaymentMeansCode").attr_raw("name"))
        {
            add(&mut cpm, val("Information", v));
        }
        let account = pm.c("PayeeFinancialAccount");
        if account.is_some() {
            let mut cfa = ram("PayeePartyCreditorFinancialAccount");
            if let Some(v) = not_empty(&account.c("ID").norm()) {
                set_val(&mut cfa, "IBANID", v);
            }
            if let Some(v) = not_empty(&account.c("Name").text()) {
                set_val(&mut cfa, "AccountName", v);
            }
            set(&mut cpm, cfa);
            if account.c("FinancialInstitutionBranch").is_some() {
                let mut cfi = ram("PayeeSpecifiedCreditorFinancialInstitution");
                if let Some(e) = id("BICID", account.c("FinancialInstitutionBranch").c("ID")) {
                    set(&mut cfi, e);
                }
                set(&mut cpm, cfi);
            }
        }
        let card = pm.c("CardAccount");
        if card.is_some() {
            let mut c = ram("ApplicableTradeSettlementFinancialCard");
            if let Some(e) = id("ID", card.c("PrimaryAccountNumberID")) {
                set(&mut c, e);
            }
            if let Some(v) = not_empty(&card.c("HolderName").text()) {
                set_val(&mut c, "CardholderName", v);
            }
            set(&mut cpm, c);
        }
        let mandate = pm.c("PaymentMandate");
        if mandate.is_some() && mandate.c("PayerFinancialAccount").is_some() {
            let mut dfa = ram("PayerPartyDebtorFinancialAccount");
            if let Some(v) = not_empty(&mandate.c("PayerFinancialAccount").c("ID").norm()) {
                set_val(&mut dfa, "IBANID", v);
            }
            set(&mut cpm, dfa);
        }
        add(&mut ret, cpm);
    }
    for tt in doc.all("TaxTotal") {
        for st in tt.all("TaxSubtotal") {
            add(&mut ret, applicable_trade_tax(st));
        }
    }
    let first_tax = |ret: &mut Element| -> usize {
        if let Some(i) = ret.children.iter().position(|n| matches!(n, Node::Element(c) if c.local == "ApplicableTradeTax")) {
            i
        } else {
            add(ret, ram("ApplicableTradeTax"));
            ret.children.len() - 1
        }
    };
    if let Some(d) = date("TaxPointDate", doc.c("TaxPointDate").date()) {
        let i = first_tax(&mut ret);
        if let Node::Element(t) = &mut ret.children[i] {
            set(t, d);
        }
    }
    if doc.has("InvoicePeriod") {
        let period = doc.c("InvoicePeriod");
        if period.has("DescriptionCode")
            && let Some(code) = codes::map_due_date_type_code_ubl_to_cii(period.c("DescriptionCode").norm().as_deref())
            && !code.is_empty()
        {
            let i = first_tax(&mut ret);
            if let Node::Element(t) = &mut ret.children[i] {
                set_val(t, "DueDateTypeCode", &code);
            }
        }
        if period.c("StartDate").is_some() || period.c("EndDate").is_some() {
            let mut spt = ram("BillingSpecifiedPeriod");
            if period.c("StartDate").is_some()
                && let Some(d) = date_time("StartDateTime", period.c("StartDate").date())
            {
                set(&mut spt, d);
            }
            if period.c("EndDate").is_some()
                && let Some(d) = date_time("EndDateTime", period.c("EndDate").date())
            {
                set(&mut spt, d);
            }
            set(&mut ret, spt);
        }
    }
    for ac in doc.all("AllowanceCharge") {
        add(&mut ret, trade_allowance_charge("SpecifiedTradeAllowanceCharge", ac));
    }
    let due_date = doc.c("DueDate").date();
    for terms in doc.all("PaymentTerms") {
        let invoice_due = if credit { None } else { Some(due_date) };
        // The invoice's due date is used where it can be read; otherwise the payment means' one.
        let invoice_due = match invoice_due {
            Some(None) => None,
            other => other,
        };
        add(&mut ret, payment_terms(terms, means, invoice_due));
    }
    let has_terms = |ret: &Element| ret.child_elements().any(|c| c.local == "SpecifiedTradePaymentTerms");
    if !has_terms(&ret) {
        let fallback = if credit {
            if means.is_some() && means.c("PaymentDueDate").is_some() { Some(means.c("PaymentDueDate").date()) } else { None }
        } else if due_date.is_some() {
            Some(due_date)
        } else {
            None
        };
        if let Some(d) = fallback {
            let mut tpt = ram("SpecifiedTradePaymentTerms");
            if let Some(d) = date_time("DueDateDateTime", d) {
                set(&mut tpt, d);
            }
            add(&mut ret, tpt);
        }
    }
    if means.is_some() && means.c("PaymentMandate").is_some() && not_empty(&means.c("PaymentMandate").c("ID").norm()).is_some() {
        let i = match ret.children.iter().position(|n| matches!(n, Node::Element(c) if c.local == "SpecifiedTradePaymentTerms")) {
            Some(i) => i,
            None => {
                add(&mut ret, ram("SpecifiedTradePaymentTerms"));
                ret.children.len() - 1
            }
        };
        if let Node::Element(t) = &mut ret.children[i]
            && let Some(e) = id("DirectDebitMandateID", means.c("PaymentMandate").c("ID"))
        {
            add(t, e);
        }
    }
    {
        let supplier = doc.c("AccountingSupplierParty");
        let parties = [doc.c("PayeeParty"), if supplier.is_some() { supplier.c("Party") } else { X::none() }];
        let mut found = false;
        for p in parties {
            if found || p.is_none() {
                continue;
            }
            for pid in p.all("PartyIdentification") {
                let idx = pid.c("ID");
                if idx.is_some() && idx.attr("schemeID").as_deref() == Some(codes::CREDITOR_REFERENCE_SCHEME_ID) {
                    if let Some(v) = not_empty(&idx.norm()) {
                        set_val(&mut ret, "CreditorReferenceID", v);
                        found = true;
                    }
                    break;
                }
            }
        }
    }
    for br in doc.all("BillingReference") {
        let inv = br.c("InvoiceDocumentReference");
        if inv.is_some() {
            let mut ird = ram("InvoiceReferencedDocument");
            if let Some(v) = not_empty(&inv.c("ID").norm()) {
                set_val(&mut ird, "IssuerAssignedID", v);
            }
            if inv.c("IssueDate").is_some()
                && let Some(f) = formatted_date_time("FormattedIssueDateTime", inv.c("IssueDate").date())
            {
                set(&mut ird, f);
            }
            set(&mut ret, ird);
        }
    }
    let tax_amounts: Vec<X> = doc.all("TaxTotal").into_iter().map(|t| t.c("TaxAmount")).filter(|t| t.is_some()).collect();
    set(&mut ret, header_monetary_summation(doc.c("LegalMonetaryTotal"), &tax_amounts, tax_currency.as_deref()));
    if let Some(v) = not_empty(&doc.c("AccountingCost").text()) {
        let mut acc = ram("ReceivableSpecifiedTradeAccountingAccount");
        set_val(&mut acc, "ID", v);
        add(&mut ret, acc);
    }
    ret
}

/// Converts a UBL 2.1 invoice (or credit note, when `credit`) whose root is `root`.
pub fn convert(root: &Element, credit: bool) -> Result<Element, String> {
    let doc = X::of(root);
    let mut cii = rsm("CrossIndustryInvoice");
    {
        let mut ctx = rsm("ExchangedDocumentContext");
        if let Some(v) = not_empty(&doc.c("CustomizationID").norm()) {
            let mut p = ram("GuidelineSpecifiedDocumentContextParameter");
            set_val(&mut p, "ID", v);
            add(&mut ctx, p);
        }
        if let Some(v) = not_empty(&doc.c("ProfileID").norm()) {
            let mut p = ram("BusinessProcessSpecifiedDocumentContextParameter");
            set_val(&mut p, "ID", v);
            add(&mut ctx, p);
        }
        set(&mut cii, ctx);
    }
    {
        let mut ed = rsm("ExchangedDocument");
        if let Some(v) = not_empty(&doc.c("ID").norm()) {
            set_val(&mut ed, "ID", v);
        }
        if let Some(v) = not_empty(&doc.c(if credit { "CreditNoteTypeCode" } else { "InvoiceTypeCode" }).norm()) {
            set_val(&mut ed, "TypeCode", v);
        }
        if doc.c("IssueDate").is_some() {
            match date_time("IssueDateTime", doc.c("IssueDate").date()) {
                Some(d) => set(&mut ed, d),
                None => ed.children.retain(|n| !matches!(n, Node::Element(c) if c.local == "IssueDateTime")),
            }
        }
        for n in doc.all("Note") {
            if let Some(e) = note("IncludedNote", n) {
                add(&mut ed, e);
            }
        }
        set(&mut cii, ed);
    }
    {
        let mut tx = rsm("SupplyChainTradeTransaction");
        for line in doc.all(if credit { "CreditNoteLine" } else { "InvoiceLine" }) {
            add(&mut tx, line_item(line, credit)?);
        }
        {
            let mut hta = ram("ApplicableHeaderTradeAgreement");
            if let Some(v) = not_empty(&doc.c("BuyerReference").text()) {
                set_val(&mut hta, "BuyerReference", v);
            }
            let supplier = doc.c("AccountingSupplierParty");
            if supplier.is_some() {
                match party("SellerTradeParty", supplier.c("Party")) {
                    Some(p) => set(&mut hta, p),
                    None => hta.children.retain(|n| !matches!(n, Node::Element(c) if c.local == "SellerTradeParty")),
                }
            }
            let customer = doc.c("AccountingCustomerParty");
            if customer.is_some() {
                match party("BuyerTradeParty", customer.c("Party")) {
                    Some(p) => set(&mut hta, p),
                    None => hta.children.retain(|n| !matches!(n, Node::Element(c) if c.local == "BuyerTradeParty")),
                }
            }
            if !credit
                && doc.has("ProjectReference")
                && let Some(v) = not_empty(&doc.c("ProjectReference").c("ID").norm())
            {
                let mut pp = ram("SpecifiedProcuringProject");
                set_val(&mut pp, "ID", v);
                set_val(&mut pp, "Name", v);
                set(&mut hta, pp);
            }
            let order = doc.c("OrderReference");
            if order.is_some() {
                let buyer_order_id = order.c("ID").norm().filter(|v| v != codes::MISSING_VALUE_PLACEHOLDER);
                if let Some(v) = not_empty(&buyer_order_id) {
                    let mut r = ram("BuyerOrderReferencedDocument");
                    set_val(&mut r, "IssuerAssignedID", v);
                    set(&mut hta, r);
                }
                if let Some(v) = not_empty(&order.c("SalesOrderID").norm()) {
                    let mut r = ram("SellerOrderReferencedDocument");
                    set_val(&mut r, "IssuerAssignedID", v);
                    set(&mut hta, r);
                }
            }
            if doc.has("ContractDocumentReference") {
                let mut r = ram("ContractReferencedDocument");
                if let Some(v) = doc.c("ContractDocumentReference").c("ID").norm() {
                    set_val(&mut r, "IssuerAssignedID", &v);
                }
                set(&mut hta, r);
            }
            if doc.c("TaxRepresentativeParty").is_some()
                && let Some(p) = party("SellerTaxRepresentativeTradeParty", doc.c("TaxRepresentativeParty"))
            {
                set(&mut hta, p);
            }
            for r in doc.all("OriginatorDocumentReference") {
                let mut o = ram("AdditionalReferencedDocument");
                if let Some(v) = not_empty(&r.c("ID").norm()) {
                    set_val(&mut o, "IssuerAssignedID", v);
                }
                set_val(&mut o, "TypeCode", codes::DOCUMENT_TYPE_CODE_ORIGINATOR_DOCUMENT);
                add(&mut hta, o);
            }
            for r in doc.all("AdditionalDocumentReference") {
                add(&mut hta, additional_referenced_document("AdditionalReferencedDocument", r));
            }
            set(&mut tx, hta);
        }
        {
            let delivery = if doc.has("Delivery") { doc.c("Delivery") } else { X::none() };
            let mut htd = header_trade_delivery(delivery);
            for (from, to) in
                [("DespatchDocumentReference", "DespatchAdviceReferencedDocument"), ("ReceiptDocumentReference", "ReceivingAdviceReferencedDocument")]
            {
                if doc.has(from) {
                    let mut r = ram(to);
                    if let Some(v) = doc.c(from).c("ID").norm() {
                        set_val(&mut r, "IssuerAssignedID", &v);
                    }
                    set(&mut htd, r);
                }
            }
            set(&mut tx, htd);
        }
        set(&mut tx, header_trade_settlement(doc, credit));
        set(&mut cii, tx);
    }
    Ok(cii)
}
