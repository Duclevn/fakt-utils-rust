//! What the Peppol lookup panel shows: `PeppolDocumentPresentation` of the Java desktop, and the
//! lookup and Directory results as JSON for the window.

use std::time::SystemTime;

use fakt_core::peppol::{
    self, Compatibility, DiscoveryDetails, EndpointCandidate, EndpointDetails, EndpointMetadataStatus, LookupResult, SmpCertificate,
};
use fakt_core::peppol_directory::{DirectoryMatch, DirectorySearchResult};
use serde_json::{json, Value};

/// One published document type and the endpoints of its service metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentGroup {
    pub document_type: String,
    pub endpoints: Vec<EndpointDetails>,
}

/// The endpoints of one process of a document type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessGroup {
    pub process: String,
    pub endpoints: Vec<EndpointDetails>,
}

impl DocumentGroup {
    /// `processGroups`: endpoints grouped by their exact process, in order.
    pub fn process_groups(&self) -> Vec<ProcessGroup> {
        let mut groups: Vec<ProcessGroup> = Vec::new();
        for endpoint in &self.endpoints {
            match groups.iter_mut().find(|g| g.process == endpoint.process) {
                Some(g) => g.endpoints.push(endpoint.clone()),
                None => groups.push(ProcessGroup { process: endpoint.process.clone(), endpoints: vec![endpoint.clone()] }),
            }
        }
        groups
    }
}

/// `group`: published types in order, then types that only endpoints name.
pub fn group(details: &DiscoveryDetails) -> Vec<DocumentGroup> {
    let mut groups: Vec<DocumentGroup> = Vec::new();
    for d in &details.document_types {
        if !d.trim().is_empty() && !groups.iter().any(|g| &g.document_type == d) {
            groups.push(DocumentGroup { document_type: d.clone(), endpoints: Vec::new() });
        }
    }
    for endpoint in &details.billing_endpoints {
        if endpoint.document_type.trim().is_empty() {
            continue;
        }
        match groups.iter_mut().find(|g| g.document_type == endpoint.document_type) {
            Some(g) => g.endpoints.push(endpoint.clone()),
            None => groups.push(DocumentGroup { document_type: endpoint.document_type.clone(), endpoints: vec![endpoint.clone()] }),
        }
    }
    groups
}

/// `splitIdentifier`: the scheme before the first `::` and the rest.
pub fn split_identifier(identifier: &str) -> (String, String) {
    match identifier.find("::") {
        Some(i) if i > 0 => (identifier[..i].to_string(), identifier[i + 2..].to_string()),
        _ => (String::new(), identifier.to_string()),
    }
}

/// `selectEndpoint`: the active endpoint, else the earliest scheduled one, else the first.
pub fn select_endpoint(endpoints: &[EndpointDetails], checked_at: SystemTime) -> Option<&EndpointDetails> {
    let candidates: Vec<&EndpointDetails> = endpoints.iter().filter(|e| !e.endpoint_url.trim().is_empty()).collect();
    if let Some(active) = candidates.iter().find(|e| e.active) {
        return Some(active);
    }
    candidates
        .iter()
        .filter(|e| e.service_active_from.is_some_and(|f| f > checked_at))
        .min_by_key(|e| e.service_active_from)
        .or_else(|| candidates.first())
        .copied()
}

/// `lifecycleStatus`.
pub fn lifecycle_status(endpoint: Option<&EndpointDetails>, checked_at: SystemTime) -> &'static str {
    let Some(e) = endpoint else { return "Not available" };
    if e.active {
        "Active"
    } else if e.service_active_from.is_some_and(|f| f > checked_at) {
        "Not yet active"
    } else if e.service_expires_at.is_some_and(|x| x <= checked_at) {
        "Expired"
    } else {
        "Inactive"
    }
}

fn status_rank(status: &str) -> u8 {
    match status {
        "Active" => 0,
        "Not yet active" => 1,
        "Expired" => 3,
        _ => 2,
    }
}

/// `bestStatus`: Active, then Not yet active, then Inactive, then Expired.
pub fn best_status(endpoints: &[EndpointDetails], checked_at: SystemTime) -> &'static str {
    endpoints.iter().map(|e| lifecycle_status(Some(e), checked_at)).min_by_key(|s| status_rank(s)).unwrap_or("")
}

/// `thisInvoiceFirst`.
pub fn this_invoice_first(groups: &[DocumentGroup], matched_registration: &str) -> Vec<DocumentGroup> {
    if matched_registration.trim().is_empty() {
        return groups.to_vec();
    }
    let mut ordered: Vec<DocumentGroup> = groups.iter().filter(|g| is_this_invoice(g, matched_registration)).cloned().collect();
    ordered.extend(groups.iter().filter(|g| !is_this_invoice(g, matched_registration)).cloned());
    ordered
}

/// `isThisInvoice`: the same scheme and value, case-sensitive.
pub fn is_this_invoice(group: &DocumentGroup, matched_registration: &str) -> bool {
    !matched_registration.trim().is_empty() && split_identifier(&group.document_type) == split_identifier(matched_registration)
}

/// `splitName`: the name before the first ` — ` and the rest.
pub fn split_name(friendly_name: &str) -> (String, String) {
    match friendly_name.find(" — ") {
        Some(i) => (friendly_name[..i].to_string(), friendly_name[i + " — ".len()..].to_string()),
        None => (friendly_name.to_string(), String::new()),
    }
}

/// `processCountText`.
pub fn process_count_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "1 process".into(),
        n => format!("{n} processes"),
    }
}

/// `rowAccessibleText`.
pub fn row_accessible_text(friendly_name: &str, process_count: usize, status: &str, this_invoice: bool) -> String {
    let mut text = format!("{friendly_name} document type");
    if process_count > 0 {
        text.push_str(", ");
        text.push_str(&process_count_text(process_count));
        if !status.trim().is_empty() {
            text.push_str(", ");
            text.push_str(status);
        }
    }
    if this_invoice {
        text.push_str(", this invoice");
    }
    text
}

/// `periodText`.
pub fn period_text(from: Option<SystemTime>, until: Option<SystemTime>, format: &dyn Fn(SystemTime) -> String) -> String {
    match (from, until) {
        (Some(f), Some(u)) => format!("{} – {}", format(f), format(u)),
        (Some(f), None) => format!("from {}", format(f)),
        (None, Some(u)) => format!("until {}", format(u)),
        (None, None) => String::new(),
    }
}

/// `signingCertificateHint`.
pub fn signing_certificate_hint(certificates: &[SmpCertificate], format: &dyn Fn(SystemTime) -> String) -> String {
    certificates.first().and_then(|c| c.valid_until).map(|u| format!("valid until {}", format(u))).unwrap_or_default()
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn local_parts(t: SystemTime) -> (java_compat::Date, i64) {
    let utc = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let local = utc + java_compat::date::local_offset_seconds(t);
    (java_compat::Date::from_epoch_day(local.div_euclid(86_400)), local.rem_euclid(86_400))
}

/// `MMM d, uuuu` in the system time zone, as the details view writes dates.
pub fn date_text(t: SystemTime) -> String {
    let (d, _) = local_parts(t);
    format!("{} {}, {}", MONTHS[d.month as usize - 1], d.day, d.year)
}

/// `yyyy-MM-dd` in the system time zone (PEPPOL_ISO_DATE_FORMAT).
pub fn iso_date_text(t: SystemTime) -> String {
    let (d, _) = local_parts(t);
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// `yyyy-MM-dd HH:mm` in the system time zone (the details view's PEPPOL_TIME_FORMAT).
pub fn iso_date_time_text(t: SystemTime) -> String {
    let (_, secs) = local_parts(t);
    format!("{} {:02}:{:02}", iso_date_text(t), secs / 3600, secs / 60 % 60)
}

/// `HH:mm` in the system time zone (the result heading's PEPPOL_TIME_FORMAT).
pub fn time_text(t: SystemTime) -> String {
    let (_, secs) = local_parts(t);
    format!("{:02}:{:02}", secs / 3600, secs / 60 % 60)
}

/// The CSS suffix of an endpoint status (`Lifecycle.style`).
pub fn lifecycle_style(status: &str) -> &'static str {
    match status {
        "Active" => "active",
        "Not yet active" => "future",
        "Expired" => "expired",
        _ => "inactive",
    }
}

/// `isInvoiceAccessPoint`: an Invoice (not a credit note) document type, UBL or CII.
fn is_invoice_access_point(e: &EndpointDetails) -> bool {
    let d = e.document_type.to_lowercase();
    !d.contains("creditnote") && (d.contains("::invoice##") || d.contains("::crossindustryinvoice##"))
}


fn opt_date(t: Option<SystemTime>) -> Value {
    t.map_or(Value::Null, |t| json!(date_text(t)))
}

fn endpoint_json(e: &EndpointDetails, checked_at: SystemTime) -> Value {
    let (process_scheme, process_value) = split_identifier(&e.process);
    let status = lifecycle_status(Some(e), checked_at);
    json!({
        "process": e.process,
        "processScheme": process_scheme,
        "processValue": process_value,
        "transportProfile": e.transport_profile,
        "endpointUrl": e.endpoint_url,
        "serviceDescription": e.service_description,
        "servicePeriod": period_text(e.service_active_from, e.service_expires_at, &iso_date_time_text),
        "serviceActiveFrom": e.service_active_from.map(iso_date_time_text),
        "serviceExpiresAt": e.service_expires_at.map(iso_date_time_text),
        "technicalContact": e.technical_contact_url,
        "technicalInformation": e.technical_information_url,
        "certificateSubject": e.certificate_subject,
        "certificateIssuer": e.certificate_issuer,
        "certificatePeriod": period_text(e.certificate_valid_from, e.certificate_valid_until, &iso_date_time_text),
        "certificateValidUntil": e.certificate_valid_until.map(iso_date_text),
        "status": status,
        "statusStyle": lifecycle_style(status),
    })
}

fn metadata_status_text(status: Option<EndpointMetadataStatus>) -> &'static str {
    match status {
        Some(EndpointMetadataStatus::Fetched) => "",
        Some(EndpointMetadataStatus::Missing) => "No endpoint metadata was returned for this document type.",
        Some(EndpointMetadataStatus::Failed) => "Endpoint metadata lookup failed for this document type.",
        Some(EndpointMetadataStatus::Truncated) => {
            "Endpoint metadata was not fetched because the published document-type list is longer than the lookup reads."
        }
        _ => "Endpoint metadata status is unknown for this document type.",
    }
}

/// One environment's lookup, ready to show.
pub fn lookup_json(result: &LookupResult, compatibility: Option<&Compatibility>) -> Value {
    let checked_at = result.checked_at;
    let details = &result.discovery_details;
    let matched = compatibility.map(|c| c.matched_smp_registration.as_str()).unwrap_or("");
    let groups: Vec<Value> = this_invoice_first(&group(details), matched)
        .iter()
        .map(|g| {
            let friendly = peppol::format_document_type(&g.document_type);
            let (main, remainder) = split_name(&friendly);
            let (scheme, value) = split_identifier(&g.document_type);
            let processes: Vec<Value> = g
                .process_groups()
                .iter()
                .map(|p| {
                    let selected = select_endpoint(&p.endpoints, checked_at);
                    json!({
                        "process": p.process,
                        "status": lifecycle_status(selected, checked_at),
                        "selected": selected.map(|e| endpoint_json(e, checked_at)),
                        "endpoints": p.endpoints.iter().map(|e| endpoint_json(e, checked_at)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            let status = best_status(&g.endpoints, checked_at);
            let this_invoice = is_this_invoice(g, matched);
            json!({
                "documentType": g.document_type,
                "scheme": scheme,
                "value": value,
                "name": friendly,
                "mainName": main,
                "nameRemainder": remainder,
                "processCount": processes.len(),
                "processCountText": process_count_text(processes.len()),
                "status": status,
                "statusStyle": lifecycle_style(status),
                "thisInvoice": this_invoice,
                "accessibleText": row_accessible_text(&friendly, processes.len(), status, this_invoice),
                "metadataNote": metadata_status_text(details.endpoint_metadata_statuses.get(&g.document_type).copied()),
                "processes": processes,
            })
        })
        .collect();
    let access_candidates: Vec<EndpointDetails> = details
        .billing_endpoints
        .iter()
        .filter(|e| is_invoice_access_point(e) && !e.endpoint_url.trim().is_empty())
        .cloned()
        .collect();
    let access_point = select_endpoint(&access_candidates, checked_at).map(|e| endpoint_json(e, checked_at));
    json!({
        "environment": result.environment.label(),
        "status": format!("{:?}", result.status),
        "billingCapability": format!("{:?}", result.billing_capability),
        "message": result.message,
        "checkedAt": iso_date_time_text(checked_at),
        "checkedTime": time_text(checked_at),
        "accessPoint": access_point,
        "smlDnsZone": details.sml_dns_zone,
        "smpUrl": details.smp_url,
        "available": details.available(),
        "documentTypes": groups,
        "businessEntities": details.business_entities.iter().map(|b| json!({
            "names": b.names.iter().map(|n| json!({"language": n.language, "value": n.value})).collect::<Vec<_>>(),
            "countryCode": b.country_code,
            "countryName": crate::code_lists::country_name(&b.country_code.to_uppercase()).map(|n| format!("{n} ({})", b.country_code.to_uppercase())).unwrap_or_else(|| b.country_code.clone()),
            "registrationDate": b.registration_date,
        })).collect::<Vec<_>>(),
        "signingCertificates": details.smp_signing_certificates.iter().map(|c| json!({
            "subject": c.subject,
            "issuer": c.issuer,
            "serialNumber": c.serial_number,
            "validFrom": opt_date(c.valid_from),
            "validUntil": opt_date(c.valid_until),
            "validPeriod": period_text(c.valid_from, c.valid_until, &iso_date_time_text),
            "publicKey": if c.public_key_size_bits > 0 { format!("{} {} bits", c.public_key_algorithm, c.public_key_size_bits) } else { c.public_key_algorithm.clone() },
            "signatureAlgorithm": c.signature_algorithm,
        })).collect::<Vec<_>>(),
        "signingCertificateHint": signing_certificate_hint(&details.smp_signing_certificates, &iso_date_text),
        "compatibility": compatibility.map(|c| json!({
            "documentTypeStatus": format!("{:?}", c.document_type_status),
            "matchedRegistration": c.matched_smp_registration,
            "matchKind": format!("{:?}", c.document_type_match_kind),
            "requestedProcess": c.requested_process,
            "processStatus": format!("{:?}", c.process_endpoint_status),
            "processReason": c.process_endpoint_reason,
        })),
    })
}

/// `InvoiceOverview.lookupTarget`: whether a party's Peppol lookup can run and, when not, why.
pub fn lookup_target(endpoint: Option<&EndpointCandidate>) -> (bool, String, String) {
    match endpoint {
        None => (false, String::new(), "No Endpoint ID (electronic address) is declared in the invoice.".into()),
        Some(c) if c.eligible() => (true, c.participant_id.as_ref().map(|p| p.display_value()).unwrap_or_default(), String::new()),
        Some(c) => (
            false,
            String::new(),
            if c.message.trim().is_empty() { "This Endpoint ID is not a Peppol participant identifier.".into() } else { c.message.clone() },
        ),
    }
}

/// `InvoiceOverview.directorySearchName` with `LookupPage.isSearchText`: the party's name to search
/// the Directory for when it has no usable participant ID; empty otherwise.
pub fn directory_search_name(lookup_enabled: bool, name: &str) -> String {
    if lookup_enabled {
        return String::new();
    }
    let collapsed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let max = fakt_core::peppol_directory::MAX_TEXT_LENGTH;
    let text = if collapsed.encode_utf16().count() > max {
        let mut units = 0;
        let cut: String = collapsed.chars().take_while(|c| { units += c.len_utf16(); units <= max }).collect();
        cut.trim().to_string()
    } else {
        collapsed
    };
    if text.trim().is_empty() || fakt_core::peppol_directory::looks_like_participant_id(&text) { String::new() } else { text }
}

/// The Seller and Buyer rows of the overview: their Peppol lookup or Directory search.
pub fn parties_json(candidates: &[EndpointCandidate], seller_name: &str, buyer_name: &str) -> Value {
    Value::Array(
        [(peppol::Party::Seller, seller_name), (peppol::Party::Buyer, buyer_name)]
            .iter()
            .map(|(party, name)| {
                let endpoint = candidates.iter().find(|c| c.party == *party);
                let (enabled, identifier, reason) = lookup_target(endpoint);
                json!({
                    "party": party.label(),
                    "lookup": enabled,
                    "identifier": identifier,
                    "tooltip": if enabled { format!("Look up {identifier} on the Peppol networks") } else { reason },
                    "searchName": directory_search_name(enabled, name),
                })
            })
            .collect(),
    )
}

/// The participants an invoice names, ready to show.
pub fn candidates_json(candidates: &[EndpointCandidate]) -> Value {
    Value::Array(
        candidates
            .iter()
            .map(|c| {
                json!({
                    "party": c.party.label(),
                    "address": c.address,
                    "scheme": c.scheme,
                    "schemeName": c.scheme_name,
                    "state": format!("{:?}", c.state),
                    "eligible": c.eligible(),
                    "participantId": c.participant_id.as_ref().map(|p| p.display_value()),
                    "message": c.message,
                })
            })
            .collect(),
    )
}

fn match_json(m: &DirectoryMatch) -> Value {
    json!({
        "participantId": m.participant_id,
        "name": m.display_name(),
        "countryCode": m.country_code(),
        "documentTypeCount": m.document_type_count,
        "documentTypes": m.document_types.iter().map(|d| json!({"id": d, "name": peppol::format_document_type(d)})).collect::<Vec<_>>(),
        "billingInvoice": m.lists_billing_invoice,
        "entities": m.entities.iter().map(|e| json!({
            "names": e.names.iter().map(|n| json!({"language": n.language, "value": n.value})).collect::<Vec<_>>(),
            "countryCode": e.country_code,
            "registrationDate": e.registration_date,
        })).collect::<Vec<_>>(),
    })
}

/// A Directory search result, ready to show.
pub fn directory_json(result: &DirectorySearchResult) -> Value {
    json!({
        "environment": result.environment.label(),
        "status": format!("{:?}", result.status),
        "message": result.message,
        "totalCount": result.total_count,
        "firstIndex": result.first_index,
        "hasMore": result.has_more(),
        "retryAfterSeconds": result.retry_after_seconds,
        "servableCount": result.servable_count(),
        "checkedTime": time_text(result.checked_at),
        "matches": result.matches.iter().map(match_json).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    //! Ported from `PeppolDocumentPresentationTest`.
    use super::*;
    use std::time::Duration;

    // InvoiceOverview.lookupTarget and directorySearchName.
    #[test]
    fn offers_a_directory_search_only_without_a_usable_id() {
        assert_eq!(directory_search_name(true, "Acme"), "");
        assert_eq!(directory_search_name(false, "  Acme \n  GmbH "), "Acme GmbH");
        assert_eq!(directory_search_name(false, "0208:0123456789"), "");
        assert_eq!(directory_search_name(false, "   "), "");
        assert_eq!(directory_search_name(false, &"a".repeat(250)).len(), 200);
        let (enabled, _, reason) = lookup_target(None);
        assert!(!enabled);
        assert_eq!(reason, "No Endpoint ID (electronic address) is declared in the invoice.");
    }

    fn endpoint(document_type: &str, process: &str) -> EndpointDetails {
        EndpointDetails { document_type: document_type.into(), process: process.into(), active: true, ..Default::default() }
    }

    fn with_dates(url: &str, from: Option<SystemTime>, until: Option<SystemTime>, active: bool) -> EndpointDetails {
        EndpointDetails {
            document_type: "document".into(),
            process: "process".into(),
            endpoint_url: url.into(),
            service_active_from: from,
            service_expires_at: until,
            active,
            ..Default::default()
        }
    }

    fn details(document_types: &[&str], endpoints: Vec<EndpointDetails>) -> DiscoveryDetails {
        DiscoveryDetails::inferred("zone", "https://smp.example.test", document_types.iter().map(|s| s.to_string()).collect(), endpoints, Vec::new(), Vec::new(), None)
    }

    const DAY: u64 = 86_400;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// 2026-08-20T00:00:00Z
    const CHECKED: u64 = 1_787_184_000;

    #[test]
    fn groups_exact_document_types_in_published_order_and_retains_all_endpoints() {
        let (first, second) = ("busdox-docid-qns::urn:example:invoice", "busdox-docid-qns::urn:example:credit-note");
        let (a, b, c) = (endpoint(first, "cenbii-procid-ubl::billing"), endpoint(first, "cenbii-procid-ubl::self-billing"), endpoint(second, "cenbii-procid-ubl::billing"));
        let groups = group(&details(&[first, second], vec![a.clone(), b.clone(), c.clone()]));
        assert_eq!(vec![first, second], groups.iter().map(|g| g.document_type.as_str()).collect::<Vec<_>>());
        assert_eq!(vec![a.clone(), b.clone()], groups[0].endpoints);
        assert_eq!(vec![c], groups[1].endpoints);
        assert_eq!(
            vec![
                ProcessGroup { process: "cenbii-procid-ubl::billing".into(), endpoints: vec![a] },
                ProcessGroup { process: "cenbii-procid-ubl::self-billing".into(), endpoints: vec![b] }
            ],
            groups[0].process_groups()
        );
    }

    #[test]
    fn adds_endpoint_document_types_that_are_not_in_published_type_list() {
        let t = "busdox-docid-qns::urn:example:invoice";
        let groups = group(&details(&[], vec![endpoint(t, "")]));
        assert_eq!(t, groups[0].document_type);
        assert_eq!(1, groups[0].endpoints.len());
    }

    #[test]
    fn splits_only_the_outer_scheme_separator() {
        let (scheme, value) = split_identifier("busdox-docid-qns::urn:example:Invoice::Invoice##urn:profile::2.1");
        assert_eq!("busdox-docid-qns", scheme);
        assert_eq!("urn:example:Invoice::Invoice##urn:profile::2.1", value);
        assert!(split_identifier("malformed").0.is_empty());
    }

    #[test]
    fn selects_active_before_future_and_future_before_other_inactive_endpoint() {
        let later = with_dates("future-later", Some(at(CHECKED + 3 * DAY)), None, false);
        let earliest = with_dates("future-earliest", Some(at(CHECKED + DAY)), None, false);
        let expired = with_dates("expired", Some(at(CHECKED - 3 * DAY)), Some(at(CHECKED - 1)), false);
        let active = with_dates("active", Some(at(CHECKED - DAY)), None, true);
        let checked = at(CHECKED);
        assert_eq!(Some(&active), select_endpoint(&[later.clone(), earliest.clone(), expired.clone(), active.clone()], checked));
        assert_eq!(Some(&earliest), select_endpoint(&[later, earliest.clone(), expired.clone()], checked));
        assert_eq!("Not yet active", lifecycle_status(Some(&earliest), checked));
        assert_eq!("Expired", lifecycle_status(Some(&expired), checked));
    }

    #[test]
    fn splits_the_friendly_name_at_the_first_dash_only() {
        assert_eq!(("Factur-X PDF + XML".into(), "Factur-X 1.0 (D22B) — EN 16931".into()), split_name("Factur-X PDF + XML — Factur-X 1.0 (D22B) — EN 16931"));
        assert_eq!(("UBL Invoice".into(), String::new()), split_name("UBL Invoice"));
        assert_eq!((String::new(), String::new()), split_name(""));
    }

    #[test]
    fn words_the_process_count() {
        assert_eq!("", process_count_text(0));
        assert_eq!("1 process", process_count_text(1));
        assert_eq!("2 processes", process_count_text(2));
        assert_eq!("12 processes", process_count_text(12));
    }

    #[test]
    fn picks_the_best_lifecycle_status_among_endpoints() {
        let checked = at(CHECKED);
        let active = with_dates("active", Some(at(CHECKED - DAY)), None, true);
        let future = with_dates("future", Some(at(CHECKED + DAY)), None, false);
        let inactive = with_dates("inactive", None, None, false);
        let expired = with_dates("expired", Some(at(CHECKED - 3 * DAY)), Some(at(CHECKED - 1)), false);
        assert_eq!("Active", best_status(&[expired.clone(), future.clone(), active], checked));
        assert_eq!("Not yet active", best_status(&[expired.clone(), future, inactive.clone()], checked));
        assert_eq!("Inactive", best_status(&[expired.clone(), inactive], checked));
        assert_eq!("Expired", best_status(&[expired], checked));
        assert_eq!("", best_status(&[], checked));
    }

    #[test]
    fn moves_only_the_document_type_of_this_invoice_to_the_front() {
        let (first, second, third) = ("busdox-docid-qns::urn:example:credit-note", "busdox-docid-qns::urn:example:invoice", "busdox-docid-qns::urn:example:other");
        let groups = group(&details(&[first, second, third], vec![endpoint(first, "p"), endpoint(second, "p"), endpoint(third, "p")]));
        assert_eq!(vec![second, first, third], this_invoice_first(&groups, second).iter().map(|g| g.document_type.as_str()).collect::<Vec<_>>());
        assert!(is_this_invoice(&groups[1], second));
        assert!(!is_this_invoice(&groups[0], second));
        assert!(!is_this_invoice(&groups[1], "busdox-docid-qns::urn:example:invoice-2"));
    }

    #[test]
    fn keeps_the_published_order_without_a_match() {
        let (first, second) = ("busdox-docid-qns::urn:example:credit-note", "busdox-docid-qns::urn:example:invoice");
        let groups = group(&details(&[first, second], vec![endpoint(first, "p"), endpoint(second, "p")]));
        assert_eq!(groups, this_invoice_first(&groups, ""));
        assert_eq!(groups, this_invoice_first(&groups, "busdox-docid-qns::urn:example:unknown"));
        assert!(!is_this_invoice(&groups[0], ""));
    }

    #[test]
    fn builds_the_accessible_name_of_a_row() {
        assert_eq!("UBL Invoice document type", row_accessible_text("UBL Invoice", 0, "", false));
        assert_eq!("UBL Invoice document type, 1 process, Active", row_accessible_text("UBL Invoice", 1, "Active", false));
        assert_eq!("UBL Invoice document type, 2 processes, Not yet active, this invoice", row_accessible_text("UBL Invoice", 2, "Not yet active", true));
        assert_eq!("UBL Invoice document type, this invoice", row_accessible_text("UBL Invoice", 0, "", true));
    }

    fn utc_minutes(t: SystemTime) -> String {
        let secs = t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64;
        let d = java_compat::Date::from_epoch_day(secs / 86_400);
        format!("{d} {:02}:{:02}", secs % 86_400 / 3600, secs % 3600 / 60)
    }

    #[test]
    fn merges_two_dates_into_one_period_line() {
        // 2025-03-01T00:00:00Z and 2027-02-19T23:59:00Z
        let (from, until) = (at(1_740_787_200), at(1_803_081_540));
        assert_eq!("2025-03-01 00:00 – 2027-02-19 23:59", period_text(Some(from), Some(until), &utc_minutes));
        assert_eq!("from 2025-03-01 00:00", period_text(Some(from), None, &utc_minutes));
        assert_eq!("until 2027-02-19 23:59", period_text(None, Some(until), &utc_minutes));
        assert_eq!("", period_text(None, None, &utc_minutes));
    }

    #[test]
    fn hints_when_the_first_signing_certificate_expires() {
        let cert = |until: Option<SystemTime>| SmpCertificate {
            subject: "CN=a".into(),
            issuer: "CN=ca".into(),
            serial_number: "1".into(),
            valid_from: None,
            valid_until: until,
            public_key_algorithm: "RSA".into(),
            public_key_size_bits: 2048,
            signature_algorithm: "SHA256withRSA".into(),
        };
        let date = |t: SystemTime| utc_minutes(t)[..10].to_string();
        // 2027-06-30T00:00:00Z
        let (known, unknown) = (cert(Some(at(1_814_313_600))), cert(None));
        assert_eq!("valid until 2027-06-30", signing_certificate_hint(&[known.clone(), unknown.clone()], &date));
        assert_eq!("", signing_certificate_hint(&[unknown, known], &date));
        assert_eq!("", signing_certificate_hint(&[], &date));
    }
}
