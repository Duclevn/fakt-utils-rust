//! Ported from `RuleSetVersionsTest` and `PeppolBisValidationTest` of the Java core.

use fakt_core::registry::{RULE_SET_VERSIONS_CODE, RuleSetVersions, UNAVAILABLE_CODE};
use fakt_core::{ValidationLayer, ValidationProfile, ValidationReport};

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn rsv(used: &str, default: Option<&str>) -> RuleSetVersions {
    RuleSetVersions::new("g:a", used, strings(&["2026.11", "2026.5", "2025.11"]), strings(&["Rules 2026.11", "Rules 2026.5", "Rules 2025.11"]), default)
}

fn round_trip(versions: RuleSetVersions) -> RuleSetVersions {
    let mut report = ValidationReport::new();
    versions.add_to(&mut report, "x.xml");
    RuleSetVersions::of(&report).unwrap()
}

#[test]
fn the_newest_version_is_the_default_when_none_is_named() {
    let v = round_trip(rsv("2026.11", None));
    assert_eq!("2026.11", v.default_version);
    assert!(v.default_used());
    assert!(v.latest_used());
}

#[test]
fn a_newest_release_that_is_not_yet_in_force_is_not_the_default() {
    let v = round_trip(rsv("2026.5", Some("2026.5")));
    assert_eq!("2026.5", v.default_version);
    assert!(v.default_used());
    assert!(!v.latest_used());
    assert!(!v.older_than_default());
}

#[test]
fn a_chosen_version_is_older_or_newer_than_the_default() {
    let older = round_trip(rsv("2025.11", Some("2026.5")));
    let newer = round_trip(rsv("2026.11", Some("2026.5")));
    assert!(!older.default_used());
    assert!(older.older_than_default());
    assert!(!newer.default_used());
    assert!(!newer.older_than_default());
    assert_eq!("2026.5", older.default_version);
}

#[test]
fn a_default_that_is_not_registered_counts_as_the_newest() {
    assert_eq!("2026.11", rsv("2026.5", Some("1999.1")).default_version);
}

// --- A Peppol BIS Billing 3.0 invoice declares itself through its CustomizationID, so the default
// (Auto) rule set already runs the Peppol rules.

const PEPPOL_BIS_BILLING: &str = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
const BUYER_ENDPOINT: &str = "      <cbc:EndpointID schemeID=\"0088\">5790000000029</cbc:EndpointID>\n";

fn invoice(buyer_endpoint: &str) -> String {
    let customization = PEPPOL_BIS_BILLING;
    format!(
        r#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:CustomizationID>{customization}</cbc:CustomizationID>
  <cbc:ProfileID>urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</cbc:ProfileID>
  <cbc:ID>PEPPOL-TEST-1</cbc:ID>
  <cbc:IssueDate>2026-11-24</cbc:IssueDate>
  <cbc:DueDate>2026-12-24</cbc:DueDate>
  <cbc:InvoiceTypeCode>380</cbc:InvoiceTypeCode>
  <cbc:DocumentCurrencyCode>EUR</cbc:DocumentCurrencyCode>
  <cbc:BuyerReference>REF-1</cbc:BuyerReference>
  <cac:AccountingSupplierParty>
    <cac:Party>
      <cbc:EndpointID schemeID="0088">5790000000012</cbc:EndpointID>
      <cac:PostalAddress>
        <cbc:StreetName>1 Example Street</cbc:StreetName>
        <cbc:CityName>Luxembourg</cbc:CityName>
        <cbc:PostalZone>1111</cbc:PostalZone>
        <cac:Country>
          <cbc:IdentificationCode>LU</cbc:IdentificationCode>
        </cac:Country>
      </cac:PostalAddress>
      <cac:PartyTaxScheme>
        <cbc:CompanyID>LU12345613</cbc:CompanyID>
        <cac:TaxScheme>
          <cbc:ID>VAT</cbc:ID>
        </cac:TaxScheme>
      </cac:PartyTaxScheme>
      <cac:PartyLegalEntity>
        <cbc:RegistrationName>Example Seller</cbc:RegistrationName>
      </cac:PartyLegalEntity>
    </cac:Party>
  </cac:AccountingSupplierParty>
  <cac:AccountingCustomerParty>
    <cac:Party>
{buyer_endpoint}      <cac:PostalAddress>
        <cbc:StreetName>2 Example Street</cbc:StreetName>
        <cbc:CityName>Luxembourg</cbc:CityName>
        <cbc:PostalZone>2222</cbc:PostalZone>
        <cac:Country>
          <cbc:IdentificationCode>LU</cbc:IdentificationCode>
        </cac:Country>
      </cac:PostalAddress>
      <cac:PartyLegalEntity>
        <cbc:RegistrationName>Example Buyer</cbc:RegistrationName>
      </cac:PartyLegalEntity>
    </cac:Party>
  </cac:AccountingCustomerParty>
  <cac:TaxTotal>
    <cbc:TaxAmount currencyID="EUR">17.00</cbc:TaxAmount>
    <cac:TaxSubtotal>
      <cbc:TaxableAmount currencyID="EUR">100.00</cbc:TaxableAmount>
      <cbc:TaxAmount currencyID="EUR">17.00</cbc:TaxAmount>
      <cac:TaxCategory>
        <cbc:ID>S</cbc:ID>
        <cbc:Percent>17</cbc:Percent>
        <cac:TaxScheme>
          <cbc:ID>VAT</cbc:ID>
        </cac:TaxScheme>
      </cac:TaxCategory>
    </cac:TaxSubtotal>
  </cac:TaxTotal>
  <cac:LegalMonetaryTotal>
    <cbc:LineExtensionAmount currencyID="EUR">100.00</cbc:LineExtensionAmount>
    <cbc:TaxExclusiveAmount currencyID="EUR">100.00</cbc:TaxExclusiveAmount>
    <cbc:TaxInclusiveAmount currencyID="EUR">117.00</cbc:TaxInclusiveAmount>
    <cbc:PayableAmount currencyID="EUR">117.00</cbc:PayableAmount>
  </cac:LegalMonetaryTotal>
  <cac:InvoiceLine>
    <cbc:ID>1</cbc:ID>
    <cbc:InvoicedQuantity unitCode="C62">1</cbc:InvoicedQuantity>
    <cbc:LineExtensionAmount currencyID="EUR">100.00</cbc:LineExtensionAmount>
    <cac:Item>
      <cbc:Name>Consulting service</cbc:Name>
      <cac:ClassifiedTaxCategory>
        <cbc:ID>S</cbc:ID>
        <cbc:Percent>17</cbc:Percent>
        <cac:TaxScheme>
          <cbc:ID>VAT</cbc:ID>
        </cac:TaxScheme>
      </cac:ClassifiedTaxCategory>
    </cac:Item>
    <cac:Price>
      <cbc:PriceAmount currencyID="EUR">100.00</cbc:PriceAmount>
    </cac:Price>
  </cac:InvoiceLine>
</Invoice>
"#
    )
}

fn validate(xml: &str) -> ValidationReport {
    fakt_core::validate_xml(xml.as_bytes(), "peppol-bis.xml", ValidationProfile::Default, "")
}

#[test]
fn auto_validates_a_peppol_bis_invoice_with_the_peppol_rule_set() {
    let report = validate(&invoice(BUYER_ENDPOINT));
    assert!(
        report.issues().iter().any(|i| i.layer == ValidationLayer::Ddd && i.code == "VESID" && i.message.starts_with("eu.peppol.bis3:invoice:")),
        "{:?}",
        report.issues()
    );
    assert!(!report.issues().iter().any(|i| i.code.ends_with("NOT-REGISTERED")), "{:?}", report.issues());
    assert!(!report.issues().iter().any(|i| i.blocking()), "{:?}", report.issues());
}

#[test]
fn auto_reports_a_peppol_only_rule() {
    // EN 16931 does not require the buyer's electronic address (BT-49); Peppol BIS does.
    let report = validate(&invoice(""));
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Phive && i.blocking() && i.code == "PEPPOL-EN16931-R010"), "{:?}", report.issues());
}

#[test]
fn auto_states_the_rule_set_and_its_registered_versions() {
    let report = validate(&invoice(BUYER_ENDPOINT));
    let v = RuleSetVersions::of(&report).unwrap();
    assert_eq!("eu.peppol.bis3:invoice", v.rule_set);
    assert!(v.default_used(), "{v:?}");
    assert!(v.versions.len() >= 2, "{v:?}");
    let mut distinct = v.versions.clone();
    distinct.dedup();
    assert_eq!(distinct, v.versions);
    assert_eq!(v.versions.len(), v.names.len());
    assert!(v.used_name().contains("Peppol") && v.used_name().contains(&v.used_version), "{}", v.used_name());
}

#[test]
fn validates_with_an_older_version_of_the_detected_rule_set() {
    let latest = RuleSetVersions::of(&validate(&invoice(""))).unwrap();
    let at = latest.versions.iter().position(|v| *v == latest.default_version).unwrap();
    let older = latest.versions[at + 1].clone();
    let report = fakt_core::validate_xml(invoice("").as_bytes(), "peppol-bis.xml", ValidationProfile::Default, &older);
    let used = RuleSetVersions::of(&report).unwrap();
    assert_eq!(older, used.used_version);
    assert!(!used.default_used());
    assert!(used.older_than_default());
    assert_eq!(latest.default_version, used.default_version);
    assert_eq!(latest.versions, used.versions);
    assert!(report.issues().iter().any(|i| i.code == RULE_SET_VERSIONS_CODE && i.message.contains("chosen instead of the default")), "{:?}", report.issues());
    assert!(report.issues().iter().any(|i| i.code == "PEPPOL-EN16931-R010"), "{:?}", report.issues());
    assert!(!report.issues().iter().any(|i| i.code.ends_with("ERROR")), "{:?}", report.issues());
}

#[test]
fn a_version_the_rule_set_does_not_register_is_a_fatal_finding() {
    let report = fakt_core::validate_xml(invoice(BUYER_ENDPOINT).as_bytes(), "peppol-bis.xml", ValidationProfile::Default, "1999.1");
    assert!(report.issues().iter().any(|i| i.fatal() && i.code == UNAVAILABLE_CODE), "{:?}", report.issues());
    assert!(RuleSetVersions::of(&report).is_none());
}
