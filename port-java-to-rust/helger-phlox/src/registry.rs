//! `PhloxModelRegistry`: the EN 16931 names (`BT-1`, `BG-4`, ...) the template uses for the
//! properties of each model class.

use std::borrow::Cow;

use crate::decimal::Decimal;
use crate::model::{Kind, Obj, Value};

enum G {
    /// A property.
    F(&'static str),
    /// A list property (never null in Java).
    L(&'static str),
    /// A derived value.
    D(fn(&Obj) -> Option<Value>),
    /// The object itself (`PhloxAdditionalTerm` `value`).
    This,
}

use G::*;

fn table(kind: Kind) -> &'static [(&'static str, G)] {
    match kind {
        Kind::Invoice => &[
            ("BT-1", F("number")),
            ("BT-2", F("issueDate")),
            ("BT-3", F("typeCode")),
            ("BT-5", F("currency")),
            ("BT-6", F("vatAccountingCurrency")),
            ("BT-7", F("vatPointDate")),
            ("BT-8", F("vatPointDateCode")),
            ("BT-9", F("paymentDueDate")),
            ("BT-10", D(buyer_references)),
            ("BT-11", F("projectReference")),
            ("BT-11-1", F("projectName")),
            ("BT-12", F("contractReference")),
            ("BT-13", F("purchaseOrderReference")),
            ("BT-14", F("salesOrderReference")),
            ("BT-15", F("receivingAdviceReference")),
            ("BT-16", F("despatchAdviceReference")),
            ("BT-17", F("tenderOrLotReference")),
            ("BT-18", F("invoicedObjectIdentifier")),
            ("BT-19", F("buyerAccountingReference")),
            ("BT-166", F("issueTime")),
            ("BT-167", F("vatExchangeRate")),
            ("BT-167-1", F("vatExchangeRateTargetCurrency")),
            ("BT-167-2", F("vatExchangeRateSourceCurrency")),
            ("BT-197", F("deliveryNoteReference")),
            ("BG-1", L("invoiceNotes")),
            ("BG-2", F("processControl")),
            ("BG-3", L("precedingInvoiceRefs")),
            ("BG-33", L("paymentTerms")),
            ("BG-4", F("seller")),
            ("BG-7", F("buyer")),
            ("BG-10", F("payee")),
            ("BG-11", F("sellerTaxRepresentative")),
            ("BG-13", F("deliveryInformation")),
            ("BG-14", F("invoicingPeriod")),
            ("BG-16", F("paymentInstructions")),
            ("BG-20", L("documentAllowances")),
            ("BG-21", L("documentCharges")),
            ("BG-22", F("documentTotals")),
            ("BG-23", L("vatBreakdowns")),
            ("BG-24", L("supportingDocuments")),
            ("BG-25", L("lines")),
            ("additional_terms", L("additionalTerms")),
        ],
        Kind::ProcessControl => &[("BT-23", F("businessProcessType")), ("BT-24", F("specificationIdentifier"))],
        Kind::PaymentTerms => &[("BT-20", F("text")), ("BG-35", L("earlyDiscounts")), ("BG-36", L("latePenalties"))],
        Kind::EarlyPaymentDiscount => &[("BT-170", F("endDate")), ("BT-171", F("percentage")), ("BT-172", F("amount"))],
        Kind::LatePaymentPenalty => &[
            ("BT-181", F("startDate")),
            ("BT-182", F("yearlyInterestPercentage")),
            ("BT-183", F("amount")),
        ],
        Kind::Seller => &[
            ("BT-27", F("name")),
            ("BT-28", F("tradingName")),
            ("BT-29", D(join_party_identifiers)),
            ("BT-30", F("legalRegistration")),
            ("BT-31", F("vatIdentifier")),
            ("BT-32", F("taxRegistration")),
            ("BT-32-1", F("taxRegistrationSchemeID")),
            ("BT-33", F("additionalLegalInfo")),
            ("BT-34", F("electronicAddress")),
            ("BG-5", F("postalAddress")),
            ("BG-6", F("contact")),
            ("additional_terms", L("additionalTerms")),
        ],
        Kind::Buyer => &[
            ("BT-44", F("name")),
            ("BT-45", F("tradingName")),
            ("BT-46", D(join_party_identifiers)),
            ("BT-47", F("legalRegistration")),
            ("BT-48", F("vatIdentifier")),
            ("BT-49", F("electronicAddress")),
            ("BG-8", F("postalAddress")),
            ("BG-9", F("contact")),
            ("additional_terms", L("additionalTerms")),
        ],
        Kind::PostalAddress => &[
            ("BT-35", F("line1")),
            ("BT-36", F("line2")),
            ("BT-37", F("city")),
            ("BT-38", F("postCode")),
            ("BT-39", F("countrySubdivision")),
            ("BT-40", F("countryCode")),
            ("BT-50", F("line1")),
            ("BT-51", F("line2")),
            ("BT-52", F("city")),
            ("BT-53", F("postCode")),
            ("BT-54", F("countrySubdivision")),
            ("BT-55", F("countryCode")),
            ("BT-64", F("line1")),
            ("BT-66", F("city")),
            ("BT-67", F("postCode")),
            ("BT-69", F("countryCode")),
            ("BT-75", F("line1")),
            ("BT-77", F("city")),
            ("BT-78", F("postCode")),
            ("BT-80", F("countryCode")),
            ("address", D(|a| format_address(a).map(Value::Str))),
            ("BT-65", F("line2")),
            ("BT-68", F("countrySubdivision")),
            ("BT-76", F("line2")),
            ("BT-79", F("countrySubdivision")),
            ("BT-162", F("line3")),
            ("BT-163", F("line3")),
            ("BT-164", F("line3")),
            ("BT-165", F("line3")),
            ("BT-203", F("line1")),
            ("BT-204", F("line2")),
            ("BT-205", F("line3")),
            ("BT-206", F("city")),
            ("BT-207", F("postCode")),
            ("BT-208", F("countrySubdivision")),
            ("BT-209", F("countryCode")),
        ],
        Kind::Contact => &[
            ("BT-41", F("name")),
            ("BT-42", F("telephone")),
            ("BT-43", F("email")),
            ("BT-56", F("name")),
            ("BT-57", F("telephone")),
            ("BT-58", F("email")),
        ],
        Kind::Payee => &[("BT-59", F("name")), ("BT-60", F("identifier")), ("BT-61", F("legalRegistration"))],
        Kind::SellerTaxRepresentative => &[
            ("BT-62", F("name")),
            ("BT-63", F("vatIdentifier")),
            ("BG-12", F("postalAddress")),
        ],
        Kind::DeliveryInformation => &[
            ("BT-70", F("partyName")),
            ("BT-71", F("locationIdentifier")),
            ("BT-72", F("actualDeliveryDate")),
            ("BG-15", F("postalAddress")),
        ],
        Kind::InvoicingPeriod => &[
            ("BT-73", F("startDate")),
            ("BT-74", F("endDate")),
            ("BT-134", F("startDate")),
            ("BT-135", F("endDate")),
        ],
        Kind::PaymentInstructions => &[
            ("BT-81", F("paymentMeansCode")),
            ("BT-82", F("paymentMeansText")),
            ("BT-83", F("remittanceInformation")),
            ("BG-17", L("creditTransfers")),
            ("BG-18", F("paymentCard")),
            ("BG-19", F("directDebit")),
            ("additional_terms", L("additionalTerms")),
        ],
        Kind::CreditTransfer => &[
            ("BT-84", F("accountIdentifier")),
            ("BT-85", F("accountName")),
            ("BT-86", F("serviceProviderID")),
        ],
        Kind::PaymentCard => &[("BT-87", F("pan")), ("BT-88", F("holderName"))],
        Kind::DirectDebit => &[
            ("BT-89", F("mandateReferenceID")),
            ("BT-90", F("bankAssignedCreditorID")),
            ("BT-91", F("debitedAccountID")),
            ("BT-215", F("debitedAccountProviderID")),
            ("BT-216", F("debitedAccountName")),
        ],
        Kind::DocumentAllowance => &[
            ("BT-92", F("amount")),
            ("BT-93", F("baseAmount")),
            ("BT-94", F("percentage")),
            ("BT-95", F("vatCategoryCode")),
            ("BT-96", F("vatRate")),
            ("BT-97", F("reason")),
            ("BT-98", F("reasonCode")),
            ("BT-173", F("exemptionReasonText")),
            ("BT-174", F("exemptionReasonCode")),
            ("BT-213", F("goodsServicesCode")),
        ],
        Kind::DocumentCharge => &[
            ("BT-99", F("amount")),
            ("BT-100", F("baseAmount")),
            ("BT-101", F("percentage")),
            ("BT-102", F("vatCategoryCode")),
            ("BT-103", F("vatRate")),
            ("BT-104", F("reason")),
            ("BT-105", F("reasonCode")),
            ("BT-175", F("exemptionReasonText")),
            ("BT-176", F("exemptionReasonCode")),
            ("BT-177", F("nonVatTaxCode")),
            ("BT-177-1", F("nonVatTaxCodeListID")),
            ("BT-214", F("goodsServicesCode")),
        ],
        Kind::DocumentTotals => &[
            ("BT-106", F("lineNetTotal")),
            ("BT-107", F("allowanceTotal")),
            ("BT-108", F("chargeTotal")),
            ("BT-109", F("taxExclusiveTotal")),
            ("BT-110", F("taxTotal")),
            ("BT-111", F("taxTotalAccountingCurrency")),
            ("BT-112", F("taxInclusiveTotal")),
            ("BT-113", F("prepaidAmount")),
            ("BT-114", F("roundingAmount")),
            ("BT-115", F("payableAmount")),
            ("BG-34", L("thirdPartyCharges")),
        ],
        Kind::ThirdPartyCharge => &[("BT-179", F("amount")), ("BT-179-1", F("lineID")), ("BT-180", F("specification"))],
        Kind::VatBreakdown => &[
            ("BT-116", F("taxableAmount")),
            ("BT-116-1", F("taxableAmountCurrency")),
            ("BT-117", F("taxAmount")),
            ("BT-118", F("categoryCode")),
            ("BT-119", F("rate")),
            ("BT-120", F("exemptionReason")),
            ("BT-121", F("exemptionReasonCode")),
            ("BT-184", F("currency")),
            ("BT-210", F("goodsServicesCode")),
        ],
        Kind::SupportingDocument => &[
            ("BT-122", F("reference")),
            ("BT-122-1", F("documentTypeCode")),
            ("BT-123", F("description")),
            ("BT-124", F("externalLocation")),
            ("BT-125", F("attachment")),
        ],
        Kind::InvoiceLine => &[
            ("BT-126", F("id")),
            ("BT-127", F("note")),
            ("BT-128", F("objectIdentifier")),
            ("BT-129", F("quantity")),
            ("BT-130", F("quantityUnit")),
            ("BT-131", F("netAmount")),
            ("BT-132", F("purchaseOrderLineRef")),
            ("BT-133", F("accountingCost")),
            ("BT-188", F("purchaseOrderReference")),
            ("BT-189", F("despatchAdviceReference")),
            ("BT-190", F("despatchAdviceLineReference")),
            ("BT-191", F("receivingAdviceReference")),
            ("BT-192", F("receivingAdviceLineReference")),
            ("BT-198", F("deliveryNoteReference")),
            ("BT-199", F("deliveryNoteLineReference")),
            ("BT-200", F("salesOrderReference")),
            ("BT-201", F("salesOrderLineReference")),
            ("BG-26", F("period")),
            ("BG-37", F("delivery")),
            ("BG-39", L("precedingInvoiceRefs")),
            ("BG-27", L("allowances")),
            ("BG-28", L("charges")),
            ("BG-29", F("price")),
            ("BG-30", F("lineVat")),
            ("BG-31", F("item")),
            ("additional_terms", L("additionalTerms")),
        ],
        Kind::InvoiceNote => &[("BT-21", F("subjectCode")), ("BT-22", F("content"))],
        Kind::PrecedingInvoiceRef => &[("BT-25", F("number")), ("BT-26", F("issueDate")), ("BT-202", F("typeCode"))],
        Kind::LinePrecedingInvoiceRef => &[
            ("BT-217", F("number")),
            ("BT-218", F("issueDate")),
            ("BT-219", F("typeCode")),
            ("BT-220", F("lineReference")),
        ],
        Kind::LineDelivery => &[
            ("BT-185", F("partyName")),
            ("BT-186", F("locationIdentifier")),
            ("BT-187", F("actualDeliveryDate")),
            ("BG-38", F("postalAddress")),
        ],
        Kind::LineAllowance => &[
            ("BT-136", F("amount")),
            ("BT-137", F("baseAmount")),
            ("BT-138", F("percentage")),
            ("BT-140", F("reasonCode")),
            ("BT-139", F("reason")),
        ],
        Kind::LineCharge => &[
            ("BT-141", F("amount")),
            ("BT-142", F("baseAmount")),
            ("BT-143", F("percentage")),
            ("BT-145", F("reasonCode")),
            ("BT-144", F("reason")),
            ("BT-193", F("nonVatTaxTypeCode")),
            ("BT-193-1", F("nonVatTaxTypeCodeListID")),
        ],
        Kind::PriceDetails => &[
            ("BT-146", F("netPrice")),
            ("BT-147", F("discount")),
            ("BT-148", F("grossPrice")),
            ("BT-149", F("baseQuantity")),
            ("BT-149-if-not-one", D(base_quantity_if_not_one)),
            ("BT-150", F("baseQuantityUnit")),
        ],
        Kind::LineVat => &[
            ("BT-151", F("categoryCode")),
            ("BT-152", F("rate")),
            ("BT-194", F("exemptionReasonText")),
            ("BT-195", F("exemptionReasonCode")),
        ],
        Kind::Item => &[
            ("BT-153", F("name")),
            ("BT-154", F("description")),
            ("BT-155", F("sellerItemID")),
            ("BT-156", F("buyerItemID")),
            ("BT-157", F("standardItemID")),
            ("BT-158", D(|i| join_classifications(i, "listID", "code"))),
            ("BT-158-2", D(|i| join_classifications(i, "listID", "listVersionID"))),
            ("BT-159", F("countryOfOrigin")),
            ("BT-196", F("goodsServicesCode")),
            ("BG-32", L("attributes")),
        ],
        Kind::ItemAttribute => &[
            ("BT-160", F("name")),
            ("BT-161", F("value")),
            ("BT-211", F("code")),
            ("BT-212", F("valueUnit")),
        ],
        Kind::ItemClassification => &[],
        Kind::Identifier => &[("value", F("value")), ("schemeID", F("schemeID"))],
        Kind::AdditionalTerm => &[("term", F("term")), ("value", This)],
        Kind::Attachment => &[("filename", F("filename")), ("mimeCode", F("mimeCode"))],
    }
}

/// Whether the registry knows this class (`knows`): every class but the item classification.
pub fn knows(kind: Kind) -> bool {
    kind != Kind::ItemClassification
}

/// Whether any class has a property of this name (`isKnownName`).
pub fn is_known_name(name: &str) -> bool {
    ALL_KINDS.iter().any(|k| table(*k).iter().any(|(n, _)| *n == name))
}

const ALL_KINDS: &[Kind] = &[
    Kind::Invoice,
    Kind::ProcessControl,
    Kind::PaymentTerms,
    Kind::EarlyPaymentDiscount,
    Kind::LatePaymentPenalty,
    Kind::Seller,
    Kind::Buyer,
    Kind::PostalAddress,
    Kind::Contact,
    Kind::Payee,
    Kind::SellerTaxRepresentative,
    Kind::DeliveryInformation,
    Kind::InvoicingPeriod,
    Kind::PaymentInstructions,
    Kind::CreditTransfer,
    Kind::PaymentCard,
    Kind::DirectDebit,
    Kind::DocumentAllowance,
    Kind::DocumentCharge,
    Kind::DocumentTotals,
    Kind::ThirdPartyCharge,
    Kind::VatBreakdown,
    Kind::SupportingDocument,
    Kind::InvoiceLine,
    Kind::InvoiceNote,
    Kind::PrecedingInvoiceRef,
    Kind::LinePrecedingInvoiceRef,
    Kind::LineDelivery,
    Kind::LineAllowance,
    Kind::LineCharge,
    Kind::PriceDetails,
    Kind::LineVat,
    Kind::Item,
    Kind::ItemAttribute,
    Kind::ItemClassification,
    Kind::Identifier,
    Kind::AdditionalTerm,
    Kind::Attachment,
];

static EMPTY_LIST: Value = Value::List(Vec::new());

fn apply<'a>(o: &'a Obj, g: &G) -> Option<Cow<'a, Value>> {
    match g {
        F(f) => o.get(f).map(Cow::Borrowed),
        L(f) => Some(Cow::Borrowed(o.get(f).unwrap_or(&EMPTY_LIST))),
        D(func) => func(o).map(Cow::Owned),
        This => Some(Cow::Owned(Value::Obj(o.clone()))),
    }
}

/// `resolve (aCtx, sName)`: the value of a named property, `None` for an unknown name or a
/// missing value.
pub fn resolve<'a>(o: &'a Obj, name: &str) -> Option<Cow<'a, Value>> {
    let (_, g) = table(o.kind).iter().find(|(n, _)| *n == name)?;
    apply(o, g)
}

/// `isEmptyRecursive`.
pub fn is_empty_recursive(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Str(s)) => s.is_empty(),
        Some(Value::List(l)) => l.is_empty(),
        Some(Value::Obj(o)) => {
            if o.kind == Kind::AdditionalTerm {
                return false;
            }
            if !knows(o.kind) {
                return false;
            }
            table(o.kind).iter().all(|(_, g)| match g {
                This => false,
                _ => is_empty_recursive(apply(o, g).as_deref()),
            })
        }
        Some(_) => false,
    }
}

fn not_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

fn buyer_references(inv: &Obj) -> Option<Value> {
    let mut sb = String::new();
    for id in inv.list("buyerReferences") {
        let Some(id) = id.as_obj() else { continue };
        if let Some(v) = not_empty(id.str("value")) {
            if !sb.is_empty() {
                sb.push_str(", ");
            }
            sb.push_str(v);
            if let Some(s) = not_empty(id.str("schemeID")) {
                sb.push_str(" (");
                sb.push_str(s);
                sb.push(')');
            }
        }
    }
    (!sb.is_empty()).then_some(Value::Str(sb))
}

fn join_party_identifiers(party: &Obj) -> Option<Value> {
    let mut sb = String::new();
    for id in party.list("identifiers") {
        let Some(id) = id.as_obj() else { continue };
        if let Some(v) = not_empty(id.str("value")) {
            if !sb.is_empty() {
                sb.push_str(", ");
            }
            if let Some(s) = not_empty(id.str("schemeID")) {
                sb.push_str(s);
                sb.push(':');
            }
            sb.push_str(v);
        }
    }
    (!sb.is_empty()).then_some(Value::Str(sb))
}

fn join_classifications(item: &Obj, prefix: &str, field: &str) -> Option<Value> {
    let mut sb = String::new();
    for c in item.list("classifications") {
        let Some(c) = c.as_obj() else { continue };
        if let Some(v) = not_empty(c.str(field)) {
            if !sb.is_empty() {
                sb.push_str(", ");
            }
            if let Some(l) = not_empty(c.str(prefix)) {
                sb.push_str(l);
                sb.push(':');
            }
            sb.push_str(v);
        }
    }
    (!sb.is_empty()).then_some(Value::Str(sb))
}

fn base_quantity_if_not_one(price: &Obj) -> Option<Value> {
    let q = price.dec("baseQuantity")?;
    let is_one = Decimal::parse("1").is_some_and(|one| q.compare(&one).is_eq());
    (!is_one).then(|| Value::Dec(q.clone()))
}

/// `formatAddress`: the street lines, then post code, city and subdivision on one line.
pub fn format_address(a: &Obj) -> Option<String> {
    let mut sb = String::new();
    let line = |sb: &mut String, part: Option<&str>| {
        if let Some(p) = not_empty(part) {
            if !sb.is_empty() {
                sb.push('\n');
            }
            sb.push_str(p);
        }
    };
    line(&mut sb, a.str("line1"));
    line(&mut sb, a.str("line2"));
    line(&mut sb, a.str("line3"));
    let mut city = String::new();
    if let Some(p) = not_empty(a.str("postCode")) {
        city.push_str(p);
    }
    if let Some(c) = not_empty(a.str("city")) {
        if !city.is_empty() {
            city.push(' ');
        }
        city.push_str(c);
    }
    if let Some(s) = not_empty(a.str("countrySubdivision")) {
        if !city.is_empty() {
            city.push_str(", ");
        }
        city.push_str(s);
    }
    line(&mut sb, Some(&city));
    (!sb.is_empty()).then_some(sb)
}
