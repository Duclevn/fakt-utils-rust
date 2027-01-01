//! The pages of a KSeF invoice in the structures FA(3) and FA(2) (`KsefPages`).

use helger_phlox::decimal::Decimal;
use helger_phlox::format::Locale;
use helger_phlox::model::{Kind, Obj, Value};
use roxmltree::Document;

use super::labels::Renamed;
use super::national::*;
use crate::national::{self, at, child, children, text};

const FLAGS: [&str; 32] = [
    "JST",
    "GV",
    "BrakID",
    "RolaInna",
    "P_16",
    "P_17",
    "P_18",
    "P_18A",
    "P_19",
    "P_22",
    "P_42_5",
    "P_23",
    "P_PMarzy",
    "P_PMarzy_2",
    "P_PMarzy_3_1",
    "P_PMarzy_3_2",
    "P_PMarzy_3_3",
    "NrKSeF",
    "NrKSeFN",
    "NrKSeFZN",
    "FP",
    "TP",
    "ZwrotAkcyzy",
    "P_12_Zal_15",
    "P_12Z_Zal_15",
    "StanPrzed",
    "StanPrzedZ",
    "Zaplacono",
    "PlatnoscInna",
    "TransportInny",
    "LadunekInny",
    "PodmiotPosredniczacy",
];
const GROUPS: [&str; 5] = ["Fa", "Stopka", "Zalacznik", "BlokDanych", "WarunkiTransakcji"];
/// Each net amount with its VAT amount and that in zloty, in the order of the schema.
const TAXES: [(&str, Option<(&str, &str)>); 13] = [
    ("P_13_1", Some(("P_14_1", "P_14_1W"))),
    ("P_13_2", Some(("P_14_2", "P_14_2W"))),
    ("P_13_3", Some(("P_14_3", "P_14_3W"))),
    ("P_13_4", Some(("P_14_4", "P_14_4W"))),
    ("P_13_5", Some(("P_14_5", "P_14_5W"))),
    ("P_13_6_1", None),
    ("P_13_6_2", None),
    ("P_13_6_3", None),
    ("P_13_7", None),
    ("P_13_8", None),
    ("P_13_9", None),
    ("P_13_10", None),
    ("P_13_11", None),
];
/// Fields that say a thing does not apply. They must be there, and say nothing to a reader.
const NOT_APPLICABLE: [&str; 3] = ["P_19N", "P_22N", "P_PMarzyN"];

/// The invoice as the pages are drawn from it, and the layout's labels that say something else for it.
pub(super) fn read(doc: &Document<'_>, profile_name: &str, locale: Locale) -> (Obj, Renamed) {
    let root = Some(doc.root_element());
    let xml = PageReader::new(PageTexts::new(locale, "pl"), &FLAGS, &GROUPS);
    let mut pages = Pages { root, body: child(root, "Fa"), xml, invoice: Obj::new_invoice(), labels: Renamed::new() };
    pages.read(profile_name);
    (pages.invoice, pages.labels)
}

struct Pages<'a> {
    root: Element<'a>,
    body: Element<'a>,
    xml: PageReader,
    invoice: Obj,
    labels: Renamed,
}

impl<'a> Pages<'a> {
    fn read(&mut self, profile_name: &str) {
        let (root, body) = (self.root, self.body);
        let kind = self.xml.text(body, "RodzajFaktury");
        self.invoice.set("kind", "INVOICE");
        self.invoice.set("number", self.xml.text(body, "P_2"));
        self.invoice.set_opt("issueDate", self.xml.date(body, "P_1"));
        self.invoice.set("typeCode", self.xml.texts.value("RodzajFaktury", &kind));
        self.invoice.set("currency", self.xml.text(body, "KodWaluty"));
        self.invoice.obj_mut("processControl").set("specificationIdentifier", profile_name);
        for name in ["KodFormularza", "WariantFormularza"] {
            self.xml.leave_out(at(root, &["Naglowek", name]));
        }
        for group in ["Zwolnienie", "NoweSrodkiTransportu", "PMarzy"] {
            for name in NOT_APPLICABLE {
                self.xml.leave_out(at(body, &["Adnotacje", group, name]));
            }
        }
        self.party("seller", child(root, "Podmiot1"));
        self.party("buyer", child(root, "Podmiot2"));
        self.supply_date(&kind);
        self.references();
        for line in children(body, "FaWiersz") {
            let line = self.line(Some(line), "");
            self.invoice.push("lines", line);
        }
        for line in children(child(body, "Zamowienie"), "ZamowienieWiersz") {
            let mut ordered = self.line(Some(line), "Z");
            let mut attribute = Obj::new(Kind::ItemAttribute);
            attribute.set("name", self.xml.texts.field("Zamowienie"));
            attribute.set("value", self.xml.texts.common("yes"));
            ordered.obj_mut("item").list_mut("attributes").insert(0, attribute.into());
            self.invoice.push("lines", ordered);
        }
        self.descriptions();
        self.totals();
        self.payment();
        for information in children(child(root, "Stopka"), "Informacje") {
            note(&mut self.invoice, "", self.xml.text(Some(information), "StopkaFaktury"));
        }
        self.xml.notes(&mut self.invoice, body);
        for name in ["Podmiot3", "PodmiotUpowazniony", "Stopka", "Zalacznik", "Naglowek"] {
            for element in children(root, name).map(Some) {
                if GROUPS.contains(&name) {
                    self.attachment_tables(element);
                    self.xml.notes(&mut self.invoice, element);
                } else {
                    let left = self.xml.left(element);
                    note(&mut self.invoice, &self.xml.texts.field(name), left);
                }
            }
        }
        self.xml.notes(&mut self.invoice, root);
    }

    // ---- Parties ----

    fn party(&mut self, role: &'static str, party: Element<'a>) {
        let is_seller = role == "seller";
        let numbers = child(party, "DaneIdentyfikacyjne");
        let mut result = Obj::new(if is_seller { Kind::Seller } else { Kind::Buyer });
        result.set("name", self.xml.text(numbers, "Nazwa"));
        let vat = if is_seller {
            self.xml.text(party, "PrefiksPodatnika") + &self.xml.text(numbers, "NIP")
        } else {
            ["NIP", "KodUE", "NrVatUE"].map(|name| self.xml.text(numbers, name)).concat()
        };
        result.set_opt("vatIdentifier", some(vat));
        let address = child(party, "Adres");
        result.set_opt("postalAddress", self.address(address));
        result.set_opt("contact", self.contact(child(party, "DaneKontaktowe")));
        for part in [numbers, address, party] {
            terms(&mut result, self.xml.rest(part));
        }
        self.invoice.set(role, result);
    }

    fn address(&mut self, address: Element<'_>) -> Option<Obj> {
        address?;
        let mut result = Obj::new(Kind::PostalAddress);
        result.set_opt("line1", some(self.xml.text(address, "AdresL1")));
        result.set_opt("line2", some(self.xml.text(address, "AdresL2")));
        result.set("countryCode", self.xml.text(address, "KodKraju"));
        Some(result)
    }

    fn contact(&mut self, contact: Element<'_>) -> Option<Obj> {
        let mut result = Obj::new(Kind::Contact);
        result.set_opt("telephone", some(self.xml.text(contact, "Telefon")));
        result.set_opt("email", some(self.xml.text(contact, "Email")));
        (!result.none_of(&["telephone", "email"])).then_some(result)
    }

    // ---- Dates and references ----

    /// P_6 is the day of the supply, and in an invoice for a prepayment the day the payment came.
    fn supply_date(&mut self, kind: &str) {
        let period = child(self.body, "OkresFa");
        if period.is_some() {
            let mut result = Obj::new(Kind::InvoicingPeriod);
            result.set_opt("startDate", self.xml.date(period, "P_6_Od"));
            result.set_opt("endDate", self.xml.date(period, "P_6_Do"));
            self.invoice.set("invoicingPeriod", result);
        }
        if child(self.body, "P_6").is_none() {
            return;
        }
        if kind.ends_with("ZAL") {
            term(&mut self.invoice, &self.xml.texts.field("P_6_ZAL"), self.xml.day(self.body, "P_6"));
        } else {
            let mut delivery = Obj::new(Kind::DeliveryInformation);
            delivery.set_opt("actualDeliveryDate", self.xml.date(self.body, "P_6"));
            self.invoice.set("deliveryInformation", delivery);
        }
    }

    fn references(&mut self) {
        for corrected in children(self.body, "DaneFaKorygowanej").map(Some) {
            self.xml.leave_out(child(corrected, "NrKSeF"));
            self.reference(corrected, "DaneFaKorygowanej", "NrFaKorygowanej", "DataWystFaKorygowanej", "NrKSeFFaKorygowanej");
        }
        for prepaid in children(self.body, "FakturaZaliczkowa").map(Some) {
            self.reference(prepaid, "FakturaZaliczkowa", "NrFaZaliczkowej", "", "NrKSeFFaZaliczkowej");
        }
        let conditions = child(self.body, "WarunkiTransakcji");
        for contract in children(conditions, "Umowy").map(Some) {
            self.reference(contract, "Umowy", "NrUmowy", "DataUmowy", "");
        }
        for order in children(conditions, "Zamowienia").map(Some) {
            self.reference(order, "Zamowienia", "NrZamowienia", "DataZamowienia", "");
        }
        for document in children(self.body, "WZ").map(Some) {
            term(&mut self.invoice, &self.xml.texts.field("WZ"), self.xml.own(document));
        }
        term(&mut self.invoice, &self.xml.texts.field("P_1M"), self.xml.text(self.body, "P_1M"));
    }

    /// The number, the date and the KSeF number of another document, by the names of their fields. Two may be empty.
    fn reference(&mut self, element: Element<'_>, name: &str, number: &str, date: &str, ksef_number: &str) {
        let number = self.xml.text(element, number);
        let ksef_number = if ksef_number.is_empty() { None } else { some(self.xml.text(element, ksef_number)) };
        let day = if date.is_empty() { String::new() } else { self.xml.day(element, date) };
        let ksef_number = ksef_number.map(|number| format!("KSeF {number}")).unwrap_or_default();
        let said = dotted([number, day, ksef_number, self.xml.left(element)]);
        term(&mut self.invoice, &self.xml.texts.field(name), said);
    }

    /// A free description may belong to one line, by its number.
    fn descriptions(&mut self) {
        for description in children(self.body, "DodatkowyOpis").map(Some) {
            let [number, name, value] = ["NrWiersza", "Klucz", "Wartosc"].map(|name| self.xml.text(description, name));
            let is_it = |line: &&mut Obj| !number.is_empty() && line.str("id") == Some(number.as_str());
            let mut lines = self.invoice.list_mut("lines").iter_mut().filter_map(|line| if let Value::Obj(line) = line { Some(line) } else { None });
            if let Some(line) = lines.find(is_it) {
                attributes(line.obj_mut("item"), vec![Entry { name, value }]);
            } else if number.is_empty() {
                note(&mut self.invoice, &name, value);
            } else {
                note(&mut self.invoice, &format!("{} {number}, {name}", self.xml.texts.field("NrWiersza")), value);
            }
        }
    }

    // ---- Lines ----

    /// A line of the invoice, or of the order a prepayment belongs to, whose fields end with `suffix`.
    fn line(&mut self, element: Element<'a>, suffix: &str) -> Obj {
        let is_order = !suffix.is_empty();
        let named = |name: &str| format!("{name}{suffix}");
        let mut line = Obj::new(Kind::InvoiceLine);
        line.set("id", self.xml.text(element, if is_order { "NrWierszaZam" } else { "NrWierszaFa" }));
        let mut item = Obj::new(Kind::Item);
        item.set("name", self.xml.text(element, &named("P_7")));
        item.set_opt("sellerItemID", some(self.xml.text(element, &named("Indeks"))));
        line.set_opt("quantity", self.xml.number(element, &named("P_8B")));
        line.set_opt("quantityUnit", some(self.xml.text(element, &named("P_8A"))));
        let mut net_price = self.xml.number(element, &named("P_9A"));
        let mut amount = self.xml.number(element, if is_order { "P_11NettoZ" } else { "P_11" });
        let mut details = Vec::new();
        // A seller may state prices with VAT only.
        if !is_order && net_price.is_none() && amount.is_none() && child(element, "P_11A").is_some() {
            net_price = self.xml.number(element, "P_9B");
            amount = self.xml.number(element, "P_11A");
            details.push(Entry { name: self.xml.texts.field("P_11A_only"), value: self.xml.texts.common("yes") });
        }
        let mut price = Obj::new(Kind::PriceDetails);
        price.set_opt("netPrice", net_price);
        line.set("price", price);
        line.set_opt("netAmount", amount);
        // The rate is a number, or a word such as zw where there is none.
        let rate_name = named("P_12");
        let rate = self.xml.number(element, &rate_name).or_else(|| self.xml.number(element, &format!("{rate_name}_XII")));
        let mut vat = Obj::new(Kind::LineVat);
        if rate.is_none() {
            vat.set_opt("categoryCode", some(self.xml.text(element, &rate_name)));
        }
        vat.set_opt("rate", rate);
        line.set("lineVat", vat);
        details.extend(some(self.xml.day(element, "P_6A")).map(|value| Entry { name: self.xml.texts.field("P_6A"), value }));
        details.extend(self.xml.rest(element));
        attributes(&mut item, details);
        line.set("item", item);
        line
    }

    // ---- Totals ----

    fn totals(&mut self) {
        let body = self.body;
        let mut in_zloty = Vec::new();
        for (net, tax) in TAXES {
            if child(body, net).is_none() && tax.is_none_or(|(tax, _)| child(body, tax).is_none()) {
                continue;
            }
            let mut breakdown = Obj::new(Kind::VatBreakdown);
            breakdown.set("categoryCode", self.xml.texts.field(net));
            breakdown.set_opt("taxableAmount", self.xml.number(body, net));
            if let Some((tax, converted)) = tax {
                breakdown.set_opt("taxAmount", self.xml.number(body, tax));
                in_zloty.extend(decimal(&text(body, &[converted])).map(|amount| (converted, amount)));
            }
            self.invoice.push("vatBreakdowns", breakdown);
        }
        if !in_zloty.is_empty() {
            self.invoice.set("vatAccountingCurrency", "PLN");
        }
        // The page shows the sum. Several amounts are listed one by one as well.
        if let [(name, _)] = in_zloty.as_slice() {
            self.xml.number(body, name);
        }
        let taxable = sum(self.invoice.list("vatBreakdowns"), "taxableAmount");
        let tax = sum(self.invoice.list("vatBreakdowns"), "taxAmount");
        let lines = self.line_total();
        let totals = self.invoice.obj_mut("documentTotals");
        totals.set_opt("lineNetTotal", lines);
        totals.set_opt("taxExclusiveTotal", taxable);
        totals.set_opt("taxTotal", tax);
        totals.set_opt("taxTotalAccountingCurrency", total(in_zloty.into_iter().map(|(_, amount)| amount)));
        totals.set_opt("taxInclusiveTotal", self.xml.number(body, "P_15"));

        let settlement = child(body, "Rozliczenie");
        for charge in children(settlement, "Obciazenia").map(Some) {
            let mut result = Obj::new(Kind::ThirdPartyCharge);
            result.set_opt("amount", self.xml.number(charge, "Kwota"));
            result.set("specification", self.xml.text(charge, "Powod"));
            self.invoice.obj_mut("documentTotals").push("thirdPartyCharges", result);
            self.labels.insert("BG-34", self.xml.texts.field("Obciazenia"));
        }
        self.sum_if_same(settlement, "SumaObciazen", "Obciazenia");
        let deducted = self.parts(settlement, "Odliczenia");
        let currency = self.invoice.str("currency").unwrap_or_default().to_string();
        for deduction in children(settlement, "Odliczenia").map(Some) {
            let reason = self.xml.text(deduction, "Powod");
            let amount = self.xml.number(deduction, "Kwota");
            let said = dotted([reason, self.xml.texts.money(amount.as_ref(), &currency)]);
            note(&mut self.invoice, &self.xml.texts.field("Odliczenia"), said);
        }
        self.sum_if_same(settlement, "SumaOdliczen", "Odliczenia");
        let paid = national::ksef_paid(body).as_ref().map(counted);
        if paid.is_none() {
            self.xml.number(settlement, "DoZaplaty");
        }
        let texts = &self.xml.texts;
        let less = if deducted.is_some() { texts.field("Odliczenia") } else { String::new() };
        let paid_name = if paid.is_some() { texts.common("paid") } else { String::new() };
        self.labels.insert("app.paid", joined(" + ", [less, paid_name]));
        let off = total([deducted, paid].into_iter().flatten()).filter(|off| !off.is_zero() && !off.is_negative());
        let totals = self.invoice.obj_mut("documentTotals");
        totals.set_opt("prepaidAmount", off);
        totals.set_opt("payableAmount", national::ksef_due(body).as_ref().map(counted));
    }

    fn parts(&self, settlement: Element<'_>, name: &str) -> Option<Decimal> {
        total(children(settlement, name).filter_map(|part| decimal(&text(Some(part), &["Kwota"]))))
    }

    /// A stated sum that is the sum of its parts says nothing new. Any other one is listed.
    fn sum_if_same(&mut self, settlement: Element<'_>, name: &str, part: &str) {
        let (parts, stated) = (self.parts(settlement, part), decimal(&text(settlement, &[name])));
        if parts.zip(stated).is_some_and(|(parts, stated)| parts.compare(&stated).is_eq()) {
            self.xml.number(settlement, name);
        }
    }

    /// The lines of the invoice, when all state a net amount and none shows the state before a correction.
    fn line_total(&self) -> Option<Decimal> {
        let lines = || children(self.body, "FaWiersz").map(Some);
        let all = lines().all(|line| child(line, "P_11").is_some() && child(line, "StanPrzed").is_none());
        total(lines().filter(|_| all).filter_map(|line| decimal(&text(line, &["P_11"]))))
    }

    // ---- Payment ----

    fn payment(&mut self) {
        let element = child(self.body, "Platnosc");
        if element.is_none() {
            return;
        }
        let currency = self.invoice.str("currency").unwrap_or_default().to_string();
        let mut payment = Obj::new(Kind::PaymentInstructions);
        let form = self.xml.text(element, "FormaPlatnosci");
        let other = self.xml.text(element, "OpisPlatnosci");
        self.xml.leave_out(child(element, "PlatnoscInna"));
        let form = some(form).map(|form| self.xml.texts.value("FormaPlatnosci", &form)).unwrap_or_default();
        payment.set_opt("paymentMeansCode", some(dotted([form, other])));
        for account in children(element, "RachunekBankowy").map(Some) {
            let mut transfer = Obj::new(Kind::CreditTransfer);
            transfer.set_opt("serviceProviderID", some(self.xml.text(account, "SWIFT")));
            transfer.set("accountIdentifier", self.xml.text(account, "NrRB"));
            payment.push("creditTransfers", transfer);
            terms(&mut payment, self.xml.rest(account));
        }
        for part in children(element, "ZaplataCzesciowa").map(Some) {
            let amount = self.xml.number(part, "KwotaZaplatyCzesciowej");
            let amount = self.xml.texts.money(amount.as_ref(), &currency);
            let said = dotted([amount, self.xml.day(part, "DataZaplatyCzesciowej"), self.xml.left(part)]);
            term(&mut payment, &self.xml.texts.field("ZaplataCzesciowa"), said);
        }
        term(&mut payment, &self.xml.texts.field("DataZaplaty"), self.xml.day(element, "DataZaplaty"));
        let mut lines = Vec::new();
        let is_one = children(element, "TerminPlatnosci").count() == 1;
        for deadline in children(element, "TerminPlatnosci").map(Some) {
            if is_one {
                self.invoice.set_opt("paymentDueDate", self.xml.date(deadline, "Termin"));
            }
            let described = child(deadline, "TerminOpis");
            // FA(3) has three fields here and FA(2) one text.
            let words = if child(described, "Ilosc").is_some() {
                joined(" ", ["Ilosc", "Jednostka", "ZdarzeniePoczatkowe"].map(|name| self.xml.text(described, name)))
            } else {
                self.xml.own(described)
            };
            let has_words = !words.is_empty();
            let line = dotted([self.xml.day(deadline, "Termin"), words, self.xml.left(deadline)]);
            if !is_one || has_words {
                lines.push(line);
            }
        }
        let discount = child(element, "Skonto");
        if discount.is_some() {
            let said = dotted(["WysokoscSkonta", "WarunkiSkonta"].map(|name| self.xml.text(discount, name)));
            lines.push(format!("{}: {said}", self.xml.texts.field("Skonto")));
        }
        terms(&mut payment, self.xml.rest(element));
        self.invoice.set("paymentInstructions", payment);
        if !lines.is_empty() {
            let mut result = Obj::new(Kind::PaymentTerms);
            result.set("text", lines.join("\n"));
            self.invoice.push("paymentTerms", result);
        }
    }

    // ---- Attachment ----

    /// A table of the attachment becomes one note, a row to a line.
    fn attachment_tables(&mut self, attachment: Element<'a>) {
        for block in children(attachment, "BlokDanych").map(Some) {
            note(&mut self.invoice, &self.xml.texts.field("Zalacznik"), self.xml.text(block, "ZNaglowek"));
            for data in children(block, "MetaDane").map(Some) {
                let name = self.xml.text(data, "ZKlucz");
                note(&mut self.invoice, &name, self.xml.text(data, "ZWartosc"));
            }
            for paragraph in children(child(block, "Tekst"), "Akapit").map(Some) {
                note(&mut self.invoice, "", self.xml.own(paragraph));
            }
            for table in children(block, "Tabela").map(Some) {
                let mut rows = Vec::new();
                for data in children(table, "TMetaDane").map(Some) {
                    rows.push(format!("{}: {}", self.xml.text(data, "TKlucz"), self.xml.text(data, "TWartosc")));
                }
                rows.push(self.xml.text(table, "Opis"));
                let mut names = Vec::new();
                for column in children(child(table, "TNaglowek"), "Kol").map(Some) {
                    self.xml.attribute(column, "Typ");
                    names.push(self.xml.text(column, "NKom"));
                }
                rows.push(names.join(" | "));
                for (row, cell) in [("Wiersz", "WKom"), ("Suma", "SKom")] {
                    for row in children(table, row).map(Some) {
                        let cells: Vec<String> = children(row, cell).map(|cell| self.xml.own(Some(cell))).collect();
                        rows.push(cells.join(" | "));
                    }
                }
                rows.retain(|row| !row.is_empty());
                note(&mut self.invoice, "", rows.join("\n"));
            }
        }
    }
}
