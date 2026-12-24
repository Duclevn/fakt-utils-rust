//! The phlox invoice model (`com.helger.phlox.api.model`).
//!
//! Each Java model class is an [`Obj`] of one [`Kind`] whose fields carry the Java property names
//! (`number`, `issueDate`, `seller`, ...). The template reaches them through the EN 16931 names of
//! [`crate::registry`], as `PhloxModelRegistry` does.

use crate::decimal::Decimal;
use java_compat::Date;

/// The model class of an [`Obj`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Invoice,
    ProcessControl,
    PaymentTerms,
    EarlyPaymentDiscount,
    LatePaymentPenalty,
    Seller,
    Buyer,
    PostalAddress,
    Contact,
    Payee,
    SellerTaxRepresentative,
    DeliveryInformation,
    InvoicingPeriod,
    PaymentInstructions,
    CreditTransfer,
    PaymentCard,
    DirectDebit,
    DocumentAllowance,
    DocumentCharge,
    DocumentTotals,
    ThirdPartyCharge,
    VatBreakdown,
    SupportingDocument,
    InvoiceLine,
    InvoiceNote,
    PrecedingInvoiceRef,
    LinePrecedingInvoiceRef,
    LineDelivery,
    LineAllowance,
    LineCharge,
    PriceDetails,
    LineVat,
    Item,
    ItemAttribute,
    ItemClassification,
    Identifier,
    AdditionalTerm,
    Attachment,
}

/// A value of the model: what a Java getter returns.
#[derive(Clone, Debug)]
pub enum Value {
    Str(String),
    Dec(Decimal),
    Date(Date),
    /// An `OffsetTime`, as its `toString()` writes it.
    Time(String),
    Bool(bool),
    Bytes(Vec<u8>),
    Obj(Obj),
    List(Vec<Value>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&Obj> {
        match self {
            Value::Obj(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_dec(&self) -> Option<&Decimal> {
        match self {
            Value::Dec(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_date(&self) -> Option<&Date> {
        match self {
            Value::Date(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}

impl From<Decimal> for Value {
    fn from(d: Decimal) -> Value {
        Value::Dec(d)
    }
}

impl From<Date> for Value {
    fn from(d: Date) -> Value {
        Value::Date(d)
    }
}

impl From<Obj> for Value {
    fn from(o: Obj) -> Value {
        Value::Obj(o)
    }
}

/// An instance of a model class.
#[derive(Clone, Debug)]
pub struct Obj {
    pub kind: Kind,
    fields: Vec<(&'static str, Value)>,
}

impl Obj {
    pub fn new(kind: Kind) -> Obj {
        Obj { kind, fields: Vec::new() }
    }

    /// A new `PhloxInvoice`: process control, seller, buyer and totals exist from the start.
    pub fn new_invoice() -> Obj {
        let mut o = Obj::new(Kind::Invoice);
        o.set("processControl", Obj::new(Kind::ProcessControl));
        o.set("seller", Obj::new(Kind::Seller));
        o.set("buyer", Obj::new(Kind::Buyer));
        o.set("documentTotals", Obj::new(Kind::DocumentTotals));
        o
    }

    /// `new PhloxIdentifier (value, schemeID)`.
    pub fn identifier(value: Option<String>, scheme: Option<String>) -> Obj {
        let mut o = Obj::new(Kind::Identifier);
        o.set_opt("value", value);
        o.set_opt("schemeID", scheme);
        o
    }

    /// `new PhloxAdditionalTerm (term, value, codeList)`.
    pub fn term(term: &str, value: impl Into<Value>, code_list: Option<&str>) -> Obj {
        let mut o = Obj::new(Kind::AdditionalTerm);
        o.set("term", term);
        o.set("value", value.into());
        if let Some(c) = code_list {
            o.set("codeList", c);
        }
        o
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.fields.iter_mut().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub fn str(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(Value::as_str)
    }

    pub fn obj(&self, name: &str) -> Option<&Obj> {
        self.get(name).and_then(Value::as_obj)
    }

    pub fn dec(&self, name: &str) -> Option<&Decimal> {
        self.get(name).and_then(Value::as_dec)
    }

    pub fn date(&self, name: &str) -> Option<&Date> {
        self.get(name).and_then(Value::as_date)
    }

    /// A list property (`ICommonsList`): empty when never added to.
    pub fn list(&self, name: &str) -> &[Value] {
        self.get(name).and_then(Value::as_list).unwrap_or(&[])
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The setter: `None` clears the property.
    pub fn set(&mut self, name: &'static str, value: impl Into<Value>) {
        let value = value.into();
        match self.get_mut(name) {
            Some(v) => *v = value,
            None => self.fields.push((name, value)),
        }
    }

    pub fn clear(&mut self, name: &str) {
        self.fields.retain(|(n, _)| *n != name);
    }

    pub fn set_opt<V: Into<Value>>(&mut self, name: &'static str, value: Option<V>) {
        match value {
            Some(v) => self.set(name, v),
            None => self.clear(name),
        }
    }

    /// The object behind an always-present property (`getSeller ()`).
    pub fn obj_mut(&mut self, name: &'static str) -> &mut Obj {
        let kind = self.kind;
        match self.get_mut(name) {
            Some(Value::Obj(_)) => {}
            _ => panic!("{name} is not an object of {kind:?}"),
        }
        match self.get_mut(name) {
            Some(Value::Obj(o)) => o,
            _ => unreachable!(),
        }
    }

    /// The list behind a list property, created empty on first use.
    pub fn list_mut(&mut self, name: &'static str) -> &mut Vec<Value> {
        if self.get(name).is_none() {
            self.fields.push((name, Value::List(Vec::new())));
        }
        let kind = self.kind;
        match self.get_mut(name) {
            Some(Value::List(l)) => l,
            _ => panic!("{name} is not a list of {kind:?}"),
        }
    }

    /// Appends to a list property.
    pub fn push(&mut self, name: &'static str, value: impl Into<Value>) {
        self.list_mut(name).push(value.into());
    }

    /// `PhloxAdditionalTerm`s of this object.
    pub fn add_term(&mut self, term: &str, value: impl Into<Value>) {
        self.push("additionalTerms", Obj::term(term, value, None));
    }

    /// The `isEmpty ()` of the classes that have one: every listed property unset.
    pub fn none_of(&self, names: &[&str]) -> bool {
        names.iter().all(|n| self.get(n).is_none())
    }
}

/// `PhloxReaderHelper.setAndAddRepeated`: the first value goes to the setter, the others become
/// additional terms.
pub fn set_and_add_repeated<V: Into<Value>>(
    values: impl IntoIterator<Item = Option<V>>,
    term: &str,
    mut setter: impl FnMut(V),
    terms: &mut Vec<Value>,
) {
    let mut first = true;
    for v in values.into_iter().flatten() {
        if first {
            setter(v);
        } else {
            terms.push(Obj::term(term, v, None).into());
        }
        first = false;
    }
}

/// `PhloxReaderHelper.addIfPresent`.
pub fn add_if_present<V: Into<Value>>(term: &str, value: Option<V>, terms: &mut Vec<Value>) {
    if let Some(v) = value {
        terms.push(Obj::term(term, v, None).into());
    }
}

impl Obj {
    /// `PhloxPostalAddress.isEmpty ()`.
    pub fn address_is_empty(&self) -> bool {
        self.none_of(&["line1", "line2", "line3", "city", "postCode", "countrySubdivision", "countryCode"])
    }

    /// `isEmpty ()` of a delivery (`PhloxDeliveryInformation`, `PhloxLineDelivery`).
    pub fn delivery_is_empty(&self) -> bool {
        self.none_of(&["partyName", "locationIdentifier", "actualDeliveryDate"])
            && self.obj("postalAddress").is_none_or(Obj::address_is_empty)
    }

    /// `PhloxInvoicingPeriod.isEmpty ()`.
    pub fn period_is_empty(&self) -> bool {
        self.none_of(&["startDate", "endDate"])
    }

    /// `PhloxCreditTransfer.isEmpty ()`.
    pub fn credit_transfer_is_empty(&self) -> bool {
        self.none_of(&["accountIdentifier", "accountName", "serviceProviderID"])
    }

    /// `PhloxSupportingDocument.isEmpty ()`.
    pub fn supporting_document_is_empty(&self) -> bool {
        self.none_of(&["reference", "documentTypeCode", "description", "externalLocation", "attachment"])
    }

    /// `PhloxContact.isEmpty ()`.
    pub fn contact_is_empty(&self) -> bool {
        self.none_of(&["name", "telephone", "email"])
    }
}
