//! `HybridXmlContextReader`: the seller's and buyer's countries (and the guideline) of the
//! embedded invoice XML, read the way Kaltblut's streaming reader reads them: only the first
//! element of each name is followed, except the repeatable tax registrations.

use crate::document::xml_text;
use crate::model::{Country, HybridXmlContext};

const CII_NS_RSM: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const CII_NS_RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const UBL_NS_CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
const UBL_NS_CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const UBL_NS_INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_NS_CREDITNOTE: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";

const CII_GUIDELINE_ID: &str = "rsm:ExchangedDocumentContext/ram:GuidelineSpecifiedDocumentContextParameter/ram:ID";
const CII_PROCESS_ID: &str = "rsm:ExchangedDocumentContext/ram:BusinessProcessSpecifiedDocumentContextParameter/ram:ID";
const CII_AGREEMENT: &str = "rsm:SupplyChainTradeTransaction/ram:ApplicableHeaderTradeAgreement";
const CII_PARTY_NAMES: [&str; 3] = ["SellerTradeParty", "SellerTaxRepresentativeTradeParty", "BuyerTradeParty"];
const CII_VAT_ID: &str = "/ram:SpecifiedTaxRegistration/ram:ID";
const CII_POSTAL_COUNTRY: &str = "/ram:PostalTradeAddress/ram:CountryID";
const UBL_CUSTOMIZATION_ID: &str = "cbc:CustomizationID";
const UBL_PROFILE_ID: &str = "cbc:ProfileID";
const UBL_PARTIES: [&str; 3] = ["cac:AccountingSupplierParty/cac:Party", "cac:TaxRepresentativeParty", "cac:AccountingCustomerParty/cac:Party"];
const UBL_TAX_SCHEME: &str = "/cac:PartyTaxScheme";
const UBL_COMPANY_ID: &str = "/cac:PartyTaxScheme/cbc:CompanyID";
const UBL_TAX_SCHEME_ID: &str = "/cac:PartyTaxScheme/cac:TaxScheme/cbc:ID";
const UBL_POSTAL_COUNTRY: &str = "/cac:PostalAddress/cac:Country/cbc:IdentificationCode";
const NON_COUNTRY_VAT_PREFIXES: [&str; 5] = ["EL", "XI", "EU", "IM", "IN"];

/// Reads the context of invoice XML; empty when it is not CII or UBL or cannot be read.
pub fn read_xml_context(xml: &[u8]) -> HybridXmlContext {
    let Some(text) = xml_text(xml) else { return HybridXmlContext::EMPTY };
    let Ok(doc) = roxmltree::Document::parse(&text) else { return HybridXmlContext::EMPTY };
    let root = doc.root_element();
    let (ns, local) = (root.tag_name().namespace().unwrap_or(""), root.tag_name().name());
    if ns == CII_NS_RSM && local == "CrossIndustryInvoice" {
        Collector::new(true).collect(root)
    } else if (ns == UBL_NS_INVOICE && local == "Invoice") || (ns == UBL_NS_CREDITNOTE && local == "CreditNote") {
        Collector::new(false).collect(root)
    } else {
        HybridXmlContext::EMPTY
    }
}

fn token(ns: Option<&str>) -> &'static str {
    match ns {
        Some(CII_NS_RAM) => "ram:",
        Some(CII_NS_RSM) => "rsm:",
        Some(UBL_NS_CBC) => "cbc:",
        Some(UBL_NS_CAC) => "cac:",
        _ => "?:",
    }
}

fn read_text(n: roxmltree::Node<'_, '_>) -> Option<String> {
    let t: String = n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
    let t = t.trim_matches(|c: char| c <= ' ');
    (!t.is_empty()).then(|| t.to_string())
}

fn upper(v: Option<String>) -> Option<String> {
    v.map(|s| s.to_uppercase())
}

fn vat_country_prefix(vat: Option<&str>) -> Option<String> {
    let v = vat?;
    let mut c = v.chars();
    let (a, b) = (c.next()?, c.next()?);
    if !a.is_ascii_alphabetic() || !b.is_ascii_alphabetic() {
        return None;
    }
    let p = format!("{a}{b}").to_uppercase();
    (!NON_COUNTRY_VAT_PREFIXES.contains(&p.as_str())).then_some(p)
}

fn resolve(seller_vat: Option<&str>, tax_rep_vat: Option<&str>, postal: Option<&str>) -> Country {
    if seller_vat.is_some() {
        return Country::from_country_code(seller_vat);
    }
    if tax_rep_vat.is_some() {
        return Country::from_country_code(tax_rep_vat);
    }
    Country::from_country_code(postal)
}

struct Collector {
    cii: bool,
    prefixes: Vec<String>,
    leaves: Vec<String>,
    branches: Vec<String>,
    customization_id: Option<String>,
    business_process: Option<String>,
    vat_id: [Option<String>; 3],
    vat_done: [bool; 3],
    postal: [Option<String>; 3],
    company_id: Option<String>,
    tax_scheme_id: Option<String>,
    stop: bool,
}

impl Collector {
    fn new(cii: bool) -> Collector {
        let parties: Vec<String> = if cii {
            CII_PARTY_NAMES.iter().map(|p| format!("{CII_AGREEMENT}/ram:{p}")).collect()
        } else {
            UBL_PARTIES.iter().map(|p| p.to_string()).collect()
        };
        let mut leaves: Vec<String> = Vec::new();
        if cii {
            leaves.extend([CII_GUIDELINE_ID.to_string(), CII_PROCESS_ID.to_string()]);
            for p in &parties {
                leaves.push(format!("{p}{CII_VAT_ID}"));
                leaves.push(format!("{p}{CII_POSTAL_COUNTRY}"));
            }
        } else {
            leaves.extend([UBL_CUSTOMIZATION_ID.to_string(), UBL_PROFILE_ID.to_string()]);
            for p in &parties {
                leaves.push(format!("{p}{UBL_COMPANY_ID}"));
                leaves.push(format!("{p}{UBL_TAX_SCHEME_ID}"));
                leaves.push(format!("{p}{UBL_POSTAL_COUNTRY}"));
            }
        }
        let mut branches = Vec::new();
        for l in &leaves {
            for (i, _) in l.match_indices('/') {
                if i > 0 && !branches.contains(&l[..i].to_string()) {
                    branches.push(l[..i].to_string());
                }
            }
        }
        Collector {
            cii,
            prefixes: parties.iter().map(|p| format!("{p}/")).collect(),
            leaves,
            branches,
            customization_id: None,
            business_process: None,
            vat_id: Default::default(),
            vat_done: [false; 3],
            postal: Default::default(),
            company_id: None,
            tax_scheme_id: None,
            stop: false,
        }
    }

    fn party(&self, path: &str) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for (i, p) in self.prefixes.iter().enumerate() {
            if path.starts_with(p.as_str()) && best.is_none_or(|(_, l)| p.len() > l) {
                best = Some((i, p.len()));
            }
        }
        best.map(|(i, _)| i)
    }

    fn collect(mut self, root: roxmltree::Node<'_, '_>) -> HybridXmlContext {
        self.walk(root, "", true);
        let seller_vat = vat_country_prefix(self.vat_id[0].as_deref());
        let buyer_vat = vat_country_prefix(self.vat_id[2].as_deref());
        let tax_rep_vat = vat_country_prefix(self.vat_id[1].as_deref());
        HybridXmlContext {
            syntax: Some(if self.cii { "CII" } else { "UBL" }),
            customization_id: self.customization_id,
            business_process_type: self.business_process,
            resolved_seller_country: resolve(seller_vat.as_deref(), tax_rep_vat.as_deref(), self.postal[0].as_deref()),
            seller_vat_country_code: seller_vat,
            seller_postal_country_code: self.postal[0].clone(),
            resolved_buyer_country: resolve(buyer_vat.as_deref(), None, self.postal[2].as_deref()),
            buyer_vat_country_code: buyer_vat,
            buyer_postal_country_code: self.postal[2].clone(),
        }
    }

    fn walk(&mut self, parent: roxmltree::Node<'_, '_>, parent_path: &str, is_root: bool) {
        let mut seen: Vec<String> = Vec::new();
        for child in parent.children().filter(|c| c.is_element()) {
            if self.stop {
                return;
            }
            let key = format!("{}{}", token(child.tag_name().namespace()), child.tag_name().name());
            if !self.cii && is_root && (key == "cac:InvoiceLine" || key == "cac:CreditNoteLine") {
                self.stop = true;
                return;
            }
            let first = !seen.contains(&key);
            if first {
                seen.push(key.clone());
            }
            let path = if is_root { key.clone() } else { format!("{parent_path}/{key}") };
            let repeatable = key == "ram:SpecifiedTaxRegistration" || key == "cac:PartyTaxScheme";
            if !first && !repeatable {
                continue;
            }
            if self.leaves.contains(&path) {
                self.on_leaf(child, &path);
            } else if self.branches.contains(&path) {
                if !self.cii && path.ends_with(UBL_TAX_SCHEME) {
                    self.company_id = None;
                    self.tax_scheme_id = None;
                }
                self.walk(child, &path, false);
                if self.stop {
                    return;
                }
                if !self.cii
                    && path.ends_with(UBL_TAX_SCHEME)
                    && let Some(p) = self.party(&path)
                    && !self.vat_done[p]
                    && self.tax_scheme_id.as_deref() == Some("VAT")
                {
                    self.vat_id[p] = self.company_id.clone();
                    self.vat_done[p] = true;
                }
                if self.cii && path == CII_AGREEMENT {
                    self.stop = true;
                    return;
                }
            }
        }
    }

    fn on_leaf(&mut self, n: roxmltree::Node<'_, '_>, path: &str) {
        if self.cii {
            if path == CII_GUIDELINE_ID {
                self.customization_id = read_text(n);
            } else if path == CII_PROCESS_ID {
                self.business_process = read_text(n);
            } else if let Some(p) = self.party(path) {
                if path.ends_with(CII_POSTAL_COUNTRY) {
                    self.postal[p] = upper(read_text(n));
                } else if !self.vat_done[p] && n.attribute("schemeID") == Some("VA") {
                    self.vat_id[p] = read_text(n);
                    self.vat_done[p] = true;
                }
            }
        } else if path == UBL_CUSTOMIZATION_ID {
            self.customization_id = read_text(n);
        } else if path == UBL_PROFILE_ID {
            self.business_process = read_text(n);
        } else if let Some(p) = self.party(path) {
            if path.ends_with(UBL_POSTAL_COUNTRY) {
                self.postal[p] = upper(read_text(n));
            } else if path.ends_with(UBL_COMPANY_ID) {
                self.company_id = read_text(n);
            } else {
                self.tax_scheme_id = read_text(n);
            }
        }
    }
}
