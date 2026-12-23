//! Offline presentation of Peppol lookups and Directory searches.
//! Only `lookup` and `directory_search` contact remote services.
use crate::{Language, overview::country_display};
use fakt_core::{
    analyze::XmlInvoiceAnalysis,
    document::{FacturxDocument, InvoiceSourceType},
    peppol::{
        self, Compatibility, DiscoveryDetails, EndpointDetails, EndpointMetadataStatus,
        Environment, LookupResult, SmpCertificate,
    },
    peppol_directory::{DirectoryQuery, DirectorySearchResult, DirectoryService, DirectoryStatus},
};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct Invoice {
    pub document_type: String,
    pub document_type_name: String,
    pub process: String,
}

/// Use the edited XML analysis. Only a PDF needs the opened document for routing.
pub fn invoice(
    lang: Language,
    analysis: &XmlInvoiceAnalysis,
    source: Option<&FacturxDocument>,
) -> fakt_core::Result<Invoice> {
    let (document_type, process) = match source.filter(|d| d.source_type == InvoiceSourceType::Pdf)
    {
        Some(pdf) => (
            peppol::document_type_for(pdf, &analysis.peppol_document_type)?,
            String::new(),
        ),
        None => (
            analysis.peppol_document_type.clone(),
            analysis.peppol_process.clone(),
        ),
    };
    let document_type_name = if document_type.is_empty() {
        String::new()
    } else {
        document_name(lang, &document_type)
    };
    Ok(Invoice {
        document_type,
        document_type_name,
        process,
    })
}

pub fn document_name(lang: Language, id: &str) -> String {
    let formatted = peppol::format_document_type(id);
    let main = formatted.split(" — ").next().unwrap_or_default();
    let key = match main {
        "Other document" => "document.other",
        "UBL Invoice" => "document.ubl.invoice",
        "UBL Credit Note" => "document.ubl.credit.note",
        "CII Invoice" => "document.cii.invoice",
        "Cross-domain acknowledgement" => "document.cross.domain.ack",
        _ => return formatted,
    };
    format!("{}{}", lang.text(key), &formatted[main.len()..])
}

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
                None => groups.push(ProcessGroup {
                    process: endpoint.process.clone(),
                    endpoints: vec![endpoint.clone()],
                }),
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
            groups.push(DocumentGroup {
                document_type: d.clone(),
                endpoints: Vec::new(),
            });
        }
    }
    for endpoint in &details.billing_endpoints {
        if endpoint.document_type.trim().is_empty() {
            continue;
        }
        match groups
            .iter_mut()
            .find(|g| g.document_type == endpoint.document_type)
        {
            Some(g) => g.endpoints.push(endpoint.clone()),
            None => groups.push(DocumentGroup {
                document_type: endpoint.document_type.clone(),
                endpoints: vec![endpoint.clone()],
            }),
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
pub fn select_endpoint(
    endpoints: &[EndpointDetails],
    checked_at: SystemTime,
) -> Option<&EndpointDetails> {
    let candidates: Vec<&EndpointDetails> = endpoints
        .iter()
        .filter(|e| !e.endpoint_url.trim().is_empty())
        .collect();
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

/// In Java's preference order. Unknown denotes no usable URL, None no endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lifecycle {
    Active,
    Future,
    Inactive,
    Expired,
    Unknown,
    None,
}
impl Lifecycle {
    pub fn label(self, lang: Language) -> &'static str {
        lang.text(match self {
            Self::Active => "active",
            Self::Future => "not.yet.active",
            Self::Inactive => "inactive",
            Self::Expired => "expired",
            Self::Unknown => "not.available",
            Self::None => return "",
        })
    }
}

pub fn lifecycle_status(endpoint: Option<&EndpointDetails>, checked_at: SystemTime) -> Lifecycle {
    let Some(e) = endpoint else {
        return Lifecycle::Unknown;
    };
    if e.active {
        Lifecycle::Active
    } else if e.service_active_from.is_some_and(|f| f > checked_at) {
        Lifecycle::Future
    } else if e.service_expires_at.is_some_and(|x| x <= checked_at) {
        Lifecycle::Expired
    } else {
        Lifecycle::Inactive
    }
}

pub fn best_status(endpoints: &[EndpointDetails], checked_at: SystemTime) -> Lifecycle {
    endpoints
        .iter()
        .map(|e| lifecycle_status(Some(e), checked_at))
        .min()
        .unwrap_or(Lifecycle::None)
}

/// `thisInvoiceFirst`.
pub fn this_invoice_first(
    groups: &[DocumentGroup],
    matched_registration: &str,
) -> Vec<DocumentGroup> {
    if matched_registration.trim().is_empty() {
        return groups.to_vec();
    }
    let mut ordered: Vec<DocumentGroup> = groups
        .iter()
        .filter(|g| is_this_invoice(g, matched_registration))
        .cloned()
        .collect();
    ordered.extend(
        groups
            .iter()
            .filter(|g| !is_this_invoice(g, matched_registration))
            .cloned(),
    );
    ordered
}

/// `isThisInvoice`: the same scheme and value, case-sensitive.
pub fn is_this_invoice(group: &DocumentGroup, matched_registration: &str) -> bool {
    !matched_registration.trim().is_empty()
        && split_identifier(&group.document_type) == split_identifier(matched_registration)
}

/// `splitName`: the name before the first ` — ` and the rest.
pub fn split_name(friendly_name: &str) -> (String, String) {
    match friendly_name.find(" — ") {
        Some(i) => (
            friendly_name[..i].to_string(),
            friendly_name[i + " — ".len()..].to_string(),
        ),
        None => (friendly_name.to_string(), String::new()),
    }
}

pub fn process_count_text(lang: Language, count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        lang.count("count.process", count)
    }
}

/// `rowAccessibleText`.
pub fn row_accessible_text(
    lang: Language,
    friendly_name: &str,
    process_count: usize,
    status: &str,
    this_invoice: bool,
) -> String {
    let mut text = format!("{friendly_name}{}", lang.text("document.type"));
    if process_count > 0 {
        text.push_str(", ");
        text.push_str(&process_count_text(lang, process_count));
        if !status.trim().is_empty() {
            text.push_str(", ");
            text.push_str(status);
        }
    }
    if this_invoice {
        text.push_str(lang.text("this.invoice.suffix"));
    }
    text
}

/// `periodText`.
pub fn period_text(
    lang: Language,
    from: Option<SystemTime>,
    until: Option<SystemTime>,
    format: &dyn Fn(SystemTime) -> String,
) -> String {
    match (from, until) {
        (Some(f), Some(u)) => format!("{} – {}", format(f), format(u)),
        (Some(f), None) => lang.format("date.from", &[&format(f)]),
        (None, Some(u)) => lang.format("date.until", &[&format(u)]),
        (None, None) => String::new(),
    }
}

/// `signingCertificateHint`.
pub fn signing_certificate_hint(
    lang: Language,
    certificates: &[SmpCertificate],
    format: &dyn Fn(SystemTime) -> String,
) -> String {
    certificates
        .first()
        .and_then(|c| c.valid_until)
        .map(|u| lang.format("valid.until.format", &[&format(u)]))
        .unwrap_or_default()
}

fn local_parts(t: SystemTime) -> (java_compat::Date, i64) {
    let utc = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64) - i64::from(e.duration().subsec_nanos() != 0),
    };
    let local = utc + java_compat::date::local_offset_seconds(t);
    (
        java_compat::Date::from_epoch_day(local.div_euclid(86_400)),
        local.rem_euclid(86_400),
    )
}

pub fn date_text(lang: Language, t: SystemTime) -> String {
    medium_date(lang, local_parts(t).0)
}

fn medium_date(lang: Language, d: java_compat::Date) -> String {
    if lang == Language::De {
        return format!("{:02}.{:02}.{}", d.day, d.month, d.year);
    }
    let month = lang.text(&format!("month.{}", d.month));
    if lang == Language::En {
        format!("{} {}, {}", month, d.day, d.year)
    } else {
        format!("{} {} {}", d.day, month, d.year)
    }
}
/// `yyyy-MM-dd` in the system time zone (PEPPOL_ISO_DATE_FORMAT).
pub fn iso_date_text(t: SystemTime) -> String {
    let (d, _) = local_parts(t);
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// `yyyy-MM-dd HH:mm` in the system time zone (the details view's PEPPOL_TIME_FORMAT).
pub fn iso_date_time_text(t: SystemTime) -> String {
    let (_, secs) = local_parts(t);
    format!(
        "{} {:02}:{:02}",
        iso_date_text(t),
        secs / 3600,
        secs / 60 % 60
    )
}

/// `HH:mm` in the system time zone (the result heading's PEPPOL_TIME_FORMAT).
pub fn time_text(t: SystemTime) -> String {
    let (_, secs) = local_parts(t);
    format!("{:02}:{:02}", secs / 3600, secs / 60 % 60)
}

/// `isInvoiceAccessPoint`: an Invoice (not a credit note) document type, UBL or CII.
fn is_invoice_access_point(e: &EndpointDetails) -> bool {
    let d = e.document_type.to_lowercase();
    !d.contains("creditnote")
        && (d.contains("::invoice##") || d.contains("::crossindustryinvoice##"))
}

#[derive(Debug, Clone)]
pub struct EndpointView {
    pub endpoint: EndpointDetails,
    pub status: Lifecycle,
    pub process_scheme: String,
    pub process_value: String,
    pub service_period: String,
    pub certificate_period: String,
}
fn endpoint_view(lang: Language, e: &EndpointDetails, checked_at: SystemTime) -> EndpointView {
    let (process_scheme, process_value) = split_identifier(&e.process);
    EndpointView {
        endpoint: e.clone(),
        status: lifecycle_status(Some(e), checked_at),
        process_scheme,
        process_value,
        service_period: period_text(
            lang,
            e.service_active_from,
            e.service_expires_at,
            &iso_date_time_text,
        ),
        certificate_period: period_text(
            lang,
            e.certificate_valid_from,
            e.certificate_valid_until,
            &iso_date_time_text,
        ),
    }
}

pub fn metadata_status_text(lang: Language, status: EndpointMetadataStatus) -> &'static str {
    use EndpointMetadataStatus::*;
    lang.text(match status {
        Fetched | Missing => "no.endpoint.metadata.was.returned.for.this",
        Failed => "endpoint.metadata.lookup.failed.for.this.document",
        Truncated => "endpoint.metadata.was.not.fetched.because.the",
        Unknown => "endpoint.metadata.status.is.unknown.for.this",
    })
}

#[derive(Debug, Clone)]
pub struct ProcessView {
    pub process: String,
    pub status: Lifecycle,
    pub selected: Option<EndpointView>,
    pub endpoints: Vec<EndpointView>,
}

#[derive(Debug, Clone)]
pub struct DocumentView {
    pub document_type: String,
    pub scheme: String,
    pub value: String,
    pub name: String,
    pub main_name: String,
    pub remainder: String,
    pub process_count_text: String,
    pub status: Lifecycle,
    pub this_invoice: bool,
    pub accessible_text: String,
    pub metadata_note: Option<&'static str>,
    pub processes: Vec<ProcessView>,
}

#[derive(Debug, Clone)]
pub struct LookupView {
    pub result: LookupResult,
    pub compatibility: Option<Compatibility>,
    /// The original, language-independent result stays in `compatibility`.
    pub process_reason: Option<String>,
    pub documents: Vec<DocumentView>,
    pub access_point: Option<EndpointView>,
    pub signing_certificate_hint: String,
    pub checked_at: String,
    pub checked_time: String,
}

/// Translate known core sentences as Java's CompatibilityReasons does. Preserve
/// the entire diagnostic when even one sentence is unfamiliar.
pub fn compatibility_reason(lang: Language, reason: &str) -> String {
    const KEYS: &[&str] = &[
        "compatibility.lookup.in.progress",
        "compatibility.unavailable",
        "compatibility.not.published",
        "compatibility.inconclusive",
        "compatibility.business.process",
        "compatibility.no.definition",
        "compatibility.deprecated",
        "compatibility.wildcard",
        "compatibility.removed",
        "compatibility.abstract",
        "compatibility.registration.removed",
        "compatibility.cannot.verify",
        "compatibility.not.allowed",
        "compatibility.metadata.unavailable",
        "compatibility.unresolved",
        "compatibility.no.allowed.set",
        "compatibility.active.processes",
        "compatibility.no.endpoint.for.process",
        "compatibility.no.active.endpoint",
        "compatibility.supported",
    ];
    if lang == Language::En {
        return reason.into();
    }
    let mut rest = reason;
    let mut translated = Vec::new();
    while !rest.is_empty() {
        let found = KEYS.iter().find_map(|key| {
            let template = Language::En.text(key);
            let Some((prefix, suffix)) = template.split_once("{0}") else {
                return rest
                    .strip_prefix(template)
                    .map(|tail| (lang.text(key).to_owned(), tail));
            };
            let body = rest.strip_prefix(prefix)?;
            let (end, _) = body.match_indices(suffix).find(|(at, _)| {
                let after = &body[at + suffix.len()..];
                *at > 0 && (suffix != "." || after.is_empty() || after.starts_with(' '))
            })?;
            Some((
                lang.format(key, &[&body[..end]]),
                &body[end + suffix.len()..],
            ))
        });
        let Some((sentence, tail)) = found else {
            return reason.into();
        };
        translated.push(sentence);
        rest = tail.trim_start_matches(' ');
    }
    translated.join(" ")
}

pub fn public_key(lang: Language, c: &SmpCertificate) -> String {
    if c.public_key_algorithm.trim().is_empty() {
        lang.text("not.available").into()
    } else if c.public_key_size_bits > 0 {
        lang.format(
            "key.bits",
            &[&c.public_key_algorithm, &c.public_key_size_bits.to_string()],
        )
    } else {
        c.public_key_algorithm.clone()
    }
}

pub fn entity_country(lang: Language, entity: &peppol::BusinessEntity) -> String {
    country_display(lang, &entity.country_code)
}

pub fn registration_date(lang: Language, entity: &peppol::BusinessEntity) -> Option<String> {
    entity.registration_date.as_ref().map(|date| {
        java_compat::Date::parse(date)
            .map(|d| medium_date(lang, d))
            .unwrap_or_else(|| date.clone())
    })
}

pub fn lookup_view(
    lang: Language,
    result: LookupResult,
    compatibility: Option<Compatibility>,
) -> LookupView {
    let checked_at = result.checked_at;
    let details = &result.discovery_details;
    let matched = compatibility
        .as_ref()
        .map_or("", |c| c.matched_smp_registration.as_str());
    let mut groups = group(details);
    groups.sort_by_key(|g| !is_this_invoice(g, matched));
    let endpoint = |e: &EndpointDetails| endpoint_view(lang, e, checked_at);
    let documents = groups
        .into_iter()
        .map(|g| {
            let name = document_name(lang, &g.document_type);
            let (main_name, remainder) = split_name(&name);
            let (scheme, value) = split_identifier(&g.document_type);
            let status = best_status(&g.endpoints, checked_at);
            let this_invoice = is_this_invoice(&g, matched);
            let metadata_note = g.endpoints.is_empty().then(|| {
                metadata_status_text(lang, details.endpoint_metadata_status(&g.document_type))
            });
            let processes: Vec<_> = g
                .process_groups()
                .into_iter()
                .map(|p| {
                    let selected = select_endpoint(&p.endpoints, checked_at);
                    ProcessView {
                        process: p.process,
                        status: lifecycle_status(selected, checked_at),
                        selected: selected.map(endpoint),
                        endpoints: p.endpoints.iter().map(endpoint).collect(),
                    }
                })
                .collect();
            let accessible_text = row_accessible_text(
                lang,
                &name,
                processes.len(),
                status.label(lang),
                this_invoice,
            );
            DocumentView {
                document_type: g.document_type,
                scheme,
                value,
                name,
                main_name,
                remainder,
                process_count_text: process_count_text(lang, processes.len()),
                status,
                this_invoice,
                accessible_text,
                metadata_note,
                processes,
            }
        })
        .collect();
    let candidates: Vec<_> = details
        .billing_endpoints
        .iter()
        .filter(|e| is_invoice_access_point(e))
        .cloned()
        .collect();
    let access_point = select_endpoint(&candidates, checked_at).map(endpoint);
    let signing_certificate_hint =
        signing_certificate_hint(lang, &details.smp_signing_certificates, &iso_date_text);
    LookupView {
        result,
        process_reason: compatibility
            .as_ref()
            .map(|c| compatibility_reason(lang, &c.process_endpoint_reason)),
        compatibility,
        documents,
        access_point,
        signing_certificate_hint,
        checked_at: iso_date_time_text(checked_at),
        checked_time: time_text(checked_at),
    }
}

#[derive(Debug, Clone)]
pub struct Lookup {
    pub participant: String,
    pub environments: Vec<LookupView>,
}

/// Blocking. Use only in response to an explicit lookup.
pub fn lookup(
    lang: Language,
    participant: &str,
    invoice: Option<&Invoice>,
) -> fakt_core::Result<Lookup> {
    let id = peppol::parse_participant_id(participant)?;
    let service = peppol::Service::new(fakt_core::peppol_network::HelgerNetworkClient::default());
    let mut results = service.lookup_both(&id);
    let environments = Environment::ALL
        .iter()
        .filter_map(|env| results.remove(env))
        .map(|r| {
            let compatibility = invoice.map(|i| {
                peppol::compatibility(&i.document_type, &i.process, &[Some(r.clone())], false)
            });
            lookup_view(lang, r, compatibility)
        })
        .collect();
    Ok(Lookup {
        participant: id.display_value(),
        environments,
    })
}

/// `InvoiceOverview.directorySearchName` with `LookupPage.isSearchText`: the party's name to search
/// the Directory for when it has no usable participant ID; empty otherwise.
pub fn directory_search_name(lookup_enabled: bool, name: &str) -> String {
    if lookup_enabled {
        return String::new();
    }
    let collapsed = name
        .trim()
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let max = fakt_core::peppol_directory::MAX_TEXT_LENGTH;
    let text = if collapsed.encode_utf16().count() > max {
        let mut units = 0;
        let cut: String = collapsed
            .chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= max
            })
            .collect();
        cut.trim().to_string()
    } else {
        collapsed
    };
    if text.trim().is_empty() || fakt_core::peppol_directory::looks_like_participant_id(&text) {
        String::new()
    } else {
        text
    }
}

#[derive(Debug, Clone)]
pub struct DirectoryView {
    pub environment: Environment,
    pub status: DirectoryStatus,
    pub message: String,
    pub checked_time: String,
    pub total_count: usize,
    pub first_index: usize,
    pub servable_count: usize,
    pub has_more: bool,
    pub retry_after_seconds: Option<u64>,
    pub matches: Vec<DirectoryRow>,
}

#[derive(Debug, Clone)]
pub struct DirectoryRow {
    pub participant_id: String,
    pub name: String,
    pub country_code: String,
    pub document_type_count: usize,
    pub document_types: Vec<DirectoryDocument>,
    pub billing_invoice: bool,
    pub entities: Vec<peppol::BusinessEntity>,
}

#[derive(Debug, Clone)]
pub struct DirectoryDocument {
    pub id: String,
    pub name: String,
}

pub fn directory_view(lang: Language, result: DirectorySearchResult) -> DirectoryView {
    let servable_count = result.servable_count();
    let has_more = result.has_more();
    let matches = result
        .matches
        .into_iter()
        .map(|m| {
            let name = m.display_name().to_owned();
            let country_code = m.country_code().to_owned();
            let document_types = m
                .document_types
                .into_iter()
                .map(|id| DirectoryDocument {
                    name: document_name(lang, &id),
                    id,
                })
                .collect();
            DirectoryRow {
                participant_id: m.participant_id,
                name,
                country_code,
                document_type_count: m.document_type_count,
                document_types,
                billing_invoice: m.lists_billing_invoice,
                entities: m.entities,
            }
        })
        .collect();
    DirectoryView {
        environment: result.environment,
        status: result.status,
        message: result.message,
        checked_time: time_text(result.checked_at),
        total_count: result.total_count,
        first_index: result.first_index,
        servable_count,
        has_more,
        retry_after_seconds: result.retry_after_seconds.try_into().ok(),
        matches,
    }
}

/// Blocking. Building a query or showing the overview never initiates a search.
pub fn directory_search(
    lang: Language,
    query: &DirectoryQuery,
    environment: Environment,
) -> DirectoryView {
    directory_view(lang, DirectoryService::default().search(query, environment))
}

#[cfg(test)]
mod tests {
    //! Ported from `PeppolDocumentPresentationTest`.
    use super::*;
    use Language::En;
    use std::time::Duration;

    // InvoiceOverview.lookupTarget and directorySearchName.
    #[test]
    fn offers_a_directory_search_only_without_a_usable_id() {
        assert_eq!(directory_search_name(true, "Acme"), "");
        assert_eq!(
            directory_search_name(false, "  Acme \n  GmbH "),
            "Acme GmbH"
        );
        assert_eq!(directory_search_name(false, "0208:0123456789"), "");
        assert_eq!(directory_search_name(false, "   "), "");
        assert_eq!(directory_search_name(false, &"a".repeat(250)).len(), 200);
        let crate::overview::LookupTarget::Unavailable { reason, .. } =
            crate::overview::lookup_target(En, None)
        else {
            panic!()
        };
        assert_eq!(
            reason,
            "No Endpoint ID (electronic address) is declared in the invoice."
        );
    }

    fn endpoint(document_type: &str, process: &str) -> EndpointDetails {
        EndpointDetails {
            document_type: document_type.into(),
            process: process.into(),
            active: true,
            ..Default::default()
        }
    }

    fn with_dates(
        url: &str,
        from: Option<SystemTime>,
        until: Option<SystemTime>,
        active: bool,
    ) -> EndpointDetails {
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
        DiscoveryDetails::inferred(
            "zone",
            "https://smp.example.test",
            document_types.iter().map(|s| s.to_string()).collect(),
            endpoints,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    const DAY: u64 = 86_400;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// 2026-08-20T00:00:00Z
    const CHECKED: u64 = 1_787_184_000;

    #[test]
    fn groups_exact_document_types_in_published_order_and_retains_all_endpoints() {
        let (first, second) = (
            "busdox-docid-qns::urn:example:invoice",
            "busdox-docid-qns::urn:example:credit-note",
        );
        let (a, b, c) = (
            endpoint(first, "cenbii-procid-ubl::billing"),
            endpoint(first, "cenbii-procid-ubl::self-billing"),
            endpoint(second, "cenbii-procid-ubl::billing"),
        );
        let groups = group(&details(
            &[first, second],
            vec![a.clone(), b.clone(), c.clone()],
        ));
        assert_eq!(
            vec![first, second],
            groups
                .iter()
                .map(|g| g.document_type.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(vec![a.clone(), b.clone()], groups[0].endpoints);
        assert_eq!(vec![c], groups[1].endpoints);
        assert_eq!(
            vec![
                ProcessGroup {
                    process: "cenbii-procid-ubl::billing".into(),
                    endpoints: vec![a]
                },
                ProcessGroup {
                    process: "cenbii-procid-ubl::self-billing".into(),
                    endpoints: vec![b]
                }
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
        let (scheme, value) =
            split_identifier("busdox-docid-qns::urn:example:Invoice::Invoice##urn:profile::2.1");
        assert_eq!("busdox-docid-qns", scheme);
        assert_eq!("urn:example:Invoice::Invoice##urn:profile::2.1", value);
        assert!(split_identifier("malformed").0.is_empty());
    }

    #[test]
    fn selects_active_before_future_and_future_before_other_inactive_endpoint() {
        let later = with_dates("future-later", Some(at(CHECKED + 3 * DAY)), None, false);
        let earliest = with_dates("future-earliest", Some(at(CHECKED + DAY)), None, false);
        let expired = with_dates(
            "expired",
            Some(at(CHECKED - 3 * DAY)),
            Some(at(CHECKED - 1)),
            false,
        );
        let active = with_dates("active", Some(at(CHECKED - DAY)), None, true);
        let checked = at(CHECKED);
        assert_eq!(
            Some(&active),
            select_endpoint(
                &[
                    later.clone(),
                    earliest.clone(),
                    expired.clone(),
                    active.clone()
                ],
                checked
            )
        );
        assert_eq!(
            Some(&earliest),
            select_endpoint(&[later, earliest.clone(), expired.clone()], checked)
        );
        assert_eq!(
            "Not yet active",
            lifecycle_status(Some(&earliest), checked).label(En)
        );
        assert_eq!(
            "Expired",
            lifecycle_status(Some(&expired), checked).label(En)
        );
    }

    #[test]
    fn splits_the_friendly_name_at_the_first_dash_only() {
        assert_eq!(
            (
                "Factur-X PDF + XML".into(),
                "Factur-X 1.0 (D22B) — EN 16931".into()
            ),
            split_name("Factur-X PDF + XML — Factur-X 1.0 (D22B) — EN 16931")
        );
        assert_eq!(
            ("UBL Invoice".into(), String::new()),
            split_name("UBL Invoice")
        );
        assert_eq!((String::new(), String::new()), split_name(""));
    }

    #[test]
    fn words_the_process_count() {
        assert_eq!("", process_count_text(En, 0));
        assert_eq!("1 process", process_count_text(En, 1));
        assert_eq!("2 processes", process_count_text(En, 2));
        assert_eq!("12 processes", process_count_text(En, 12));
    }

    #[test]
    fn picks_the_best_lifecycle_status_among_endpoints() {
        let checked = at(CHECKED);
        let active = with_dates("active", Some(at(CHECKED - DAY)), None, true);
        let future = with_dates("future", Some(at(CHECKED + DAY)), None, false);
        let inactive = with_dates("inactive", None, None, false);
        let expired = with_dates(
            "expired",
            Some(at(CHECKED - 3 * DAY)),
            Some(at(CHECKED - 1)),
            false,
        );
        assert_eq!(
            "Active",
            best_status(&[expired.clone(), future.clone(), active], checked).label(En)
        );
        assert_eq!(
            "Not yet active",
            best_status(&[expired.clone(), future, inactive.clone()], checked).label(En)
        );
        assert_eq!(
            "Inactive",
            best_status(&[expired.clone(), inactive], checked).label(En)
        );
        assert_eq!("Expired", best_status(&[expired], checked).label(En));
        assert_eq!("", best_status(&[], checked).label(En));
    }

    #[test]
    fn moves_only_the_document_type_of_this_invoice_to_the_front() {
        let (first, second, third) = (
            "busdox-docid-qns::urn:example:credit-note",
            "busdox-docid-qns::urn:example:invoice",
            "busdox-docid-qns::urn:example:other",
        );
        let groups = group(&details(
            &[first, second, third],
            vec![
                endpoint(first, "p"),
                endpoint(second, "p"),
                endpoint(third, "p"),
            ],
        ));
        assert_eq!(
            vec![second, first, third],
            this_invoice_first(&groups, second)
                .iter()
                .map(|g| g.document_type.as_str())
                .collect::<Vec<_>>()
        );
        assert!(is_this_invoice(&groups[1], second));
        assert!(!is_this_invoice(&groups[0], second));
        assert!(!is_this_invoice(
            &groups[1],
            "busdox-docid-qns::urn:example:invoice-2"
        ));
    }

    #[test]
    fn keeps_the_published_order_without_a_match() {
        let (first, second) = (
            "busdox-docid-qns::urn:example:credit-note",
            "busdox-docid-qns::urn:example:invoice",
        );
        let groups = group(&details(
            &[first, second],
            vec![endpoint(first, "p"), endpoint(second, "p")],
        ));
        assert_eq!(groups, this_invoice_first(&groups, ""));
        assert_eq!(
            groups,
            this_invoice_first(&groups, "busdox-docid-qns::urn:example:unknown")
        );
        assert!(!is_this_invoice(&groups[0], ""));
    }

    #[test]
    fn builds_the_accessible_name_of_a_row() {
        assert_eq!(
            "UBL Invoice document type",
            row_accessible_text(En, "UBL Invoice", 0, "", false)
        );
        assert_eq!(
            "UBL Invoice document type, 1 process, Active",
            row_accessible_text(En, "UBL Invoice", 1, "Active", false)
        );
        assert_eq!(
            "UBL Invoice document type, 2 processes, Not yet active, this invoice",
            row_accessible_text(En, "UBL Invoice", 2, "Not yet active", true)
        );
        assert_eq!(
            "UBL Invoice document type, this invoice",
            row_accessible_text(En, "UBL Invoice", 0, "", true)
        );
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
        assert_eq!(
            "2025-03-01 00:00 – 2027-02-19 23:59",
            period_text(En, Some(from), Some(until), &utc_minutes)
        );
        assert_eq!(
            "from 2025-03-01 00:00",
            period_text(En, Some(from), None, &utc_minutes)
        );
        assert_eq!(
            "until 2027-02-19 23:59",
            period_text(En, None, Some(until), &utc_minutes)
        );
        assert_eq!("", period_text(En, None, None, &utc_minutes));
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
        assert_eq!(
            "valid until 2027-06-30",
            signing_certificate_hint(En, &[known.clone(), unknown.clone()], &date)
        );
        assert_eq!("", signing_certificate_hint(En, &[unknown, known], &date));
        assert_eq!("", signing_certificate_hint(En, &[], &date));
    }

    #[test]
    fn compatibility_translates_whole_reasons_and_preserves_identifiers() {
        let raw = "The invoice's business process (BT-23) S1 is not a Peppol transport process. Active allowed AS4 v2 processes: urn:example:1.2.";
        for lang in Language::ALL {
            let text = compatibility_reason(lang, raw);
            assert!(
                text.contains("S1") && text.contains("urn:example:1.2"),
                "{text}"
            );
            assert_eq!(text == raw, lang == En);
            let unknown = format!("{raw} New diagnostic.");
            assert_eq!(compatibility_reason(lang, &unknown), unknown);
        }
    }
    #[test]
    fn directory_keeps_paging_and_retry_information() {
        let limited = DirectorySearchResult::rate_limited(Environment::Test, at(CHECKED), 42);
        assert_eq!(directory_view(En, limited).retry_after_seconds, Some(42));
        let result = DirectorySearchResult {
            environment: Environment::Test,
            status: DirectoryStatus::Found,
            message: String::new(),
            checked_at: at(CHECKED),
            total_count: 90,
            first_index: 0,
            retry_after_seconds: -1,
            matches: vec![fakt_core::peppol_directory::DirectoryMatch {
                participant_id: "0208:0123456789".into(),
                document_types: vec!["example".into()],
                document_type_count: 2,
                lists_billing_invoice: true,
                entities: Vec::new(),
            }],
        };
        let page = directory_view(En, result);
        assert!(page.has_more);
        assert_eq!(page.retry_after_seconds, None);
        assert_eq!(page.matches[0].document_type_count, 2);
        assert_eq!(page.matches[0].document_types[0].id, "example");
    }

    #[test]
    fn renders_lookup_with_empty_metadata_and_a_selected_access_point() {
        let mut e = endpoint("scheme::Invoice##profile", "scheme::process");
        e.endpoint_url = "https://example.test/".into();
        let result = LookupResult {
            environment: Environment::Production,
            status: peppol::Status::Registered,
            billing_capability: peppol::BillingCapability::Supported,
            checked_at: at(CHECKED),
            message: String::new(),
            discovery_details: details(&["scheme::Empty"], vec![e]),
        };
        let view = lookup_view(En, result, None);
        assert!(view.documents[0].metadata_note.is_some());
        assert!(view.documents[1].metadata_note.is_none());
        assert_eq!(view.documents[1].processes[0].status, Lifecycle::Active);
        assert_eq!(view.access_point.unwrap().process_value, "process");
    }

    #[test]
    fn metadata_and_status_are_localized() {
        assert_eq!(
            metadata_status_text(En, EndpointMetadataStatus::Fetched),
            metadata_status_text(En, EndpointMetadataStatus::Missing)
        );
        assert!(
            metadata_status_text(En, EndpointMetadataStatus::Truncated).ends_with("safety limit.")
        );
        assert_eq!(process_count_text(Language::De, 2), "2 Prozesse");
        assert_eq!(lifecycle_status(None, at(CHECKED)), Lifecycle::Unknown);
    }
}
