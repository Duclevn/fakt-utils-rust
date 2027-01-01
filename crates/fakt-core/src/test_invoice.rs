//! Test invoices with fictional companies: `TestInvoice` and `TestInvoiceWriter` of the Java core.
//!
//! The companies do not exist. Their identifiers have correct check digits, so other software
//! accepts them, and were not found in the public registers that could be asked.

use crate::date::Date;
use crate::decimal::Decimal;
use crate::dom::{self, Document, Element};
use crate::validate::ValidationProfile;
use crate::{FaktError, Result};

mod ebinterface;
mod fatturapa;
mod ksef;
mod xml;

pub const MAX_LINES: usize = 5;
pub const MAX_ADJUSTMENTS: usize = 5;
const MAX_DESCRIPTION: usize = 100;
const MAX_FATTURAPA_NUMBER: usize = 20;
const PAYMENT_DAYS: i64 = 30;

fn dec(s: &str) -> Decimal {
    s.parse().expect("a decimal literal")
}

pub fn max_quantity() -> Decimal {
    dec("9999")
}

pub fn max_amount() -> Decimal {
    dec("99999.99")
}

/// How the finished test invoice is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Ubl,
    Cii,
    EbInterface,
    FatturaPa,
    Ksef,
    /// A PDF that carries the CII XML.
    Pdf,
}

impl Container {
    pub fn extension(self) -> &'static str {
        if self == Container::Pdf { ".pdf" } else { ".xml" }
    }
}

macro_rules! enum_with_names {
    ($name:ident { $($variant:ident = $java:literal),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),*];
            /// The Java enum constant's name.
            pub fn java_name(self) -> &'static str { match self { $($name::$variant => $java),* } }
            pub fn from_java_name(s: &str) -> Option<$name> { Self::ALL.iter().copied().find(|v| v.java_name() == s) }
        }
    };
}

enum_with_names!(Format {
    PeppolBis = "PEPPOL_BIS",
    PeppolSelfBilling = "PEPPOL_SELF_BILLING",
    FacturxEn16931 = "FACTURX_EN16931",
    FacturxExtended = "FACTURX_EXTENDED",
    ExtendedCtcFr = "EXTENDED_CTC_FR",
    XrechnungUbl = "XRECHNUNG_UBL",
    XrechnungCii = "XRECHNUNG_CII",
    ZugferdEn16931 = "ZUGFERD_EN16931",
    ZugferdXrechnung = "ZUGFERD_XRECHNUNG",
    EbInterface = "EBINTERFACE",
    FatturaPa = "FATTURAPA",
    Ksef = "KSEF",
});

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::PeppolBis => "Peppol BIS Billing 3.0 (UBL XML)",
            Format::PeppolSelfBilling => "Peppol BIS Self-Billing 3.0 (UBL XML)",
            Format::FacturxEn16931 => "Factur-X EN 16931 (PDF)",
            Format::FacturxExtended => "Factur-X EXTENDED (PDF)",
            Format::ExtendedCtcFr => "France CTC EXTENDED-CTC-FR (CII XML)",
            Format::XrechnungUbl => "XRechnung 3.0 (UBL XML)",
            Format::XrechnungCii => "XRechnung 3.0 (CII XML)",
            Format::ZugferdEn16931 => "ZUGFeRD EN 16931 (PDF)",
            Format::ZugferdXrechnung => "ZUGFeRD XRECHNUNG (PDF)",
            Format::EbInterface => "ebInterface 6.1 (XML)",
            Format::FatturaPa => "FatturaPA 1.2 (XML)",
            Format::Ksef => "KSeF FA(3) (XML)",
        }
    }

    pub fn container(self) -> Container {
        match self {
            Format::PeppolBis | Format::PeppolSelfBilling | Format::XrechnungUbl => Container::Ubl,
            Format::ExtendedCtcFr | Format::XrechnungCii => Container::Cii,
            Format::EbInterface => Container::EbInterface,
            Format::FatturaPa => Container::FatturaPa,
            Format::Ksef => Container::Ksef,
            _ => Container::Pdf,
        }
    }

    /// The specification identifier (BT-24). That of a format that is not EN 16931 is its namespace.
    pub fn specification(self) -> &'static str {
        match self {
            Format::PeppolBis => "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0",
            Format::PeppolSelfBilling => "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:selfbilling:3.0",
            Format::FacturxEn16931 | Format::ZugferdEn16931 => "urn:cen.eu:en16931:2017",
            Format::FacturxExtended => "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
            Format::ExtendedCtcFr => "urn:cen.eu:en16931:2017#conformant#urn.cpro.gouv.fr:1p0:extended-ctc-fr",
            Format::XrechnungUbl | Format::XrechnungCii | Format::ZugferdXrechnung => "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0",
            Format::EbInterface => "http://www.ebinterface.at/schema/6p1/",
            Format::FatturaPa => "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2",
            Format::Ksef => "http://crd.gov.pl/wzor/2025/06/25/13775/",
        }
    }

    /// The type code (BT-3), a word in ebInterface. Poland corrects an invoice (KOR) instead of crediting it.
    pub fn type_code(self, credit_note: bool) -> &'static str {
        match (self, credit_note) {
            (Format::PeppolSelfBilling, false) => "389",
            (Format::PeppolSelfBilling, true) => "261",
            (Format::EbInterface, false) => "Invoice",
            (Format::EbInterface, true) => "CreditMemo",
            (Format::FatturaPa, false) => "TD01",
            (Format::FatturaPa, true) => "TD04",
            (Format::Ksef, false) => "VAT",
            (Format::Ksef, true) => "KOR",
            (_, false) => "380",
            (_, true) => "381",
        }
    }

    /// The rules the document is made for: France CTC for the French formats.
    pub fn validation_profile(self) -> ValidationProfile {
        match self {
            Format::FacturxEn16931 | Format::FacturxExtended | Format::ExtendedCtcFr => ValidationProfile::FranceCtc,
            _ => ValidationProfile::Default,
        }
    }
}

enum_with_names!(Process {
    Billing = "BILLING",
    SelfBilling = "SELF_BILLING",
    BillingWithResponse = "BILLING_WITH_RESPONSE",
    FranceRegulated = "FRANCE_REGULATED",
    FranceNonRegulated = "FRANCE_NON_REGULATED",
    S1 = "S1",
    B1 = "B1",
    M1 = "M1",
    S2 = "S2",
    B2 = "B2",
    M2 = "M2",
    None = "NONE",
});

impl Process {
    /// The business process identifier (BT-23); ebInterface, FatturaPA and KSeF state none.
    pub fn value(self) -> &'static str {
        match self {
            Process::Billing => "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0",
            Process::SelfBilling => "urn:fdc:peppol.eu:2017:poacc:selfbilling:01:1.0",
            Process::BillingWithResponse => "urn:peppol:bis:billing_with_response",
            Process::FranceRegulated => "urn:peppol:france:billing:regulated",
            Process::FranceNonRegulated => "urn:peppol:france:billing:non-regulated",
            Process::None => "",
            other => other.java_name(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Process::Billing => "Billing",
            Process::SelfBilling => "Self-billing",
            Process::BillingWithResponse => "Billing with response",
            Process::FranceRegulated => "France, regulated",
            Process::FranceNonRegulated => "France, non-regulated",
            Process::S1 => "Services",
            Process::B1 => "Goods",
            Process::M1 => "Goods and services",
            Process::S2 => "Services, already paid",
            Process::B2 => "Goods, already paid",
            Process::M2 => "Goods and services, already paid",
            Process::None => "None",
        }
    }

    /// The French rules then want the paid amount to be the total and nothing due (BR-FR-CO-09).
    pub fn already_paid(self) -> bool {
        matches!(self, Process::S2 | Process::B2 | Process::M2)
    }
}

/// A fictional company. `region`, `legal_id` and `legal_id_scheme` may be empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Company {
    pub name: &'static str,
    pub street: &'static str,
    pub postal_code: &'static str,
    pub city: &'static str,
    pub region: &'static str,
    pub vat_id: &'static str,
    pub legal_id: &'static str,
    pub legal_id_scheme: &'static str,
    pub endpoint_scheme: &'static str,
    pub endpoint_id: &'static str,
}

impl Company {
    /// The address as the country writes it on one line.
    pub fn address(&self, country: Country) -> String {
        let town =
            if country == Country::UnitedKingdom { format!("{} {}", self.city, self.postal_code) } else { format!("{} {}", self.postal_code, self.city) };
        format!("{}, {}{}", self.street, town, if self.region.is_empty() { String::new() } else { format!(" {}", self.region) })
    }

    pub fn participant_id(&self) -> String {
        format!("{}:{}", self.endpoint_scheme, self.endpoint_id)
    }
}

const fn company(
    name: &'static str,
    street: &'static str,
    postal_code: &'static str,
    city: &'static str,
    region: &'static str,
    vat_id: &'static str,
    legal_id: &'static str,
    legal_id_scheme: &'static str,
    endpoint_scheme: &'static str,
    endpoint_id: &'static str,
) -> Company {
    Company { name, street, postal_code, city, region, vat_id, legal_id, legal_id_scheme, endpoint_scheme, endpoint_id }
}

enum_with_names!(Country {
    Austria = "AUSTRIA",
    Belgium = "BELGIUM",
    France = "FRANCE",
    Germany = "GERMANY",
    Italy = "ITALY",
    Poland = "POLAND",
    Spain = "SPAIN",
    UnitedKingdom = "UNITED_KINGDOM",
});

struct CountryData {
    code: &'static str,
    label: &'static str,
    currency: &'static str,
    vat_rates: &'static str,
    lower_rate: &'static str,
    note: &'static str,
    formats: &'static [Format],
    seller: Company,
    buyer: Company,
}

impl Country {
    fn data(self) -> CountryData {
        use Format::*;
        match self {
            Country::Austria => CountryData {
                code: "AT",
                label: "Austria",
                currency: "EUR",
                vat_rates: "20 13 10 4.9 0",
                lower_rate: "10",
                note: "",
                formats: &[EbInterface, PeppolBis, PeppolSelfBilling],
                seller: company("Musterlieferant Test GmbH", "Beispielgasse 10", "1040", "Wien", "", "ATU99999993", "", "", "9914", "ATU99999993"),
                buyer: company("Mustereinkauf Test GmbH", "Musterweg 25", "8010", "Graz", "", "ATU99999984", "", "", "9914", "ATU99999984"),
            },
            Country::Belgium => CountryData {
                code: "BE",
                label: "Belgium",
                currency: "EUR",
                vat_rates: "21 12 6 0",
                lower_rate: "6",
                note: "",
                formats: &[PeppolBis, PeppolSelfBilling],
                seller: company("Test Seller BV", "Voorbeeldstraat 10", "1000", "Brussel", "", "BE0999999922", "0999999922", "0208", "0208", "0999999922"),
                buyer: company("Test Buyer SRL", "Rue de l'Exemple 25", "4000", "Liège", "", "BE0999999823", "0999999823", "0208", "0208", "0999999823"),
            },
            Country::France => CountryData {
                code: "FR",
                label: "France",
                currency: "EUR",
                vat_rates: "20 10 5.5 0",
                lower_rate: "5.5",
                note: "",
                formats: &[FacturxEn16931, FacturxExtended, ExtendedCtcFr, PeppolBis, PeppolSelfBilling],
                seller: company("Test Seller SARL", "10 rue de l'Exemple", "75002", "Paris", "", "FR79999999956", "999999956", "0002", "0225", "999999956"),
                buyer: company("Test Buyer SAS", "25 avenue du Modèle", "69003", "Lyon", "", "FR54999999980", "999999980", "0002", "0225", "999999980"),
            },
            Country::Germany => CountryData {
                code: "DE",
                label: "Germany",
                currency: "EUR",
                vat_rates: "19 7 0",
                lower_rate: "7",
                note: "",
                formats: &[XrechnungUbl, XrechnungCii, ZugferdEn16931, ZugferdXrechnung, PeppolBis, PeppolSelfBilling],
                seller: company("Test Seller GmbH", "Musterstraße 10", "10115", "Berlin", "", "DE999999995", "HRB 999998", "", "9930", "DE999999995"),
                buyer: company("Test Buyer GmbH", "Beispielweg 25", "80331", "München", "", "DE999999987", "HRB 999999", "", "9930", "DE999999987"),
            },
            Country::Italy => CountryData {
                code: "IT",
                label: "Italy",
                currency: "EUR",
                vat_rates: "22 10 5 4 0",
                lower_rate: "4",
                note: "",
                formats: &[FatturaPa, PeppolBis, PeppolSelfBilling],
                seller: company(
                    "Test Seller S.r.l.",
                    "Via dell'Esempio 10",
                    "00184",
                    "Roma",
                    "RM",
                    "IT99999990585",
                    "99999990585",
                    "",
                    "0211",
                    "IT99999990585",
                ),
                buyer: company("Test Buyer S.r.l.", "Via del Modello 25", "20121", "Milano", "MI", "IT99999980156", "99999980156", "", "0211", "IT99999980156"),
            },
            Country::Poland => CountryData {
                code: "PL",
                label: "Poland",
                currency: "PLN",
                vat_rates: "23 8 5 0",
                lower_rate: "5",
                note: "",
                formats: &[Ksef, PeppolBis, PeppolSelfBilling],
                seller: company(
                    "Test Seller Sp. z o.o.",
                    "ul. Przykładowa 10",
                    "00-001",
                    "Warszawa",
                    "",
                    "PL9999999982",
                    "9999999982",
                    "",
                    "9945",
                    "PL9999999982",
                ),
                buyer: company("Test Buyer Sp. z o.o.", "ul. Wzorcowa 25", "30-001", "Kraków", "", "PL9999999976", "9999999976", "", "9945", "PL9999999976"),
            },
            Country::Spain => CountryData {
                code: "ES",
                label: "Spain",
                currency: "EUR",
                vat_rates: "21 10 4 0",
                lower_rate: "4",
                note: "A Peppol invoice. The format of the Spanish tax agency (AEAT) for domestic invoices is not available here.",
                formats: &[PeppolBis, PeppolSelfBilling],
                seller: company("Test Seller S.L.", "Calle del Ejemplo 10", "28001", "Madrid", "", "ESB28999993", "B28999993", "", "9920", "ESB28999993"),
                buyer: company("Test Buyer S.L.", "Avenida del Modelo 25", "46001", "València", "", "ESB46999991", "B46999991", "", "9920", "ESB46999991"),
            },
            Country::UnitedKingdom => CountryData {
                code: "GB",
                label: "United Kingdom",
                currency: "GBP",
                vat_rates: "20 5 0",
                lower_rate: "0",
                note: "",
                formats: &[PeppolBis, PeppolSelfBilling],
                seller: company("Test Seller Ltd", "10 Example Street", "EC1A 1BB", "London", "", "GB999999973", "99999998", "", "9932", "GB999999973"),
                buyer: company("Test Buyer Ltd", "25 Sample Road", "M1 1AE", "Manchester", "", "GB999999875", "99999999", "", "9932", "GB999999875"),
            },
        }
    }

    pub fn code(self) -> &'static str {
        self.data().code
    }

    pub fn label(self) -> &'static str {
        self.data().label
    }

    pub fn currency(self) -> &'static str {
        self.data().currency
    }

    /// The VAT rates, the standard one first.
    pub fn vat_rates(self) -> Vec<Decimal> {
        self.data().vat_rates.split(' ').map(dec).collect()
    }

    /// Which domestic format is missing here; empty when none is.
    pub fn note(self) -> &'static str {
        self.data().note
    }

    /// The formats, the usual one first.
    pub fn formats(self) -> &'static [Format] {
        self.data().formats
    }

    pub fn seller(self) -> Company {
        self.data().seller
    }

    pub fn buyer(self) -> Company {
        self.data().buyer
    }

    /// The two lines every new test invoice starts with.
    pub fn sample_lines(self) -> Vec<Line> {
        vec![
            Line { description: "Consulting day".into(), quantity: dec("2"), net_price: dec("450.00"), vat_rate: self.vat_rates()[0] },
            Line { description: "Training manual".into(), quantity: dec("5"), net_price: dec("24.90"), vat_rate: dec(self.data().lower_rate) },
        ]
    }
}

/// One invoice line: quantity times net price, at one VAT rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub description: String,
    pub quantity: Decimal,
    pub net_price: Decimal,
    pub vat_rate: Decimal,
}

fn is_xml_text(s: &str) -> bool {
    s.chars().all(|c| {
        let c = c as u32;
        c == 0x9 || (0x20..=0xD7FF).contains(&c) || (0xE000..=0xFFFD).contains(&c) || c >= 0x10000
    })
}

fn require_positive(value: &Decimal, decimals: i64, max: &Decimal, message: &str) -> Result<()> {
    if value.signum() <= 0 || value > max || value.stripped_scale() > decimals {
        return Err(facturx!(TEST_AMOUNT, "{}", message));
    }
    Ok(())
}

impl Line {
    /// Checks a line as the Java record's constructor does; the description is stripped.
    pub fn new(description: &str, quantity: Decimal, net_price: Decimal, vat_rate: Decimal) -> Result<Line> {
        let description = java_compat::strip(description).to_string();
        let len = description.encode_utf16().count();
        if description.is_empty() || len > MAX_DESCRIPTION || !is_xml_text(&description) {
            return Err(facturx!(TEST_DESCRIPTION, "Description: 1 to {} characters", MAX_DESCRIPTION));
        }
        require_positive(&quantity, 3, &max_quantity(), "Quantity: above 0, up to 9,999, at most 3 decimals")?;
        require_positive(&net_price, 4, &max_amount(), "Net price: above 0, up to 99,999.99, at most 4 decimals")?;
        Ok(Line { description, quantity, net_price, vat_rate })
    }

    /// Quantity times net price, before the line's own discounts and charges.
    pub fn amount(&self) -> Decimal {
        self.quantity.multiply(&self.net_price).set_scale_half_up(2)
    }
}

/// A discount or a freight charge on line `line` (from 0) or, with [`WHOLE_INVOICE`], on the whole
/// invoice. `vat_rate` counts only there.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustment {
    pub charge: bool,
    pub line: i32,
    pub amount: Decimal,
    pub vat_rate: Option<Decimal>,
}

pub const WHOLE_INVOICE: i32 = -1;

impl Adjustment {
    pub fn new(charge: bool, line: i32, amount: Decimal, vat_rate: Option<Decimal>) -> Result<Adjustment> {
        require_positive(&amount, 2, &max_amount(), "Discount or charge: above 0, up to 99,999.99, at most 2 decimals")?;
        let amount = amount.set_scale_half_up(2);
        if line < WHOLE_INVOICE {
            return Err(FaktError::Facturx("line".into()));
        }
        if line == WHOLE_INVOICE && vat_rate.is_none() {
            return Err(FaktError::Facturx("vatRate".into()));
        }
        Ok(Adjustment { charge, line, amount, vat_rate })
    }

    fn signed(&self) -> Decimal {
        if self.charge { self.amount } else { self.amount.negate() }
    }
}

/// The taxable amount and VAT of one rate.
#[derive(Debug, Clone, PartialEq)]
pub struct VatTotal {
    pub rate: Decimal,
    pub taxable: Decimal,
    pub tax: Decimal,
}

/// The totals of EN 16931; `vat` starts with the highest rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Totals {
    pub line_amounts: Vec<Decimal>,
    pub lines: Decimal,
    pub discounts: Decimal,
    pub charges: Decimal,
    pub net: Decimal,
    pub vat: Vec<VatTotal>,
    pub tax: Decimal,
    pub total: Decimal,
    pub paid: Decimal,
    pub due: Decimal,
}

impl Totals {
    /// Also for input no invoice could have: the form shows what it adds up to.
    pub fn of(lines: &[Line], adjustments: &[Adjustment], already_paid: bool) -> Totals {
        let zero = Decimal::new(0, 2);
        let mut line_amounts = Vec::new();
        // A TreeMap with the reversed natural order: the first key of an equal rate stays.
        let mut taxable: Vec<(Decimal, Decimal)> = Vec::new();
        let merge = |rate: Decimal, amount: Decimal, taxable: &mut Vec<(Decimal, Decimal)>| {
            if let Some(entry) = taxable.iter_mut().find(|(r, _)| *r == rate) {
                entry.1 = entry.1.add(&amount);
            } else {
                taxable.push((rate, amount));
            }
        };
        let mut sum = zero;
        for (index, line) in lines.iter().enumerate() {
            let mut amount = line.amount();
            for a in adjustments {
                if a.line == index as i32 {
                    amount = amount.add(&a.signed());
                }
            }
            line_amounts.push(amount);
            sum = sum.add(&amount);
            merge(line.vat_rate, amount, &mut taxable);
        }
        let mut discounts = zero;
        let mut charges = zero;
        for a in adjustments {
            if a.line == WHOLE_INVOICE {
                merge(a.vat_rate.expect("a rate on a whole-invoice adjustment"), a.signed(), &mut taxable);
                if a.charge {
                    charges = charges.add(&a.amount);
                } else {
                    discounts = discounts.add(&a.amount);
                }
            }
        }
        taxable.sort_by_key(|(rate, _)| std::cmp::Reverse(*rate));
        let mut vat = Vec::new();
        let mut tax = zero;
        for (rate, base) in taxable {
            let amount = base.multiply(&rate).move_point_left(2).set_scale_half_up(2);
            tax = tax.add(&amount);
            vat.push(VatTotal { rate, taxable: base, tax: amount });
        }
        let net = sum.subtract(&discounts).add(&charges);
        let total = net.add(&tax);
        let paid = if already_paid { total } else { zero };
        Totals { line_amounts, lines: sum, discounts, charges, net, vat, tax, total, paid, due: total.subtract(&paid) }
    }
}

/// What a test invoice is made from.
#[derive(Debug, Clone, PartialEq)]
pub struct TestInvoice {
    pub country: Country,
    pub format: Format,
    pub process: Process,
    pub credit_note: bool,
    pub number: String,
    pub issue_date: Date,
    pub preceding_number: String,
    pub preceding_date: Option<Date>,
    pub lines: Vec<Line>,
    pub adjustments: Vec<Adjustment>,
}

/// The characters and length the French rules allow in an invoice number (BR-FR-01, BR-FR-02).
fn is_number(number: &str) -> bool {
    (1..=35).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_alphanumeric() || b"-+_/".contains(&b))
}

/// FatturaPA allows 20 characters, of which the SdI wants one to be a digit (00425).
pub fn is_valid_number(format: Format, number: &str) -> bool {
    let fits = format != Format::FatturaPa || number.len() <= MAX_FATTURAPA_NUMBER && number.bytes().any(|b| b.is_ascii_digit());
    is_number(number) && fits
}

/// The first and last year of a date. The schema of KSeF takes due dates from July 2016 to the first day of 2050.
pub fn years(format: Format) -> (i32, i32) {
    if format == Format::Ksef { (2017, 2048) } else { (2000, 2099) }
}

pub fn is_valid_date(format: Format, date: Option<Date>) -> bool {
    let (first, last) = years(format);
    date.is_some_and(|d| (first..=last).contains(&d.year))
}

/// The processes (BT-23) the rules of `format` accept; the first is the usual one.
pub fn processes(country: Country, format: Format, credit_note: bool) -> Vec<Process> {
    use Process::*;
    match format {
        Format::PeppolBis | Format::PeppolSelfBilling => {
            let mut p = vec![if format == Format::PeppolBis { Billing } else { SelfBilling }, BillingWithResponse];
            if country == Country::France {
                p.extend([FranceRegulated, FranceNonRegulated]);
            }
            p
        }
        Format::FacturxEn16931 | Format::FacturxExtended | Format::ExtendedCtcFr => {
            if credit_note {
                vec![S1, B1, M1]
            } else {
                vec![S1, B1, M1, S2, B2, M2]
            }
        }
        Format::EbInterface | Format::FatturaPa | Format::Ksef => vec![Process::None],
        _ => vec![Billing],
    }
}

/// Whether FatturaPA takes the text: nothing beyond ISO 8859-1.
pub fn is_latin(text: &str) -> bool {
    text.chars().all(|c| c <= '\u{FF}')
}

fn require_rate(country: Country, rate: &Decimal) -> Result<()> {
    if !country.vat_rates().iter().any(|r| r == rate) {
        return Err(facturx!(TEST_RATE, "{} % is not a VAT rate of {}.", rate.to_plain_string(), country.label()));
    }
    Ok(())
}

impl TestInvoice {
    /// Checks the invoice as the Java record's constructor does.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        country: Country,
        format: Format,
        process: Process,
        credit_note: bool,
        number: &str,
        issue_date: Option<Date>,
        preceding_number: &str,
        preceding_date: Option<Date>,
        lines: Vec<Line>,
        adjustments: Vec<Adjustment>,
    ) -> Result<TestInvoice> {
        if !country.formats().contains(&format) {
            return Err(facturx!(TEST_FORMAT, "{} is not available for {}.", format.label(), country.label()));
        }
        if !processes(country, format, credit_note).contains(&process) {
            return Err(facturx!(TEST_PROCESS, "The process {} is not valid for this document.", process.value()));
        }
        let require_number = |field: &str, v: &str| {
            if !is_number(v) {
                return Err(facturx!(TEST_NUMBER, "{}: 1 to 35 letters, digits or - + _ /", field));
            }
            if !is_valid_number(format, v) {
                return Err(facturx!(TEST_NUMBER, "{}: FatturaPA takes at most 20 characters, one of them a digit", field));
            }
            Ok(())
        };
        let require_date = |field: &str, d: Option<Date>| {
            if is_valid_date(format, d) {
                return Ok(());
            }
            if format == Format::Ksef {
                return Err(facturx!(TEST_DATE, "{}: a date from 2017 to 2048", field));
            }
            Err(facturx!(TEST_DATE, "{}: a date from 2000 to 2099", field))
        };
        require_number("Invoice number", number)?;
        require_date("Issue date", issue_date)?;
        let (preceding_number, preceding_date) = if credit_note {
            require_number("Preceding invoice", preceding_number)?;
            require_date("Preceding invoice date", preceding_date)?;
            (preceding_number.to_string(), preceding_date)
        } else {
            (String::new(), None)
        };
        if lines.is_empty() || lines.len() > MAX_LINES || adjustments.len() > MAX_ADJUSTMENTS {
            return Err(facturx!(TEST_LINES, "A test invoice has 1 to {} lines and at most {} discounts and charges.", MAX_LINES, MAX_ADJUSTMENTS));
        }
        for line in &lines {
            require_rate(country, &line.vat_rate)?;
            if format == Format::FatturaPa && !is_latin(&line.description) {
                return Err(facturx!(TEST_LATIN_DESCRIPTION, "Description: FatturaPA takes the letters of Western Europe only, and no € sign"));
            }
        }
        for a in &adjustments {
            if a.line >= lines.len() as i32 {
                return Err(facturx!(TEST_ADJUSTMENT, "A discount or charge belongs to a line that does not exist."));
            }
            if a.line < 0 {
                require_rate(country, a.vat_rate.as_ref().expect("checked by Adjustment::new"))?;
            }
        }
        let totals = Totals::of(&lines, &adjustments, process.already_paid());
        if totals.line_amounts.iter().any(|a| a.signum() < 0) {
            return Err(facturx!(TEST_DISCOUNT, "A discount is larger than its line"));
        }
        for vat in &totals.vat {
            if vat.taxable.signum() < 0 {
                return Err(facturx!(TEST_DISCOUNT, "The discount is larger than the lines at {} % VAT", vat.rate.to_plain_string()));
            }
        }
        Ok(TestInvoice {
            country,
            format,
            process,
            credit_note,
            number: number.into(),
            issue_date: issue_date.expect("checked"),
            preceding_number,
            preceding_date,
            lines,
            adjustments,
        })
    }

    /// The totals as the invoice states them.
    pub fn totals(&self) -> Totals {
        Totals::of(&self.lines, &self.adjustments, self.process.already_paid())
    }

    /// The invoice in its own format when that is ebInterface, FatturaPA or KSeF FA(3), and otherwise as UBL 2.1, of
    /// which the other formats are made (`FacturxService.createTestInvoice`).
    pub fn to_xml(&self) -> Vec<u8> {
        let xml = match self.format.container() {
            Container::EbInterface => ebinterface::write(self),
            Container::FatturaPa => fatturapa::write(self),
            Container::Ksef => ksef::write(self),
            Container::Ubl | Container::Cii | Container::Pdf => Writer { invoice: self, currency: self.country.currency() }.write(),
        };
        xml.into_bytes()
    }
}

const UBL: &str = "urn:oasis:names:specification:ubl:schema:xsd:";
const CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

struct Writer<'a> {
    invoice: &'a TestInvoice,
    currency: &'static str,
}

fn group<'e>(parent: &'e mut Element, name: &str) -> &'e mut Element {
    parent.append(Element::new(CAC, &format!("cac:{name}")))
}

fn text<'e>(parent: &'e mut Element, name: &str, value: &str) -> &'e mut Element {
    let e = parent.append(Element::new(CBC, &format!("cbc:{name}")));
    e.set_text_content(value);
    e
}

impl Writer<'_> {
    fn write(&self) -> String {
        let inv = self.invoice;
        let credit = inv.credit_note;
        let country = inv.country;
        let format = inv.format;
        let name = if credit { "CreditNote" } else { "Invoice" };
        let ns = format!("{UBL}{name}-2");
        let mut root = Element::new(&ns, name);
        root.declarations = vec![("".into(), root.ns.clone()), ("cac".into(), CAC.into()), ("cbc".into(), CBC.into())];
        text(&mut root, "CustomizationID", format.specification());
        text(&mut root, "ProfileID", inv.process.value());
        text(&mut root, "ID", &inv.number);
        text(&mut root, "IssueDate", &inv.issue_date.to_string());
        if !credit {
            // An invoice that is already paid was due when it was issued.
            let days = if inv.process.already_paid() { 0 } else { PAYMENT_DAYS };
            text(&mut root, "DueDate", &inv.issue_date.plus_days(days).to_string());
        }
        text(&mut root, &format!("{name}TypeCode"), format.type_code(credit));
        if format.validation_profile() == ValidationProfile::FranceCtc {
            // The three notes the French rules want on every invoice (BR-FR-05).
            text(&mut root, "Note", "#PMT#Indemnité forfaitaire pour frais de recouvrement : 40 EUR");
            text(&mut root, "Note", "#PMD#Pénalités de retard : trois fois le taux d'intérêt légal");
            text(&mut root, "Note", "#AAB#Pas d'escompte pour paiement anticipé");
        }
        text(&mut root, "DocumentCurrencyCode", self.currency);
        text(&mut root, "BuyerReference", "TEST-REFERENCE");
        if credit {
            let reference = group(group(&mut root, "BillingReference"), "InvoiceDocumentReference");
            text(reference, "ID", &inv.preceding_number);
            text(reference, "IssueDate", &inv.preceding_date.map(|d| d.to_string()).unwrap_or_default());
        }
        self.party(group(&mut root, "AccountingSupplierParty"), &country.seller(), true);
        self.party(group(&mut root, "AccountingCustomerParty"), &country.buyer(), false);
        text(group(&mut root, "Delivery"), "ActualDeliveryDate", &inv.issue_date.to_string());
        if country == Country::Germany {
            // The German rules want payment instructions; code 1 needs no bank account.
            text(group(&mut root, "PaymentMeans"), "PaymentMeansCode", "1");
        }
        if credit {
            text(group(&mut root, "PaymentTerms"), "Note", &format!("{PAYMENT_DAYS} days"));
        }
        for a in &inv.adjustments {
            if a.line == WHOLE_INVOICE {
                let e = self.adjustment(&mut root, a);
                self.tax_category(e, "TaxCategory", a.vat_rate.as_ref().expect("checked"));
            }
        }
        let totals = inv.totals();
        self.totals(&mut root, &totals);
        for index in 0..inv.lines.len() {
            self.line(&mut root, index, &totals);
        }
        dom::serialize(&Document::with_root(root), true)
    }

    fn party(&self, parent: &mut Element, c: &Company, seller: bool) {
        let party = group(parent, "Party");
        text(party, "EndpointID", c.endpoint_id).set_attribute("schemeID", c.endpoint_scheme);
        let address = group(party, "PostalAddress");
        text(address, "StreetName", c.street);
        text(address, "CityName", c.city);
        text(address, "PostalZone", c.postal_code);
        if !c.region.is_empty() {
            text(address, "CountrySubentity", c.region);
        }
        text(group(address, "Country"), "IdentificationCode", self.invoice.country.code());
        let tax = group(party, "PartyTaxScheme");
        text(tax, "CompanyID", c.vat_id);
        text(group(tax, "TaxScheme"), "ID", "VAT");
        let legal = group(party, "PartyLegalEntity");
        text(legal, "RegistrationName", c.name);
        if !c.legal_id.is_empty() {
            let id = text(legal, "CompanyID", c.legal_id);
            if !c.legal_id_scheme.is_empty() {
                id.set_attribute("schemeID", c.legal_id_scheme);
            }
        }
        if seller && self.invoice.country == Country::Germany {
            // The number is one the German regulator keeps free for fiction.
            let contact = group(party, "Contact");
            text(contact, "Name", "Erika Mustermann");
            text(contact, "Telephone", "+49 30 23125000");
            text(contact, "ElectronicMail", "test@example.com");
        }
    }

    fn amount(&self, parent: &mut Element, name: &str, value: &Decimal) {
        text(parent, name, &value.to_plain_string()).set_attribute("currencyID", self.currency);
    }

    fn totals(&self, root: &mut Element, t: &Totals) {
        let tax = group(root, "TaxTotal");
        self.amount(tax, "TaxAmount", &t.tax);
        for vat in &t.vat {
            let sub = group(tax, "TaxSubtotal");
            self.amount(sub, "TaxableAmount", &vat.taxable);
            self.amount(sub, "TaxAmount", &vat.tax);
            self.tax_category(sub, "TaxCategory", &vat.rate);
        }
        let m = group(root, "LegalMonetaryTotal");
        self.amount(m, "LineExtensionAmount", &t.lines);
        self.amount(m, "TaxExclusiveAmount", &t.net);
        self.amount(m, "TaxInclusiveAmount", &t.total);
        if t.discounts.signum() > 0 {
            self.amount(m, "AllowanceTotalAmount", &t.discounts);
        }
        if t.charges.signum() > 0 {
            self.amount(m, "ChargeTotalAmount", &t.charges);
        }
        if self.invoice.process.already_paid() {
            self.amount(m, "PrepaidAmount", &t.paid);
        }
        self.amount(m, "PayableAmount", &t.due);
    }

    fn line(&self, root: &mut Element, index: usize, t: &Totals) {
        let credit = self.invoice.credit_note;
        let line = &self.invoice.lines[index];
        let e = group(root, if credit { "CreditNoteLine" } else { "InvoiceLine" });
        text(e, "ID", &(index + 1).to_string());
        text(e, if credit { "CreditedQuantity" } else { "InvoicedQuantity" }, &line.quantity.to_plain_string()).set_attribute("unitCode", "C62");
        self.amount(e, "LineExtensionAmount", &t.line_amounts[index]);
        for a in &self.invoice.adjustments {
            if a.line == index as i32 {
                self.adjustment(e, a);
            }
        }
        let item = group(e, "Item");
        text(item, "Name", &line.description);
        self.tax_category(item, "ClassifiedTaxCategory", &line.vat_rate);
        self.amount(group(e, "Price"), "PriceAmount", &line.net_price);
    }

    fn adjustment<'e>(&self, parent: &'e mut Element, a: &Adjustment) -> &'e mut Element {
        let e = group(parent, "AllowanceCharge");
        text(e, "ChargeIndicator", if a.charge { "true" } else { "false" });
        text(e, "AllowanceChargeReasonCode", if a.charge { "FC" } else { "95" });
        text(e, "AllowanceChargeReason", if a.charge { "Freight service" } else { "Discount" });
        self.amount(e, "Amount", &a.amount);
        e
    }

    fn tax_category(&self, parent: &mut Element, name: &str, rate: &Decimal) {
        let c = group(parent, name);
        text(c, "ID", if rate.signum() == 0 { "Z" } else { "S" });
        text(c, "Percent", &rate.to_plain_string());
        text(group(c, "TaxScheme"), "ID", "VAT");
    }
}
