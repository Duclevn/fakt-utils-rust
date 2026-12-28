//! Ported from `PeppolServiceTest` of the Java core. Java's interrupt and linkage-error cases are
//! a failed lookup here, as any other error of the network client.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fakt_core::document::{FacturxDocument, InvoiceSourceType, InvoiceSummary};
use fakt_core::peppol::*;
use fakt_core::report::ValidationReport;

struct Fake<F: Fn(&ParticipantId, Environment) -> Result<NetworkResult, String> + Send + Sync>(F);

impl<F: Fn(&ParticipantId, Environment) -> Result<NetworkResult, String> + Send + Sync> NetworkClient for Fake<F> {
    fn lookup(&self, p: &ParticipantId, e: Environment) -> Result<NetworkResult, String> {
        (self.0)(p, e)
    }
}

fn july5() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_783_209_600) // 2026-07-05T00:00:00Z
}

fn network(registered: bool, capability: BillingCapability, message: &str) -> NetworkResult {
    NetworkResult { registered, billing_capability: capability, message: message.into(), discovery_details: DiscoveryDetails::default() }
}

fn registered() -> Result<NetworkResult, String> {
    Ok(network(true, BillingCapability::Supported, "registered"))
}

fn service<F: Fn(&ParticipantId, Environment) -> Result<NetworkResult, String> + Send + Sync>(f: F) -> Service<Fake<F>> {
    Service::with_clock(Fake(f), july5)
}

fn pid(s: &str, v: &str) -> ParticipantId {
    ParticipantId::new(s, v).unwrap()
}

fn result(status: Status, document_types: &[&str]) -> Option<LookupResult> {
    Some(LookupResult {
        environment: Environment::Production,
        status,
        billing_capability: BillingCapability::Unknown,
        checked_at: july5(),
        message: String::new(),
        discovery_details: DiscoveryDetails::inferred(
            "sml.example",
            "https://smp.example",
            document_types.iter().map(|s| s.to_string()).collect(),
            vec![],
            vec![],
            vec![],
            None,
        ),
    })
}

fn result_with(status: Status, document_types: &[&str], endpoints: Vec<EndpointDetails>) -> Option<LookupResult> {
    Some(LookupResult {
        environment: Environment::Test,
        status,
        billing_capability: BillingCapability::Unknown,
        checked_at: july5(),
        message: String::new(),
        discovery_details: DiscoveryDetails::new(
            "sml.example",
            "https://smp.example",
            document_types.iter().map(|s| s.to_string()).collect(),
            endpoints,
            vec![],
            vec![],
            Default::default(),
        ),
    })
}

fn result_with_statuses(
    document_type: &str,
    endpoints: Vec<EndpointDetails>,
    status: EndpointMetadataStatus,
    more: &[(&str, EndpointMetadataStatus)],
) -> Option<LookupResult> {
    let mut statuses = std::collections::BTreeMap::new();
    statuses.insert(document_type.to_string(), status);
    for (k, v) in more {
        statuses.insert(k.to_string(), *v);
    }
    Some(LookupResult {
        environment: Environment::Test,
        status: Status::Registered,
        billing_capability: BillingCapability::Unknown,
        checked_at: july5(),
        message: String::new(),
        discovery_details: DiscoveryDetails::new("sml.example", "https://smp.example", vec![document_type.into()], endpoints, vec![], vec![], statuses),
    })
}

fn endpoint(document_type: &str, process: &str, active: bool) -> EndpointDetails {
    endpoint_on(document_type, process, active, "peppol-transport-as4-v2_0")
}

fn endpoint_on(document_type: &str, process: &str, active: bool, transport: &str) -> EndpointDetails {
    EndpointDetails {
        document_type: document_type.into(),
        process: process.into(),
        transport_profile: transport.into(),
        endpoint_url: "https://ap.example.test/as4".into(),
        service_description: "Synthetic active endpoint".into(),
        active,
        ..Default::default()
    }
}

fn seller(scheme: Option<&str>, value: &str) -> EndpointCandidate {
    let attribute = scheme.map(|s| format!(" schemeID=\"{s}\"")).unwrap_or_default();
    let xml = format!(
        r#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:SupplyChainTradeTransaction>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:SellerTradeParty><ram:URIUniversalCommunication><ram:URIID{attribute}>{value}</ram:URIID></ram:URIUniversalCommunication></ram:SellerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>"#
    );
    find_endpoints(xml.as_bytes()).unwrap().remove(0)
}

fn document(path: &str, source_type: InvoiceSourceType, xml: &str, summary: InvoiceSummary) -> FacturxDocument {
    FacturxDocument {
        source_path: PathBuf::from(path),
        source_type,
        pdf_page_count: if source_type == InvoiceSourceType::Pdf { 1 } else { 0 },
        original_xml: xml.as_bytes().to_vec(),
        xml_text: xml.into(),
        summary,
        validation_report: ValidationReport::default(),
    }
}

fn summary(profile: &str) -> InvoiceSummary {
    InvoiceSummary { guideline_id: "urn:cen.eu:en16931:2017".into(), syntax_id: "cii".into(), profile_name: profile.into(), ..Default::default() }
}

#[test]
fn parses_free_text_participant_identifiers() {
    assert_eq!(pid("0225", "152857363"), parse_participant_id(" 0225:152857363 ").unwrap());
    assert_eq!(pid("0225", "152857363"), parse_participant_id("ISO6523-ACTORID-UPIS::0225:152857363").unwrap());
}

#[test]
fn rejects_malformed_or_ineligible_free_text_participant_identifiers() {
    for input in ["152857363", "XXXX:152857363", "0205:ABC1234", "0208:bad:value"] {
        assert!(parse_participant_id(input).is_err(), "{input}");
    }
}

#[test]
fn extracts_cii_seller_and_buyer_electronic_addresses() {
    let endpoints = find_endpoints(
        br#"<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:SupplyChainTradeTransaction>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:SellerTradeParty>
        <ram:URIUniversalCommunication><ram:URIID schemeID="0088">7300010000001</ram:URIID></ram:URIUniversalCommunication>
      </ram:SellerTradeParty>
      <ram:BuyerTradeParty>
        <ram:URIUniversalCommunication><ram:URIID schemeID="0208">0105477107</ram:URIID></ram:URIUniversalCommunication>
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>"#,
    )
    .unwrap();
    assert_eq!(EndpointState::Eligible, endpoints[0].state);
    assert_eq!("0088:7300010000001", endpoints[0].participant_id.as_ref().unwrap().display_value());
    assert_eq!(EndpointState::Eligible, endpoints[1].state);
    assert_eq!("0208:0105477107", endpoints[1].participant_id.as_ref().unwrap().display_value());
}

#[test]
fn anchors_cii_endpoints_to_canonical_header_parties() {
    let endpoints = find_endpoints(
        br#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100"
    xmlns:ext="urn:example:extension">
  <ext:SellerTradeParty>
    <ext:URIUniversalCommunication><ext:URIID schemeID="0088">9999999999999</ext:URIID></ext:URIUniversalCommunication>
  </ext:SellerTradeParty>
  <rsm:SupplyChainTradeTransaction>
    <ram:ApplicableHeaderTradeDelivery>
      <ram:SellerTradeParty>
        <ram:URIUniversalCommunication><ram:URIID schemeID="0088">7300099999999</ram:URIID></ram:URIUniversalCommunication>
      </ram:SellerTradeParty>
    </ram:ApplicableHeaderTradeDelivery>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:SellerTradeParty>
        <ram:URIUniversalCommunication><ram:URIID schemeID="0088">7300010000001</ram:URIID></ram:URIUniversalCommunication>
      </ram:SellerTradeParty>
      <ram:BuyerTradeParty>
        <ram:URIUniversalCommunication><ram:URIID schemeID="0208">0105477107</ram:URIID></ram:URIUniversalCommunication>
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>"#,
    )
    .unwrap();
    assert_eq!("0088:7300010000001", endpoints[0].participant_id.as_ref().unwrap().display_value());
    assert_eq!("0208:0105477107", endpoints[1].participant_id.as_ref().unwrap().display_value());
}

#[test]
fn rejects_oversized_xml_before_peppol_parsing() {
    let oversized = vec![b' '; 10 * 1024 * 1024 + 1];
    assert!(find_endpoints(&oversized).unwrap_err().to_string().contains("10 MiB limit"));
    assert!(determine_document_type_identifier(&oversized).unwrap_err().to_string().contains("10 MiB limit"));
}

const UBL_PARTIES: &str = r#"<cac:AccountingSupplierParty><cac:Party><cbc:EndpointID schemeID="0088">7300010000001</cbc:EndpointID></cac:Party></cac:AccountingSupplierParty>
<cac:AccountingCustomerParty><cac:Party><cbc:EndpointID schemeID="0208">0105477107</cbc:EndpointID></cac:Party></cac:AccountingCustomerParty>"#;

fn ubl_with(root: &str, namespace: &str) -> String {
    format!(
        "<{root}{namespace} xmlns:cbc=\"urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2\" xmlns:cac=\"urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2\">{UBL_PARTIES}</{root}>"
    )
}

#[test]
fn extracts_ubl_invoice_and_credit_note_endpoints() {
    for root in ["Invoice", "CreditNote"] {
        let xml = ubl_with(root, &format!(" xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:{root}-2\""));
        assert!(find_endpoints(xml.as_bytes()).unwrap().iter().all(|e| e.eligible()));
    }
}

#[test]
fn ignores_namespace_less_and_foreign_namespace_ubl_lookalikes() {
    for namespace in ["", " xmlns=\"urn:example:foreign-ubl\""] {
        for root in ["Invoice", "CreditNote"] {
            let endpoints = find_endpoints(ubl_with(root, namespace).as_bytes()).unwrap();
            assert_eq!(EndpointState::Missing, endpoints[0].state);
            assert_eq!(EndpointState::Missing, endpoints[1].state);
        }
    }
}

#[test]
fn does_not_substitute_contact_tax_legal_or_party_identifiers() {
    let endpoints = find_endpoints(
        br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2"
    xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2">
  <cac:AccountingSupplierParty><cac:Party>
    <cac:PartyIdentification><cbc:ID schemeID="0208">0105477107</cbc:ID></cac:PartyIdentification>
    <cac:PartyLegalEntity><cbc:CompanyID schemeID="0208">0105477107</cbc:CompanyID></cac:PartyLegalEntity>
    <cac:Contact><cbc:ElectronicMail>billing@example.com</cbc:ElectronicMail></cac:Contact>
  </cac:Party></cac:AccountingSupplierParty>
</Invoice>"#,
    )
    .unwrap();
    assert_eq!(EndpointState::Missing, endpoints[0].state);
    assert_eq!(EndpointState::Missing, endpoints[1].state);
}

#[test]
fn classifies_email_missing_invalid_and_non_registrable_schemes() {
    assert_eq!(EndpointState::Email, seller(Some("EM"), "billing@example.com").state);
    assert_eq!(EndpointState::MissingScheme, seller(None, "0105477107").state);
    assert_eq!(EndpointState::InvalidScheme, seller(Some("XXXX"), "0105477107").state);
    assert_eq!(EndpointState::NonRegistrable, seller(Some("0205"), "ABC1234").state);
    assert_eq!(EndpointState::InvalidValue, seller(Some("0208"), "bad:value").state);
}

#[test]
fn an_empty_endpoint_id_with_an_active_scheme_is_missing_instead_of_failing() {
    let empty = seller(Some("0088"), "");
    assert_eq!(EndpointState::Missing, empty.state);
    assert_eq!(EndpointState::Missing, seller(Some("0088"), "   ").state);
    assert!(!empty.eligible());
}

#[test]
fn keeps_production_test_and_errors_independent() {
    let s = service(|_, e| if e == Environment::Test { Err("test network unavailable".into()) } else { registered() });
    let results = s.lookup_both(&pid("0208", "0105477107"));
    assert_eq!(Status::Registered, results[&Environment::Production].status);
    assert_eq!(BillingCapability::Supported, results[&Environment::Production].billing_capability);
    assert_eq!(Status::LookupFailed, results[&Environment::Test].status);
}

#[test]
fn reports_provider_failures_as_failed_lookups() {
    let s = service(|_, _| Err("DNS resolver provider is unavailable".into()));
    let r = s.lookup(&pid("0225", "152857363"), Environment::Test);
    assert_eq!(Status::LookupFailed, r.status);
    assert_eq!("Peppol lookup failed: DNS resolver provider is unavailable", r.message);
    let s = service(|_, _| Err("org/apache/hc/client5/http/ssl/TlsSocketStrategy".into()));
    assert_eq!("Peppol lookup failed: org/apache/hc/client5/http/ssl/TlsSocketStrategy", s.lookup(&pid("0225", "152857363"), Environment::Test).message);
}

#[test]
fn distinguishes_not_registered_from_registered_without_billing() {
    let s = service(|_, e| {
        Ok(if e == Environment::Production {
            network(false, BillingCapability::Unknown, "not registered")
        } else {
            network(true, BillingCapability::NotPublished, "no billing")
        })
    });
    let results = s.lookup_both(&pid("0208", "0105477107"));
    assert_eq!(Status::NotRegistered, results[&Environment::Production].status);
    assert_eq!(Status::Registered, results[&Environment::Test].status);
    assert_eq!(BillingCapability::NotPublished, results[&Environment::Test].billing_capability);
}

#[test]
fn preserves_structured_discovery_details() {
    let endpoint = EndpointDetails {
        document_type: "busdox-docid-qns::invoice".into(),
        process: "cenbii-procid-ubl::billing".into(),
        transport_profile: "peppol-transport-as4-v2_0".into(),
        endpoint_url: "https://ap.example.test/as4".into(),
        service_description: "Test access point".into(),
        certificate_subject: "CN=AP".into(),
        certificate_issuer: "CN=CA".into(),
        active: true,
        ..Default::default()
    };
    let details = DiscoveryDetails::inferred(
        "participant.sml.test.tech.peppol.org.",
        "https://smp.example.test",
        vec!["busdox-docid-qns::invoice".into()],
        vec![endpoint],
        vec![],
        vec![],
        None,
    );
    let d = details.clone();
    let s = service(move |_, _| {
        Ok(NetworkResult { registered: true, billing_capability: BillingCapability::Supported, message: "registered".into(), discovery_details: d.clone() })
    });
    let r = s.lookup(&pid("0225", "152857363"), Environment::Test);
    assert_eq!(details, r.discovery_details);
    assert_eq!("https://ap.example.test/as4", r.discovery_details.billing_endpoints[0].endpoint_url);
}

const PEPPOL_BILLING_UBL: &str = r#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:CustomizationID>urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0</cbc:CustomizationID>
</Invoice>"#;

#[test]
fn determines_and_matches_the_exact_peppol_invoice_document_type() {
    let document_type = determine_document_type_identifier(PEPPOL_BILLING_UBL.as_bytes()).unwrap();
    // The envelope an access point puts around an invoice does not change what the invoice is.
    let envelope = format!(
        "<s:StandardBusinessDocument xmlns:s='http://www.unece.org/cefact/namespaces/StandardBusinessDocumentHeader'><s:StandardBusinessDocumentHeader/>{PEPPOL_BILLING_UBL}</s:StandardBusinessDocument>"
    );
    assert_eq!(document_type, determine_document_type_identifier(envelope.as_bytes()).unwrap());
    let matching = result(Status::Registered, &[&document_type]);
    let other = document_type.replace("::Invoice##", "::CreditNote##");
    let different_syntax = result(Status::Registered, &[&other]);
    assert!(document_type.starts_with("busdox-docid-qns::urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##"));
    assert_eq!(InvoiceSupport::Supported, invoice_support(&document_type, &[matching], false));
    assert_eq!(InvoiceSupport::NotSupported, invoice_support(&document_type, &[different_syntax], false));
}

#[test]
fn derives_the_requested_process_from_ddd_for_standalone_ubl() {
    let process = determine_process_identifier(
        br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:ProfileID>urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</cbc:ProfileID>
</Invoice>"#,
    )
    .unwrap();
    assert_eq!("cenbii-procid-ubl::urn:fdc:peppol.eu:2017:poacc:billing:01:1.0", process);
}

const CII_S1: &str = r#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:ExchangedDocumentContext>
    <ram:BusinessProcessSpecifiedDocumentContextParameter>
      <ram:ID>S1</ram:ID>
    </ram:BusinessProcessSpecifiedDocumentContextParameter>
    <ram:GuidelineSpecifiedDocumentContextParameter>
      <ram:ID>urn:cen.eu:en16931:2017</ram:ID>
    </ram:GuidelineSpecifiedDocumentContextParameter>
  </rsm:ExchangedDocumentContext>
</rsm:CrossIndustryInvoice>"#;

#[test]
fn a_business_process_code_in_cii_leaves_the_transport_process_unresolved() {
    let standalone = document("standalone-cii.xml", InvoiceSourceType::Xml, CII_S1, InvoiceSummary::default());
    let document_type = determine_document_type_for(&standalone).unwrap();
    let candidate = determine_process_identifier(CII_S1.as_bytes()).unwrap();
    let selected = determine_process_for(&standalone).unwrap();
    let allowed = "cenbii-procid-ubl::urn:fdc:peppol.eu:poacc:en16931:any";
    let c =
        compatibility(&document_type, &selected, &[result_with(Status::Registered, &[&document_type], vec![endpoint(&document_type, allowed, true)])], false);
    assert_eq!("cenbii-procid-ubl::S1", candidate);
    assert_eq!(candidate, selected);
    assert!(document_type.starts_with("busdox-docid-qns::urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100::CrossIndustryInvoice##"));
    assert_eq!(InvoiceSupport::Supported, c.document_type_status);
    assert_eq!(ProcessEndpointSupport::AvailableRequiresSelection, c.process_endpoint_status);
    assert_eq!("", c.requested_process);
    assert_eq!(vec![allowed.to_string()], c.matching_endpoints.iter().map(|e| e.process.clone()).collect::<Vec<_>>());
    assert!(
        c.process_endpoint_reason.starts_with("The invoice's business process (BT-23) S1 is not a Peppol transport process."),
        "{}",
        c.process_endpoint_reason
    );
}

fn cii_with_buyer(scheme: &str, value: &str) -> String {
    format!(
        r#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:ExchangedDocumentContext>
    <ram:GuidelineSpecifiedDocumentContextParameter>
      <ram:ID>urn:cen.eu:en16931:2017</ram:ID>
    </ram:GuidelineSpecifiedDocumentContextParameter>
  </rsm:ExchangedDocumentContext>
  <rsm:SupplyChainTradeTransaction>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:BuyerTradeParty>
        <ram:URIUniversalCommunication>
          <ram:URIID schemeID="{scheme}">{value}</ram:URIID>
        </ram:URIUniversalCommunication>
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>"#
    )
}

#[test]
fn uses_the_facturx_pdf_transport_type_instead_of_its_embedded_cii_type() {
    let cii = cii_with_buyer("0225", "366392322");
    let pdf = document("invoice.pdf", InvoiceSourceType::Pdf, &cii, summary("Factur-X Extended"));
    let document_type = determine_document_type_for(&pdf).unwrap();
    let embedded = determine_document_type_identifier(cii.as_bytes()).unwrap();
    assert_eq!("busdox-docid-qns::urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D22B", document_type);
    assert_ne!(embedded, document_type);
    assert_eq!("", determine_process_for(&pdf).unwrap());
    assert_eq!("0225:366392322", find_endpoints(cii.as_bytes()).unwrap()[1].participant_id.as_ref().unwrap().display_value());
    assert_eq!(InvoiceSupport::Supported, invoice_support(&document_type, &[result(Status::Registered, &[&document_type])], false));
    let regulated = "cenbii-procid-ubl::urn:peppol:france:billing:regulated";
    let non_regulated = "cenbii-procid-ubl::urn:peppol:france:billing:non-regulated";
    let unresolved = compatibility(
        &document_type,
        "",
        &[result_with(Status::Registered, &[&document_type], vec![endpoint(&document_type, regulated, true), endpoint(&document_type, non_regulated, true)])],
        false,
    );
    assert_eq!(ProcessEndpointSupport::AvailableRequiresSelection, unresolved.process_endpoint_status);
    assert_eq!(2, unresolved.matching_endpoints.len());
    let standalone = document("invoice.xml", InvoiceSourceType::Xml, &cii, summary("Factur-X Extended"));
    assert_eq!(embedded, determine_document_type_for(&standalone).unwrap());
    let unknown_hybrid = document("unknown-hybrid.pdf", InvoiceSourceType::Pdf, &cii, summary("ZUGFeRD EN 16931"));
    assert_eq!("", determine_document_type_for(&unknown_hybrid).unwrap());
}

#[test]
fn requires_explicit_france_ctc_buyer_routing_for_facturx_pdf_transport_type() {
    let cii = cii_with_buyer("0088", "7300010000001");
    let pdf = document("non-france-facturx.pdf", InvoiceSourceType::Pdf, &cii, summary("Factur-X Extended"));
    assert_eq!("", determine_document_type_for(&pdf).unwrap());
}

#[test]
fn does_not_classify_an_unrecognized_pdf_cii_label_as_facturx() {
    let cii = cii_with_buyer("0225", "366392322");
    let pdf = document("unrecognized-hybrid.pdf", InvoiceSourceType::Pdf, &cii, summary("Factur-X Unrecognized"));
    assert_eq!("", determine_document_type_for(&pdf).unwrap());
}

#[test]
fn matches_exact_document_types_case_sensitively_before_wildcard_rules() {
    let ddd = determine_document_type_identifier(
        br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:CustomizationID>urn:peppol:pint:billing-1@jp-1</cbc:CustomizationID>
  <cbc:ProfileID>urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</cbc:ProfileID>
</Invoice>"#,
    )
    .unwrap();
    assert!(ddd.starts_with("peppol-doctype-wildcard::"), "{ddd}");
    let document_type = "peppol-doctype-wildcard::urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:peppol:pint:billing-1@country@sub::2.1";
    let root_wildcard = document_type.replace("billing-1@country@sub", "billing-1*");
    let country_wildcard = document_type.replace("billing-1@country@sub", "billing-1@country*");

    let exact_wildcard = compatibility(document_type, "", &[result(Status::Registered, &[&root_wildcard, document_type])], false);
    assert_eq!(DocumentTypeMatchKind::Exact, exact_wildcard.document_type_match_kind);
    assert_eq!(document_type, exact_wildcard.matched_smp_registration);

    let busdox = document_type.replace("peppol-doctype-wildcard::", "busdox-docid-qns::");
    let exact = compatibility(&busdox, "", &[result(Status::Registered, &[&root_wildcard, &busdox])], false);
    assert_eq!(InvoiceSupport::Supported, exact.document_type_status);
    assert_eq!(DocumentTypeMatchKind::Exact, exact.document_type_match_kind);
    assert_eq!(busdox, exact.matched_smp_registration);

    let wildcard = compatibility(document_type, "", &[result(Status::Registered, &[&root_wildcard, &country_wildcard])], false);
    assert_eq!(InvoiceSupport::Supported, wildcard.document_type_status);
    assert_eq!(DocumentTypeMatchKind::Wildcard, wildcard.document_type_match_kind);
    assert_eq!(country_wildcard, wildcard.matched_smp_registration);

    let syntax_mismatch = country_wildcard.replace("Invoice-2", "CreditNote-2");
    assert_eq!(InvoiceSupport::NotSupported, invoice_support(document_type, &[result(Status::Registered, &[&syntax_mismatch])], false));
    let version_mismatch = format!("{}9.9", &country_wildcard[..country_wildcard.rfind("::").unwrap() + 2]);
    assert_eq!(InvoiceSupport::NotSupported, invoice_support(document_type, &[result(Status::Registered, &[&version_mismatch])], false));
    let case_mismatch = country_wildcard.replace("billing-1@country", "Billing-1@country");
    assert_eq!(InvoiceSupport::NotSupported, invoice_support(document_type, &[result(Status::Registered, &[&case_mismatch])], false));
    let scheme_mismatch = document_type.replace("peppol-doctype-wildcard::", "busdox-docid-qns::");
    assert_eq!(InvoiceSupport::NotSupported, invoice_support(document_type, &[result(Status::Registered, &[&scheme_mismatch])], false));
}

const FACTURX_PDF: &str = "busdox-docid-qns::urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D22B";

#[test]
fn separates_document_publication_from_process_and_active_endpoint_metadata() {
    let dt = FACTURX_PDF;
    let regulated = "cenbii-procid-ubl::urn:peppol:france:billing:regulated";
    let non_regulated = "cenbii-procid-ubl::urn:peppol:france:billing:non-regulated";
    let active_regulated = endpoint(dt, regulated, true);
    let inactive_regulated = endpoint(dt, regulated, false);
    let active_non_regulated = endpoint(dt, non_regulated, true);

    let active = compatibility(dt, regulated, &[result_with(Status::Registered, &[dt], vec![active_regulated.clone()])], false);
    assert_eq!(InvoiceSupport::Supported, active.document_type_status);
    assert_eq!(ProcessEndpointSupport::Supported, active.process_endpoint_status);

    let case_different =
        compatibility(dt, &regulated.replace("regulated", "Regulated"), &[result_with(Status::Registered, &[dt], vec![active_regulated.clone()])], false);
    assert_eq!(ProcessEndpointSupport::NotSupported, case_different.process_endpoint_status);

    let padded = compatibility(dt, &format!(" {regulated} "), &[result_with(Status::Registered, &[dt], vec![active_regulated.clone()])], false);
    assert_eq!(ProcessEndpointSupport::NotSupported, padded.process_endpoint_status);

    let wrong = compatibility(
        dt,
        "cenbii-procid-ubl::urn:peppol:france:billing:missing",
        &[result_with(Status::Registered, &[dt], vec![active_regulated.clone()])],
        false,
    );
    assert_eq!(InvoiceSupport::Supported, wrong.document_type_status);
    assert_eq!(ProcessEndpointSupport::NotSupported, wrong.process_endpoint_status);
    assert!(wrong.process_endpoint_reason.contains("not an allowed process"));
    assert_eq!(1, wrong.matching_endpoints.len());

    let inactive = compatibility(dt, regulated, &[result_with(Status::Registered, &[dt], vec![inactive_regulated])], false);
    assert_eq!(ProcessEndpointSupport::NotSupported, inactive.process_endpoint_status);

    let unresolved = compatibility(dt, "", &[result_with(Status::Registered, &[dt], vec![active_regulated.clone(), active_non_regulated])], false);
    assert_eq!(InvoiceSupport::Supported, unresolved.document_type_status);
    assert_eq!(ProcessEndpointSupport::AvailableRequiresSelection, unresolved.process_endpoint_status);
    assert_eq!(2, unresolved.matching_endpoints.len());

    let missing = compatibility(dt, regulated, &[result_with(Status::Registered, &[dt], vec![])], false);
    assert_eq!(InvoiceSupport::Supported, missing.document_type_status);
    assert_eq!(ProcessEndpointSupport::Unknown, missing.process_endpoint_status);

    let non_as4 =
        compatibility(dt, regulated, &[result_with(Status::Registered, &[dt], vec![endpoint_on(dt, regulated, true, "peppol-transport-as4-v2_1")])], false);
    assert_eq!(ProcessEndpointSupport::NotSupported, non_as4.process_endpoint_status);

    let fetched_without_rows = compatibility(dt, regulated, &[result_with_statuses(dt, vec![], EndpointMetadataStatus::Fetched, &[])], false);
    assert_eq!(ProcessEndpointSupport::NotSupported, fetched_without_rows.process_endpoint_status);

    let unrelated_failure = compatibility(
        dt,
        regulated,
        &[result_with_statuses(
            dt,
            vec![active_regulated],
            EndpointMetadataStatus::Fetched,
            &[("busdox-docid-qns::unrelated", EndpointMetadataStatus::Failed)],
        )],
        false,
    );
    assert_eq!(ProcessEndpointSupport::Supported, unrelated_failure.process_endpoint_status);
}

#[test]
fn does_not_authorize_an_unrelated_active_process_for_facturx() {
    let unrelated = "cenbii-procid-ubl::urn:peppol:bis:billing:unrelated";
    let c = compatibility(FACTURX_PDF, unrelated, &[result_with(Status::Registered, &[FACTURX_PDF], vec![endpoint(FACTURX_PDF, unrelated, true)])], false);
    assert_eq!(InvoiceSupport::Supported, c.document_type_status);
    assert_eq!(ProcessEndpointSupport::NotSupported, c.process_endpoint_status);
    assert!(c.process_endpoint_reason.contains("not an allowed process"));
    assert!(c.matching_endpoints.is_empty());
}

#[test]
fn rejects_an_abstract_invoice_document_type_even_when_it_is_a_wildcard_registration() {
    let abstract_type = "peppol-doctype-wildcard::urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:peppol:pint:billing-1::2.1";
    let c = compatibility(abstract_type, "", &[result(Status::Registered, &[abstract_type])], false);
    assert_eq!(InvoiceSupport::NotSupported, c.document_type_status);
    assert_eq!(ProcessEndpointSupport::NotSupported, c.process_endpoint_status);
    assert!(c.process_endpoint_reason.contains("abstract"));
}

#[test]
fn rejects_removed_document_types_from_current_compatibility_when_bundled_definition_exists() {
    let Some(removed) = helger_peppol::codelists::DOCUMENT_TYPES.iter().find(|d| d.2 == helger_peppol::State::Removed) else {
        return;
    };
    let c = compatibility(removed.0, "", &[result(Status::Registered, &[removed.0])], false);
    assert_eq!(InvoiceSupport::NotSupported, c.document_type_status);
    assert!(c.process_endpoint_reason.contains("removed"));
}

#[test]
fn reports_checking_and_unknown_invoice_support_without_false_negatives() {
    let failed = result(Status::LookupFailed, &[]);
    assert_eq!(InvoiceSupport::Checking, invoice_support("", &[], true));
    assert_eq!(InvoiceSupport::Unknown, invoice_support("", &[], false));
    assert_eq!(InvoiceSupport::Unknown, invoice_support("busdox-docid-qns::invoice", std::slice::from_ref(&failed), false));
    assert_eq!(InvoiceSupport::Unknown, invoice_support("busdox-docid-qns::invoice", &[result(Status::Registered, &[]), failed], false));
}

#[test]
fn every_lookup_and_refresh_queries_the_network_live() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seconds = Arc::new(AtomicU64::new(0));
    let c = calls.clone();
    let s = seconds.clone();
    let service = Service::with_clock(
        Fake(move |_, _| {
            let n = c.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(if n == 1 { network(true, BillingCapability::Supported, "registered") } else { network(false, BillingCapability::Unknown, "not registered") })
        }),
        move || july5() + Duration::from_secs(s.load(Ordering::SeqCst)),
    );
    let id = pid("0208", "0105477107");
    let first = service.lookup(&id, Environment::Production);
    seconds.store(1, Ordering::SeqCst);
    let second = service.lookup(&id, Environment::Production);
    service.refresh(&id, Environment::Production);
    assert_eq!(3, calls.load(Ordering::SeqCst), "lookups must never be answered from a cache");
    assert_eq!(Status::Registered, first.status);
    assert_eq!(Status::NotRegistered, second.status);
    assert_eq!(july5() + Duration::from_secs(1), second.checked_at);
}
