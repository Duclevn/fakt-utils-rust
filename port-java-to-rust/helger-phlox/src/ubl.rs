//! `Ubl21InvoiceReader` (and, for EN 16931:2026, `Ubl25InvoiceReader`): a UBL `Invoice` or
//! `CreditNote` into the model.

use crate::decimal::Decimal;
use java_compat::Date;
use roxmltree::Node;

use crate::cii::{add_creditor_ids, document_kind, is_vat_accounting_amount};
use crate::format;
use crate::jx::{J, Ws, parse_time, str_opt};
use crate::model::{Kind, Obj, Value, add_if_present, set_and_add_repeated};
use crate::reader::{ReadError, Warnings};

const CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

const TAX_SCHEME_VAT: &str = "VAT";
const TAX_SCHEME_LOCAL: &str = "LOC";
const TERM_TAX_REGISTRATION: &str = "additional.taxregistration";
const TERM_PRICE_CHARGE: &str = "additional.pricecharge";
const TERM_LINE_DOCUMENT: &str = "additional.linedocument";
const TERM_PAYMENT_INSTRUCTION_NOTE: &str = "additional.paymentinstructionnote";
const TERM_CARD_NETWORK: &str = "additional.cardnetwork";
const SEPA_SCHEME_ID: &str = "SEPA";
const CREDIT_NOTE_OBJECT_DOCUMENT_TYPE: &str = "ATS";

type R<T> = Result<T, ReadError>;

#[derive(Clone, Copy)]
struct X<'a, 'i>(J<'a, 'i>);

impl<'a, 'i> X<'a, 'i> {
    /// A `cac` child.
    fn a(self, local: &str) -> Self {
        X(self.0.c(CAC, local))
    }
    /// The `cac` children.
    fn aa(self, local: &str) -> Vec<Self> {
        self.0.all(CAC, local).into_iter().map(X).collect()
    }
    /// A `cbc` child.
    fn b(self, local: &str) -> Self {
        X(self.0.c(CBC, local))
    }
    /// The `cbc` children.
    fn bb(self, local: &str) -> Vec<Self> {
        self.0.all(CBC, local).into_iter().map(X).collect()
    }
    fn is_some(self) -> bool {
        self.0.is_some()
    }
    fn is_none(self) -> bool {
        self.0.is_none()
    }
    /// An identifier or code (`xsd:normalizedString`), trimmed.
    fn id(self) -> Option<String> {
        str_opt(self.0.value(Ws::Replace))
    }
    /// A text or name, trimmed.
    fn text(self) -> Option<String> {
        str_opt(self.0.value(Ws::Keep))
    }
    /// The untrimmed text (for `joinNotes`).
    fn raw_text(self) -> Option<String> {
        self.0.value(Ws::Keep)
    }
    fn attr(self, name: &str) -> Option<String> {
        str_opt(self.0.attr(name, Ws::Replace))
    }
    fn dec(self) -> Option<Decimal> {
        self.0.dec()
    }
    fn date(self) -> Option<Date> {
        self.0.date()
    }
    fn is_true(self) -> bool {
        self.0.is_true()
    }
}

/// `joinNotes`: the trimmed texts joined with line breaks.
fn join_notes(texts: &[X]) -> String {
    let mut sb = String::new();
    for t in texts {
        if let Some(v) = str_opt(t.raw_text()) {
            if !sb.is_empty() {
                sb.push('\n');
            }
            sb.push_str(&v);
        }
    }
    sb
}

/// `joinTexts`.
fn join_texts(texts: &[X]) -> Option<String> {
    str_opt(Some(join_notes(texts)))
}

fn identifier(id: X) -> Option<Obj> {
    id.is_some().then(|| Obj::identifier(id.id(), id.attr("schemeID")))
}

fn add_identifier(id: X, target: &mut Vec<Value>) {
    if let Some(o) = identifier(id)
        && o.has("value")
    {
        target.push(o.into());
    }
}

fn is_sepa_creditor_id(id: X) -> bool {
    id.is_some() && id.attr("schemeID").as_deref() == Some(SEPA_SCHEME_ID)
}

fn str_without_filler(s: Option<String>) -> Option<String> {
    s.filter(|v| v != "None" && v != "NA")
}

/// `parseInvoiceNote`: `#SUBJECT#content` carries a subject code.
fn parse_invoice_note(raw: Option<String>) -> Option<Obj> {
    let note = str_opt(raw)?;
    let mut o = Obj::new(Kind::InvoiceNote);
    if let Some(rest) = note.strip_prefix('#')
        && let Some(end) = rest.find('#')
        && end > 0
    {
        o.set("subjectCode", rest[..end].to_string());
        o.set("content", rest[end + 1..].to_string());
        return Some(o);
    }
    o.set("content", note);
    Some(o)
}

const DUTY_TAX_FEE_TYPE_CODES: &[&str] = &[
    "AAA", "AAB", "AAC", "AAD", "AAE", "AAF", "AAG", "AAH", "AAI", "AAJ", "AAK", "AAL", "AAM", "AAO", "AAP", "ADD", "BOL",
    "CAP", "CAR", "COC", "CST", "CUD", "CVD", "ENV", "EXC", "EXP", "FET", "FRE", "GCN", "GST", "ILL", "IMP", "IND", "LAC",
    "LCN", "LDP", "LOC", "LST", "MCA", "MCD", "OTH", "PDB", "PDC", "PRF", "SCN", "SSS", "STT", "SUP", "SUR", "SWT", "TAC",
    "TOT", "TOX", "TTA", "VAD", "VAT",
];

/// `_isLineNonVatTaxCodeWithoutListID`: a duty or tax code other than VAT that is not also a charge
/// reason, without a list identifier.
fn is_line_non_vat_tax_code_without_list_id(ac: X) -> bool {
    let rc = ac.b("AllowanceChargeReasonCode");
    if rc.is_none() || rc.0.attr("listID", Ws::Replace).is_some() {
        return false;
    }
    let Some(code) = rc.id() else { return false };
    code != "VAT" && DUTY_TAX_FEE_TYPE_CODES.contains(&code.as_str()) && !format::is_code("chargereason", &code)
}

pub struct UblReader {
    v25: bool,
}

impl UblReader {
    fn read_address(&self, a: X) -> Obj {
        let mut o = Obj::new(Kind::PostalAddress);
        let t = |el: &str| if self.v25 { join_texts(&a.bb(el)) } else { a.b(el).text() };
        o.set_opt("line1", t("StreetName"));
        o.set_opt("line2", t("AdditionalStreetName"));
        let mut line3 = String::new();
        for al in a.aa("AddressLine") {
            let line = if self.v25 { join_texts(&al.bb("Line")) } else { al.b("Line").text() };
            if let Some(l) = line {
                if !line3.is_empty() {
                    line3.push('\n');
                }
                line3.push_str(&l);
            }
        }
        o.set_opt("line3", str_opt(Some(line3)));
        o.set_opt("city", t("CityName"));
        o.set_opt("postCode", t("PostalZone"));
        o.set_opt("countrySubdivision", t("CountrySubentity"));
        let c = a.a("Country");
        if c.is_some() {
            o.set_opt("countryCode", c.b("IdentificationCode").id());
        }
        o
    }

    fn read_contact(&self, c: X) -> Obj {
        let mut o = Obj::new(Kind::Contact);
        o.set_opt("name", c.b("Name").text());
        o.set_opt("telephone", c.b("Telephone").text());
        o.set_opt("email", c.b("ElectronicMail").text());
        o
    }

    fn party_names(&self, names: &[X]) -> Vec<Option<String>> {
        names.iter().map(|pn| pn.b("Name").text()).collect()
    }

    fn vat_identifiers(&self, party: X) -> Vec<Option<String>> {
        party
            .aa("PartyTaxScheme")
            .into_iter()
            .filter(|pts| pts.a("TaxScheme").is_some() && pts.a("TaxScheme").b("ID").id().as_deref() == Some(TAX_SCHEME_VAT))
            .map(|pts| pts.b("CompanyID").id())
            .collect()
    }

    fn tax_registrations(&self, party: X) -> Vec<Obj> {
        let mut ret = Vec::new();
        for pts in party.aa("PartyTaxScheme") {
            let ts = pts.a("TaxScheme");
            if ts.is_some() && ts.b("ID").id().as_deref() != Some(TAX_SCHEME_VAT) {
                let scheme = ts.b("ID").id();
                if let Some(id) = identifier(pts.b("CompanyID"))
                    && id.has("value")
                {
                    if id.has("schemeID") || scheme.as_deref() == Some(TAX_SCHEME_LOCAL) {
                        ret.push(id);
                    } else {
                        ret.push(Obj::identifier(id.str("value").map(str::to_string), scheme));
                    }
                }
            }
        }
        ret
    }

    fn legal_entities<T>(&self, party: X, f: impl Fn(X) -> Option<T>) -> Vec<Option<T>> {
        party.aa("PartyLegalEntity").into_iter().map(f).collect()
    }

    fn read_buyer(&self, cp: X, buyer: &mut Obj) {
        let party = cp.a("Party");
        if party.is_none() {
            return;
        }
        let mut terms = Vec::new();
        set_and_add_repeated(self.legal_entities(party, |le| le.b("RegistrationName").text()), "BT-44", |v| buyer.set("name", v), &mut terms);
        set_and_add_repeated(
            self.legal_entities(party, |le| identifier(le.b("CompanyID"))),
            "BT-47",
            |v| buyer.set("legalRegistration", v),
            &mut terms,
        );
        set_and_add_repeated(self.party_names(&party.aa("PartyName")), "BT-45", |v| buyer.set("tradingName", v), &mut terms);
        for pi in party.aa("PartyIdentification") {
            add_identifier(pi.b("ID"), buyer.list_mut("identifiers"));
        }
        set_and_add_repeated(self.vat_identifiers(party), "BT-48", |v| buyer.set("vatIdentifier", v), &mut terms);
        for r in self.tax_registrations(party) {
            terms.push(Obj::term(TERM_TAX_REGISTRATION, r, None).into());
        }
        if party.b("EndpointID").is_some() {
            buyer.set_opt("electronicAddress", identifier(party.b("EndpointID")));
        }
        if party.a("PostalAddress").is_some() {
            buyer.set("postalAddress", self.read_address(party.a("PostalAddress")));
        }
        if party.a("Contact").is_some() {
            buyer.set("contact", self.read_contact(party.a("Contact")));
        }
        buyer.list_mut("additionalTerms").extend(terms);
    }

    fn read_seller(&self, sp: X, seller: &mut Obj) {
        let party = sp.a("Party");
        if party.is_none() {
            return;
        }
        let mut terms = Vec::new();
        set_and_add_repeated(self.legal_entities(party, |le| le.b("RegistrationName").text()), "BT-27", |v| seller.set("name", v), &mut terms);
        set_and_add_repeated(
            self.legal_entities(party, |le| identifier(le.b("CompanyID"))),
            "BT-30",
            |v| seller.set("legalRegistration", v),
            &mut terms,
        );
        let v25 = self.v25;
        set_and_add_repeated(
            self.legal_entities(party, |le| if v25 { join_texts(&le.bb("CompanyLegalForm")) } else { le.b("CompanyLegalForm").text() }),
            "BT-33",
            |v| seller.set("additionalLegalInfo", v),
            &mut terms,
        );
        set_and_add_repeated(self.party_names(&party.aa("PartyName")), "BT-28", |v| seller.set("tradingName", v), &mut terms);
        for pi in party.aa("PartyIdentification") {
            if !is_sepa_creditor_id(pi.b("ID")) {
                add_identifier(pi.b("ID"), seller.list_mut("identifiers"));
            }
        }
        set_and_add_repeated(self.vat_identifiers(party), "BT-31", |v| seller.set("vatIdentifier", v), &mut terms);
        let mut first = true;
        for r in self.tax_registrations(party) {
            if first {
                seller.set_opt("taxRegistration", r.str("value").map(str::to_string));
                seller.set_opt("taxRegistrationSchemeID", r.str("schemeID").map(str::to_string));
            } else {
                terms.push(Obj::term("BT-32", r, None).into());
            }
            first = false;
        }
        if party.b("EndpointID").is_some() {
            seller.set_opt("electronicAddress", identifier(party.b("EndpointID")));
        }
        if party.a("PostalAddress").is_some() {
            seller.set("postalAddress", self.read_address(party.a("PostalAddress")));
        }
        if party.a("Contact").is_some() {
            seller.set("contact", self.read_contact(party.a("Contact")));
        }
        seller.list_mut("additionalTerms").extend(terms);
    }

    fn read_payee(&self, party: X, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::Payee);
        set_and_add_repeated(self.party_names(&party.aa("PartyName")), "BT-59", |v| o.set("name", v), terms);
        let mut ids = Vec::new();
        for pi in party.aa("PartyIdentification") {
            if !is_sepa_creditor_id(pi.b("ID")) {
                add_identifier(pi.b("ID"), &mut ids);
            }
        }
        set_and_add_repeated(ids.into_iter().map(Some), "BT-60", |v| o.set("identifier", v), terms);
        set_and_add_repeated(
            self.legal_entities(party, |le| identifier(le.b("CompanyID"))),
            "BT-61",
            |v| o.set("legalRegistration", v),
            terms,
        );
        o
    }

    fn read_tax_rep(&self, party: X, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::SellerTaxRepresentative);
        set_and_add_repeated(self.party_names(&party.aa("PartyName")), "BT-62", |v| o.set("name", v), terms);
        set_and_add_repeated(self.vat_identifiers(party), "BT-63", |v| o.set("vatIdentifier", v), terms);
        for r in self.tax_registrations(party) {
            terms.push(Obj::term(TERM_TAX_REGISTRATION, r, None).into());
        }
        if party.a("PostalAddress").is_some() {
            o.set("postalAddress", self.read_address(party.a("PostalAddress")));
        }
        o
    }

    fn read_delivery(&self, d: X, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::DeliveryInformation);
        if d.a("DeliveryParty").is_some() {
            set_and_add_repeated(
                self.party_names(&d.a("DeliveryParty").aa("PartyName")),
                "BT-70",
                |v| o.set("partyName", v),
                terms,
            );
        }
        let loc = d.a("DeliveryLocation");
        if loc.is_some() {
            if loc.b("ID").is_some() {
                o.set_opt("locationIdentifier", identifier(loc.b("ID")));
            }
            if loc.a("Address").is_some() {
                o.set("postalAddress", self.read_address(loc.a("Address")));
            }
        }
        o.set_opt("actualDeliveryDate", d.b("ActualDeliveryDate").date());
        o
    }

    fn read_header_delivery(&self, ds: &[X], model: &mut Obj) {
        for d in ds {
            let mut terms = Vec::new();
            let di = self.read_delivery(*d, &mut terms);
            model.list_mut("additionalTerms").extend(terms);
            if !di.delivery_is_empty() {
                if !model.has("deliveryInformation") {
                    model.set("deliveryInformation", di);
                } else {
                    let t = model.list_mut("additionalTerms");
                    add_if_present("BT-70", di.str("partyName").map(str::to_string), t);
                    add_if_present("BT-71", di.obj("locationIdentifier").cloned(), t);
                    add_if_present("BT-72", di.date("actualDeliveryDate").copied(), t);
                    add_if_present("BG-15", di.obj("postalAddress").cloned(), t);
                }
            }
        }
    }

    fn sepa_creditor_ids(&self, supplier: X, payee: X) -> Vec<Option<String>> {
        let mut ret = Vec::new();
        if payee.is_some() {
            for pi in payee.aa("PartyIdentification") {
                if is_sepa_creditor_id(pi.b("ID")) {
                    ret.push(pi.b("ID").id());
                }
            }
        }
        if supplier.is_some() && supplier.a("Party").is_some() {
            for pi in supplier.a("Party").aa("PartyIdentification") {
                if is_sepa_creditor_id(pi.b("ID")) {
                    ret.push(pi.b("ID").id());
                }
            }
        }
        ret
    }

    fn read_payment_instructions(&self, pms: &[X], supplier: X, payee: X, model: &mut Obj) {
        let creditor_ids = self.sepa_creditor_ids(supplier, payee);
        if pms.is_empty() && creditor_ids.is_empty() {
            return;
        }
        let mut out = Obj::new(Kind::PaymentInstructions);
        let mut terms: Vec<Value> = Vec::new();
        let mut dd_means = false;
        let mut first = true;
        for pm in pms {
            let code = pm.b("PaymentMeansCode").id();
            let text = if pm.b("PaymentMeansCode").is_some() { pm.b("PaymentMeansCode").0.attr("name", Ws::Keep).and_then(|s| str_opt(Some(s))) } else { None };
            let remittance: Vec<Option<String>> = pm.bb("PaymentID").iter().map(|i| i.id()).collect();
            if first {
                out.set_opt("paymentMeansCode", code.clone());
                out.set_opt("paymentMeansText", text);
                set_and_add_repeated(remittance, "BT-83", |v| out.set("remittanceInformation", v), &mut terms);
            } else {
                if let Some(c) = &code {
                    terms.push(Obj::term("BT-81", c.clone(), Some("paymentmeans")).into());
                }
                add_if_present("BT-82", text, &mut terms);
                for r in remittance {
                    add_if_present("BT-83", r, &mut terms);
                }
            }
            first = false;
            if format::is_direct_debit(code.as_deref()) {
                dd_means = true;
            }
            for n in pm.bb("InstructionNote") {
                if let Some(s) = n.text() {
                    terms.push(Obj::term(TERM_PAYMENT_INSTRUCTION_NOTE, s, None).into());
                }
            }
            let acc = pm.a("PayeeFinancialAccount");
            if acc.is_some() {
                let mut ct = Obj::new(Kind::CreditTransfer);
                ct.set_opt("accountIdentifier", acc.b("ID").id());
                ct.set_opt("accountName", acc.b("Name").text());
                if acc.a("FinancialInstitutionBranch").is_some() {
                    ct.set_opt("serviceProviderID", acc.a("FinancialInstitutionBranch").b("ID").id());
                }
                if !ct.credit_transfer_is_empty() {
                    ct.set_opt("paymentMeansCode", code.clone());
                    out.push("creditTransfers", ct);
                }
            }
            let cards = if self.v25 { pm.aa("CardAccount") } else { vec![pm.a("CardAccount")] };
            for ca in cards {
                if ca.is_none() {
                    continue;
                }
                let mut card = Obj::new(Kind::PaymentCard);
                card.set_opt("pan", ca.b("PrimaryAccountNumberID").id());
                card.set_opt("holderName", ca.b("HolderName").text());
                if !out.has("paymentCard") {
                    out.set("paymentCard", card);
                } else {
                    add_if_present("BT-87", card.str("pan").map(str::to_string), &mut terms);
                    add_if_present("BT-88", card.str("holderName").map(str::to_string), &mut terms);
                }
                if let Some(n) = ca.b("NetworkID").id() {
                    terms.push(Obj::term(TERM_CARD_NETWORK, n, None).into());
                }
            }
            let mandate = pm.a("PaymentMandate");
            if mandate.is_some() {
                let mut dd = Obj::new(Kind::DirectDebit);
                dd.set_opt("mandateReferenceID", mandate.b("ID").id());
                let pfa = mandate.a("PayerFinancialAccount");
                if pfa.is_some() {
                    dd.set_opt("debitedAccountID", pfa.b("ID").id());
                    dd.set_opt("debitedAccountName", pfa.b("Name").text());
                    if pfa.a("FinancialInstitutionBranch").is_some() {
                        dd.set_opt("debitedAccountProviderID", pfa.a("FinancialInstitutionBranch").b("ID").id());
                    }
                }
                if !out.has("directDebit") {
                    out.set("directDebit", dd);
                } else {
                    add_if_present("BT-89", dd.str("mandateReferenceID").map(str::to_string), &mut terms);
                    add_if_present("BT-91", dd.str("debitedAccountID").map(str::to_string), &mut terms);
                    add_if_present("BT-215", dd.str("debitedAccountProviderID").map(str::to_string), &mut terms);
                    add_if_present("BT-216", dd.str("debitedAccountName").map(str::to_string), &mut terms);
                }
            }
        }
        out.list_mut("additionalTerms").extend(terms);
        add_creditor_ids(creditor_ids, dd_means, &mut out);
        model.set("paymentInstructions", out);
    }

    fn read_payment_due_dates(&self, pms: &[X], model: &mut Obj) {
        for pm in pms {
            if let Some(d) = pm.b("PaymentDueDate").date() {
                match model.date("paymentDueDate").copied() {
                    None => model.set("paymentDueDate", d),
                    Some(e) if e != d => model.add_term("BT-9", d),
                    _ => {}
                }
            }
        }
    }

    fn further_tax_categories(&self, tcs: &[X], cat: &str, rate: &str, terms: &mut Vec<Value>) {
        for tc in tcs.iter().skip(1) {
            add_if_present(cat, tc.b("ID").id(), terms);
            if let Some(p) = tc.b("Percent").dec() {
                terms.push(Obj::term(rate, p.to_plain_string(), None).into());
            }
        }
    }

    fn is_non_vat_tax_code(&self, ac: X) -> bool {
        let rc = ac.b("AllowanceChargeReasonCode");
        rc.is_some() && rc.0.attr("listID", Ws::Replace).as_deref() == Some("5153")
    }

    fn read_doc_ac(&self, ac: X, charge: bool, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(if charge { Kind::DocumentCharge } else { Kind::DocumentAllowance });
        if ac.b("Amount").is_some() {
            o.set_opt("amount", ac.b("Amount").dec());
        }
        if ac.b("BaseAmount").is_some() {
            o.set_opt("baseAmount", ac.b("BaseAmount").dec());
        }
        if ac.b("MultiplierFactorNumeric").is_some() {
            o.set_opt("percentage", ac.b("MultiplierFactorNumeric").dec());
        }
        o.set_opt("reason", join_texts(&ac.bb("AllowanceChargeReason")));
        if charge && self.v25 && self.is_non_vat_tax_code(ac) {
            o.set_opt("nonVatTaxCode", ac.b("AllowanceChargeReasonCode").id());
            o.set_opt("nonVatTaxCodeListID", ac.b("AllowanceChargeReasonCode").attr("listID"));
        } else {
            o.set_opt("reasonCode", ac.b("AllowanceChargeReasonCode").id());
        }
        let tcs = ac.aa("TaxCategory");
        if let Some(tc) = tcs.first() {
            o.set_opt("vatCategoryCode", tc.b("ID").id());
            if tc.b("Percent").is_some() {
                o.set_opt("vatRate", tc.b("Percent").dec());
            }
            o.set_opt("exemptionReasonText", join_texts(&tc.bb("TaxExemptionReason")));
            o.set_opt("exemptionReasonCode", tc.b("TaxExemptionReasonCode").id());
            if self.v25 {
                o.set_opt("goodsServicesCode", tc.b("SupplyTypeCode").id());
            }
        }
        if charge {
            self.further_tax_categories(&tcs, "BT-102", "BT-103", terms);
        } else {
            self.further_tax_categories(&tcs, "BT-95", "BT-96", terms);
        }
        o
    }

    fn read_totals(&self, lmt: X, model: &mut Obj) {
        let totals = model.obj_mut("documentTotals");
        for (el, field) in [
            ("LineExtensionAmount", "lineNetTotal"),
            ("AllowanceTotalAmount", "allowanceTotal"),
            ("ChargeTotalAmount", "chargeTotal"),
            ("TaxExclusiveAmount", "taxExclusiveTotal"),
            ("TaxInclusiveAmount", "taxInclusiveTotal"),
            ("PrepaidAmount", "prepaidAmount"),
            ("PayableRoundingAmount", "roundingAmount"),
            ("PayableAmount", "payableAmount"),
        ] {
            if lmt.b(el).is_some() {
                totals.set_opt(field, lmt.b(el).dec());
            }
        }
    }

    fn read_vat_breakdown(&self, sub: X, currency: Option<&str>) -> Obj {
        let mut o = Obj::new(Kind::VatBreakdown);
        if sub.b("TaxableAmount").is_some() {
            o.set_opt("taxableAmount", sub.b("TaxableAmount").dec());
        }
        if sub.b("TaxAmount").is_some() {
            o.set_opt("taxAmount", sub.b("TaxAmount").dec());
            if let Some(c) = sub.b("TaxAmount").attr("currencyID")
                && Some(c.as_str()) != currency
            {
                o.set("currency", c);
            }
        }
        if sub.b("TaxableAmount").is_some() {
            let c = sub.b("TaxableAmount").attr("currencyID");
            let breakdown = o.str("currency").map(str::to_string).or(currency.map(str::to_string));
            if let Some(c) = c
                && Some(&c) != breakdown.as_ref()
            {
                o.set("taxableAmountCurrency", c);
            }
        }
        let tc = sub.a("TaxCategory");
        if tc.is_some() {
            o.set_opt("categoryCode", tc.b("ID").id());
            if tc.b("Percent").is_some() {
                o.set_opt("rate", tc.b("Percent").dec());
            }
            o.set_opt("exemptionReason", join_texts(&tc.bb("TaxExemptionReason")));
            o.set_opt("exemptionReasonCode", tc.b("TaxExemptionReasonCode").id());
            if self.v25 {
                o.set_opt("goodsServicesCode", tc.b("SupplyTypeCode").id());
            }
        }
        o
    }

    fn read_tax_totals(&self, tts: &[X], model: &mut Obj) -> R<()> {
        let currency = model.str("currency").map(str::to_string);
        let acct = model.str("vatAccountingCurrency").map(str::to_string);
        for tt in tts {
            let ta = tt.b("TaxAmount");
            if ta.is_some() {
                let amount = ta.dec();
                let cid = ta.0.attr("currencyID", Ws::Replace);
                let accounting = is_vat_accounting_amount(currency.as_deref(), acct.as_deref(), cid.as_deref());
                let totals = model.obj_mut("documentTotals");
                if accounting && !totals.has("taxTotalAccountingCurrency") {
                    totals.set_opt("taxTotalAccountingCurrency", amount);
                } else if !accounting && !totals.has("taxTotal") {
                    totals.set_opt("taxTotal", amount);
                } else {
                    let a = amount.ok_or(ReadError::npe())?;
                    model.add_term(
                        if accounting { "BT-111" } else { "BT-110" },
                        format!("{} {}", a.to_plain_string(), cid.unwrap_or_else(|| "null".to_string())),
                    );
                }
            }
            for sub in tt.aa("TaxSubtotal") {
                let bd = self.read_vat_breakdown(sub, currency.as_deref());
                model.push("vatBreakdowns", bd);
            }
        }
        Ok(())
    }

    fn document_type(&self, r: X) -> Option<String> {
        let code = r.b("DocumentTypeCode").id();
        let text = if self.v25 { join_texts(&r.bb("DocumentType")) } else { r.b("DocumentType").text() };
        if code.as_deref() == Some("916") {
            return text;
        }
        match (code, text) {
            (None, t) => t,
            (Some(c), None) => Some(c),
            (Some(c), Some(t)) => Some(format!("{c}, {t}")),
        }
    }

    fn read_supporting_document(&self, r: X) -> Obj {
        let mut o = Obj::new(Kind::SupportingDocument);
        o.set_opt("reference", r.b("ID").id());
        o.set_opt("documentTypeCode", self.document_type(r));
        o.set_opt("description", join_texts(&r.bb("DocumentDescription")));
        let att = r.a("Attachment");
        if att.is_some() {
            if att.a("ExternalReference").is_some() {
                o.set_opt("externalLocation", att.a("ExternalReference").b("URI").id());
            }
            let bin = att.b("EmbeddedDocumentBinaryObject");
            if bin.is_some() {
                let mut a = Obj::new(Kind::Attachment);
                if let Some(bytes) = bin.0.base64() {
                    a.set("binary", Value::Bytes(bytes));
                }
                a.set_opt("mimeCode", bin.attr("mimeCode"));
                a.set_opt("filename", str_opt(bin.0.attr("filename", Ws::Keep)));
                o.set("attachment", a);
            }
        }
        o
    }

    fn is_only_an_id(&self, r: X) -> bool {
        r.b("ID").id().is_some()
            && r.b("DocumentType").is_none()
            && r.b("DocumentTypeCode").is_none()
            && r.bb("DocumentDescription").is_empty()
            && r.a("Attachment").is_none()
    }

    fn read_line_ac(&self, ac: X, charge: bool) -> Obj {
        let mut o = Obj::new(if charge { Kind::LineCharge } else { Kind::LineAllowance });
        if ac.b("Amount").is_some() {
            o.set_opt("amount", ac.b("Amount").dec());
        }
        if ac.b("BaseAmount").is_some() {
            o.set_opt("baseAmount", ac.b("BaseAmount").dec());
        }
        if ac.b("MultiplierFactorNumeric").is_some() {
            o.set_opt("percentage", ac.b("MultiplierFactorNumeric").dec());
        }
        o.set_opt("reason", join_texts(&ac.bb("AllowanceChargeReason")));
        if charge && self.v25 && (self.is_non_vat_tax_code(ac) || is_line_non_vat_tax_code_without_list_id(ac)) {
            o.set_opt("nonVatTaxTypeCode", ac.b("AllowanceChargeReasonCode").id());
            o.set("nonVatTaxTypeCodeListID", "5153");
        } else {
            o.set_opt("reasonCode", ac.b("AllowanceChargeReasonCode").id());
        }
        o
    }

    fn read_price(&self, p: X, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::PriceDetails);
        if p.b("PriceAmount").is_some() {
            o.set_opt("netPrice", p.b("PriceAmount").dec());
        }
        let bq = p.b("BaseQuantity");
        if bq.is_some() {
            o.set_opt("baseQuantity", bq.dec());
            o.set_opt("baseQuantityUnit", bq.attr("unitCode"));
        }
        let mut first_discount = true;
        for ac in p.aa("AllowanceCharge") {
            let amount = if ac.b("Amount").is_some() { ac.b("Amount").dec() } else { None };
            let base = if ac.b("BaseAmount").is_some() { ac.b("BaseAmount").dec() } else { None };
            if ac.b("ChargeIndicator").is_some() && ac.b("ChargeIndicator").is_true() {
                add_if_present(TERM_PRICE_CHARGE, amount, terms);
                add_if_present("BT-148", base, terms);
            } else if first_discount {
                o.set_opt("discount", amount);
                o.set_opt("grossPrice", base);
                first_discount = false;
            } else {
                add_if_present("BT-147", amount, terms);
                add_if_present("BT-148", base, terms);
            }
        }
        o
    }

    fn read_item(&self, item: X) -> Obj {
        let mut o = Obj::new(Kind::Item);
        if self.v25 {
            o.set_opt("name", join_texts(&item.bb("Name")));
        } else {
            o.set_opt("name", item.b("Name").text());
        }
        o.set_opt("description", join_texts(&item.bb("Description")));
        if item.a("SellersItemIdentification").is_some() {
            o.set_opt("sellerItemID", item.a("SellersItemIdentification").b("ID").id());
        }
        if item.a("BuyersItemIdentification").is_some() {
            o.set_opt("buyerItemID", item.a("BuyersItemIdentification").b("ID").id());
        }
        let sii = item.a("StandardItemIdentification");
        if sii.is_some() && sii.b("ID").is_some() {
            o.set_opt("standardItemID", identifier(sii.b("ID")));
        }
        if item.a("OriginCountry").is_some() {
            o.set_opt("countryOfOrigin", item.a("OriginCountry").b("IdentificationCode").id());
        }
        for cc in item.aa("CommodityClassification") {
            let icc = cc.b("ItemClassificationCode");
            if icc.is_some() && icc.id().is_some() {
                let mut ic = Obj::new(Kind::ItemClassification);
                ic.set_opt("code", icc.id());
                ic.set_opt("listID", icc.attr("listID"));
                ic.set_opt("listVersionID", icc.attr("listVersionID"));
                o.push("classifications", ic);
            }
        }
        for ip in item.aa("AdditionalItemProperty") {
            let mut a = Obj::new(Kind::ItemAttribute);
            a.set_opt("name", ip.b("Name").text());
            a.set_opt("code", ip.b("NameCode").id());
            let text = ip.b("Value").text();
            let vq = ip.b("ValueQuantity");
            let number = if vq.is_some() { vq.dec() } else { None };
            if let Some(n) = number {
                let num = n.to_plain_string();
                a.set("value", match text {
                    None => num,
                    Some(t) => format!("{t} / {num}"),
                });
                a.set_opt("valueUnit", vq.attr("unitCode"));
            } else {
                a.set_opt("value", text);
            }
            if a.has("name") || a.has("code") || a.has("value") {
                o.push("attributes", a);
            }
        }
        o
    }

    fn read_line_delivery(&self, d: X, terms: &mut Vec<Value>) -> Option<Obj> {
        let mut o = Obj::new(Kind::LineDelivery);
        let mut any = false;
        if d.a("DeliveryParty").is_some() {
            set_and_add_repeated(
                self.party_names(&d.a("DeliveryParty").aa("PartyName")),
                "BT-185",
                |v| o.set("partyName", v),
                terms,
            );
        }
        any |= o.has("partyName");
        let loc = d.a("DeliveryLocation");
        if loc.is_some() {
            if loc.b("ID").is_some() {
                o.set_opt("locationIdentifier", identifier(loc.b("ID")));
                any = true;
            }
            if loc.a("Address").is_some() {
                let a = self.read_address(loc.a("Address"));
                if !a.address_is_empty() {
                    o.set("postalAddress", a);
                    any = true;
                }
            }
        }
        o.set_opt("actualDeliveryDate", d.b("ActualDeliveryDate").date());
        any |= o.has("actualDeliveryDate");
        any.then_some(o)
    }

    fn read_line_references(&self, line: X, out: &mut Obj) {
        let mut terms = Vec::new();
        let olrs = line.aa("OrderLineReference");
        let dlrs = line.aa("DespatchLineReference");
        let rlrs = line.aa("ReceiptLineReference");
        set_and_add_repeated(olrs.iter().map(|r| str_without_filler(r.b("LineID").id())), "BT-132", |v| out.set("purchaseOrderLineRef", v), &mut terms);
        set_and_add_repeated(
            olrs.iter().map(|r| str_without_filler(r.b("SalesOrderLineID").id())),
            "BT-201",
            |v| out.set("salesOrderLineReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            olrs.iter().map(|r| if r.a("OrderReference").is_none() { None } else { r.a("OrderReference").b("ID").id() }),
            "BT-188",
            |v| out.set("purchaseOrderReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            olrs.iter().map(|r| if r.a("OrderReference").is_none() { None } else { r.a("OrderReference").b("SalesOrderID").id() }),
            "BT-200",
            |v| out.set("salesOrderReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            dlrs.iter().map(|r| str_without_filler(r.b("LineID").id())),
            "BT-190",
            |v| out.set("despatchAdviceLineReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            dlrs.iter().map(|r| if r.a("DocumentReference").is_none() { None } else { r.a("DocumentReference").b("ID").id() }),
            "BT-189",
            |v| out.set("despatchAdviceReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            rlrs.iter().map(|r| str_without_filler(r.b("LineID").id())),
            "BT-192",
            |v| out.set("receivingAdviceLineReference", v),
            &mut terms,
        );
        set_and_add_repeated(
            rlrs.iter().map(|r| if r.a("DocumentReference").is_none() { None } else { r.a("DocumentReference").b("ID").id() }),
            "BT-191",
            |v| out.set("receivingAdviceReference", v),
            &mut terms,
        );
        let mut notes = Vec::new();
        let mut note_lines = Vec::new();
        for d in line.aa("Delivery") {
            if self.v25 {
                notes.extend(d.aa("DeliveryNoteDocumentReference").iter().map(|r| r.b("ID").id()));
                note_lines.extend(d.aa("DeliveryNoteLineReference").iter().map(|r| str_without_filler(r.b("LineID").id())));
            }
            if let Some(ld) = self.read_line_delivery(d, &mut terms) {
                if !out.has("delivery") {
                    out.set("delivery", ld);
                } else {
                    add_if_present("BT-185", ld.str("partyName").map(str::to_string), &mut terms);
                    add_if_present("BT-186", ld.obj("locationIdentifier").cloned(), &mut terms);
                    add_if_present("BT-187", ld.date("actualDeliveryDate").copied(), &mut terms);
                    add_if_present("BG-38", ld.obj("postalAddress").cloned(), &mut terms);
                }
            }
        }
        set_and_add_repeated(notes, "BT-198", |v| out.set("deliveryNoteReference", v), &mut terms);
        set_and_add_repeated(note_lines, "BT-199", |v| out.set("deliveryNoteLineReference", v), &mut terms);
        out.list_mut("additionalTerms").extend(terms);
    }

    fn read_line_preceding_refs(&self, line: X, out: &mut Obj) {
        for br in line.aa("BillingReference") {
            let dr = br.a("InvoiceDocumentReference");
            if dr.is_some() {
                let mut r = Obj::new(Kind::LinePrecedingInvoiceRef);
                r.set_opt("number", dr.b("ID").id());
                r.set_opt("issueDate", dr.b("IssueDate").date());
                r.set_opt("typeCode", dr.b("DocumentTypeCode").id());
                let mut terms = Vec::new();
                set_and_add_repeated(
                    br.aa("BillingReferenceLine").iter().map(|l| l.b("ID").id()),
                    "BT-220",
                    |v| r.set("lineReference", v),
                    &mut terms,
                );
                out.list_mut("additionalTerms").extend(terms);
                if r.has("number") || r.has("issueDate") || r.has("typeCode") {
                    out.push("precedingInvoiceRefs", r);
                }
            }
        }
    }

    fn read_line_common(&self, line: X, out: &mut Obj) {
        let mut object_ids = Vec::new();
        let mut terms = Vec::new();
        for dr in line.aa("DocumentReference") {
            let id = dr.b("ID");
            if id.is_some() {
                let tc = dr.b("DocumentTypeCode").id();
                if tc.as_deref() == Some("130") {
                    object_ids.push(identifier(id));
                } else {
                    let s = id.attr("schemeID");
                    let text = format!(
                        "{}{}{}",
                        s.map(|s| format!("{s}:")).unwrap_or_default(),
                        id.id().unwrap_or_default(),
                        tc.map(|t| format!(" ({t})")).unwrap_or_default()
                    );
                    terms.push(Obj::term(TERM_LINE_DOCUMENT, text, None).into());
                }
            }
        }
        set_and_add_repeated(object_ids, "BT-128", |v| out.set("objectIdentifier", v), &mut terms);
        for p in line.aa("InvoicePeriod") {
            let mut ip = Obj::new(Kind::InvoicingPeriod);
            ip.set_opt("startDate", p.b("StartDate").date());
            ip.set_opt("endDate", p.b("EndDate").date());
            if !ip.period_is_empty() {
                if !out.has("period") {
                    out.set("period", ip);
                } else {
                    add_if_present("BT-134", ip.date("startDate").copied(), &mut terms);
                    add_if_present("BT-135", ip.date("endDate").copied(), &mut terms);
                }
            }
        }
        for ac in line.aa("AllowanceCharge") {
            let charge = ac.b("ChargeIndicator").is_some() && ac.b("ChargeIndicator").is_true();
            let o = self.read_line_ac(ac, charge);
            out.push(if charge { "charges" } else { "allowances" }, o);
        }
        if line.a("Price").is_some() {
            let price = self.read_price(line.a("Price"), &mut terms);
            out.set("price", price);
        }
        let item = line.a("Item");
        if item.is_some() {
            out.set("item", self.read_item(item));
            for tc in item.aa("ClassifiedTaxCategory") {
                let mut v = Obj::new(Kind::LineVat);
                v.set_opt("categoryCode", tc.b("ID").id());
                if tc.b("Percent").is_some() {
                    v.set_opt("rate", tc.b("Percent").dec());
                }
                v.set_opt("exemptionReasonText", join_texts(&tc.bb("TaxExemptionReason")));
                v.set_opt("exemptionReasonCode", tc.b("TaxExemptionReasonCode").id());
                if !out.has("lineVat") {
                    out.set("lineVat", v);
                    if self.v25 {
                        out.obj_mut("item").set_opt("goodsServicesCode", tc.b("SupplyTypeCode").id());
                    }
                } else {
                    add_if_present("BT-151", v.str("categoryCode").map(str::to_string), &mut terms);
                    add_if_present("BT-152", v.dec("rate").map(|r| r.to_plain_string()), &mut terms);
                    add_if_present("BT-194", v.str("exemptionReasonText").map(str::to_string), &mut terms);
                    add_if_present("BT-195", v.str("exemptionReasonCode").map(str::to_string), &mut terms);
                }
            }
        }
        out.list_mut("additionalTerms").extend(terms);
    }

    fn read_line(&self, line: X, credit_note: bool) -> Obj {
        let mut o = Obj::new(Kind::InvoiceLine);
        o.set_opt("id", line.b("ID").id());
        o.set_opt("note", join_texts(&line.bb("Note")));
        let q = line.b(if credit_note { "CreditedQuantity" } else { "InvoicedQuantity" });
        if q.is_some() {
            o.set_opt("quantity", q.dec());
            o.set_opt("quantityUnit", q.attr("unitCode"));
        }
        if line.b("LineExtensionAmount").is_some() {
            o.set_opt("netAmount", line.b("LineExtensionAmount").dec());
        }
        o.set_opt("accountingCost", line.b("AccountingCost").text());
        self.read_line_references(line, &mut o);
        self.read_line_preceding_refs(line, &mut o);
        self.read_line_common(line, &mut o);
        o
    }

    fn read_payment_terms(&self, pts: &[X], model: &mut Obj) {
        for pt in pts {
            let mut o = Obj::new(Kind::PaymentTerms);
            if !self.v25 {
                o.set_opt("text", join_texts(&pt.bb("Note")));
            } else if !pt.bb("Note").is_empty() {
                o.set("text", join_notes(&pt.bb("Note")));
            }
            let mut d = Obj::new(Kind::EarlyPaymentDiscount);
            if pt.a("SettlementPeriod").is_some() {
                d.set_opt("endDate", pt.a("SettlementPeriod").b("EndDate").date());
            }
            d.set_opt("percentage", pt.b("SettlementDiscountPercent").dec());
            if pt.b("SettlementDiscountAmount").is_some() {
                d.set_opt("amount", pt.b("SettlementDiscountAmount").dec());
            }
            if d.has("endDate") || d.has("percentage") || d.has("amount") {
                o.push("earlyDiscounts", d);
            }
            let mut p = Obj::new(Kind::LatePaymentPenalty);
            if pt.a("PenaltyPeriod").is_some() {
                p.set_opt("startDate", pt.a("PenaltyPeriod").b("StartDate").date());
            }
            if !self.v25 {
                p.set_opt("yearlyInterestPercentage", pt.b("PenaltySurchargePercent").dec());
            } else if pt.a("PenaltyInterestRate").is_some() {
                p.set_opt("yearlyInterestPercentage", pt.a("PenaltyInterestRate").b("InterestRatePercent").dec());
            }
            if pt.b("PenaltyAmount").is_some() {
                p.set_opt("amount", pt.b("PenaltyAmount").dec());
            }
            if p.has("startDate") || p.has("yearlyInterestPercentage") || p.has("amount") {
                o.push("latePenalties", p);
            }
            if o.has("text") || !o.list("earlyDiscounts").is_empty() || !o.list("latePenalties").is_empty() {
                model.push("paymentTerms", o);
            }
        }
    }

    fn read_document_references(&self, refs: &[X], term: &str, field: &'static str, model: &mut Obj) {
        let mut terms = Vec::new();
        set_and_add_repeated(refs.iter().map(|r| r.b("ID").id()), term, |v| model.set(field, v), &mut terms);
        model.list_mut("additionalTerms").extend(terms);
    }

    /// `readInvoice` / `readCreditNote` of UBL 2.1.
    pub fn read(&self, root: Node, credit_note: bool, w: &mut Warnings) -> R<Obj> {
        let doc = X(J::of(root));
        let mut model = Obj::new_invoice();
        model.set("edition", if self.v25 { "EN2026" } else { "EN2017" });
        model.set_opt("number", doc.b("ID").id());
        model.set_opt("issueDate", doc.b("IssueDate").date());
        let it = doc.b("IssueTime");
        if let Some((t, has_offset)) = it.0.raw().and_then(|s| parse_time(&s)) {
            if has_offset {
                model.set("issueTime", Value::Time(t));
            } else {
                model.add_term("BT-166", t);
            }
        }
        let type_code = doc.b(if credit_note { "CreditNoteTypeCode" } else { "InvoiceTypeCode" }).id();
        model.set_opt("typeCode", type_code.clone());
        model.set("kind", document_kind(type_code.as_deref(), credit_note, w));
        if self.v25 {
            for a in doc.aa("Annotation") {
                let subject = a.b("SubjectCode").id();
                let content = join_texts(&a.bb("AnnotationContent"));
                if subject.is_some() || content.is_some() {
                    let mut n = Obj::new(Kind::InvoiceNote);
                    n.set_opt("subjectCode", subject);
                    n.set_opt("content", content);
                    model.push("invoiceNotes", n);
                }
            }
        }
        for n in doc.bb("Note") {
            if let Some(note) = parse_invoice_note(n.raw_text()) {
                model.push("invoiceNotes", note);
            }
        }
        model.set_opt("currency", doc.b("DocumentCurrencyCode").id());
        model.set_opt("vatAccountingCurrency", doc.b("TaxCurrencyCode").id());
        let er = doc.a("TaxExchangeRate");
        if er.is_some() {
            model.set_opt("vatExchangeRate", er.b("CalculationRate").dec());
            model.set_opt("vatExchangeRateTargetCurrency", er.b("TargetCurrencyCode").id());
            model.set_opt("vatExchangeRateSourceCurrency", er.b("SourceCurrencyCode").id());
        }
        model.set_opt("vatPointDate", doc.b("TaxPointDate").date());
        if !credit_note || self.v25 {
            model.set_opt("paymentDueDate", doc.b("DueDate").date());
        }
        if self.v25 {
            for r in doc.aa("BuyerAssignedReference") {
                let scheme = r.b("BuyerReferenceCode").id();
                for b in r.bb("BuyerReference") {
                    if let Some(v) = b.text() {
                        model.push("buyerReferences", Obj::identifier(Some(v), scheme.clone()));
                    }
                }
            }
            if let Some(legacy) = doc.b("BuyerReference").text()
                && !model.list("buyerReferences").iter().any(|i| i.as_obj().and_then(|o| o.str("value")) == Some(&legacy))
            {
                model.push("buyerReferences", Obj::identifier(Some(legacy), None));
            }
        } else if let Some(br) = doc.b("BuyerReference").text() {
            model.push("buyerReferences", Obj::identifier(Some(br), None));
        }
        model.set_opt("buyerAccountingReference", doc.b("AccountingCost").text());
        {
            let pc = model.obj_mut("processControl");
            pc.set_opt("businessProcessType", doc.b("ProfileID").id());
            pc.set_opt("specificationIdentifier", doc.b("CustomizationID").id());
        }
        let order = doc.a("OrderReference");
        if order.is_some() {
            model.set_opt("purchaseOrderReference", str_without_filler(order.b("ID").id()));
            model.set_opt("salesOrderReference", order.b("SalesOrderID").id());
        }
        self.read_document_references(&doc.aa("ContractDocumentReference"), "BT-12", "contractReference", &mut model);
        self.read_document_references(&doc.aa("ReceiptDocumentReference"), "BT-15", "receivingAdviceReference", &mut model);
        self.read_document_references(&doc.aa("DespatchDocumentReference"), "BT-16", "despatchAdviceReference", &mut model);
        if self.v25 {
            self.read_document_references(&doc.aa("DeliveryNoteDocumentReference"), "BT-197", "deliveryNoteReference", &mut model);
        }
        self.read_document_references(&doc.aa("OriginatorDocumentReference"), "BT-17", "tenderOrLotReference", &mut model);
        let projects = if credit_note && !self.v25 { Vec::new() } else { doc.aa("ProjectReference") };
        self.read_document_references(&projects, "BT-11", "projectReference", &mut model);
        let mut object_ids = Vec::new();
        for r in doc.aa("AdditionalDocumentReference") {
            let tc = r.b("DocumentTypeCode").id();
            let is_object = if self.v25 {
                tc.as_deref() == Some("130")
                    || (credit_note && join_texts(&r.bb("DocumentType")).as_deref() == Some(CREDIT_NOTE_OBJECT_DOCUMENT_TYPE))
            } else if credit_note {
                r.b("DocumentType").text().as_deref() == Some(CREDIT_NOTE_OBJECT_DOCUMENT_TYPE) || tc.as_deref() == Some("130")
            } else {
                tc.as_deref() == Some("130")
            };
            if is_object {
                if r.b("ID").is_some() {
                    object_ids.push(identifier(r.b("ID")));
                }
            } else if credit_note && !self.v25 && !model.has("projectReference") && self.is_only_an_id(r) {
                model.set_opt("projectReference", r.b("ID").id());
            } else {
                let d = self.read_supporting_document(r);
                if !d.supporting_document_is_empty() {
                    model.push("supportingDocuments", d);
                }
            }
        }
        let mut terms = Vec::new();
        set_and_add_repeated(object_ids, "BT-18", |v| model.set("invoicedObjectIdentifier", v), &mut terms);
        model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        for br in doc.aa("BillingReference") {
            let dr = br.a("InvoiceDocumentReference");
            if dr.is_some() {
                let mut r = Obj::new(Kind::PrecedingInvoiceRef);
                r.set_opt("number", dr.b("ID").id());
                r.set_opt("issueDate", dr.b("IssueDate").date());
                r.set_opt("typeCode", dr.b("DocumentTypeCode").id());
                if r.has("number") || r.has("issueDate") || r.has("typeCode") {
                    model.push("precedingInvoiceRefs", r);
                }
            }
        }
        let supplier = doc.a("AccountingSupplierParty");
        if supplier.is_some() {
            self.read_seller(supplier, model.obj_mut("seller"));
        }
        if doc.a("AccountingCustomerParty").is_some() {
            self.read_buyer(doc.a("AccountingCustomerParty"), model.obj_mut("buyer"));
        }
        let payee = doc.a("PayeeParty");
        if payee.is_some() {
            let p = self.read_payee(payee, &mut terms);
            model.set("payee", p);
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        }
        if doc.a("TaxRepresentativeParty").is_some() {
            let r = self.read_tax_rep(doc.a("TaxRepresentativeParty"), &mut terms);
            model.set("sellerTaxRepresentative", r);
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        }
        self.read_header_delivery(&doc.aa("Delivery"), &mut model);
        let mut codes = Vec::new();
        for p in doc.aa("InvoicePeriod") {
            let mut ip = Obj::new(Kind::InvoicingPeriod);
            ip.set_opt("startDate", p.b("StartDate").date());
            ip.set_opt("endDate", p.b("EndDate").date());
            for c in p.bb("DescriptionCode") {
                codes.push(c.id());
            }
            if !ip.period_is_empty() {
                if !model.has("invoicingPeriod") {
                    model.set("invoicingPeriod", ip);
                } else {
                    let t = model.list_mut("additionalTerms");
                    add_if_present("BT-73", ip.date("startDate").copied(), t);
                    add_if_present("BT-74", ip.date("endDate").copied(), t);
                }
            }
        }
        set_and_add_repeated(codes, "BT-8", |v| model.set("vatPointDateCode", v), &mut terms);
        model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        let pms = doc.aa("PaymentMeans");
        self.read_payment_instructions(&pms, supplier, payee, &mut model);
        self.read_payment_due_dates(&pms, &mut model);
        self.read_payment_terms(&doc.aa("PaymentTerms"), &mut model);
        for ac in doc.aa("AllowanceCharge") {
            let charge = ac.b("ChargeIndicator").is_some() && ac.b("ChargeIndicator").is_true();
            let o = self.read_doc_ac(ac, charge, &mut terms);
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
            model.push(if charge { "documentCharges" } else { "documentAllowances" }, o);
        }
        if doc.a("LegalMonetaryTotal").is_some() {
            self.read_totals(doc.a("LegalMonetaryTotal"), &mut model);
        }
        if self.v25 {
            for cl in doc.aa(if credit_note { "CollectionCreditNoteLine" } else { "CollectionInvoiceLine" }) {
                let mut tpc = Obj::new(Kind::ThirdPartyCharge);
                tpc.set_opt("lineID", cl.b("ID").id());
                if cl.b("TaxInclusiveLineExtensionAmount").is_some() {
                    tpc.set_opt("amount", cl.b("TaxInclusiveLineExtensionAmount").dec());
                }
                if cl.a("Item").is_some() {
                    tpc.set_opt("specification", join_texts(&cl.a("Item").bb("Description")));
                }
                if tpc.has("amount") || tpc.has("specification") {
                    model.obj_mut("documentTotals").push("thirdPartyCharges", tpc);
                }
            }
        }
        self.read_tax_totals(&doc.aa("TaxTotal"), &mut model)?;
        for l in doc.aa(if credit_note { "CreditNoteLine" } else { "InvoiceLine" }) {
            let line = self.read_line(l, credit_note);
            model.push("lines", line);
        }
        Ok(model)
    }
}

/// Reads a UBL invoice or credit note.
pub fn read(root: Node, credit_note: bool, edition2026: bool, w: &mut Warnings) -> R<Obj> {
    // UBL 2.5 (EN 16931:2026) is read with its own differences; see `UblReader::v25`.
    UblReader { v25: edition2026 }.read(root, credit_note, w)
}
