//! `CiiD16BInvoiceReader` and `CiiD25AInvoiceReader`: a CII `CrossIndustryInvoice` into the
//! model. The two editions share the code; `d25a` switches on what EN 16931:2026 changed (repeated
//! buyer references, notes' subject codes, preceding invoices, accounts, the goods or services
//! codes).

use crate::decimal::Decimal;
use java_compat::Date;
use roxmltree::Node;

use crate::format;
use crate::jx::{J, Ws, str_opt};
use crate::model::{Kind, Obj, Value, add_if_present, set_and_add_repeated};
use crate::reader::{ReadError, Warnings};

const RSM: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const UDT: &str = "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100";
const QDT: &str = "urn:un:unece:uncefact:data:standard:QualifiedDataType:100";

const TAX_SCHEME_VAT: &str = "VA";
const TERM_TAX_REGISTRATION: &str = "additional.taxregistration";
const TERM_PRICE_CHARGE: &str = "additional.pricecharge";
const TERM_LINE_DOCUMENT: &str = "additional.linedocument";
const TERM_LINE_ALLOWANCE_CHARGE_TOTAL: &str = "additional.lineallowancechargetotal";
const FORMAT_CODE_DATE_TIME: &str = "208";

type R<T> = Result<T, ReadError>;

#[derive(Clone, Copy)]
struct X<'a, 'i>(J<'a, 'i>);

impl<'a, 'i> X<'a, 'i> {
    fn c(self, local: &str) -> Self {
        X(self.0.c(RAM, local))
    }
    fn all(self, local: &str) -> Vec<Self> {
        self.0.all(RAM, local).into_iter().map(X).collect()
    }
    fn is_some(self) -> bool {
        self.0.is_some()
    }
    fn is_none(self) -> bool {
        self.0.is_none()
    }
    /// The value of an identifier or code (`xsd:token`), trimmed.
    fn tok(self) -> Option<String> {
        str_opt(self.0.value(Ws::Collapse))
    }
    /// The value of a text (`xsd:string`), trimmed.
    fn text(self) -> Option<String> {
        str_opt(self.0.value(Ws::Keep))
    }
    fn attr(self, name: &str) -> Option<String> {
        str_opt(self.0.attr(name, Ws::Collapse))
    }
    fn dec(self) -> Option<Decimal> {
        self.0.dec()
    }
    /// `ChargeIndicator/Indicator` is true.
    fn indicator(self) -> bool {
        self.0.c(UDT, "Indicator").is_true()
    }
}

fn join_texts(texts: &[X]) -> Option<String> {
    if texts.is_empty() {
        return None;
    }
    let mut sb = String::new();
    for t in texts {
        if let Some(v) = t.text() {
            if !sb.is_empty() {
                sb.push('\n');
            }
            sb.push_str(&v);
        }
    }
    (!sb.is_empty()).then_some(sb)
}

fn amounts(list: &[X]) -> Vec<Option<Decimal>> {
    list.iter().map(|a| a.dec()).collect()
}

fn identifier(id: X) -> Option<Obj> {
    id.is_some().then(|| Obj::identifier(id.tok(), id.attr("schemeID")))
}

fn add_identifier(id: X, target: &mut Vec<Value>) {
    if id.tok().is_some()
        && let Some(i) = identifier(id)
    {
        target.push(i.into());
    }
}

fn read_party_identifiers(tp: X, target: &mut Vec<Value>) {
    for id in tp.all("GlobalID") {
        add_identifier(id, target);
    }
    for id in tp.all("ID") {
        add_identifier(id, target);
    }
}

fn vat_identifiers(tp: X) -> Vec<Option<String>> {
    tp.all("SpecifiedTaxRegistration")
        .into_iter()
        .filter(|tr| {
            let id = tr.c("ID");
            id.is_some() && id.attr("schemeID").is_some_and(|s| s.eq_ignore_ascii_case(TAX_SCHEME_VAT))
        })
        .map(|tr| tr.c("ID").tok())
        .collect()
}

fn tax_registrations(tp: X) -> Vec<Value> {
    let mut ret = Vec::new();
    for tr in tp.all("SpecifiedTaxRegistration") {
        let id = tr.c("ID");
        if id.is_some() && !id.attr("schemeID").is_some_and(|s| s.eq_ignore_ascii_case(TAX_SCHEME_VAT)) {
            add_identifier(id, &mut ret);
        }
    }
    ret
}

fn read_address(a: X) -> Obj {
    let mut o = Obj::new(Kind::PostalAddress);
    o.set_opt("line1", a.c("LineOne").text());
    o.set_opt("line2", a.c("LineTwo").text());
    o.set_opt("line3", a.c("LineThree").text());
    o.set_opt("city", a.c("CityName").text());
    o.set_opt("postCode", a.c("PostcodeCode").tok());
    if a.c("CountryID").is_some() {
        o.set_opt("countryCode", a.c("CountryID").tok());
    }
    o.set_opt("countrySubdivision", join_texts(&a.all("CountrySubDivisionName")));
    o
}

fn read_contact(tc: X) -> Obj {
    let mut o = Obj::new(Kind::Contact);
    let person = tc.c("PersonName").text();
    let dept = tc.c("DepartmentName").text();
    let name = match (person, dept) {
        (None, d) => d,
        (Some(p), None) => Some(p),
        (Some(p), Some(d)) => Some(format!("{p}, {d}")),
    };
    o.set_opt("name", name);
    if tc.c("TelephoneUniversalCommunication").is_some() {
        o.set_opt("telephone", tc.c("TelephoneUniversalCommunication").c("CompleteNumber").text());
    }
    let mail = tc.c("EmailURIUniversalCommunication");
    if mail.is_some() && mail.c("URIID").is_some() {
        o.set_opt("email", mail.c("URIID").tok());
    }
    o
}

fn electronic_addresses(tp: X) -> Vec<Option<Obj>> {
    tp.all("URIUniversalCommunication")
        .into_iter()
        .filter(|uc| uc.c("URIID").is_some())
        .map(|uc| identifier(uc.c("URIID")))
        .collect()
}

fn read_contacts(tp: X, target: &mut Obj, terms: [&str; 3], term_target: &mut Vec<Value>) {
    let mut first = true;
    for tc in tp.all("DefinedTradeContact") {
        let c = read_contact(tc);
        if first {
            target.set("contact", c);
        } else {
            add_if_present(terms[0], c.str("name").map(str::to_string), term_target);
            add_if_present(terms[1], c.str("telephone").map(str::to_string), term_target);
            add_if_present(terms[2], c.str("email").map(str::to_string), term_target);
        }
        first = false;
    }
}

/// `EEN16931DateFormatCode.parseDateTime`: a format 208 value (`uuuuMMddHHmmssZ`) as its date and
/// the `toString ()` of its `OffsetTime`.
fn parse_208(s: &str) -> Option<(Date, String)> {
    let b = s.as_bytes();
    if b.len() != 19 || !b[..14].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let sign = b[14];
    if (sign != b'+' && sign != b'-') || !b[15..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s[r].parse::<u32>().ok();
    let date = smart_date(num(0..4)? as i32, num(4..6)?, num(6..8)?)?;
    let (h, mi, se) = (num(8..10)?, num(10..12)?, num(12..14)?);
    if h > 23 || mi > 59 || se > 59 {
        return None;
    }
    let (oh, om) = (num(15..17)?, num(17..19)?);
    if oh > 18 || om > 59 {
        return None;
    }
    let mut t = format!("{h:02}:{mi:02}");
    if se > 0 {
        t.push_str(&format!(":{se:02}"));
    }
    if oh == 0 && om == 0 {
        t.push('Z');
    } else {
        t.push_str(&format!("{}{oh:02}:{om:02}", sign as char));
    }
    Some((date, t))
}

/// `ResolverStyle.SMART` for year, month and day: the day must be 1 to 31 and is cut to the end of
/// the month.
fn smart_date(y: i32, m: u32, d: u32) -> Option<Date> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    (0..4).find_map(|k| if d > k { Date::new(y, m, d - k) } else { None })
}

fn all_digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}

/// `EEN16931DateFormatCode.parseLocalDate`.
fn parse_local_date(code: &str, s: &str) -> Option<Date> {
    if s.is_empty() {
        return None;
    }
    match code {
        "101" => {
            if !all_digits(s, 6) {
                return None;
            }
            smart_date(2000 + s[0..2].parse::<i32>().ok()?, s[2..4].parse().ok()?, s[4..6].parse().ok()?)
        }
        "102" => {
            if s.len() < 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let yl = s.len() - 4;
            smart_date(s[..yl].parse().ok()?, s[yl..yl + 2].parse().ok()?, s[yl + 2..].parse().ok()?)
        }
        "103" => {
            if !all_digits(s, 5) {
                return None;
            }
            let y = 2000 + s[0..2].parse::<i32>().ok()?;
            let w: i64 = s[2..4].parse().ok()?;
            let e: i64 = s[4..5].parse().ok()?;
            if !(1..=53).contains(&w) || !(1..=7).contains(&e) {
                return None;
            }
            let jan4 = Date::new(y, 1, 4)?;
            let dow = (jan4.epoch_day() + 3).rem_euclid(7);
            let week1_monday = jan4.epoch_day() - dow;
            Some(Date::from_epoch_day(week1_monday + (w - 1) * 7 + (e - 1)))
        }
        "105" => {
            if !all_digits(s, 5) {
                return None;
            }
            let y = 2000 + s[0..2].parse::<i32>().ok()?;
            let doy: i64 = s[2..5].parse().ok()?;
            let len = if Date::new(y, 2, 29).is_some() { 366 } else { 365 };
            if !(1..=len).contains(&doy) {
                return None;
            }
            Some(Date::new(y, 1, 1)?.plus_days(doy - 1))
        }
        "208" => parse_208(s).map(|(d, _)| d),
        _ => None,
    }
}

/// `parseFormattedDate (value, format, errors)`.
fn parse_formatted_date(value: Option<String>, format: Option<String>, w: &mut Warnings) -> Option<Date> {
    let date = str_opt(value)?;
    let code = str_opt(format).unwrap_or_else(|| "102".to_string());
    if !matches!(code.as_str(), "2" | "3" | "4" | "101" | "102" | "103" | "105" | "208") {
        w.warn(format!("Unsupported CII date format code '{code}' on value '{date}'"));
        return None;
    }
    let ret = parse_local_date(&code, &date);
    if ret.is_none() {
        w.warn(format!("Could not parse CII date '{date}' with format code '{code}'"));
    }
    ret
}

/// `parseFormattedDate (value, format, term, terms, errors)`: an unreadable date, or a date with a
/// time, is also kept as an additional term.
fn parse_formatted_date_t(
    value: Option<String>,
    format: Option<String>,
    term: &str,
    terms: &mut Vec<Value>,
    w: &mut Warnings,
) -> Option<Date> {
    let ret = parse_formatted_date(value.clone(), format.clone(), w);
    if let Some(d) = str_opt(value)
        && (ret.is_none() || str_opt(format).as_deref() == Some(FORMAT_CODE_DATE_TIME))
    {
        terms.push(Obj::term(term, d, None).into());
    }
    ret
}

fn date_time(dt: X, term: &str, terms: &mut Vec<Value>, w: &mut Warnings) -> Option<Date> {
    let s = dt.0.c(UDT, "DateTimeString");
    if dt.is_none() || s.is_none() {
        return None;
    }
    parse_formatted_date_t(s.value(Ws::Keep), s.attr("format", Ws::Keep), term, terms, w)
}

fn formatted_date_time(fdt: X, term: &str, terms: &mut Vec<Value>, w: &mut Warnings) -> Option<Date> {
    let s = fdt.0.c(QDT, "DateTimeString");
    if fdt.is_none() || s.is_none() {
        return None;
    }
    parse_formatted_date_t(s.value(Ws::Keep), s.attr("format", Ws::Keep), term, terms, w)
}

fn date_only(dt: X, term: &str, terms: &mut Vec<Value>, w: &mut Warnings) -> Option<Date> {
    if dt.is_none() {
        return None;
    }
    let s = dt.0.c(UDT, "DateString");
    if s.is_some() {
        return parse_formatted_date_t(s.value(Ws::Keep), s.attr("format", Ws::Keep), term, terms, w);
    }
    dt.0.c(UDT, "Date").date()
}

fn read_period(sp: X, start: &str, end: &str, terms: &mut Vec<Value>, w: &mut Warnings) -> Obj {
    let mut o = Obj::new(Kind::InvoicingPeriod);
    o.set_opt("startDate", date_time(sp.c("StartDateTime"), start, terms, w));
    o.set_opt("endDate", date_time(sp.c("EndDateTime"), end, terms, w));
    o
}

pub struct CiiReader {
    d25a: bool,
}

impl CiiReader {
    fn read_seller(&self, tp: X, seller: &mut Obj) {
        let mut terms = Vec::new();
        seller.set_opt("name", tp.c("Name").text());
        let lo = tp.c("SpecifiedLegalOrganization");
        if lo.is_some() {
            seller.set_opt("tradingName", lo.c("TradingBusinessName").text());
            if lo.c("ID").is_some() {
                seller.set_opt("legalRegistration", identifier(lo.c("ID")));
            }
        }
        read_party_identifiers(tp, seller.list_mut("identifiers"));
        set_and_add_repeated(vat_identifiers(tp), "BT-31", |v| seller.set("vatIdentifier", v), &mut terms);
        let regs = tax_registrations(tp);
        let mut first = true;
        for r in regs {
            let o = r.as_obj().unwrap();
            if first {
                seller.set_opt("taxRegistration", o.str("value").map(str::to_string));
                seller.set_opt("taxRegistrationSchemeID", o.str("schemeID").map(str::to_string));
            } else {
                terms.push(Obj::term("BT-32", r.clone(), None).into());
            }
            first = false;
        }
        seller.set_opt("additionalLegalInfo", join_texts(&tp.all("Description")));
        set_and_add_repeated(
            electronic_addresses(tp),
            "BT-34",
            |v| seller.set("electronicAddress", v),
            &mut terms,
        );
        if tp.c("PostalTradeAddress").is_some() {
            seller.set("postalAddress", read_address(tp.c("PostalTradeAddress")));
        }
        read_contacts(tp, seller, ["BT-41", "BT-42", "BT-43"], &mut terms);
        seller.list_mut("additionalTerms").extend(terms);
    }

    fn read_buyer(&self, tp: X, buyer: &mut Obj) {
        let mut terms = Vec::new();
        buyer.set_opt("name", tp.c("Name").text());
        let lo = tp.c("SpecifiedLegalOrganization");
        if lo.is_some() {
            buyer.set_opt("tradingName", lo.c("TradingBusinessName").text());
            if lo.c("ID").is_some() {
                buyer.set_opt("legalRegistration", identifier(lo.c("ID")));
            }
        }
        read_party_identifiers(tp, buyer.list_mut("identifiers"));
        set_and_add_repeated(vat_identifiers(tp), "BT-48", |v| buyer.set("vatIdentifier", v), &mut terms);
        for r in tax_registrations(tp) {
            terms.push(Obj::term(TERM_TAX_REGISTRATION, r, None).into());
        }
        set_and_add_repeated(electronic_addresses(tp), "BT-49", |v| buyer.set("electronicAddress", v), &mut terms);
        if tp.c("PostalTradeAddress").is_some() {
            buyer.set("postalAddress", read_address(tp.c("PostalTradeAddress")));
        }
        read_contacts(tp, buyer, ["BT-56", "BT-57", "BT-58"], &mut terms);
        buyer.list_mut("additionalTerms").extend(terms);
    }

    fn read_payee(&self, tp: X, model_terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::Payee);
        o.set_opt("name", tp.c("Name").text());
        let mut ids = Vec::new();
        read_party_identifiers(tp, &mut ids);
        set_and_add_repeated(ids.into_iter().map(Some), "BT-60", |v| o.set("identifier", v), model_terms);
        let lo = tp.c("SpecifiedLegalOrganization");
        if lo.is_some() {
            if lo.c("ID").is_some() {
                o.set_opt("legalRegistration", identifier(lo.c("ID")));
            }
            add_if_present("BT-59", lo.c("TradingBusinessName").text(), model_terms);
        }
        o
    }

    fn read_tax_rep(&self, tp: X, model_terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::SellerTaxRepresentative);
        o.set_opt("name", tp.c("Name").text());
        set_and_add_repeated(vat_identifiers(tp), "BT-63", |v| o.set("vatIdentifier", v), model_terms);
        for r in tax_registrations(tp) {
            model_terms.push(Obj::term(TERM_TAX_REGISTRATION, r, None).into());
        }
        if tp.c("PostalTradeAddress").is_some() {
            o.set("postalAddress", read_address(tp.c("PostalTradeAddress")));
        }
        o
    }

    fn further_tax_categories(&self, tts: &[X], cat: &str, rate: &str, terms: &mut Vec<Value>) -> R<()> {
        for tt in tts.iter().skip(1) {
            add_if_present(cat, tt.c("CategoryCode").tok(), terms);
            let p = tt.c("RateApplicablePercent");
            if p.is_some() {
                let v = p.dec().ok_or(ReadError::npe())?;
                terms.push(Obj::term(rate, v.to_plain_string(), None).into());
            }
        }
        Ok(())
    }

    fn read_doc_allowance(&self, ac: X, terms: &mut Vec<Value>) -> R<Obj> {
        let mut o = Obj::new(Kind::DocumentAllowance);
        set_and_add_repeated(amounts(&ac.all("ActualAmount")), "BT-92", |v| o.set("amount", v), terms);
        if ac.c("BasisAmount").is_some() {
            o.set_opt("baseAmount", ac.c("BasisAmount").dec());
        }
        if ac.c("CalculationPercent").is_some() {
            o.set_opt("percentage", ac.c("CalculationPercent").dec());
        }
        o.set_opt("reason", ac.c("Reason").text());
        o.set_opt("reasonCode", ac.c("ReasonCode").tok());
        let tts = ac.all("CategoryTradeTax");
        if let Some(tt) = tts.first() {
            o.set_opt("vatCategoryCode", tt.c("CategoryCode").tok());
            if tt.c("RateApplicablePercent").is_some() {
                o.set_opt("vatRate", tt.c("RateApplicablePercent").dec());
            }
            o.set_opt("exemptionReasonText", tt.c("ExemptionReason").text());
            o.set_opt("exemptionReasonCode", tt.c("ExemptionReasonCode").tok());
            if self.d25a {
                o.set_opt("goodsServicesCode", tt.c("SupplyTypeCode").tok());
            }
        }
        self.further_tax_categories(&tts, "BT-95", "BT-96", terms)?;
        Ok(o)
    }

    fn read_doc_charge(&self, ac: X, terms: &mut Vec<Value>) -> R<Obj> {
        let mut o = Obj::new(Kind::DocumentCharge);
        set_and_add_repeated(amounts(&ac.all("ActualAmount")), "BT-99", |v| o.set("amount", v), terms);
        if ac.c("BasisAmount").is_some() {
            o.set_opt("baseAmount", ac.c("BasisAmount").dec());
        }
        if ac.c("CalculationPercent").is_some() {
            o.set_opt("percentage", ac.c("CalculationPercent").dec());
        }
        o.set_opt("reason", ac.c("Reason").text());
        let rc = ac.c("ReasonCode");
        if rc.is_some() && rc.0.attr("listID", Ws::Collapse).as_deref() == Some("5153") {
            o.set_opt("nonVatTaxCode", rc.tok());
            o.set_opt("nonVatTaxCodeListID", rc.0.attr("listID", Ws::Collapse));
        } else {
            o.set_opt("reasonCode", rc.tok());
        }
        let tts = ac.all("CategoryTradeTax");
        if let Some(tt) = tts.first() {
            o.set_opt("vatCategoryCode", tt.c("CategoryCode").tok());
            if tt.c("RateApplicablePercent").is_some() {
                o.set_opt("vatRate", tt.c("RateApplicablePercent").dec());
            }
            o.set_opt("exemptionReasonText", tt.c("ExemptionReason").text());
            o.set_opt("exemptionReasonCode", tt.c("ExemptionReasonCode").tok());
            if self.d25a {
                o.set_opt("goodsServicesCode", tt.c("SupplyTypeCode").tok());
            }
        }
        self.further_tax_categories(&tts, "BT-102", "BT-103", terms)?;
        Ok(o)
    }

    fn read_supporting_document(&self, rd: X, terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::SupportingDocument);
        o.set_opt("reference", rd.c("IssuerAssignedID").tok());
        let tc = rd.c("TypeCode").tok();
        if tc.as_deref() != Some("916") {
            o.set_opt("documentTypeCode", tc);
        }
        o.set_opt("description", join_texts(&rd.all("Name")));
        if rd.c("URIID").is_some() {
            o.set_opt("externalLocation", rd.c("URIID").tok());
        }
        let mut first = true;
        for b in rd.all("AttachmentBinaryObject") {
            let mut a = Obj::new(Kind::Attachment);
            if let Some(bytes) = b.0.base64() {
                a.set("binary", Value::Bytes(bytes));
            }
            a.set_opt("mimeCode", b.attr("mimeCode"));
            a.set_opt("filename", str_opt(b.0.attr("filename", Ws::Keep)));
            if first {
                o.set("attachment", a);
            } else {
                add_if_present("BT-125-2", a.str("filename").map(str::to_string), terms);
                add_if_present("BT-125-1", a.str("mimeCode").map(str::to_string), terms);
            }
            first = false;
        }
        o
    }

    fn read_item(&self, p: X) -> Obj {
        let mut o = Obj::new(Kind::Item);
        o.set_opt("name", join_texts(&p.all("Name")));
        if self.d25a {
            o.set_opt("description", join_texts(&p.all("Description")));
        } else {
            o.set_opt("description", p.c("Description").text());
        }
        if p.c("SellerAssignedID").is_some() {
            o.set_opt("sellerItemID", p.c("SellerAssignedID").tok());
        }
        if p.c("BuyerAssignedID").is_some() {
            o.set_opt("buyerItemID", p.c("BuyerAssignedID").tok());
        }
        if p.c("GlobalID").is_some() {
            o.set_opt("standardItemID", identifier(p.c("GlobalID")));
        }
        let oc = p.c("OriginTradeCountry");
        if oc.is_some() && oc.c("ID").is_some() {
            o.set_opt("countryOfOrigin", oc.c("ID").tok());
        }
        for pc in p.all("DesignatedProductClassification") {
            let cc = pc.c("ClassCode");
            if cc.is_some() && cc.tok().is_some() {
                let mut ic = Obj::new(Kind::ItemClassification);
                ic.set_opt("code", cc.tok());
                ic.set_opt("listID", cc.attr("listID"));
                ic.set_opt("listVersionID", cc.attr("listVersionID"));
                o.push("classifications", ic);
            }
        }
        for pc in p.all("ApplicableProductCharacteristic") {
            let mut a = Obj::new(Kind::ItemAttribute);
            a.set_opt("name", join_texts(&pc.all("Description")));
            a.set_opt("code", pc.c("TypeCode").tok());
            let text = join_texts(&pc.all("Value"));
            let vm = pc.c("ValueMeasure");
            if let Some(n) = vm.dec() {
                let num = n.to_plain_string();
                a.set("value", match text {
                    None => num,
                    Some(t) => format!("{t} / {num}"),
                });
                a.set_opt("valueUnit", vm.attr("unitCode"));
            } else {
                a.set_opt("value", text);
            }
            if a.has("name") || a.has("code") || a.has("value") {
                o.push("attributes", a);
            }
        }
        o
    }

    fn read_price(&self, lta: X, line_terms: &mut Vec<Value>) -> Obj {
        let mut o = Obj::new(Kind::PriceDetails);
        let net = lta.c("NetPriceProductTradePrice");
        if net.is_some() {
            set_and_add_repeated(amounts(&net.all("ChargeAmount")), "BT-146", |v| o.set("netPrice", v), line_terms);
            let bq = net.c("BasisQuantity");
            if bq.is_some() {
                o.set_opt("baseQuantity", bq.dec());
                o.set_opt("baseQuantityUnit", bq.attr("unitCode"));
            }
        }
        let gross = lta.c("GrossPriceProductTradePrice");
        if gross.is_some() {
            set_and_add_repeated(
                amounts(&gross.all("ChargeAmount")),
                "BT-148",
                |v| o.set("grossPrice", v),
                line_terms,
            );
            let mut first_discount = true;
            for ac in gross.all("AppliedTradeAllowanceCharge") {
                let charge = ac.c("ChargeIndicator").indicator();
                for a in amounts(&ac.all("ActualAmount")) {
                    if charge {
                        add_if_present(TERM_PRICE_CHARGE, a, line_terms);
                    } else if first_discount {
                        o.set_opt("discount", a);
                        first_discount = false;
                    } else {
                        add_if_present("BT-147", a, line_terms);
                    }
                }
            }
            let gq = gross.c("BasisQuantity");
            if gq.is_some() {
                match o.dec("baseQuantity").cloned() {
                    None => {
                        o.set_opt("baseQuantity", gq.dec());
                        o.set_opt("baseQuantityUnit", gq.attr("unitCode"));
                    }
                    Some(bq) => {
                        if let Some(gv) = gq.dec()
                            && (bq.compare(&gv) != std::cmp::Ordering::Equal
                                || o.str("baseQuantityUnit").map(str::to_string) != gq.attr("unitCode"))
                        {
                            line_terms.push(
                                Obj::term(
                                    "BT-149",
                                    format!("{} {}", gv.to_plain_string(), gq.attr("unitCode").unwrap_or_default()),
                                    None,
                                )
                                .into(),
                            );
                        }
                    }
                }
            }
        }
        o
    }

    fn read_line_delivery(&self, ltd: X, line_terms: &mut Vec<Value>, w: &mut Warnings) -> Obj {
        let mut o = Obj::new(Kind::LineDelivery);
        let ship_to = ltd.c("ShipToTradeParty");
        if ship_to.is_some() {
            o.set_opt("partyName", ship_to.c("Name").text());
            let mut ids = Vec::new();
            read_party_identifiers(ship_to, &mut ids);
            set_and_add_repeated(ids.into_iter().map(Some), "BT-186", |v| o.set("locationIdentifier", v), line_terms);
            if ship_to.c("PostalTradeAddress").is_some() {
                o.set("postalAddress", read_address(ship_to.c("PostalTradeAddress")));
            }
        }
        let ev = ltd.c("ActualDeliverySupplyChainEvent");
        if ev.is_some() {
            o.set_opt("actualDeliveryDate", date_time(ev.c("OccurrenceDateTime"), "BT-187", line_terms, w));
        }
        o
    }

    fn read_line_vat(&self, tts: &[X], line: &mut Obj) {
        let mut terms = Vec::new();
        for tt in tts {
            let mut v = Obj::new(Kind::LineVat);
            v.set_opt("categoryCode", tt.c("CategoryCode").tok());
            if tt.c("RateApplicablePercent").is_some() {
                v.set_opt("rate", tt.c("RateApplicablePercent").dec());
            }
            v.set_opt("exemptionReasonText", tt.c("ExemptionReason").text());
            v.set_opt("exemptionReasonCode", tt.c("ExemptionReasonCode").tok());
            if !line.has("lineVat") {
                if self.d25a && line.has("item") {
                    line.obj_mut("item").set_opt("goodsServicesCode", tt.c("SupplyTypeCode").tok());
                }
                line.set("lineVat", v);
            } else {
                add_if_present("BT-151", v.str("categoryCode").map(str::to_string), &mut terms);
                add_if_present("BT-152", v.dec("rate").map(|r| r.to_plain_string()), &mut terms);
                add_if_present("BT-194", v.str("exemptionReasonText").map(str::to_string), &mut terms);
                add_if_present("BT-195", v.str("exemptionReasonCode").map(str::to_string), &mut terms);
            }
        }
        line.list_mut("additionalTerms").extend(terms);
    }

    fn read_line_document_references(&self, rds: &[X], line: &mut Obj) {
        let mut object_ids = Vec::new();
        let mut terms = Vec::new();
        for rd in rds {
            let iid = rd.c("IssuerAssignedID");
            if iid.is_some() {
                let tc = rd.c("TypeCode").tok();
                let scheme = rd.c("ReferenceTypeCode").tok();
                if tc.as_deref() == Some("130") {
                    object_ids.push(Some(Obj::identifier(iid.tok(), scheme.or_else(|| iid.attr("schemeID")))));
                } else {
                    let s = iid.attr("schemeID");
                    let text = format!(
                        "{}{}{}",
                        s.map(|s| format!("{s}:")).unwrap_or_default(),
                        iid.tok().unwrap_or_default(),
                        tc.map(|t| format!(" ({t})")).unwrap_or_default()
                    );
                    terms.push(Obj::term(TERM_LINE_DOCUMENT, text, None).into());
                }
            }
        }
        line.list_mut("additionalTerms").extend(terms);
        let mut terms = Vec::new();
        set_and_add_repeated(object_ids, "BT-128", |v| line.set("objectIdentifier", v), &mut terms);
        line.list_mut("additionalTerms").extend(terms);
    }

    fn read_line_preceding_ref(&self, rd: X, line: &mut Obj, w: &mut Warnings) {
        let mut terms = Vec::new();
        let mut r = Obj::new(Kind::LinePrecedingInvoiceRef);
        r.set_opt("number", rd.c("IssuerAssignedID").tok());
        r.set_opt("issueDate", formatted_date_time(rd.c("FormattedIssueDateTime"), "BT-218", &mut terms, w));
        r.set_opt("typeCode", rd.c("TypeCode").tok());
        r.set_opt("lineReference", rd.c("LineID").tok());
        line.list_mut("additionalTerms").extend(terms);
        if r.has("number") || r.has("issueDate") || r.has("typeCode") || r.has("lineReference") {
            line.push("precedingInvoiceRefs", r);
        }
    }

    fn read_line(&self, l: X, w: &mut Warnings) -> R<Obj> {
        let mut o = Obj::new(Kind::InvoiceLine);
        let ld = l.c("AssociatedDocumentLineDocument");
        if ld.is_some() {
            o.set_opt("id", ld.c("LineID").tok());
            let mut note = String::new();
            for n in ld.all("IncludedNote") {
                if let Some(c) = join_texts(&n.all("Content")) {
                    if !note.is_empty() {
                        note.push('\n');
                    }
                    note.push_str(&c);
                }
            }
            o.set_opt("note", str_opt(Some(note)));
        }
        let tpr = l.c("SpecifiedTradeProduct");
        if tpr.is_some() {
            o.set("item", self.read_item(tpr));
        }
        let lta = l.c("SpecifiedLineTradeAgreement");
        if lta.is_some() {
            let mut terms = Vec::new();
            let price = self.read_price(lta, &mut terms);
            o.list_mut("additionalTerms").extend(terms);
            o.set("price", price);
            let bo = lta.c("BuyerOrderReferencedDocument");
            if bo.is_some() {
                o.set_opt("purchaseOrderLineRef", bo.c("LineID").tok());
                o.set_opt("purchaseOrderReference", bo.c("IssuerAssignedID").tok());
            }
            let so = lta.c("SellerOrderReferencedDocument");
            if so.is_some() {
                o.set_opt("salesOrderReference", so.c("IssuerAssignedID").tok());
                o.set_opt("salesOrderLineReference", so.c("LineID").tok());
            }
        }
        let ltd = l.c("SpecifiedLineTradeDelivery");
        if ltd.is_some() {
            let q = ltd.c("BilledQuantity");
            if q.is_some() {
                o.set_opt("quantity", q.dec());
                o.set_opt("quantityUnit", q.attr("unitCode"));
            }
            for (el, r, lr) in [
                ("DespatchAdviceReferencedDocument", "despatchAdviceReference", "despatchAdviceLineReference"),
                ("ReceivingAdviceReferencedDocument", "receivingAdviceReference", "receivingAdviceLineReference"),
                ("DeliveryNoteReferencedDocument", "deliveryNoteReference", "deliveryNoteLineReference"),
            ] {
                let d = ltd.c(el);
                if d.is_some() {
                    o.set_opt(r, d.c("IssuerAssignedID").tok());
                    o.set_opt(lr, d.c("LineID").tok());
                }
            }
            if ltd.c("ShipToTradeParty").is_some() || ltd.c("ActualDeliverySupplyChainEvent").is_some() {
                let mut terms = Vec::new();
                let d = self.read_line_delivery(ltd, &mut terms, w);
                o.list_mut("additionalTerms").extend(terms);
                if !d.delivery_is_empty() {
                    o.set("delivery", d);
                }
            }
        }
        let lts = l.c("SpecifiedLineTradeSettlement");
        if lts.is_some() {
            let mut terms = Vec::new();
            let ms = lts.c("SpecifiedTradeSettlementLineMonetarySummation");
            if ms.is_some() {
                set_and_add_repeated(amounts(&ms.all("LineTotalAmount")), "BT-131", |v| o.set("netAmount", v), &mut terms);
                for a in amounts(&ms.all("TotalAllowanceChargeAmount")) {
                    // `new PhloxAdditionalTerm (term, null)` throws
                    terms.push(Obj::term(TERM_LINE_ALLOWANCE_CHARGE_TOTAL, a.ok_or(ReadError::npe())?, None).into());
                }
            }
            set_and_add_repeated(
                lts.all("ReceivableSpecifiedTradeAccountingAccount").iter().map(|a| a.c("ID").tok()),
                "BT-133",
                |v| o.set("accountingCost", v),
                &mut terms,
            );
            if lts.c("BillingSpecifiedPeriod").is_some() {
                let p = read_period(lts.c("BillingSpecifiedPeriod"), "BT-134", "BT-135", &mut terms, w);
                if !p.period_is_empty() {
                    o.set("period", p);
                }
            }
            o.list_mut("additionalTerms").extend(terms);
            if self.d25a {
                for rd in lts.all("InvoiceReferencedDocument") {
                    self.read_line_preceding_ref(rd, &mut o, w);
                }
            } else {
                let rd = lts.c("InvoiceReferencedDocument");
                if rd.is_some() {
                    self.read_line_preceding_ref(rd, &mut o, w);
                }
            }
            self.read_line_document_references(&lts.all("AdditionalReferencedDocument"), &mut o);
            self.read_line_vat(&lts.all("ApplicableTradeTax"), &mut o);
            let mut terms = Vec::new();
            for ac in lts.all("SpecifiedTradeAllowanceCharge") {
                let ac_amounts = amounts(&ac.all("ActualAmount"));
                if ac.c("ChargeIndicator").indicator() {
                    let mut c = Obj::new(Kind::LineCharge);
                    set_and_add_repeated(ac_amounts, "BT-141", |v| c.set("amount", v), &mut terms);
                    if ac.c("BasisAmount").is_some() {
                        c.set_opt("baseAmount", ac.c("BasisAmount").dec());
                    }
                    if ac.c("CalculationPercent").is_some() {
                        c.set_opt("percentage", ac.c("CalculationPercent").dec());
                    }
                    c.set_opt("reason", ac.c("Reason").text());
                    let rc = ac.c("ReasonCode");
                    if rc.is_some() && rc.0.attr("listID", Ws::Collapse).as_deref() == Some("5153") {
                        c.set_opt("nonVatTaxTypeCode", rc.tok());
                        c.set_opt("nonVatTaxTypeCodeListID", rc.0.attr("listID", Ws::Collapse));
                    } else {
                        c.set_opt("reasonCode", rc.tok());
                    }
                    o.push("charges", c);
                } else {
                    let mut a = Obj::new(Kind::LineAllowance);
                    set_and_add_repeated(ac_amounts, "BT-136", |v| a.set("amount", v), &mut terms);
                    if ac.c("BasisAmount").is_some() {
                        a.set_opt("baseAmount", ac.c("BasisAmount").dec());
                    }
                    if ac.c("CalculationPercent").is_some() {
                        a.set_opt("percentage", ac.c("CalculationPercent").dec());
                    }
                    a.set_opt("reason", ac.c("Reason").text());
                    a.set_opt("reasonCode", ac.c("ReasonCode").tok());
                    o.push("allowances", a);
                }
            }
            o.list_mut("additionalTerms").extend(terms);
        }
        Ok(o)
    }

    fn read_payment_terms(&self, pts: &[X], model: &mut Obj, w: &mut Warnings) {
        for pt in pts {
            let mut terms = Vec::new();
            let mut o = Obj::new(Kind::PaymentTerms);
            o.set_opt("text", join_texts(&pt.all("Description")));
            let d = pt.c("ApplicableTradePaymentDiscountTerms");
            if d.is_some() {
                let mut ed = Obj::new(Kind::EarlyPaymentDiscount);
                ed.set_opt("endDate", date_time(d.c("BasisDateTime"), "BT-170", &mut terms, w));
                if d.c("CalculationPercent").is_some() {
                    ed.set_opt("percentage", d.c("CalculationPercent").dec());
                }
                if d.c("ActualDiscountAmount").is_some() {
                    ed.set_opt("amount", d.c("ActualDiscountAmount").dec());
                }
                if ed.has("endDate") || ed.has("percentage") || ed.has("amount") {
                    o.push("earlyDiscounts", ed);
                }
            }
            let p = pt.c("ApplicableTradePaymentPenaltyTerms");
            if p.is_some() {
                let mut lp = Obj::new(Kind::LatePaymentPenalty);
                lp.set_opt("startDate", date_time(p.c("BasisDateTime"), "BT-181", &mut terms, w));
                if p.c("CalculationPercent").is_some() {
                    lp.set_opt("yearlyInterestPercentage", p.c("CalculationPercent").dec());
                }
                if p.c("ActualPenaltyAmount").is_some() {
                    lp.set_opt("amount", p.c("ActualPenaltyAmount").dec());
                }
                if lp.has("startDate") || lp.has("yearlyInterestPercentage") || lp.has("amount") {
                    o.push("latePenalties", lp);
                }
            }
            model.list_mut("additionalTerms").extend(terms);
            if o.has("text") || !o.list("earlyDiscounts").is_empty() || !o.list("latePenalties").is_empty() {
                model.push("paymentTerms", o);
            }
        }
    }

    fn read_payment_instructions(&self, hts: X, model: &mut Obj, w: &mut Warnings) {
        let means = hts.all("SpecifiedTradeSettlementPaymentMeans");
        let pts = hts.all("SpecifiedTradePaymentTerms");
        self.read_payment_terms(&pts, model, w);
        for pt in &pts {
            if pt.c("DueDateDateTime").is_some() {
                let mut terms = Vec::new();
                let due = date_time(pt.c("DueDateDateTime"), "BT-9", &mut terms, w);
                model.list_mut("additionalTerms").extend(terms);
                if let Some(d) = due {
                    match model.date("paymentDueDate").copied() {
                        None => model.set("paymentDueDate", d),
                        Some(existing) if existing != d => model.add_term("BT-9", d),
                        _ => {}
                    }
                }
            }
        }
        let creditor_id = hts.c("CreditorReferenceID").tok();
        let payment_refs = hts.all("PaymentReference");
        if means.is_empty() && pts.is_empty() && payment_refs.is_empty() && creditor_id.is_none() {
            return;
        }
        let mut pi = Obj::new(Kind::PaymentInstructions);
        let mut pi_terms: Vec<Value> = Vec::new();
        pi.set_opt("remittanceInformation", join_texts(&payment_refs));
        let mut dd_means = false;
        let mut first = true;
        for m in &means {
            let code = m.c("TypeCode").tok();
            let text = join_texts(&m.all("Information"));
            if first {
                pi.set_opt("paymentMeansCode", code.clone());
                pi.set_opt("paymentMeansText", text);
            } else {
                if let Some(c) = &code {
                    pi_terms.push(Obj::term("BT-81", c.clone(), Some("paymentmeans")).into());
                }
                add_if_present("BT-82", text, &mut pi_terms);
            }
            first = false;
            if format::is_direct_debit(code.as_deref()) {
                dd_means = true;
            }
            let accounts =
                if self.d25a { m.all("PayeePartyCreditorFinancialAccount") } else { vec![m.c("PayeePartyCreditorFinancialAccount")] };
            for fa in accounts {
                if fa.is_none() {
                    continue;
                }
                let mut ct = Obj::new(Kind::CreditTransfer);
                ct.set_opt("paymentMeansCode", code.clone());
                set_and_add_repeated(
                    [fa.c("IBANID").tok(), fa.c("ProprietaryID").tok()],
                    "BT-84",
                    |v| ct.set("accountIdentifier", v),
                    &mut pi_terms,
                );
                ct.set_opt("accountName", fa.c("AccountName").text());
                let fi = m.c("PayeeSpecifiedCreditorFinancialInstitution");
                if fi.is_some() {
                    ct.set_opt("serviceProviderID", fi.c("BICID").tok());
                }
                if !ct.credit_transfer_is_empty() {
                    pi.push("creditTransfers", ct);
                }
            }
            let card = m.c("ApplicableTradeSettlementFinancialCard");
            if card.is_some() {
                let mut pc = Obj::new(Kind::PaymentCard);
                pc.set_opt("pan", card.c("ID").tok());
                pc.set_opt("holderName", card.c("CardholderName").text());
                if !pi.has("paymentCard") {
                    pi.set("paymentCard", pc);
                } else {
                    add_if_present("BT-87", pc.str("pan").map(str::to_string), &mut pi_terms);
                    add_if_present("BT-88", pc.str("holderName").map(str::to_string), &mut pi_terms);
                }
            }
        }
        let mut dd = Obj::new(Kind::DirectDebit);
        let mut direct_debit = false;
        let mut mandates = Vec::new();
        for pt in &pts {
            for mid in pt.all("DirectDebitMandateID") {
                mandates.push(mid.tok());
                direct_debit = true;
            }
        }
        set_and_add_repeated(mandates, "BT-89", |v| dd.set("mandateReferenceID", v), &mut pi_terms);
        let mut first_payer = true;
        for m in &means {
            let fa = m.c("PayerPartyDebtorFinancialAccount");
            let fi = m.c("PayerSpecifiedDebtorFinancialInstitution");
            if fa.is_some() || fi.is_some() {
                let mut payer = if first_payer { std::mem::replace(&mut dd, Obj::new(Kind::DirectDebit)) } else { Obj::new(Kind::DirectDebit) };
                if fa.is_some() {
                    set_and_add_repeated(
                        [fa.c("IBANID").tok(), fa.c("ProprietaryID").tok()],
                        "BT-91",
                        |v| payer.set("debitedAccountID", v),
                        &mut pi_terms,
                    );
                    payer.set_opt("debitedAccountName", fa.c("AccountName").text());
                }
                if fi.is_some() {
                    payer.set_opt("debitedAccountProviderID", fi.c("BICID").tok());
                }
                if !first_payer {
                    add_if_present("BT-89", payer.str("mandateReferenceID").map(str::to_string), &mut pi_terms);
                    add_if_present("BT-91", payer.str("debitedAccountID").map(str::to_string), &mut pi_terms);
                    add_if_present("BT-215", payer.str("debitedAccountProviderID").map(str::to_string), &mut pi_terms);
                    add_if_present("BT-216", payer.str("debitedAccountName").map(str::to_string), &mut pi_terms);
                } else {
                    dd = payer;
                }
                first_payer = false;
                direct_debit = true;
            }
        }
        if direct_debit {
            pi.set("directDebit", dd);
        }
        pi.list_mut("additionalTerms").extend(pi_terms);
        add_creditor_ids(creditor_id.into_iter().map(Some).collect(), dd_means, &mut pi);
        if pi.has("paymentMeansCode")
            || pi.has("paymentMeansText")
            || pi.has("remittanceInformation")
            || !pi.list("creditTransfers").is_empty()
            || pi.has("paymentCard")
            || pi.has("directDebit")
            || !pi.list("additionalTerms").is_empty()
        {
            model.set("paymentInstructions", pi);
        }
    }

    fn read_totals(&self, s: X, model: &mut Obj) -> R<()> {
        let mut terms = Vec::new();
        {
            let totals = model.obj_mut("documentTotals");
            for (el, term, field) in [
                ("LineTotalAmount", "BT-106", "lineNetTotal"),
                ("AllowanceTotalAmount", "BT-107", "allowanceTotal"),
                ("ChargeTotalAmount", "BT-108", "chargeTotal"),
                ("TaxBasisTotalAmount", "BT-109", "taxExclusiveTotal"),
                ("GrandTotalAmount", "BT-112", "taxInclusiveTotal"),
                ("TotalPrepaidAmount", "BT-113", "prepaidAmount"),
                ("RoundingAmount", "BT-114", "roundingAmount"),
                ("DuePayableAmount", "BT-115", "payableAmount"),
            ] {
                set_and_add_repeated(amounts(&s.all(el)), term, |v| totals.set(field, v), &mut terms);
            }
        }
        let currency = model.str("currency").map(str::to_string);
        let acct = model.str("vatAccountingCurrency").map(str::to_string);
        for a in s.all("TaxTotalAmount") {
            let cid = a.attr("currencyID");
            let accounting = is_vat_accounting_amount(currency.as_deref(), acct.as_deref(), a.0.attr("currencyID", Ws::Collapse).as_deref());
            let _ = cid;
            let totals = model.obj_mut("documentTotals");
            let value = a.dec();
            if accounting && !totals.has("taxTotalAccountingCurrency") {
                totals.set_opt("taxTotalAccountingCurrency", value);
            } else if !accounting && !totals.has("taxTotal") {
                totals.set_opt("taxTotal", value);
            } else {
                let v = value.ok_or(ReadError::npe())?;
                terms.push(
                    Obj::term(
                        if accounting { "BT-111" } else { "BT-110" },
                        format!("{} {}", v.to_plain_string(), java_null(a.0.attr("currencyID", Ws::Collapse))),
                        None,
                    )
                    .into(),
                );
            }
        }
        model.list_mut("additionalTerms").extend(terms);
        Ok(())
    }

    /// `readCrossIndustryInvoice`.
    pub fn read(&self, root: Node, w: &mut Warnings) -> R<Obj> {
        let mut model = Obj::new_invoice();
        model.set("edition", if self.d25a { "EN2026" } else { "EN2017" });
        let cii = J::of(root);
        let mut terms: Vec<Value> = Vec::new();
        let ctx = X(cii.c(RSM, "ExchangedDocumentContext"));
        if ctx.is_some() {
            let bp = ctx.all("BusinessProcessSpecifiedDocumentContextParameter");
            if !bp.is_empty() {
                let pc = model.obj_mut("processControl");
                set_and_add_repeated(bp.iter().map(|p| p.c("ID").tok()), "BT-23", |v| pc.set("businessProcessType", v), &mut terms);
            }
            let gl = ctx.all("GuidelineSpecifiedDocumentContextParameter");
            if !gl.is_empty() {
                let pc = model.obj_mut("processControl");
                set_and_add_repeated(gl.iter().map(|p| p.c("ID").tok()), "BT-24", |v| pc.set("specificationIdentifier", v), &mut terms);
            }
        }
        model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        let ed = X(cii.c(RSM, "ExchangedDocument"));
        if ed.is_some() {
            model.set_opt("number", ed.c("ID").tok());
            self.read_issue_date_time(ed.c("IssueDateTime"), &mut model, w);
            let type_code = ed.c("TypeCode").tok();
            model.set_opt("typeCode", type_code.clone());
            model.set("kind", document_kind(type_code.as_deref(), false, w));
            for n in ed.all("IncludedNote") {
                let mut note = Obj::new(Kind::InvoiceNote);
                if self.d25a {
                    set_and_add_repeated(n.all("SubjectCode").iter().map(|c| c.tok()), "BT-21", |v| note.set("subjectCode", v), &mut terms);
                } else {
                    note.set_opt("subjectCode", n.c("SubjectCode").tok());
                }
                note.set_opt("content", join_texts(&n.all("Content")));
                if note.has("content") || note.has("subjectCode") {
                    model.push("invoiceNotes", note);
                }
            }
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        }
        let scct = X(cii.c(RSM, "SupplyChainTradeTransaction"));
        if scct.is_none() {
            return Ok(model);
        }
        let hta = scct.c("ApplicableHeaderTradeAgreement");
        if hta.is_some() {
            if self.d25a {
                for id in hta.all("BuyerReferenceID") {
                    if let Some(v) = id.tok() {
                        model.push("buyerReferences", Obj::identifier(Some(v), id.attr("schemeID")));
                    }
                }
                if let Some(legacy) = hta.c("BuyerReference").text()
                    && !model.list("buyerReferences").iter().any(|i| i.as_obj().and_then(|o| o.str("value")) == Some(&legacy))
                {
                    model.push("buyerReferences", Obj::identifier(Some(legacy), None));
                }
            } else if let Some(br) = hta.c("BuyerReference").text() {
                model.push("buyerReferences", Obj::identifier(Some(br), None));
            }
            for (el, field) in [
                ("ContractReferencedDocument", "contractReference"),
                ("BuyerOrderReferencedDocument", "purchaseOrderReference"),
                ("SellerOrderReferencedDocument", "salesOrderReference"),
            ] {
                if hta.c(el).is_some() {
                    model.set_opt(field, hta.c(el).c("IssuerAssignedID").tok());
                }
            }
            let proj = hta.c("SpecifiedProcuringProject");
            if proj.is_some() {
                model.set_opt("projectReference", proj.c("ID").tok());
                if let Some(name) = proj.c("Name").text()
                    && model.str("projectReference") != Some(&name)
                    && name != "None"
                {
                    model.set("projectName", name);
                }
            }
            if hta.c("SellerTradeParty").is_some() {
                self.read_seller(hta.c("SellerTradeParty"), model.obj_mut("seller"));
            }
            if hta.c("BuyerTradeParty").is_some() {
                self.read_buyer(hta.c("BuyerTradeParty"), model.obj_mut("buyer"));
            }
            if hta.c("SellerTaxRepresentativeTradeParty").is_some() {
                let rep = self.read_tax_rep(hta.c("SellerTaxRepresentativeTradeParty"), &mut terms);
                model.set("sellerTaxRepresentative", rep);
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
            }
            let mut tender_ids = Vec::new();
            let mut object_ids = Vec::new();
            for rd in hta.all("AdditionalReferencedDocument") {
                let tc = rd.c("TypeCode").tok();
                if tc.as_deref() == Some("50") {
                    tender_ids.push(rd.c("IssuerAssignedID").tok());
                } else if tc.as_deref() == Some("130") {
                    let scheme = rd.c("ReferenceTypeCode").tok();
                    if let Some(v) = rd.c("IssuerAssignedID").tok() {
                        object_ids.push(Some(Obj::identifier(Some(v), scheme)));
                    }
                } else {
                    let doc = self.read_supporting_document(rd, &mut terms);
                    model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                    if !doc.supporting_document_is_empty() {
                        model.push("supportingDocuments", doc);
                    }
                }
            }
            set_and_add_repeated(tender_ids, "BT-17", |v| model.set("tenderOrLotReference", v), &mut terms);
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
            set_and_add_repeated(object_ids, "BT-18", |v| model.set("invoicedObjectIdentifier", v), &mut terms);
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
        }
        let htd = scct.c("ApplicableHeaderTradeDelivery");
        if htd.is_some() {
            for (el, field) in [
                ("ReceivingAdviceReferencedDocument", "receivingAdviceReference"),
                ("DespatchAdviceReferencedDocument", "despatchAdviceReference"),
                ("DeliveryNoteReferencedDocument", "deliveryNoteReference"),
            ] {
                if htd.c(el).is_some() {
                    model.set_opt(field, htd.c(el).c("IssuerAssignedID").tok());
                }
            }
            if htd.c("ShipToTradeParty").is_some() || htd.c("ActualDeliverySupplyChainEvent").is_some() {
                let mut di = Obj::new(Kind::DeliveryInformation);
                let ship_to = htd.c("ShipToTradeParty");
                if ship_to.is_some() {
                    di.set_opt("partyName", ship_to.c("Name").text());
                    let mut ids = Vec::new();
                    read_party_identifiers(ship_to, &mut ids);
                    set_and_add_repeated(ids.into_iter().map(Some), "BT-71", |v| di.set("locationIdentifier", v), &mut terms);
                    if ship_to.c("PostalTradeAddress").is_some() {
                        di.set("postalAddress", read_address(ship_to.c("PostalTradeAddress")));
                    }
                }
                let ev = htd.c("ActualDeliverySupplyChainEvent");
                if ev.is_some() {
                    di.set_opt("actualDeliveryDate", date_time(ev.c("OccurrenceDateTime"), "BT-72", &mut terms, w));
                }
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                if !di.delivery_is_empty() {
                    model.set("deliveryInformation", di);
                }
            }
        }
        let hts = scct.c("ApplicableHeaderTradeSettlement");
        if hts.is_some() {
            if hts.c("InvoiceCurrencyCode").is_some() {
                model.set_opt("currency", hts.c("InvoiceCurrencyCode").tok());
            }
            if hts.c("TaxCurrencyCode").is_some() {
                model.set_opt("vatAccountingCurrency", hts.c("TaxCurrencyCode").tok());
            }
            set_and_add_repeated(
                hts.all("ReceivableSpecifiedTradeAccountingAccount").iter().map(|a| a.c("ID").tok()),
                "BT-19",
                |v| model.set("buyerAccountingReference", v),
                &mut terms,
            );
            model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
            if hts.c("PayeeTradeParty").is_some() {
                let payee = self.read_payee(hts.c("PayeeTradeParty"), &mut terms);
                model.set("payee", payee);
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
            }
            let refs = if self.d25a { hts.all("InvoiceReferencedDocument") } else { vec![hts.c("InvoiceReferencedDocument")] };
            for rd in refs {
                if rd.is_none() {
                    continue;
                }
                let mut r = Obj::new(Kind::PrecedingInvoiceRef);
                r.set_opt("number", rd.c("IssuerAssignedID").tok());
                r.set_opt("issueDate", formatted_date_time(rd.c("FormattedIssueDateTime"), "BT-26", &mut terms, w));
                r.set_opt("typeCode", rd.c("TypeCode").tok());
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                if r.has("number") || r.has("issueDate") || r.has("typeCode") {
                    model.push("precedingInvoiceRefs", r);
                }
            }
            let ex = hts.c("InvoiceApplicableTradeCurrencyExchange");
            if ex.is_some() {
                if ex.c("ConversionRate").is_some() {
                    model.set_opt("vatExchangeRate", ex.c("ConversionRate").dec());
                }
                model.set_opt("vatExchangeRateTargetCurrency", ex.c("TargetCurrencyCode").tok());
                model.set_opt("vatExchangeRateSourceCurrency", ex.c("SourceCurrencyCode").tok());
            }
            if hts.c("BillingSpecifiedPeriod").is_some() {
                let p = read_period(hts.c("BillingSpecifiedPeriod"), "BT-73", "BT-74", &mut terms, w);
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                if !p.period_is_empty() {
                    model.set("invoicingPeriod", p);
                }
            }
            for tt in hts.all("ApplicableTradeTax") {
                let mut bd = Obj::new(Kind::VatBreakdown);
                set_and_add_repeated(amounts(&tt.all("BasisAmount")), "BT-116", |v| bd.set("taxableAmount", v), &mut terms);
                set_and_add_repeated(amounts(&tt.all("CalculatedAmount")), "BT-117", |v| bd.set("taxAmount", v), &mut terms);
                bd.set_opt("categoryCode", tt.c("CategoryCode").tok());
                if tt.c("RateApplicablePercent").is_some() {
                    bd.set_opt("rate", tt.c("RateApplicablePercent").dec());
                }
                bd.set_opt("exemptionReason", tt.c("ExemptionReason").text());
                bd.set_opt("exemptionReasonCode", tt.c("ExemptionReasonCode").tok());
                if let Some(c) = tt.c("CurrencyCode").tok()
                    && model.str("currency") != Some(&c)
                {
                    bd.set("currency", c);
                }
                if self.d25a {
                    bd.set_opt("goodsServicesCode", tt.c("SupplyTypeCode").tok());
                }
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                model.push("vatBreakdowns", bd);
                let vpd = date_only(tt.c("TaxPointDate"), "BT-7", &mut terms, w);
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                if let Some(d) = vpd {
                    match model.date("vatPointDate").copied() {
                        None => model.set("vatPointDate", d),
                        Some(e) if e != d => model.add_term("BT-7", d),
                        _ => {}
                    }
                }
                if let Some(code) = tt.c("DueDateTypeCode").tok() {
                    let mapped = format::due_date_type_code_cii_to_ubl(&code);
                    match model.str("vatPointDateCode").map(str::to_string) {
                        None => model.set("vatPointDateCode", mapped),
                        Some(e) if e != mapped => {
                            model.push("additionalTerms", Obj::term("BT-8", mapped, Some("vatpointdate")))
                        }
                        _ => {}
                    }
                }
            }
            for ac in hts.all("SpecifiedTradeAllowanceCharge") {
                if ac.c("ChargeIndicator").indicator() {
                    let c = self.read_doc_charge(ac, &mut terms)?;
                    model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                    model.push("documentCharges", c);
                } else {
                    let a = self.read_doc_allowance(ac, &mut terms)?;
                    model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                    model.push("documentAllowances", a);
                }
            }
            self.read_payment_instructions(hts, &mut model, w);
            for fa in hts.all("SpecifiedFinancialAdjustment") {
                let mut tpc = Obj::new(Kind::ThirdPartyCharge);
                set_and_add_repeated(amounts(&fa.all("ActualAmount")), "BT-179", |v| tpc.set("amount", v), &mut terms);
                model.list_mut("additionalTerms").extend(std::mem::take(&mut terms));
                tpc.set_opt("specification", join_texts(&fa.all("Reason")));
                if tpc.has("amount") || tpc.has("specification") {
                    model.obj_mut("documentTotals").push("thirdPartyCharges", tpc);
                }
            }
            let ms = hts.c("SpecifiedTradeSettlementHeaderMonetarySummation");
            if ms.is_some() {
                self.read_totals(ms, &mut model)?;
            }
        }
        for l in scct.all("IncludedSupplyChainTradeLineItem") {
            let line = self.read_line(l, w)?;
            model.push("lines", line);
        }
        Ok(model)
    }

    fn read_issue_date_time(&self, dt: X, model: &mut Obj, w: &mut Warnings) {
        let s = dt.0.c(UDT, "DateTimeString");
        if dt.is_none() || s.is_none() {
            return;
        }
        let format = s.attr("format", Ws::Keep);
        if str_opt(format.clone()).as_deref() == Some(FORMAT_CODE_DATE_TIME) {
            let value = str_opt(s.value(Ws::Keep));
            match value.as_deref().and_then(parse_208) {
                None => {
                    w.warn("Could not parse the invoice issue date and time".to_string());
                    if let Some(v) = value {
                        model.add_term("BT-2", v);
                    }
                }
                Some((d, t)) => {
                    model.set("issueDate", d);
                    model.set("issueTime", Value::Time(t));
                }
            }
        } else {
            let mut terms = Vec::new();
            let d = parse_formatted_date_t(s.value(Ws::Keep), format, "BT-2", &mut terms, w);
            model.set_opt("issueDate", d);
            model.list_mut("additionalTerms").extend(terms);
        }
    }
}

fn java_null(s: Option<String>) -> String {
    s.unwrap_or_else(|| "null".to_string())
}

/// `isVatAccountingAmount`.
pub fn is_vat_accounting_amount(invoice: Option<&str>, accounting: Option<&str>, amount: Option<&str>) -> bool {
    accounting.is_some() && accounting == amount && accounting != invoice
}

/// `PhloxReaderHelper.getDocumentKind`.
pub fn document_kind(type_code: Option<&str>, default_credit_note: bool, w: &mut Warnings) -> &'static str {
    let default = if default_credit_note { "CREDIT_NOTE" } else { "INVOICE" };
    let Some(code) = type_code.filter(|c| !c.is_empty()) else { return default };
    match format::invoice_type_code(code) {
        Some(true) => "CREDIT_NOTE",
        Some(false) => "INVOICE",
        None => {
            w.warn(format!("Unknown BT-3 invoice type code '{code}'"));
            default
        }
    }
}

/// `PhloxReaderHelper.addCreditorIDs`.
pub fn add_creditor_ids(ids: Vec<Option<String>>, direct_debit_means: bool, pi: &mut Obj) {
    let mut first = true;
    for id in ids.into_iter().flatten() {
        if first && (direct_debit_means || pi.has("directDebit")) {
            if !pi.has("directDebit") {
                pi.set("directDebit", Obj::new(Kind::DirectDebit));
            }
            pi.obj_mut("directDebit").set("bankAssignedCreditorID", id);
        } else {
            pi.add_term("BT-90", id);
        }
        first = false;
    }
}

/// Reads a CII invoice of either edition.
pub fn read(root: Node, d25a: bool, w: &mut Warnings) -> R<Obj> {
    CiiReader { d25a }.read(root, w)
}
