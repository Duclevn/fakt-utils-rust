//! CII D16B to UBL 2.1: a port of `CIID16BToUBL21Converter`, `AbstractCIIToUBL2017Converter` and
//! `AbstractCIIToUBLConverterBase` of en16931-cii2ubl 4.0.3, with its default settings.
//!
//! The CII is read through [`X`] with the JAXB adapters of the CII D16B schema (`xsd:token` values
//! collapsed, `xsd:string` ones as they are); the UBL is built in the converter's order and put in
//! schema order by [`super::jaxb::write`].

use super::codes;
use super::jaxb::text_element;
use super::jaxb_in::{encode_base64, X};
use crate::date::Date;
use crate::decimal::Decimal;
use crate::dom::{Attr, Element, Node};

pub const CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
pub const CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
pub const CEC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2";
pub const INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
pub const CREDIT_NOTE: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";

const VAT_SCHEME: &str = "VAT";
const CARD_ACCOUNT_NETWORK_ID: &str = "mapped-from-cii";

/// The namespaces JAXB declares on the UBL root, in its order.
pub fn namespaces(credit: bool) -> [(&'static str, &'static str); 4] {
    [("", if credit { CREDIT_NOTE } else { INVOICE }), ("cac", CAC), ("cec", CEC), ("cbc", CBC)]
}

/// One entry of ph's `ErrorList`.
#[derive(Debug, Clone)]
pub struct ConversionError {
    pub level: &'static str,
    pub field: Option<String>,
    pub text: String,
}

impl ConversionError {
    pub fn is_error(&self) -> bool {
        matches!(self.level, "ERROR" | "FATAL_ERROR")
    }
}

#[derive(Default)]
pub struct Errors(pub Vec<ConversionError>);

impl Errors {
    fn add(&mut self, level: &'static str, field: Option<&[&str]>, text: String) {
        self.0.push(ConversionError { level, field: field.map(|p| p.join("/")), text });
    }

    fn error(&mut self, text: String) {
        self.add("ERROR", None, text);
    }

    fn warn(&mut self, text: String) {
        self.add("WARN", None, text);
    }

    pub fn has_error(&self) -> bool {
        self.0.iter().any(ConversionError::is_error)
    }

    /// `ErrorList.toString ()`, with the identity hash of each entry as zeros.
    pub fn render(&self) -> String {
        let items: Vec<String> = self
            .0
            .iter()
            .map(|e| {
                let field = e.field.as_ref().map(|f| format!("ErrorFieldName={f}; ")).unwrap_or_default();
                format!("[SingleError@0x00000000: ErrorLevel={}; {field}ErrorLocation=[]; ErrorText=[Text={}]]", e.level, e.text)
            })
            .collect();
        format!("[{}]", items.join(", "))
    }
}

fn cac(local: &str) -> Element {
    Element::new(CAC, &format!("cac:{local}"))
}

fn cbc(local: &str, value: &str) -> Element {
    text_element(CBC, &format!("cbc:{local}"), value)
}

/// A `cbc:` element of a convenience setter that may get `null`: the element is made even then.
fn cbc_opt(local: &str, value: Option<&str>) -> Element {
    match value {
        Some(v) => cbc(local, v),
        None => Element::new(CBC, &format!("cbc:{local}")),
    }
}

fn set(parent: &mut Element, child: Element) {
    let q = child.qname();
    if let Some(i) = parent.children.iter().position(|n| matches!(n, Node::Element(e) if e.qname() == q)) {
        parent.children[i] = Node::Element(child);
    } else {
        parent.children.push(Node::Element(child));
    }
}

fn set_opt(parent: &mut Element, child: Option<Element>, qname: &str) {
    match child {
        Some(c) => set(parent, c),
        None => remove(parent, qname),
    }
}

fn remove(parent: &mut Element, qname: &str) {
    parent.children.retain(|n| !matches!(n, Node::Element(e) if e.qname() == qname));
}

fn add(parent: &mut Element, child: Element) {
    parent.children.push(Node::Element(child));
}

fn get<'e>(parent: &'e Element, qname: &str) -> Option<&'e Element> {
    parent.child_elements().find(|e| e.qname() == qname)
}

fn get_mut<'e>(parent: &'e mut Element, qname: &str) -> Option<&'e mut Element> {
    parent.child_elements_mut().find(|e| e.qname() == qname)
}

fn has(parent: &Element, qname: &str) -> bool {
    get(parent, qname).is_some()
}

fn value_of(e: &Element) -> Option<String> {
    e.children.iter().find_map(|n| if let Node::Text(t) = n { Some(t.clone()) } else { None })
}

fn not_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

fn attr_if(e: &mut Element, name: &str, value: Option<String>) {
    if let Some(v) = value {
        e.attributes.retain(|a| a.local != name);
        e.attributes.push(Attr::plain(name, &v));
    }
}

fn date_text(d: &Date) -> String {
    d.to_string()
}

fn dec_text(d: &Decimal) -> String {
    d.to_plain_string()
}

/// Values of `xsd:token` in CII: collapsed by JAXB.
trait Cii {
    fn tok(self) -> Option<String>;
}

impl Cii for X<'_> {
    fn tok(self) -> Option<String> {
        self.raw().map(|s| super::jaxb_in::collapse(&s))
    }
}

/// `copyID`.
fn copy_id(x: X, qname_local: &str) -> Option<Element> {
    x.element()?;
    let v = x.tok()?;
    if v.is_empty() {
        return None;
    }
    let mut e = cbc(qname_local, &v);
    attr_if(&mut e, "schemeID", x.attr_token("schemeID"));
    attr_if(&mut e, "schemeName", x.attr_raw("schemeName"));
    attr_if(&mut e, "schemeAgencyID", x.attr_token("schemeAgencyID"));
    attr_if(&mut e, "schemeAgencyName", x.attr_raw("schemeAgencyName"));
    attr_if(&mut e, "schemeVersionID", x.attr_token("schemeVersionID"));
    attr_if(&mut e, "schemeDataURI", x.attr_raw("schemeDataURI"));
    attr_if(&mut e, "schemeURI", x.attr_raw("schemeURI"));
    Some(e)
}

/// `copyName`.
fn copy_name(x: X, local: &str) -> Option<Element> {
    x.element()?;
    let v = x.text()?;
    if v.is_empty() {
        return None;
    }
    let mut e = cbc(local, &v);
    attr_if(&mut e, "languageID", x.attr_token("languageID"));
    attr_if(&mut e, "languageLocaleID", x.attr_token("languageLocaleID"));
    Some(e)
}

/// `copyCode`.
fn copy_code(x: X, local: &str) -> Option<Element> {
    x.element()?;
    let v = x.tok()?;
    if v.is_empty() {
        return None;
    }
    let mut e = cbc(local, &v);
    attr_if(&mut e, "listID", x.attr_token("listID"));
    attr_if(&mut e, "listAgencyID", x.attr_token("listAgencyID"));
    attr_if(&mut e, "listAgencyName", x.attr_raw("listAgencyName"));
    attr_if(&mut e, "listName", x.attr_raw("listName"));
    attr_if(&mut e, "listVersionID", x.attr_token("listVersionID"));
    attr_if(&mut e, "name", x.attr_raw("name"));
    attr_if(&mut e, "languageID", x.attr_token("languageID"));
    attr_if(&mut e, "listURI", x.attr_raw("listURI"));
    attr_if(&mut e, "listSchemeURI", x.attr_raw("listSchemeURI"));
    Some(e)
}

/// `copyQuantity`.
fn copy_quantity(x: X, local: &str) -> Option<Element> {
    x.element()?;
    let v = x.dec()?;
    let mut e = cbc(local, &dec_text(&v.strip_trailing_zeros()));
    attr_if(&mut e, "unitCode", x.attr_token("unitCode"));
    attr_if(&mut e, "unitCodeListID", x.attr_token("unitCodeListID"));
    attr_if(&mut e, "unitCodeListAgencyID", x.attr_token("unitCodeListAgencyID"));
    attr_if(&mut e, "unitCodeListAgencyName", x.attr_raw("unitCodeListAgencyName"));
    Some(e)
}

/// `copyAmount`.
fn copy_amount(x: X, local: &str, default_currency: Option<&str>) -> Option<Element> {
    x.element()?;
    let v = x.dec()?;
    let mut e = cbc(local, &dec_text(&v.strip_trailing_zeros()));
    let currency = x.attr_token("currencyID");
    let currency = match currency {
        Some(c) if !c.is_empty() => Some(c),
        _ => default_currency.map(str::to_string),
    };
    attr_if(&mut e, "currencyID", currency);
    attr_if(&mut e, "currencyCodeListVersionID", x.attr_token("currencyCodeListVersionID"));
    Some(e)
}

/// `EEN16931DateFormatCode.parseLocalDate` for the formats the code list has.
fn parse_date_in_format(s: &str, format: &str) -> Option<Date> {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !digits(s) {
        // Only 208 has a sign.
        if format != "208" {
            return None;
        }
    }
    let num = |a: usize, b: usize| s.get(a..b).and_then(|t| t.parse::<i32>().ok());
    let resolve = |y: i32, m: i32, d: i32| -> Option<Date> {
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        let mut day = d as u32;
        while day > 28 && Date::new(y, m as u32, day).is_none() {
            day -= 1;
        }
        Date::new(y, m as u32, day)
    };
    match format {
        "102" if s.len() == 8 => resolve(num(0, 4)?, num(4, 6)?, num(6, 8)?),
        "4" if s.len() == 8 => resolve(num(4, 8)?, num(2, 4)?, num(0, 2)?),
        "2" if s.len() == 6 => resolve(2000 + num(4, 6)?, num(2, 4)?, num(0, 2)?),
        "3" if s.len() == 6 => resolve(2000 + num(4, 6)?, num(0, 2)?, num(2, 4)?),
        "101" if s.len() == 6 => resolve(2000 + num(0, 2)?, num(2, 4)?, num(4, 6)?),
        "105" if s.len() == 5 => {
            let (y, doy) = (2000 + num(0, 2)?, num(2, 5)?);
            let first = Date::new(y, 1, 1)?;
            let leap = Date::new(y, 2, 29).is_some();
            if doy < 1 || doy > if leap { 366 } else { 365 } {
                return None;
            }
            Some(first.plus_days(doy as i64 - 1))
        }
        "208" if s.len() == 19 && digits(&s[..14]) && matches!(&s[14..15], "+" | "-") && digits(&s[15..]) => {
            resolve(num(0, 4)?, num(4, 6)?, num(6, 8)?)
        }
        _ => None,
    }
}

/// `parseDate (value, format, errors)` of the base converter.
fn parse_date_value(value: Option<&str>, format: Option<&str>, errors: &mut Errors) -> Option<Date> {
    let value = value.filter(|v| !v.is_empty())?;
    let f = match format {
        None | Some("") => "102",
        Some(f @ ("102" | "2" | "3" | "4" | "101" | "103" | "105" | "208")) => f,
        Some(other) => {
            errors.error(format!("Unsupported date format '{other}'"));
            return None;
        }
    };
    let d = if f == "103" { None } else { parse_date_in_format(value, f) };
    if d.is_none() {
        errors.error(format!("Failed to parse the date '{value}' using format '{f}'"));
    }
    d
}

/// `parseDate` of a `DateTimeString`/`DateString` element.
fn parse_date(x: X, errors: &mut Errors) -> Option<Date> {
    x.element()?;
    parse_date_value(x.text().as_deref(), x.attr_raw("format").as_deref(), errors)
}

/// `parseIndicator`: `Some(true|false)`, `None` for undefined.
fn parse_indicator(indicator: X, errors: &mut Errors) -> Result<Option<bool>, String> {
    if indicator.is_none() {
        return Ok(None);
    }
    if let Some(b) = indicator.c("Indicator").boolean() {
        return Ok(Some(b));
    }
    let s = indicator.c("IndicatorString");
    if s.is_some() {
        return Ok(match s.text().as_deref() {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => {
                errors.error("Failed to parse the indicator value '".to_string() + "IndicatorType" + "' to a boolean value.");
                None
            }
        });
    }
    Err("Indicator has neither string nor boolean".into())
}

fn is_usable_global_id(value: Option<&str>, scheme: Option<&str>) -> bool {
    match (value, scheme) {
        (Some(v), Some(s)) if !v.is_empty() && !s.is_empty() => s != codes::CREDITOR_REFERENCE_SCHEME_ID,
        _ => false,
    }
}

fn usable_global_ids(party: X) -> Vec<X> {
    party.all("GlobalID").into_iter().filter(|g| is_usable_global_id(g.tok().as_deref(), g.attr_token("schemeID").as_deref())).collect()
}

/// The identity of a UBL identifier for `EqualsHelper.equals`: value and every attribute.
fn id_key(e: &Element) -> (Option<String>, Vec<(String, String)>) {
    let mut attrs: Vec<(String, String)> = e.attributes.iter().map(|a| (a.local.clone(), a.value.clone())).collect();
    attrs.sort();
    (value_of(e), attrs)
}

fn extract_first_party_id(party: X) -> Option<Element> {
    let id = if !usable_global_ids(party).is_empty() {
        usable_global_ids(party).into_iter().next()
    } else if party.has("ID") {
        Some(party.c("ID"))
    } else {
        None
    };
    id.and_then(|i| copy_id(i, "ID"))
}

fn add_party_id(id: Option<Element>, party: &mut Element) {
    let Some(id) = id else { return };
    let key = id_key(&id);
    let exists = party
        .child_elements()
        .filter(|c| c.qname() == "cac:PartyIdentification")
        .any(|pi| get(pi, "cbc:ID").is_some_and(|i| id_key(i) == key));
    if !exists {
        let mut pi = cac("PartyIdentification");
        set(&mut pi, id);
        add(party, pi);
    }
}

fn convert_postal_address(local: &str, a: X) -> Element {
    let mut ret = cac(local);
    if let Some(v) = not_empty(a.c("LineOne").text().as_deref()) {
        set(&mut ret, cbc("StreetName", v));
    }
    if let Some(v) = not_empty(a.c("LineTwo").text().as_deref()) {
        set(&mut ret, cbc("AdditionalStreetName", v));
    }
    if let Some(v) = not_empty(a.c("LineThree").text().as_deref()) {
        let mut line = cac("AddressLine");
        set(&mut line, cbc("Line", v));
        add(&mut ret, line);
    }
    if let Some(v) = not_empty(a.c("CityName").text().as_deref()) {
        set(&mut ret, cbc("CityName", v));
    }
    if let Some(v) = not_empty(a.c("PostcodeCode").tok().as_deref()) {
        set(&mut ret, cbc("PostalZone", v));
    }
    if a.has("CountrySubDivisionName") {
        set(&mut ret, cbc_opt("CountrySubentity", a.c("CountrySubDivisionName").text().as_deref()));
    }
    if let Some(v) = not_empty(a.c("CountryID").tok().as_deref()) {
        let mut c = cac("Country");
        set(&mut c, cbc("IdentificationCode", v));
        set(&mut ret, c);
    }
    ret
}

fn convert_party(p: X, multi_id: bool, use_legal_entity_name: bool) -> Element {
    let mut ret = cac("Party");
    if p.has("URIUniversalCommunication") {
        set_opt(&mut ret, copy_id(p.c("URIUniversalCommunication").c("URIID"), "EndpointID"), "cbc:EndpointID");
    }
    if multi_id {
        if !usable_global_ids(p).is_empty() {
            for g in usable_global_ids(p) {
                add_party_id(copy_id(g, "ID"), &mut ret);
            }
        } else {
            for i in p.all("ID") {
                add_party_id(copy_id(i, "ID"), &mut ret);
            }
        }
    } else {
        add_party_id(extract_first_party_id(p), &mut ret);
    }
    let name = p.c("Name");
    if name.is_some() && not_empty(name.text().as_deref()).is_some() {
        if use_legal_entity_name {
            let mut le = cac("PartyLegalEntity");
            set(&mut le, cbc("RegistrationName", &name.text().unwrap_or_default()));
            add(&mut ret, le);
        } else if let Some(n) = copy_name(name, "Name") {
            let mut pn = cac("PartyName");
            set(&mut pn, n);
            add(&mut ret, pn);
        }
    }
    if p.c("PostalTradeAddress").is_some() {
        set(&mut ret, convert_postal_address("PostalAddress", p.c("PostalTradeAddress")));
    }
    ret
}

fn convert_party_tax_scheme(reg: X) -> Option<Element> {
    let id = reg.c("ID");
    id.element()?;
    let mut ts = cac("PartyTaxScheme");
    set(&mut ts, cbc_opt("CompanyID", id.tok().as_deref()));
    let scheme = match id.attr_token("schemeID") {
        Some(s) if !s.is_empty() && s != "VA" => s,
        _ => VAT_SCHEME.to_string(),
    };
    let mut tax = cac("TaxScheme");
    set(&mut tax, cbc("ID", &scheme));
    set(&mut ts, tax);
    Some(ts)
}

fn convert_party_legal_entity(tp: X, party: &mut Element) {
    let existing = has(party, "cac:PartyLegalEntity");
    let mut le = match get(party, "cac:PartyLegalEntity") {
        Some(e) => e.clone(),
        None => cac("PartyLegalEntity"),
    };
    let slo = tp.c("SpecifiedLegalOrganization");
    if slo.is_some() {
        if let Some(v) = not_empty(slo.c("TradingBusinessName").text().as_deref()) {
            let mut pn = cac("PartyName");
            set(&mut pn, cbc("Name", v));
            add(party, pn);
        }
        set_opt(&mut le, copy_id(slo.c("ID"), "CompanyID"), "cbc:CompanyID");
    }
    for d in tp.all("Description") {
        if let Some(v) = not_empty(d.text().as_deref()) {
            set(&mut le, cbc("CompanyLegalForm", v));
            break;
        }
    }
    if !has(&le, "cbc:RegistrationName") && !has(party, "cac:PartyName")
        && let Some(v) = not_empty(tp.c("Name").text().as_deref())
    {
        set(&mut le, cbc("RegistrationName", v));
    }
    if existing {
        if let Some(i) = party.children.iter().position(|n| matches!(n, Node::Element(e) if e.qname() == "cac:PartyLegalEntity")) {
            party.children[i] = Node::Element(le);
        }
    } else if has(&le, "cbc:RegistrationName") || has(&le, "cbc:CompanyID") || has(&le, "cbc:CompanyLegalForm") {
        add(party, le);
    }
}

fn convert_contact(tp: X) -> Option<Element> {
    if !tp.has("DefinedTradeContact") {
        return None;
    }
    let dtc = tp.c("DefinedTradeContact");
    let mut c = cac("Contact");
    match copy_name(dtc.c("PersonName"), "Name") {
        Some(n) => set(&mut c, n),
        None => {
            if let Some(n) = copy_name(dtc.c("DepartmentName"), "Name") {
                set(&mut c, n);
            }
        }
    }
    let tel = dtc.c("TelephoneUniversalCommunication");
    if tel.is_some()
        && let Some(v) = not_empty(tel.c("CompleteNumber").text().as_deref())
    {
        set(&mut c, cbc("Telephone", v));
    }
    let mail = dtc.c("EmailURIUniversalCommunication");
    if mail.is_some()
        && let Some(v) = not_empty(mail.c("URIID").tok().as_deref())
    {
        set(&mut c, cbc("ElectronicMail", v));
    }
    if !has(&c, "cbc:Name") && !has(&c, "cbc:Telephone") && !has(&c, "cbc:ElectronicMail") {
        return None;
    }
    Some(c)
}

fn copy_note(n: X) -> Option<Element> {
    n.element()?;
    let mut sb = String::new();
    if let Some(code) = not_empty(n.c("SubjectCode").tok().as_deref()) {
        sb.push('#');
        sb.push_str(code);
        sb.push('#');
    }
    let mut first = true;
    for t in n.all("Content") {
        if !sb.is_empty() && !first {
            sb.push('\n');
        }
        match t.text() {
            Some(v) => sb.push_str(&v),
            None => sb.push_str("null"),
        }
        first = false;
    }
    Some(cbc("Note", &sb))
}

fn convert_document_reference(local: &str, rd: X, errors: &mut Errors) -> Option<Element> {
    rd.element()?;
    let id = rd.c("IssuerAssignedID").tok();
    let id = not_empty(id.as_deref())?;
    let mut ret = cac(local);
    let mut id_e = cbc("ID", id);
    attr_if(&mut id_e, "schemeID", rd.c("ReferenceTypeCode").tok());
    set(&mut ret, id_e);
    let type_code = rd.c("TypeCode").tok();
    if codes::is_valid_document_reference_type_code(type_code.as_deref()) {
        set(&mut ret, cbc_opt("DocumentTypeCode", type_code.as_deref()));
    }
    let fdt = rd.c("FormattedIssueDateTime");
    if fdt.is_some() {
        let d = parse_date(fdt.c("DateTimeString"), errors);
        set(&mut ret, cbc_opt("IssueDate", d.map(|d| date_text(&d)).as_deref()));
    }
    for item in rd.all("Name") {
        let mut dd = cbc_opt("DocumentDescription", item.text().as_deref());
        attr_if(&mut dd, "languageID", item.attr_token("languageID"));
        attr_if(&mut dd, "languageLocaleID", item.attr_token("languageLocaleID"));
        add(&mut ret, dd);
    }
    if rd.has("AttachmentBinaryObject") {
        let bin = rd.c("AttachmentBinaryObject");
        let mut att = cac("Attachment");
        let mut emb = match bin.base64() {
            Some(bytes) => cbc("EmbeddedDocumentBinaryObject", &encode_base64(&bytes)),
            None => cbc_opt("EmbeddedDocumentBinaryObject", None),
        };
        attr_if(&mut emb, "mimeCode", bin.attr_token("mimeCode"));
        attr_if(&mut emb, "filename", bin.attr_raw("filename"));
        set(&mut att, emb);
        set(&mut ret, att);
    }
    if let Some(uri) = not_empty(rd.c("URIID").tok().as_deref()) {
        if !has(&ret, "cac:Attachment") {
            set(&mut ret, cac("Attachment"));
        }
        let att = get_mut(&mut ret, "cac:Attachment").expect("just set");
        let mut ext = cac("ExternalReference");
        set(&mut ext, cbc("URI", uri));
        set(att, ext);
    }
    Some(ret)
}

/// `_copyAllowanceCharge`.
fn copy_allowance_charge(ac: X, out: &mut Element, default_currency: Option<&str>) {
    if let Some(v) = not_empty(ac.c("ReasonCode").tok().as_deref()) {
        set(out, cbc("AllowanceChargeReasonCode", v));
    }
    if ac.c("Reason").is_some() {
        add(out, cbc_opt("AllowanceChargeReason", ac.c("Reason").text().as_deref()));
    }
    if ac.c("CalculationPercent").is_some() {
        set(out, cbc_opt("MultiplierFactorNumeric", ac.c("CalculationPercent").dec().map(|d| dec_text(&d)).as_deref()));
    }
    if ac.has("ActualAmount") {
        set_opt(out, copy_amount(ac.c("ActualAmount"), "Amount", default_currency), "cbc:Amount");
    }
    set_opt(out, copy_amount(ac.c("BasisAmount"), "BaseAmount", default_currency), "cbc:BaseAmount");
    for tt in ac.all("CategoryTradeTax") {
        let mut cat = cac("TaxCategory");
        set(&mut cat, cbc_opt("ID", tt.c("CategoryCode").tok().as_deref()));
        if let Some(p) = tt.c("RateApplicablePercent").dec() {
            set(&mut cat, cbc("Percent", &dec_text(&p.strip_trailing_zeros())));
        }
        let mut scheme = cac("TaxScheme");
        set(&mut scheme, cbc("ID", VAT_SCHEME));
        set(&mut cat, scheme);
        add(out, cat);
    }
}

struct PaymentMeansOutcome {
    means: Option<Element>,
    seller_id: Option<Element>,
}

fn convert_payment_means(settlement: X, pm: X, errors: &mut Errors) -> PaymentMeansOutcome {
    let type_code = pm.c("TypeCode").tok();
    let tc = type_code.as_deref();
    let mut ret = cac("PaymentMeans");
    let mut code = cbc_opt("PaymentMeansCode", tc);
    if pm.has("Information") {
        attr_if(&mut code, "name", pm.c("Information").text());
    }
    set(&mut ret, code);
    for r in settlement.all("PaymentReference") {
        add(&mut ret, cbc_opt("PaymentID", r.text().as_deref()));
    }
    let payee_account = pm.c("PayeePartyCreditorFinancialAccount");
    let is_bg17 = payee_account.is_some()
        && (codes::is_payment_means_code_credit_transfer(tc)
            || not_empty(payee_account.c("IBANID").tok().as_deref()).is_some()
            || not_empty(payee_account.c("ProprietaryID").tok().as_deref()).is_some());
    if is_bg17 {
        let mut fa = cac("PayeeFinancialAccount");
        let id = copy_id(payee_account.c("IBANID"), "ID").or_else(|| copy_id(payee_account.c("ProprietaryID"), "ID"));
        set_opt(&mut fa, id, "cbc:ID");
        set_opt(&mut fa, copy_name(payee_account.c("AccountName"), "Name"), "cbc:Name");
        let institution = pm.c("PayeeSpecifiedCreditorFinancialInstitution");
        if institution.is_some()
            && let Some(bic) = copy_id(institution.c("BICID"), "ID")
        {
            let mut branch = cac("FinancialInstitutionBranch");
            set(&mut branch, bic);
            set(&mut fa, branch);
        }
        set(&mut ret, fa);
    }
    let is_bg18 = codes::is_payment_means_code_payment_card(tc);
    if is_bg18 {
        let card = pm.c("ApplicableTradeSettlementFinancialCard");
        if card.is_none() {
            errors.warn(
                "The element 'ApplicableTradeSettlementFinancialCard' is missing for Payment Card Information - skipping BG-18 in the UBL output".into(),
            );
        } else {
            let mut ca = cac("CardAccount");
            let pan = copy_id(card.c("ID"), "PrimaryAccountNumberID");
            let pan_value = pan.as_ref().and_then(value_of);
            set_opt(&mut ca, pan, "cbc:PrimaryAccountNumberID");
            set(&mut ca, cbc("NetworkID", CARD_ACCOUNT_NETWORK_ID));
            if let Some(v) = not_empty(card.c("CardholderName").text().as_deref()) {
                set(&mut ca, cbc("HolderName", v));
            }
            if not_empty(pan_value.as_deref()).is_none() {
                errors.error("The Payment card primary account number is missing".into());
            } else {
                set(&mut ret, ca);
            }
        }
    }
    let mut seller_id = None;
    let is_bg19 = codes::is_payment_means_code_direct_debit(tc);
    if is_bg19 {
        let mut mandate = cac("PaymentMandate");
        for terms in settlement.all("SpecifiedTradePaymentTerms") {
            if terms.has("DirectDebitMandateID") {
                let id = copy_id(terms.c("DirectDebitMandateID"), "ID");
                let found = id.is_some();
                set_opt(&mut mandate, id, "cbc:ID");
                if found {
                    break;
                }
            }
        }
        let creditor = settlement.c("CreditorReferenceID");
        if creditor.is_some()
            && let Some(mut id) = copy_id(creditor, "ID")
        {
            attr_if(&mut id, "schemeID", Some(codes::CREDITOR_REFERENCE_SCHEME_ID.to_string()));
            seller_id = Some(id);
        }
        let mut fa = cac("PayerFinancialAccount");
        let account = pm.c("PayerPartyDebtorFinancialAccount");
        if account.is_some() {
            set_opt(&mut fa, copy_id(account.c("IBANID"), "ID"), "cbc:ID");
        }
        let institution = pm.c("PayerSpecifiedDebtorFinancialInstitution");
        if institution.is_some()
            && let Some(bic) = copy_id(institution.c("BICID"), "ID")
        {
            let mut branch = cac("FinancialInstitutionBranch");
            set(&mut branch, bic);
            set(&mut fa, branch);
        }
        if has(&fa, "cbc:ID") || has(&fa, "cac:FinancialInstitutionBranch") {
            set(&mut mandate, fa);
        }
        set(&mut ret, mandate);
    }
    // isPaymentMeansCodeOtherKnown is always true.
    PaymentMeansOutcome { means: Some(ret), seller_id }
}

fn create_order_ref(buyer: X, seller: X) -> Option<Element> {
    let mut id: Option<Option<String>> = None;
    if buyer.is_some() {
        id = Some(buyer.c("IssuerAssignedID").tok());
    }
    let mut sales: Option<String> = None;
    if seller.is_some() {
        if id.as_ref().and_then(|v| v.as_ref()).is_none() {
            id = Some(Some(codes::MISSING_VALUE_PLACEHOLDER.to_string()));
        }
        if let Some(v) = not_empty(seller.c("IssuerAssignedID").tok().as_deref()) {
            sales = Some(v.to_string());
        }
    }
    let id_value = id.as_ref().and_then(|v| v.clone());
    if not_empty(id_value.as_deref()).is_none() && not_empty(sales.as_deref()).is_none() {
        return None;
    }
    let mut r = cac("OrderReference");
    if let Some(i) = id {
        set(&mut r, cbc_opt("ID", i.as_deref()));
    }
    if let Some(s) = sales {
        set(&mut r, cbc("SalesOrderID", &s));
    }
    Some(r)
}

/// `swapQuantityAndPriceIfNeeded`: the new quantity and price, where they change.
fn swap_quantity_and_price(negative_line: bool, quantity: Decimal, price: Option<Decimal>, errors: &mut Errors) -> (Option<Decimal>, Option<Decimal>) {
    let q = quantity.to_plain_string();
    if negative_line {
        let neg_quantity = quantity.signum() < 0;
        match price {
            Some(p) => {
                let neg_price = p.signum() < 0;
                if neg_quantity == neg_price {
                    errors.warn(format!("A negative line extension amount with quantity {q} and price {} looks interesting.", p.to_plain_string()));
                } else if neg_price {
                    return (Some(quantity.negate()), Some(p.negate()));
                }
            }
            None => {
                if !neg_quantity {
                    errors.warn(format!("A negative line extension amount with quantity {q} looks interesting."));
                }
            }
        }
    } else {
        let neg_quantity = quantity.signum() < 0;
        match price {
            Some(p) => {
                let neg_price = p.signum() < 0;
                if neg_quantity && neg_price {
                    return (Some(quantity.negate()), Some(p.negate()));
                } else if neg_quantity || neg_price {
                    errors.warn(format!("A positive line extension amount with quantity {q} and price {} looks interesting.", p.to_plain_string()));
                }
            }
            None => {
                if neg_quantity {
                    errors.warn(format!("A positive line extension amount with quantity {q} looks interesting."));
                }
            }
        }
    }
    (None, None)
}

fn set_value(e: &mut Element, value: &str) {
    e.children.retain(|n| !matches!(n, Node::Text(_)));
    e.children.push(Node::Text(value.to_string()));
}

/// `isInvoiceType`: `Some(true)` for an invoice, `Some(false)` for a credit note.
fn is_invoice_type(cii: X, errors: &mut Errors) -> Option<bool> {
    let type_code = cii.c("ExchangedDocument").c("TypeCode").tok();
    let real = type_code.as_deref().map(str::trim);
    if codes::is_invoice_type_code(real) {
        return Some(true);
    }
    if codes::is_credit_note_type_code(real) {
        return Some(false);
    }
    let due = cii.c("SupplyChainTradeTransaction").c("ApplicableHeaderTradeSettlement").c("SpecifiedTradeSettlementHeaderMonetarySummation").c("DuePayableAmount");
    if due.is_some() {
        return Some(due.dec().is_some_and(|d| d.signum() >= 0));
    }
    errors.warn(format!(
        "Could not determine, if the provided CII document is an Invoice or a CreditNote. TypeCode is '{}'; DuePayable is null",
        real.unwrap_or("null")
    ));
    None
}

/// The UBL of a CII document: `Ok(None)` where the converter gives none.
pub fn convert(root: &Element, errors: &mut Errors) -> Result<Option<(Element, bool)>, String> {
    let cii = X::of(root);
    let invoice = is_invoice_type(cii, errors).unwrap_or(true);
    let credit = !invoice;
    Ok(convert_document(cii, credit, errors)?.map(|e| (e, credit)))
}

fn convert_document(cii: X, credit: bool, errors: &mut Errors) -> Result<Option<Element>, String> {
    let ed = cii.c("ExchangedDocument");
    let sctt = cii.c("SupplyChainTradeTransaction");
    if sctt.is_none() {
        return Ok(None);
    }
    let agreement = sctt.c("ApplicableHeaderTradeAgreement");
    let delivery = sctt.c("ApplicableHeaderTradeDelivery");
    let settlement = sctt.c("ApplicableHeaderTradeSettlement");
    if agreement.is_none() || delivery.is_none() || settlement.is_none() {
        return Ok(None);
    }
    let (root_name, root_ns) = if credit { ("CreditNote", CREDIT_NOTE) } else { ("Invoice", INVOICE) };
    let mut doc = Element::new(root_ns, root_name);
    let edc = cii.c("ExchangedDocumentContext");
    if edc.is_some() {
        if edc.has("BusinessProcessSpecifiedDocumentContextParameter") {
            set(&mut doc, cbc_opt("ProfileID", edc.c("BusinessProcessSpecifiedDocumentContextParameter").c("ID").tok().as_deref()));
        }
        if edc.has("GuidelineSpecifiedDocumentContextParameter") {
            set(&mut doc, cbc_opt("CustomizationID", edc.c("GuidelineSpecifiedDocumentContextParameter").c("ID").tok().as_deref()));
        }
    }
    if ed.is_some() {
        set(&mut doc, cbc_opt("ID", ed.c("ID").tok().as_deref()));
    }
    let mut supplier = cac("AccountingSupplierParty");
    let mut customer = cac("AccountingCustomerParty");

    if ed.is_some() && ed.c("IssueDateTime").is_some()
        && let Some(d) = parse_date(ed.c("IssueDateTime").c("DateTimeString"), errors)
    {
        set(&mut doc, cbc("IssueDate", &date_text(&d)));
    }
    let mut due_date: Option<Date> = None;
    for terms in settlement.all("SpecifiedTradePaymentTerms") {
        if terms.c("DueDateDateTime").is_some() {
            due_date = parse_date(terms.c("DueDateDateTime").c("DateTimeString"), errors);
            if due_date.is_some() {
                break;
            }
        }
    }
    let payment_due_date = if credit {
        due_date
    } else {
        if let Some(d) = due_date {
            set(&mut doc, cbc("DueDate", &date_text(&d)));
        }
        None
    };
    if ed.is_some() {
        set(&mut doc, cbc_opt(if credit { "CreditNoteTypeCode" } else { "InvoiceTypeCode" }, ed.c("TypeCode").tok().as_deref()));
        for n in ed.all("IncludedNote") {
            if let Some(e) = copy_note(n) {
                add(&mut doc, e);
            }
        }
    }
    for tt in settlement.all("ApplicableTradeTax") {
        if tt.c("TaxPointDate").is_some()
            && let Some(d) = parse_date(tt.c("TaxPointDate").c("DateString"), errors)
        {
            set(&mut doc, cbc("TaxPointDate", &date_text(&d)));
            break;
        }
    }
    let default_currency = settlement.c("InvoiceCurrencyCode").tok();
    let dc = default_currency.as_deref();
    set(&mut doc, cbc_opt("DocumentCurrencyCode", dc));
    if let Some(v) = settlement.c("TaxCurrencyCode").tok() {
        set(&mut doc, cbc("TaxCurrencyCode", &v));
    }
    for acc in settlement.all("ReceivableSpecifiedTradeAccountingAccount") {
        if let Some(v) = not_empty(acc.c("ID").tok().as_deref()) {
            set(&mut doc, cbc("AccountingCost", v));
            break;
        }
    }
    if let Some(v) = agreement.c("BuyerReference").text() {
        set(&mut doc, cbc("BuyerReference", &v));
    }
    {
        let mut period = cac("InvoicePeriod");
        let spt = settlement.c("BillingSpecifiedPeriod");
        if spt.is_some() {
            if spt.c("StartDateTime").is_some() {
                let d = parse_date(spt.c("StartDateTime").c("DateTimeString"), errors);
                set(&mut period, cbc_opt("StartDate", d.map(|d| date_text(&d)).as_deref()));
            }
            if spt.c("EndDateTime").is_some() {
                let d = parse_date(spt.c("EndDateTime").c("DateTimeString"), errors);
                set(&mut period, cbc_opt("EndDate", d.map(|d| date_text(&d)).as_deref()));
            }
        }
        if settlement.has("ApplicableTradeTax") {
            let code = settlement.c("ApplicableTradeTax").c("DueDateTypeCode").tok();
            if let Some(c) = not_empty(code.as_deref()) {
                let mapped = codes::map_due_date_type_code_cii_to_ubl(Some(c));
                add(&mut period, cbc_opt("DescriptionCode", mapped.as_deref()));
            }
        }
        let used = get(&period, "cbc:StartDate").is_some_and(|e| value_of(e).is_some())
            || get(&period, "cbc:EndDate").is_some_and(|e| value_of(e).is_some())
            || has(&period, "cbc:DescriptionCode");
        if used {
            add(&mut doc, period);
        }
    }
    if let Some(r) = create_order_ref(agreement.c("BuyerOrderReferencedDocument"), agreement.c("SellerOrderReferencedDocument")) {
        set(&mut doc, r);
    }
    if let Some(r) = convert_document_reference("InvoiceDocumentReference", settlement.c("InvoiceReferencedDocument"), errors) {
        let mut br = cac("BillingReference");
        set(&mut br, r);
        add(&mut doc, br);
    }
    if let Some(r) = convert_document_reference("DespatchDocumentReference", delivery.c("DespatchAdviceReferencedDocument"), errors) {
        add(&mut doc, r);
    }
    if let Some(r) = convert_document_reference("ReceiptDocumentReference", delivery.c("ReceivingAdviceReferencedDocument"), errors) {
        add(&mut doc, r);
    }
    for rd in agreement.all("AdditionalReferencedDocument") {
        if rd.c("TypeCode").tok().as_deref() == Some(codes::DOCUMENT_TYPE_CODE_ORIGINATOR_DOCUMENT)
            && let Some(mut r) = convert_document_reference("OriginatorDocumentReference", rd, errors)
        {
            remove(&mut r, "cbc:DocumentTypeCode");
            add(&mut doc, r);
        }
    }
    if let Some(r) = convert_document_reference("ContractDocumentReference", agreement.c("ContractReferencedDocument"), errors) {
        add(&mut doc, r);
    }
    for rd in agreement.all("AdditionalReferencedDocument") {
        if rd.c("TypeCode").tok().as_deref() != Some(codes::DOCUMENT_TYPE_CODE_ORIGINATOR_DOCUMENT)
            && let Some(r) = convert_document_reference("AdditionalDocumentReference", rd, errors)
        {
            add(&mut doc, r);
        }
    }
    {
        let project = agreement.c("SpecifiedProcuringProject");
        if project.is_some()
            && let Some(id) = not_empty(project.c("ID").tok().as_deref())
        {
            if credit {
                let mut r = cac("AdditionalDocumentReference");
                set(&mut r, cbc("ID", id));
                add(&mut doc, r);
            } else {
                let mut r = cac("ProjectReference");
                set(&mut r, cbc("ID", id));
                add(&mut doc, r);
            }
        }
    }
    let tax_schemes = |party: X, ubl: &mut Element| {
        for reg in party.all("SpecifiedTaxRegistration") {
            if let Some(ts) = convert_party_tax_scheme(reg) {
                add(ubl, ts);
            }
        }
    };
    {
        let seller = agreement.c("SellerTradeParty");
        if seller.is_some() {
            let mut p = convert_party(seller, true, true);
            tax_schemes(seller, &mut p);
            convert_party_legal_entity(seller, &mut p);
            if let Some(c) = convert_contact(seller) {
                set(&mut p, c);
            }
            set(&mut supplier, p);
        }
    }
    {
        let buyer = agreement.c("BuyerTradeParty");
        if buyer.is_some() {
            let mut p = convert_party(buyer, false, true);
            tax_schemes(buyer, &mut p);
            convert_party_legal_entity(buyer, &mut p);
            if let Some(c) = convert_contact(buyer) {
                set(&mut p, c);
            }
            set(&mut customer, p);
        }
    }
    let mut payee: Option<Element> = None;
    {
        let pp = settlement.c("PayeeTradeParty");
        if pp.is_some() {
            let mut p = convert_party(pp, false, false);
            p.local = "PayeeParty".into();
            tax_schemes(pp, &mut p);
            convert_party_legal_entity(pp, &mut p);
            if let Some(c) = convert_contact(pp) {
                set(&mut p, c);
            }
            payee = Some(p);
        }
    }
    {
        let tr = agreement.c("SellerTaxRepresentativeTradeParty");
        if tr.is_some() {
            let mut p = convert_party(tr, false, false);
            p.local = "TaxRepresentativeParty".into();
            tax_schemes(tr, &mut p);
            if let Some(c) = convert_contact(tr) {
                set(&mut p, c);
            }
            set(&mut doc, p);
        }
    }
    {
        let mut d = cac("Delivery");
        let mut use_delivery = false;
        let sce = delivery.c("ActualDeliverySupplyChainEvent");
        if sce.is_some() && sce.c("OccurrenceDateTime").is_some() {
            let date = parse_date(sce.c("OccurrenceDateTime").c("DateTimeString"), errors);
            set(&mut d, cbc_opt("ActualDeliveryDate", date.map(|d| date_text(&d)).as_deref()));
            use_delivery = true;
        }
        let ship_to = delivery.c("ShipToTradeParty");
        if ship_to.is_some() {
            let mut location = cac("DeliveryLocation");
            let mut use_location = false;
            if let Some(id) = extract_first_party_id(ship_to) {
                set(&mut location, id);
                use_location = true;
            }
            if ship_to.c("PostalTradeAddress").is_some() {
                set(&mut location, convert_postal_address("Address", ship_to.c("PostalTradeAddress")));
                use_location = true;
            }
            if use_location {
                set(&mut d, location);
                use_delivery = true;
            }
            let name = ship_to.c("Name");
            if name.is_some() && not_empty(name.text().as_deref()).is_some() {
                let mut party = cac("DeliveryParty");
                let mut pn = cac("PartyName");
                set_opt(&mut pn, copy_name(name, "Name"), "cbc:Name");
                add(&mut party, pn);
                set(&mut d, party);
                use_delivery = true;
            }
        }
        if use_delivery {
            add(&mut doc, d);
        }
    }
    let mut payment_means: Vec<Element> = Vec::new();
    for pm in settlement.all("SpecifiedTradeSettlementPaymentMeans") {
        let outcome = convert_payment_means(settlement, pm, errors);
        if let Some(seller_id) = outcome.seller_id {
            match payee.as_mut() {
                Some(p) => add_party_id(Some(seller_id), p),
                None => {
                    if let Some(p) = get_mut(&mut supplier, "cac:Party") {
                        add_party_id(Some(seller_id), p);
                    }
                }
            }
        }
        if let Some(mut m) = outcome.means {
            if credit && payment_means.is_empty()
                && let Some(d) = payment_due_date
            {
                set(&mut m, cbc("PaymentDueDate", &date_text(&d)));
            }
            payment_means.push(m);
        }
    }
    let mut payment_terms: Vec<Element> = Vec::new();
    for terms in settlement.all("SpecifiedTradePaymentTerms") {
        let mut t = cac("PaymentTerms");
        for d in terms.all("Description") {
            if let Some(n) = copy_name(d, "Note") {
                add(&mut t, n);
            }
        }
        if has(&t, "cbc:Note") {
            payment_terms.push(t);
        }
    }
    let root_path = if credit { "CrossIndustryCreditNote" } else { "CrossIndustryInvoice" };
    let mut allowances: Vec<Element> = Vec::new();
    for ac in settlement.all("SpecifiedTradeAllowanceCharge") {
        let charge = if ac.c("ChargeIndicator").is_some() {
            parse_indicator(ac.c("ChargeIndicator"), errors)?
        } else {
            errors.add(
                "ERROR",
                Some(&[root_path, "SupplyChainTradeTransaction", "ApplicableHeaderTradeSettlement", "SpecifiedTradeAllowanceCharge"]),
                "Failed to determine if SpecifiedTradeAllowanceCharge is an Allowance or a Charge".into(),
            );
            None
        };
        if let Some(c) = charge {
            let mut a = cac("AllowanceCharge");
            set(&mut a, cbc("ChargeIndicator", if c { "true" } else { "false" }));
            copy_allowance_charge(ac, &mut a, dc);
            allowances.push(a);
        }
    }
    let summation = settlement.c("SpecifiedTradeSettlementHeaderMonetarySummation");
    let mut tax_totals: Vec<Element> = Vec::new();
    if summation.is_some() && summation.has("TaxTotalAmount") {
        for t in summation.all("TaxTotalAmount") {
            let mut tt = cac("TaxTotal");
            set_opt(&mut tt, copy_amount(t, "TaxAmount", dc), "cbc:TaxAmount");
            tax_totals.push(tt);
        }
    } else {
        let mut amount = cbc("TaxAmount", "0");
        attr_if(&mut amount, "currencyID", default_currency.clone());
        let mut tt = cac("TaxTotal");
        set(&mut tt, amount);
        tax_totals.push(tt);
    }
    for tax in settlement.all("ApplicableTradeTax") {
        let mut sub = cac("TaxSubtotal");
        if tax.has("BasisAmount") {
            set_opt(&mut sub, copy_amount(tax.c("BasisAmount"), "TaxableAmount", dc), "cbc:TaxableAmount");
        }
        if tax.has("CalculatedAmount") {
            set_opt(&mut sub, copy_amount(tax.c("CalculatedAmount"), "TaxAmount", dc), "cbc:TaxAmount");
        }
        let mut cat = cac("TaxCategory");
        set(&mut cat, cbc_opt("ID", tax.c("CategoryCode").tok().as_deref()));
        if let Some(p) = tax.c("RateApplicablePercent").dec() {
            set(&mut cat, cbc("Percent", &dec_text(&p.strip_trailing_zeros())));
        }
        if let Some(v) = not_empty(tax.c("ExemptionReasonCode").tok().as_deref()) {
            set(&mut cat, cbc("TaxExemptionReasonCode", v));
        }
        if tax.c("ExemptionReason").is_some() {
            let r = tax.c("ExemptionReason");
            let mut e = cbc_opt("TaxExemptionReason", r.text().as_deref());
            attr_if(&mut e, "languageID", r.attr_token("languageID"));
            attr_if(&mut e, "languageLocaleID", r.attr_token("languageLocaleID"));
            add(&mut cat, e);
        }
        let mut scheme = cac("TaxScheme");
        set(&mut scheme, cbc("ID", VAT_SCHEME));
        set(&mut cat, scheme);
        set(&mut sub, cat);
        add(&mut tax_totals[0], sub);
    }
    let mut monetary = cac("LegalMonetaryTotal");
    if summation.is_some() {
        for (from, to) in [
            ("LineTotalAmount", "LineExtensionAmount"),
            ("TaxBasisTotalAmount", "TaxExclusiveAmount"),
            ("GrandTotalAmount", "TaxInclusiveAmount"),
            ("AllowanceTotalAmount", "AllowanceTotalAmount"),
            ("ChargeTotalAmount", "ChargeTotalAmount"),
            ("TotalPrepaidAmount", "PrepaidAmount"),
        ] {
            if summation.has(from) {
                set_opt(&mut monetary, copy_amount(summation.c(from), to, dc), &format!("cbc:{to}"));
            }
        }
        if summation.has("RoundingAmount") && summation.c("RoundingAmount").dec().is_some_and(|d| d.signum() != 0) {
            set_opt(&mut monetary, copy_amount(summation.c("RoundingAmount"), "PayableRoundingAmount", dc), "cbc:PayableRoundingAmount");
        }
        if summation.has("DuePayableAmount") {
            set_opt(&mut monetary, copy_amount(summation.c("DuePayableAmount"), "PayableAmount", dc), "cbc:PayableAmount");
        }
    }

    // Lines.
    let mut lines: Vec<Element> = Vec::new();
    for item in sctt.all("IncludedSupplyChainTradeLineItem") {
        lines.push(convert_line(item, credit, dc, root_path, errors)?);
    }

    // Assemble in the converter's order (the writer puts the schema order).
    set(&mut doc, supplier);
    set(&mut doc, customer);
    if let Some(p) = payee {
        set(&mut doc, p);
    }
    for m in payment_means {
        add(&mut doc, m);
    }
    for t in payment_terms {
        add(&mut doc, t);
    }
    for a in allowances {
        add(&mut doc, a);
    }
    for t in tax_totals {
        add(&mut doc, t);
    }
    set(&mut doc, monetary);
    for l in lines {
        add(&mut doc, l);
    }
    Ok(Some(doc))
}

fn convert_line(item: X, credit: bool, dc: Option<&str>, root_path: &str, errors: &mut Errors) -> Result<Element, String> {
    let mut line = cac(if credit { "CreditNoteLine" } else { "InvoiceLine" });
    let dld = item.c("AssociatedDocumentLineDocument");
    set_opt(&mut line, copy_id(dld.c("LineID"), "ID"), "cbc:ID");
    for n in dld.all("IncludedNote") {
        if let Some(e) = copy_note(n) {
            add(&mut line, e);
        }
    }
    let mut negative_line = false;
    let settlement = item.c("SpecifiedLineTradeSettlement");
    let sum = settlement.c("SpecifiedTradeSettlementLineMonetarySummation");
    if sum.is_some() && sum.has("LineTotalAmount") {
        let a = copy_amount(sum.c("LineTotalAmount"), "LineExtensionAmount", dc);
        if let Some(a) = a.as_ref()
            && value_of(a).and_then(|v| v.parse::<Decimal>().ok()).is_some_and(|d| d.signum() < 0)
        {
            negative_line = true;
        }
        set_opt(&mut line, a, "cbc:LineExtensionAmount");
    }
    let quantity_name = if credit { "CreditedQuantity" } else { "InvoicedQuantity" };
    let delivery = item.c("SpecifiedLineTradeDelivery");
    if delivery.is_some() && delivery.c("BilledQuantity").is_some() {
        set_opt(&mut line, copy_quantity(delivery.c("BilledQuantity"), quantity_name), &format!("cbc:{quantity_name}"));
    }
    if settlement.has("ReceivableSpecifiedTradeAccountingAccount") {
        set(&mut line, cbc_opt("AccountingCost", settlement.c("ReceivableSpecifiedTradeAccountingAccount").c("ID").tok().as_deref()));
    }
    let period = settlement.c("BillingSpecifiedPeriod");
    if period.is_some() {
        let mut p = cac("InvoicePeriod");
        let mut used = false;
        if period.c("StartDateTime").is_some() {
            let d = parse_date(period.c("StartDateTime").c("DateTimeString"), errors);
            used |= d.is_some();
            set(&mut p, cbc_opt("StartDate", d.map(|d| date_text(&d)).as_deref()));
        }
        if period.c("EndDateTime").is_some() {
            let d = parse_date(period.c("EndDateTime").c("DateTimeString"), errors);
            used |= d.is_some();
            set(&mut p, cbc_opt("EndDate", d.map(|d| date_text(&d)).as_deref()));
        }
        if used {
            add(&mut line, p);
        }
    }
    let agreement = item.c("SpecifiedLineTradeAgreement");
    if agreement.is_some() {
        let bor = agreement.c("BuyerOrderReferencedDocument");
        if bor.is_some() && not_empty(bor.c("LineID").tok().as_deref()).is_some() {
            let mut olr = cac("OrderLineReference");
            set_opt(&mut olr, copy_id(bor.c("LineID"), "LineID"), "cbc:LineID");
            add(&mut line, olr);
        }
    }
    for rd in settlement.all("AdditionalReferencedDocument") {
        if let Some(r) = convert_document_reference("DocumentReference", rd, errors) {
            add(&mut line, r);
        }
    }
    for ac in settlement.all("SpecifiedTradeAllowanceCharge") {
        let charge = if ac.c("ChargeIndicator").is_some() {
            parse_indicator(ac.c("ChargeIndicator"), errors)?
        } else {
            errors.add(
                "ERROR",
                Some(&[root_path, "SupplyChainTradeTransaction", "IncludedSupplyChainTradeLineItem", "SpecifiedLineTradeSettlement", "SpecifiedTradeAllowanceCharge"]),
                "Failed to determine if SpecifiedTradeAllowanceCharge is an Allowance or a Charge".into(),
            );
            None
        };
        if let Some(c) = charge {
            let mut a = cac("AllowanceCharge");
            set(&mut a, cbc("ChargeIndicator", if c { "true" } else { "false" }));
            copy_allowance_charge(ac, &mut a, dc);
            add(&mut line, a);
        }
    }
    let mut ubl_item = cac("Item");
    let product = item.c("SpecifiedTradeProduct");
    if product.is_some() {
        if product.c("Description").is_some()
            && let Some(d) = copy_name(product.c("Description"), "Description")
        {
            add(&mut ubl_item, d);
        }
        if product.has("Name") {
            set_opt(&mut ubl_item, copy_name(product.c("Name"), "Name"), "cbc:Name");
        }
        for (from, to) in [("BuyerAssignedID", "BuyersItemIdentification"), ("SellerAssignedID", "SellersItemIdentification"), ("GlobalID", "StandardItemIdentification")] {
            if product.c(from).is_some()
                && let Some(id) = copy_id(product.c(from), "ID")
                && value_of(&id).is_some_and(|v| !v.is_empty())
            {
                let mut ii = cac(to);
                set(&mut ii, id);
                set(&mut ubl_item, ii);
            }
        }
        let origin = product.c("OriginTradeCountry");
        if origin.is_some() {
            let mut c = cac("OriginCountry");
            set(&mut c, cbc_opt("IdentificationCode", origin.c("ID").tok().as_deref()));
            if origin.has("Name") {
                set_opt(&mut c, copy_name(origin.c("Name"), "Name"), "cbc:Name");
            }
            set(&mut ubl_item, c);
        }
        for pc in product.all("DesignatedProductClassification") {
            let code = pc.c("ClassCode");
            if code.is_some()
                && let Some(c) = copy_code(code, "ItemClassificationCode")
            {
                let mut cc = cac("CommodityClassification");
                set(&mut cc, c);
                add(&mut ubl_item, cc);
            }
        }
    }
    for tax in settlement.all("ApplicableTradeTax") {
        let mut cat = cac("ClassifiedTaxCategory");
        set(&mut cat, cbc_opt("ID", tax.c("CategoryCode").tok().as_deref()));
        if let Some(p) = tax.c("RateApplicablePercent").dec() {
            set(&mut cat, cbc("Percent", &dec_text(&p.strip_trailing_zeros())));
        }
        let mut scheme = cac("TaxScheme");
        set(&mut scheme, cbc("ID", VAT_SCHEME));
        set(&mut cat, scheme);
        add(&mut ubl_item, cat);
    }
    if product.is_some() {
        for apc in product.all("ApplicableProductCharacteristic") {
            if apc.has("Description") {
                let mut prop = cac("AdditionalItemProperty");
                let name = copy_name(apc.c("Description"), "Name");
                let has_name = name.is_some();
                set_opt(&mut prop, name, "cbc:Name");
                if apc.has("Value") {
                    set(&mut prop, cbc_opt("Value", apc.c("Value").text().as_deref()));
                }
                if has_name {
                    add(&mut ubl_item, prop);
                }
            }
        }
    }

    let mut price = cac("Price");
    let mut use_price = false;
    let mut price_ac = cac("AllowanceCharge");
    set(&mut price_ac, cbc("ChargeIndicator", "false"));
    let mut use_price_ac = false;
    if agreement.is_some() {
        let mut bt150: Option<Option<String>> = None;
        let gross = agreement.c("GrossPriceProductTradePrice");
        if gross.is_some() {
            if gross.has("AppliedTradeAllowanceCharge") {
                let tac = gross.c("AppliedTradeAllowanceCharge");
                if tac.has("ActualAmount") {
                    let a = copy_amount(tac.c("ActualAmount"), "Amount", dc);
                    use_price_ac = a.is_some();
                    set_opt(&mut price_ac, a, "cbc:Amount");
                }
            }
            if gross.has("ChargeAmount") {
                set_opt(&mut price_ac, copy_amount(gross.c("ChargeAmount"), "BaseAmount", dc), "cbc:BaseAmount");
                if !use_price_ac {
                    let mut zero = cbc("Amount", "0");
                    attr_if(&mut zero, "currencyID", dc.map(str::to_string));
                    set(&mut price_ac, zero);
                    use_price_ac = true;
                }
            }
            if gross.c("BasisQuantity").is_some() {
                bt150 = Some(gross.c("BasisQuantity").attr_token("unitCode"));
            }
        }
        let net = agreement.c("NetPriceProductTradePrice");
        if net.is_some() {
            if net.has("ChargeAmount") {
                let a = copy_amount(net.c("ChargeAmount"), "PriceAmount", dc);
                use_price = a.is_some();
                set_opt(&mut price, a, "cbc:PriceAmount");
            }
            let mut bt149 = if gross.is_some() { gross.c("BasisQuantity") } else { X::none() };
            if bt149.is_none() {
                bt149 = net.c("BasisQuantity");
            }
            if bt149.is_some() {
                let bq = copy_quantity(bt149, "BaseQuantity");
                let has_bq = bq.is_some();
                set_opt(&mut price, bq, "cbc:BaseQuantity");
                if has_bq {
                    let unit = match &bt150 {
                        Some(u) => Some(u.clone()),
                        None => {
                            if net.c("BasisQuantity").is_some() {
                                Some(net.c("BasisQuantity").attr_token("unitCode"))
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(u) = unit {
                        let bq = get_mut(&mut price, "cbc:BaseQuantity").expect("set");
                        bq.attributes.retain(|a| a.local != "unitCode");
                        if let Some(u) = u {
                            bq.attributes.push(Attr::plain("unitCode", &u));
                        }
                    }
                }
            }
        }
    }
    add(&mut price, price_ac);
    let quantity_q = format!("cbc:{quantity_name}");
    let quantity_value = get(&line, &quantity_q).and_then(value_of).and_then(|v| v.parse::<Decimal>().ok());
    if let Some(q) = quantity_value {
        let price_value = if use_price { get(&price, "cbc:PriceAmount").and_then(value_of).and_then(|v| v.parse::<Decimal>().ok()) } else { None };
        let (new_q, new_p) = swap_quantity_and_price(negative_line, q, price_value, errors);
        if let Some(nq) = new_q
            && let Some(e) = get_mut(&mut line, &quantity_q)
        {
            set_value(e, &nq.to_plain_string());
        }
        if let Some(np) = new_p
            && let Some(e) = get_mut(&mut price, "cbc:PriceAmount")
        {
            set_value(e, &np.to_plain_string());
        }
    }
    if use_price {
        if !use_price_ac {
            remove(&mut price, "cac:AllowanceCharge");
        }
        set(&mut line, price);
    }
    set(&mut line, ubl_item);
    Ok(line)
}
