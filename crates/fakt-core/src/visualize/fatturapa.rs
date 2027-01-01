//! The pages of a FatturaPA file, one document for each invoice in it (`FatturaPaPages`).

use helger_phlox::decimal::Decimal;
use helger_phlox::format::Locale;
use helger_phlox::model::{Kind, Obj};
use roxmltree::{Document, Node};

use super::labels::Renamed;
use super::national::*;
use crate::national::{at, child, children, text};

const FLAGS: [&str; 3] = ["Ritenuta", "BolloVirtuale", "Art73"];
const GROUPS: [&str; 4] = ["FatturaElettronicaHeader", "DatiGenerali", "DatiGeneraliDocumento", "DatiBeniServizi"];
/// What a document can refer to, in the order of the schema.
const REFERENCES: [&str; 8] =
    ["DatiOrdineAcquisto", "DatiContratto", "DatiConvenzione", "DatiRicezione", "DatiFattureCollegate", "DatiSAL", "DatiDDT", "FatturaPrincipale"];

/// The invoices as the pages are drawn from them, and the layout's labels that say something else for each.
pub(super) fn read(doc: &Document<'_>, profile_name: &str, locale: Locale) -> Vec<(Obj, Renamed)> {
    let root = Some(doc.root_element());
    let mut bodies: Vec<Element> = children(root, "FatturaElettronicaBody").map(Some).collect();
    if bodies.is_empty() {
        bodies.push(None);
    }
    let pages = bodies.into_iter().map(|body| {
        // Each has a reader of its own.
        let xml = PageReader::new(PageTexts::new(locale, "it"), &FLAGS, &GROUPS);
        let mut pages = Pages { root, body, xml, invoice: Obj::new_invoice(), labels: Renamed::new() };
        pages.read(profile_name);
        (pages.invoice, pages.labels)
    });
    pages.collect()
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
        let header = child(self.root, "FatturaElettronicaHeader");
        let general = at(self.body, &["DatiGenerali", "DatiGeneraliDocumento"]);
        let goods = child(self.body, "DatiBeniServizi");
        self.invoice.set("kind", "INVOICE");
        self.invoice.set("number", self.xml.text(general, "Numero"));
        self.invoice.set_opt("issueDate", self.xml.date(general, "Data"));
        let kind = self.xml.text(general, "TipoDocumento");
        self.invoice.set("typeCode", self.xml.texts.value("TipoDocumento", &kind));
        self.invoice.set("currency", self.xml.text(general, "Divisa"));
        let specification = joined(" ", [profile_name.into(), self.xml.attribute(self.root, "versione")]);
        self.invoice.obj_mut("processControl").set("specificationIdentifier", specification);
        self.seller(child(header, "CedentePrestatore"));
        self.representative(child(header, "RappresentanteFiscale"));
        self.buyer(header);
        self.references(child(self.body, "DatiGenerali"));
        for line in children(goods, "DettaglioLinee") {
            let line = self.line(Some(line));
            self.invoice.push("lines", line);
        }
        self.adjustments(general);
        for recap in children(goods, "DatiRiepilogo") {
            let breakdown = self.breakdown(Some(recap));
            self.invoice.push("vatBreakdowns", breakdown);
        }
        let due = self.payment();
        self.totals(general, due);
        for reason in children(general, "Causale") {
            note(&mut self.invoice, "", self.xml.own(Some(reason)));
        }
        self.attachments();
        self.xml.notes(&mut self.invoice, self.body);
        self.xml.notes(&mut self.invoice, header);
        let system = self.xml.attribute(self.root, "SistemaEmittente");
        if !system.is_empty() {
            let created = Entry { name: self.xml.texts.field("SistemaEmittente"), value: system };
            note(&mut self.invoice, &self.xml.texts.field("FatturaElettronica"), created.to_string());
        }
    }

    // ---- Parties ----

    fn seller(&mut self, party: Element<'a>) {
        let mut seller = Obj::new(Kind::Seller);
        self.identity(&mut seller, party);
        seller.set_opt("postalAddress", self.address(child(party, "Sede")));
        seller.set_opt("contact", self.contact(child(party, "Contatti")));
        let register = child(party, "IscrizioneREA");
        if register.is_some() {
            let number = format!("REA {}-{}", self.xml.text(register, "Ufficio"), self.xml.text(register, "NumeroREA"));
            seller.set("legalRegistration", Obj::identifier(Some(number), None));
        }
        terms(&mut seller, self.party_rest(party));
        self.invoice.set("seller", seller);
    }

    fn buyer(&mut self, header: Element<'a>) {
        let party = child(header, "CessionarioCommittente");
        let transmission = child(header, "DatiTrasmissione");
        let code = self.xml.text(transmission, "CodiceDestinatario");
        let mut buyer = Obj::new(Kind::Buyer);
        self.identity(&mut buyer, party);
        buyer.set_opt("postalAddress", self.address(child(party, "Sede")));
        term(&mut buyer, &self.xml.texts.field("CodiceDestinatario"), code);
        term(&mut buyer, &self.xml.texts.field("PECDestinatario"), self.xml.text(transmission, "PECDestinatario"));
        terms(&mut buyer, self.party_rest(party));
        self.invoice.set("buyer", buyer);
    }

    fn representative(&mut self, party: Element<'a>) {
        if party.is_some() {
            let mut representative = Obj::new(Kind::SellerTaxRepresentative);
            representative.set("name", self.name(party));
            representative.set("vatIdentifier", self.vat_number(party));
            self.invoice.set("sellerTaxRepresentative", representative);
        }
    }

    fn identity(&mut self, result: &mut Obj, party: Element<'a>) {
        result.set("name", self.name(party));
        result.set_opt("vatIdentifier", some(self.vat_number(party)));
    }

    fn name(&mut self, party: Element<'a>) -> String {
        let person = at(party, &["DatiAnagrafici", "Anagrafica"]);
        joined(" ", ["Denominazione", "Nome", "Cognome"].map(|name| self.xml.text(person, name)))
    }

    fn vat_number(&mut self, party: Element<'a>) -> String {
        let number = at(party, &["DatiAnagrafici", "IdFiscaleIVA"]);
        self.xml.text(number, "IdPaese") + &self.xml.text(number, "IdCodice")
    }

    /// The fields of the personal data one by one, then what else the party has.
    fn party_rest(&mut self, party: Element<'a>) -> Vec<Entry> {
        let personal = child(party, "DatiAnagrafici");
        let parts = [child(personal, "Anagrafica"), personal, child(party, "IscrizioneREA"), child(party, "Contatti"), party];
        parts.into_iter().flat_map(|part| self.xml.rest(part)).collect()
    }

    fn address(&mut self, address: Element<'_>) -> Option<Obj> {
        address?;
        let mut result = Obj::new(Kind::PostalAddress);
        result.set("line1", joined(" ", [self.xml.text(address, "Indirizzo"), self.xml.text(address, "NumeroCivico")]));
        result.set("postCode", self.xml.text(address, "CAP"));
        let town = self.xml.text(address, "Comune");
        let province = some(self.xml.text(address, "Provincia")).map(|province| format!("({province})"));
        result.set("city", joined(" ", [town, province.unwrap_or_default()]));
        result.set("countryCode", self.xml.text(address, "Nazione"));
        Some(result)
    }

    fn contact(&mut self, contact: Element<'_>) -> Option<Obj> {
        let mut result = Obj::new(Kind::Contact);
        result.set_opt("telephone", some(self.xml.text(contact, "Telefono")));
        result.set_opt("email", some(self.xml.text(contact, "Email")));
        (!result.none_of(&["telephone", "email"])).then_some(result)
    }

    // ---- References ----

    fn references(&mut self, general: Element<'a>) {
        for name in REFERENCES {
            for reference in children(general, name).map(Some) {
                let number = ["IdDocumento", "NumeroDDT", "RiferimentoFase", "NumeroFatturaPrincipale"].map(|name| self.xml.text(reference, name));
                let day = ["Data", "DataDDT", "DataFatturaPrincipale"].map(|name| self.xml.day(reference, name));
                let lines: Vec<String> = children(reference, "RiferimentoNumeroLinea").map(|line| self.xml.own(Some(line))).collect();
                let lines = if lines.is_empty() { String::new() } else { lines.join(", ") };
                let lines = some(lines).map(|lines| format!("{} {lines}", self.xml.texts.field("RiferimentoNumeroLinea")));
                let said = dotted([joined(" ", number), joined(" ", day), lines.unwrap_or_default(), self.xml.left(reference)]);
                term(&mut self.invoice, &self.xml.texts.field(name), said);
            }
        }
    }

    // ---- Lines ----

    fn line(&mut self, element: Element<'a>) -> Obj {
        let mut line = Obj::new(Kind::InvoiceLine);
        line.set("id", self.xml.text(element, "NumeroLinea"));
        let mut item = Obj::new(Kind::Item);
        item.set("name", self.xml.text(element, "Descrizione"));
        line.set_opt("quantity", self.xml.number(element, "Quantita"));
        line.set_opt("quantityUnit", some(self.xml.text(element, "UnitaMisura")));
        let mut price = Obj::new(Kind::PriceDetails);
        price.set_opt("netPrice", self.xml.number(element, "PrezzoUnitario"));
        line.set("price", price);
        line.set_opt("netAmount", self.xml.number(element, "PrezzoTotale"));
        let mut vat = Obj::new(Kind::LineVat);
        vat.set_opt("rate", self.xml.number(element, "AliquotaIVA"));
        vat.set_opt("categoryCode", some(self.xml.text(element, "Natura")));
        line.set("lineVat", vat);
        if child(element, "DataInizioPeriodo").is_some() || child(element, "DataFinePeriodo").is_some() {
            let mut period = Obj::new(Kind::InvoicingPeriod);
            period.set_opt("startDate", self.xml.date(element, "DataInizioPeriodo"));
            period.set_opt("endDate", self.xml.date(element, "DataFinePeriodo"));
            line.set("period", period);
        }
        let mut details = Vec::new();
        for code in children(element, "CodiceArticolo").map(Some) {
            details.push(Entry { name: self.xml.text(code, "CodiceTipo"), value: self.xml.text(code, "CodiceValore") });
        }
        // The change applies to the unit price, by a rate or an amount, so it is shown as it is stated.
        for change in children(element, "ScontoMaggiorazione").map(Some) {
            let is_surcharge = self.xml.text(change, "Tipo") == "MG";
            let name = self.xml.texts.common(if is_surcharge { "surcharge" } else { "discount" });
            let percent = self.xml.number(change, "Percentuale").map(|percent| self.xml.texts.number(&percent) + " %");
            let value = dotted([percent.unwrap_or_default(), self.number(change, "Importo"), self.xml.left(change)]);
            details.push(Entry { name, value });
        }
        for other in children(element, "AltriDatiGestionali").map(Some) {
            let name = self.xml.text(other, "TipoDato");
            let text = self.xml.text(other, "RiferimentoTesto");
            let value = dotted([text, self.number(other, "RiferimentoNumero"), self.xml.day(other, "RiferimentoData"), self.xml.left(other)]);
            details.push(Entry { name, value });
        }
        details.extend(self.xml.rest(element));
        attributes(&mut item, details);
        line.set("item", item);
        line
    }

    /// The number a child holds, written in the language.
    fn number(&mut self, parent: Element<'_>, name: &str) -> String {
        self.xml.number(parent, name).map(|number| self.xml.texts.number(&number)).unwrap_or_default()
    }

    // ---- Allowances, charges, taxes and totals ----

    fn adjustments(&mut self, general: Element<'a>) {
        for change in children(general, "ScontoMaggiorazione").map(Some) {
            let (percent, amount) = (self.xml.number(change, "Percentuale"), self.xml.number(change, "Importo"));
            let is_surcharge = self.xml.text(change, "Tipo") == "MG";
            let (kind, list) = if is_surcharge { (Kind::DocumentCharge, "documentCharges") } else { (Kind::DocumentAllowance, "documentAllowances") };
            let mut result = Obj::new(kind);
            result.set_opt("percentage", percent);
            result.set_opt("amount", amount);
            self.invoice.push(list, result);
        }
        // The contribution to a professional's pension fund is part of the taxable amount, as a charge is.
        for fund in children(general, "DatiCassaPrevidenziale").map(Some) {
            let mut charge = Obj::new(Kind::DocumentCharge);
            charge.set("reasonCode", self.xml.text(fund, "TipoCassa"));
            for (field, name) in
                [("percentage", "AlCassa"), ("amount", "ImportoContributoCassa"), ("baseAmount", "ImponibileCassa"), ("vatRate", "AliquotaIVA")]
            {
                charge.set_opt(field, self.xml.number(fund, name));
            }
            charge.set_opt("vatCategoryCode", some(self.xml.text(fund, "Natura")));
            charge.set("reason", joined("; ", [self.xml.texts.field("DatiCassaPrevidenziale"), self.xml.left(fund)]));
            self.invoice.push("documentCharges", charge);
        }
    }

    fn breakdown(&mut self, recap: Element<'a>) -> Obj {
        let nature = self.xml.text(recap, "Natura");
        let due = self.xml.text(recap, "EsigibilitaIVA");
        let mut breakdown = Obj::new(Kind::VatBreakdown);
        breakdown.set_opt("rate", self.xml.number(recap, "AliquotaIVA"));
        let texts = &self.xml.texts;
        breakdown.set("categoryCode", if nature.is_empty() { texts.common("vat") } else { texts.value("Natura", &nature) });
        let due = some(due).map(|due| texts.value("EsigibilitaIVA", &due)).unwrap_or_default();
        breakdown.set_opt("taxableAmount", self.xml.number(recap, "ImponibileImporto"));
        breakdown.set_opt("taxAmount", self.xml.number(recap, "Imposta"));
        breakdown.set_opt("exemptionReason", some(dotted([self.xml.text(recap, "RiferimentoNormativo"), due, self.xml.left(recap)])));
        breakdown
    }

    fn totals(&mut self, general: Element<'a>, stated: Option<Decimal>) {
        let taxable = sum(self.invoice.list("vatBreakdowns"), "taxableAmount");
        let tax = sum(self.invoice.list("vatBreakdowns"), "taxAmount");
        let stated_total = self.xml.number(general, "ImportoTotaleDocumento");
        let invoice_total = stated_total.or_else(|| Some(plus(taxable.as_ref()?, tax.as_ref().unwrap_or(&zero()))));
        let amounts = |list: Vec<Node<'a, 'a>>, name| total(list.into_iter().filter_map(|n| decimal(&text(Some(n), &[name])))).filter(|n| !n.is_zero());
        let withheld = amounts(children(general, "DatiRitenuta").collect(), "ImportoRitenuta");
        // With split payment the buyer pays the VAT to the state and not to the seller.
        let recaps = children(child(self.body, "DatiBeniServizi"), "DatiRiepilogo");
        let split = amounts(recaps.filter(|recap| text(Some(*recap), &["EsigibilitaIVA"]) == "S").collect(), "Imposta");
        let deducted = total([&withheld, &split].into_iter().flatten().cloned()).filter(|n| !n.is_zero());
        if deducted.is_some() {
            let name = |there: bool, field| if there { self.xml.texts.field(field) } else { String::new() };
            let label = joined(" + ", [name(withheld.is_some(), "DatiRitenuta"), name(split.is_some(), "EsigibilitaIVA.S")]);
            self.labels.insert("app.paid", label);
        }
        let lines = sum(self.invoice.list("lines"), "netAmount");
        let allowances = sum(self.invoice.list("documentAllowances"), "amount").filter(|n| !n.is_zero());
        let charges = sum(self.invoice.list("documentCharges"), "amount").filter(|n| !n.is_zero());
        let due = stated.or_else(|| Some(minus(invoice_total.as_ref()?, deducted.as_ref().unwrap_or(&zero()))));
        let totals = self.invoice.obj_mut("documentTotals");
        totals.set_opt("lineNetTotal", lines);
        totals.set_opt("allowanceTotal", allowances);
        totals.set_opt("chargeTotal", charges);
        totals.set_opt("taxExclusiveTotal", taxable);
        totals.set_opt("taxTotal", tax);
        totals.set_opt("taxInclusiveTotal", invoice_total);
        totals.set_opt("prepaidAmount", deducted);
        totals.set_opt("roundingAmount", self.xml.number(general, "Arrotondamento"));
        totals.set_opt("payableAmount", due);
    }

    // ---- Payment ----

    /// The sum of the payments, or `None` when the invoice states none.
    fn payment(&mut self) -> Option<Decimal> {
        let blocks: Vec<Element> = children(self.body, "DatiPagamento").map(Some).collect();
        let parts: Vec<Element> = blocks.iter().flat_map(|block| children(*block, "DettaglioPagamento")).map(Some).collect();
        let first = *parts.first()?;
        let mut payment = Obj::new(Kind::PaymentInstructions);
        let mut lines = Vec::new();
        for block in blocks {
            let condition = self.xml.text(block, "CondizioniPagamento");
            lines.extend(some(condition).map(|condition| self.xml.texts.value("CondizioniPagamento", &condition)));
        }
        let means_of = |part: Element<'_>| text(part, &["ModalitaPagamento"]);
        let same_means = parts.iter().all(|part| means_of(*part) == means_of(first));
        if same_means {
            let means = self.xml.text(first, "ModalitaPagamento");
            payment.set("paymentMeansCode", self.xml.texts.value("ModalitaPagamento", &means));
        }
        let currency = self.invoice.str("currency").unwrap_or_default().to_string();
        let is_one = parts.len() == 1;
        let mut due = zero();
        for part in parts {
            let amount = self.xml.number(part, "ImportoPagamento");
            due = plus(&due, amount.as_ref().unwrap_or(&zero()));
            if is_one {
                self.invoice.set_opt("paymentDueDate", self.xml.date(part, "DataScadenzaPagamento"));
            } else {
                let means = self.xml.text(part, "ModalitaPagamento");
                let day = self.xml.day(part, "DataScadenzaPagamento");
                let texts = &self.xml.texts;
                let means = if same_means { String::new() } else { texts.value("ModalitaPagamento", &means) };
                lines.push(dotted([day, texts.money(amount.as_ref(), &currency), means]));
            }
            self.account(&mut payment, part);
            let more = self.xml.rest(part);
            if is_one {
                terms(&mut payment, more);
            } else if let Some(line) = lines.last_mut()
                && !more.is_empty()
            {
                *line = dotted([line.clone(), listed(&more)]);
            }
        }
        let mut terms = Obj::new(Kind::PaymentTerms);
        terms.set_opt("text", some(lines.join("\n")));
        self.invoice.set("paymentInstructions", payment);
        self.invoice.push("paymentTerms", terms);
        Some(due)
    }

    fn account(&mut self, payment: &mut Obj, part: Element<'a>) {
        let iban = self.xml.text(part, "IBAN");
        if iban.is_empty() {
            return;
        }
        let known = payment.list("creditTransfers").iter().filter_map(|t| t.as_obj()).find(|t| t.str("accountIdentifier") == Some(iban.as_str()));
        let Some(known) = known else {
            let mut transfer = Obj::new(Kind::CreditTransfer);
            transfer.set("accountIdentifier", iban);
            transfer.set_opt("accountName", some(self.xml.text(part, "Beneficiario")));
            transfer.set_opt("serviceProviderID", some(self.xml.text(part, "BIC")));
            payment.push("creditTransfers", transfer);
            return;
        };
        let says = |field, name| known.str(field).unwrap_or_default() == text(part, &[name]);
        if says("accountName", "Beneficiario") && says("serviceProviderID", "BIC") {
            self.xml.text(part, "Beneficiario");
            self.xml.text(part, "BIC");
        }
    }

    fn attachments(&mut self) {
        for element in children(self.body, "Allegati").map(Some) {
            let mut document = Obj::new(Kind::SupportingDocument);
            document.set("reference", self.xml.text(element, "NomeAttachment"));
            let format = self.xml.text(element, "FormatoAttachment");
            self.xml.leave_out(child(element, "Attachment"));
            let description = dotted([format, self.xml.text(element, "DescrizioneAttachment"), self.xml.left(element)]);
            document.set_opt("description", some(description));
            self.invoice.push("supportingDocuments", document);
        }
    }
}
