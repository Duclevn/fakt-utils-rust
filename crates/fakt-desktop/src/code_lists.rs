//! Tools > Peppol code lists (`CodeListCatalog`, `CountryNames`): the OpenPeppol eDEC code lists
//! bundled with the app, each turned into rows of the same shape. Nothing here touches the network.

use serde_json::{json, Map, Value};

pub const VERSION: &str = "9.8";
pub const RELEASE_DATE: &str = "2026-11-26";
pub const SOURCE_URL: &str = "https://docs.peppol.eu/edelivery/codelists/";

const DOCUMENT_TYPES: &str = "document-types";
const PARTICIPANT_SCHEMES: &str = "participant-identifier-schemes";
const PROCESSES: &str = "processes";
const TRANSPORT_PROFILES: &str = "transport-profiles";
const SPIS_USE_CASES: &str = "spis-use-cases";

const COUNTRY_NAMES: &str = include_str!("../codelists/country-names.txt");

fn resource(id: &str) -> Result<Vec<Value>, String> {
    let text = match id {
        DOCUMENT_TYPES => include_str!("../codelists/document-types-v9.8.json"),
        PARTICIPANT_SCHEMES => include_str!("../codelists/participant-identifier-schemes-v9.8.json"),
        PROCESSES => include_str!("../codelists/processes-v9.8.json"),
        TRANSPORT_PROFILES => include_str!("../codelists/transport-profiles-v9.8.json"),
        _ => include_str!("../codelists/spis-use-cases-v9.8.json"),
    };
    let path = format!("{id}-v{VERSION}.json");
    let root: Value = serde_json::from_str(text).map_err(|e| format!("Could not read the code list {path}: {e}"))?;
    if root["version"].as_str() != Some(VERSION) {
        return Err(format!("The code list {path} is not version {VERSION}."));
    }
    Ok(root["values"].as_array().cloned().unwrap_or_default())
}

/// `CountryNames.name`: the English name of an ISO 3166 code.
pub fn country_name(code: &str) -> Option<&'static str> {
    let key = code.trim().to_uppercase();
    COUNTRY_NAMES.lines().find_map(|l| l.split_once('=').filter(|(c, _)| c.trim() == key).map(|(_, n)| n.trim()))
}

/// `CountryNames.codesByName`: every (code, name), ordered by English name.
pub fn countries_by_name() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = COUNTRY_NAMES
        .lines()
        .filter_map(|l| l.split_once('=').map(|(c, n)| (c.trim().to_string(), n.trim().to_string())))
        .filter(|(c, _)| !c.is_empty() && !c.starts_with('#'))
        .collect();
    all.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    all
}

/// `CountryNames.label`: "DE - Germany", or the code as it is.
pub fn country_label(code: &str) -> String {
    match country_name(code) {
        Some(name) => format!("{} - {name}", code.trim()),
        None => code.to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Active,
    Deprecated,
    Removed,
}

impl State {
    fn of(value: &str) -> State {
        match value.trim().to_lowercase().as_str() {
            "deprecated" => State::Deprecated,
            "removed" => State::Removed,
            _ => State::Active,
        }
    }

    fn label(self) -> &'static str {
        match self {
            State::Active => "Active",
            State::Deprecated => "Deprecated",
            State::Removed => "Removed",
        }
    }

    fn meaning(self) -> &'static str {
        match self {
            State::Active => "May be used.",
            State::Deprecated => "Do not use for new documents; it is still accepted until it is removed.",
            State::Removed => "No longer accepted in the Peppol network.",
        }
    }
}

fn text(node: &Value, field: &str) -> String {
    match node.get(field) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn yes_no(node: &Value, field: &str) -> String {
    match node.get(field) {
        None | Some(Value::Null) => String::new(),
        Some(v) => if v.as_bool().unwrap_or(false) { "Yes".into() } else { "No".into() },
    }
}

#[derive(Clone)]
struct Link {
    text: String,
    list: &'static str,
    query: String,
}

struct Detail {
    label: String,
    value: String,
    monospace: bool,
    links: Vec<Link>,
}

fn detail(label: &str, value: String) -> Detail {
    Detail { label: label.into(), value, monospace: false, links: Vec::new() }
}

fn code(label: &str, value: String) -> Detail {
    Detail { label: label.into(), value, monospace: true, links: Vec::new() }
}

struct Entry {
    code: String,
    name: String,
    state: State,
    cells: Map<String, Value>,
    details: Vec<Detail>,
    search: String,
}

fn entry(code: String, name: String, state: &str, cells: Vec<(&str, String)>, details: Vec<Detail>) -> Entry {
    let mut search = String::new();
    for (_, cell) in &cells {
        search.push_str(cell);
        search.push('\n');
    }
    for d in &details {
        search.push_str(&d.value);
        search.push('\n');
        for l in &d.links {
            search.push_str(&l.text);
            search.push('\n');
        }
    }
    let details = details.into_iter().filter(|d| !d.value.trim().is_empty() || !d.links.is_empty()).collect();
    Entry {
        code,
        name,
        state: State::of(state),
        cells: cells.into_iter().map(|(k, v)| (k.to_string(), Value::String(v))).collect(),
        details,
        search: search.to_lowercase(),
    }
}

fn lifecycle(details: &mut Vec<Detail>, node: &Value) {
    details.push(detail("Since release", text(node, "initial-release")));
    details.push(detail("Deprecated in release", text(node, "deprecation-release")));
    details.push(detail("Removal date", text(node, "removal-date")));
}

struct CodeList {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    columns: Vec<(&'static str, &'static str, u32, bool)>,
    facets: Vec<(&'static str, &'static str)>,
    entries: Vec<Entry>,
}

fn document_types(values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let scheme = text(node, "scheme");
        let value = text(node, "value");
        let links: Vec<Link> = node["process-ids"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| Link { text: format!("{}::{}", text(p, "scheme"), text(p, "value")), list: PROCESSES, query: text(p, "value") })
            .collect();
        let mut details = vec![
            code("Identifier", value.clone()),
            code("Scheme", scheme.clone()),
            code("Full identifier", format!("{scheme}::{value}")),
            Detail { label: "Processes".into(), value: if links.is_empty() { "None".into() } else { String::new() }, monospace: true, links },
            detail("Category", text(node, "category")),
            detail("Community", text(node, "domain-community")),
            detail("BIS version", text(node, "bis-version")),
            detail("Abstract", yes_no(node, "abstract")),
            detail("Issued by OpenPeppol", yes_no(node, "issued-by-openpeppol")),
        ];
        lifecycle(&mut details, node);
        details.push(detail("Comment", text(node, "comment")));
        let cells = vec![
            ("name", text(node, "name")),
            ("category", text(node, "category")),
            ("community", text(node, "domain-community")),
            ("bis", text(node, "bis-version")),
            ("state", State::of(&text(node, "state")).label().to_string()),
            ("since", text(node, "initial-release")),
        ];
        entries.push(entry(value, text(node, "name"), &text(node, "state"), cells, details));
    }
    CodeList {
        id: DOCUMENT_TYPES,
        title: "Document types",
        description: "The document type identifiers a Peppol message may carry, with the processes each belongs to.",
        columns: vec![("name", "Name", 300, false), ("category", "Category", 150, false), ("community", "Community", 120, false), ("bis", "BIS", 60, false), ("state", "State", 100, false), ("since", "Since", 70, false)],
        facets: vec![("category", "Category"), ("community", "Community")],
        entries,
    }
}

fn participant_schemes(values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let icd = text(node, "iso6523");
        let mut details = vec![
            code("ICD (ISO 6523)", icd.clone()),
            code("Scheme ID", text(node, "schemeid")),
            code("Participant identifier", format!("iso6523-actorid-upis::{icd}:…")),
            detail("Country", country_label(&text(node, "country"))),
            detail("Issuing agency", text(node, "issuing-agency")),
            detail("Structure", text(node, "structure")),
            detail("Display", text(node, "display")),
            code("Examples", text(node, "examples")),
            code("Validation rules", text(node, "validation-rules")),
            detail("Usage", text(node, "usage")),
            detail("Registrable in SMP", yes_no(node, "registrable")),
        ];
        lifecycle(&mut details, node);
        let cells = vec![
            ("icd", icd.clone()),
            ("schemeid", text(node, "schemeid")),
            ("name", text(node, "scheme-name")),
            ("country", text(node, "country")),
            ("state", State::of(&text(node, "state")).label().to_string()),
        ];
        entries.push(entry(icd, text(node, "scheme-name"), &text(node, "state"), cells, details));
    }
    CodeList {
        id: PARTICIPANT_SCHEMES,
        title: "Participant identifier schemes",
        description: "The ISO 6523 schemes (ICD) a Peppol participant identifier may use, such as 0009 (SIRET) or 0208 (Belgian KBO).",
        columns: vec![("icd", "ICD", 70, true), ("schemeid", "Scheme ID", 140, true), ("name", "Name", 340, false), ("country", "Country", 100, false), ("state", "State", 100, false)],
        facets: vec![("country", "Country")],
        entries,
    }
}

fn processes(values: &[Value], document_types: &[Value]) -> CodeList {
    let mut used_by: Vec<(String, Vec<Link>)> = Vec::new();
    for dt in document_types {
        for p in dt["process-ids"].as_array().into_iter().flatten() {
            let key = format!("{}::{}", text(p, "scheme"), text(p, "value"));
            let link = Link { text: text(dt, "name"), list: DOCUMENT_TYPES, query: text(dt, "value") };
            match used_by.iter_mut().find(|(k, _)| *k == key) {
                Some((_, links)) => links.push(link),
                None => used_by.push((key, vec![link])),
            }
        }
    }
    let mut entries = Vec::new();
    for node in values {
        let scheme = text(node, "scheme");
        let value = text(node, "value");
        let key = format!("{scheme}::{value}");
        let documents = used_by.iter().find(|(k, _)| *k == key).map(|(_, l)| l.clone()).unwrap_or_default();
        let count = documents.len();
        let details = vec![
            code("Identifier", value.clone()),
            code("Scheme", scheme.clone()),
            code("Full identifier", key.clone()),
            Detail {
                label: format!("Used by {count} document {}", if count == 1 { "type" } else { "types" }),
                value: if documents.is_empty() { "None".into() } else { String::new() },
                monospace: false,
                links: documents,
            },
        ];
        let cells = vec![
            ("value", value.clone()),
            ("scheme", scheme),
            ("used", count.to_string()),
            ("state", State::of(&text(node, "state")).label().to_string()),
        ];
        entries.push(entry(value.clone(), value, &text(node, "state"), cells, details));
    }
    CodeList {
        id: PROCESSES,
        title: "Processes",
        description: "The process identifiers a document type is exchanged in, such as the Peppol BIS Billing 3.0 process.",
        columns: vec![("value", "Identifier", 420, true), ("scheme", "Scheme", 150, true), ("used", "Document types", 110, false), ("state", "State", 100, false)],
        facets: vec![("scheme", "Scheme")],
        entries,
    }
}

fn transport_profiles(values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let id = text(node, "profile-id");
        let mut details = vec![
            code("Profile ID", id.clone()),
            detail("Protocol", text(node, "protocol")),
            detail("Profile version", text(node, "profile-version")),
        ];
        lifecycle(&mut details, node);
        details.push(detail("Comment", text(node, "comment")));
        let cells = vec![
            ("protocol", text(node, "protocol")),
            ("version", text(node, "profile-version")),
            ("id", id.clone()),
            ("state", State::of(&text(node, "state")).label().to_string()),
            ("since", text(node, "initial-release")),
        ];
        let name = format!("{} {}", text(node, "protocol"), text(node, "profile-version"));
        entries.push(entry(id, name, &text(node, "state"), cells, details));
    }
    CodeList {
        id: TRANSPORT_PROFILES,
        title: "Transport profiles",
        description: "The transport protocols an access point may publish in an SMP endpoint.",
        columns: vec![("protocol", "Protocol", 90, false), ("version", "Version", 80, false), ("id", "Profile ID", 300, true), ("state", "State", 100, false), ("since", "Since", 70, false)],
        facets: vec![],
        entries,
    }
}

fn spis_use_cases(values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let id = text(node, "use-case-id");
        let mut details = vec![code("Use case ID", id.clone())];
        lifecycle(&mut details, node);
        details.push(detail("Comment", text(node, "comment")));
        let cells = vec![
            ("id", id.clone()),
            ("state", State::of(&text(node, "state")).label().to_string()),
            ("since", text(node, "initial-release")),
            ("comment", text(node, "comment")),
        ];
        entries.push(entry(id.clone(), id, &text(node, "state"), cells, details));
    }
    CodeList {
        id: SPIS_USE_CASES,
        title: "SPIS use cases",
        description: "The use case identifiers of the Service Provider Identification Scheme (SPIS).",
        columns: vec![("id", "Use case ID", 120, true), ("state", "State", 100, false), ("since", "Since", 70, false), ("comment", "Comment", 200, false)],
        facets: vec![],
        entries,
    }
}

/// `CodeListsPage.allLabel`: "All categories", "All communities", "All countries", "All schemes".
pub fn all_label(facet: &str) -> String {
    let lower = facet.to_lowercase();
    match lower.strip_suffix('y') {
        Some(stem) => format!("All {stem}ies"),
        None => format!("All {lower}s"),
    }
}

/// `facetValues`: the values a facet's filter offers, as a case-insensitive TreeSet keeps them.
fn facet_values(entries: &[Entry], key: &str) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for e in entries {
        let v = e.cells.get(key).and_then(Value::as_str).unwrap_or("");
        if v.trim().is_empty() || values.iter().any(|x| x.to_lowercase() == v.to_lowercase()) {
            continue;
        }
        values.push(v.to_string());
    }
    values.sort_by_key(|a| a.to_lowercase());
    values
}

fn list_json(list: CodeList) -> Value {
    let mut entries = list.entries;
    // Active rows first, then deprecated, then removed; the published order within each state.
    entries.sort_by_key(|e| e.state);
    let facets: Vec<Value> = list
        .facets
        .iter()
        .map(|(key, label)| {
            let values = facet_values(&entries, key);
            json!({
                "key": key,
                "label": label,
                "all": all_label(label),
                "values": values.iter().map(|v| json!({
                    "value": v,
                    "label": if *key == "country" { country_label(v) } else { v.clone() },
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "id": list.id,
        "title": list.title,
        "description": list.description,
        "columns": list.columns.iter().map(|(k, h, w, m)| json!({ "key": k, "header": h, "width": w, "monospace": m })).collect::<Vec<_>>(),
        "facets": facets,
        "entries": entries.iter().map(|e| json!({
            "code": e.code,
            "name": e.name,
            "state": e.state.label(),
            "stateMeaning": e.state.meaning(),
            "cells": e.cells,
            "search": e.search,
            "details": e.details.iter().map(|d| json!({
                "label": d.label,
                "value": d.value,
                "monospace": d.monospace,
                "links": d.links.iter().map(|l| json!({ "text": l.text, "list": l.list, "query": l.query })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Every list, in the order of the page's tabs.
pub fn load() -> Result<Value, String> {
    let document_type_values = resource(DOCUMENT_TYPES)?;
    let lists = vec![
        document_types(&document_type_values),
        participant_schemes(&resource(PARTICIPANT_SCHEMES)?),
        processes(&resource(PROCESSES)?, &document_type_values),
        transport_profiles(&resource(TRANSPORT_PROFILES)?),
        spis_use_cases(&resource(SPIS_USE_CASES)?),
    ];
    Ok(json!({
        "version": VERSION,
        "releaseDate": RELEASE_DATE,
        "sourceUrl": SOURCE_URL,
        "lists": lists.into_iter().map(list_json).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_bundled_list() {
        let all = load().unwrap();
        let lists = all["lists"].as_array().unwrap();
        let counts: Vec<(String, usize)> = lists.iter().map(|l| (l["title"].as_str().unwrap().to_string(), l["entries"].as_array().unwrap().len())).collect();
        assert_eq!(counts, [("Document types".into(), 351), ("Participant identifier schemes".into(), 106), ("Processes".into(), 126), ("Transport profiles".into(), 5), ("SPIS use cases".into(), 2)]);
        // Active rows come first.
        let states: Vec<&str> = lists[0]["entries"].as_array().unwrap().iter().map(|e| e["state"].as_str().unwrap()).collect();
        let first_other = states.iter().position(|s| *s != "Active").unwrap();
        assert!(states[first_other..].iter().all(|s| *s != "Active"));
    }

    #[test]
    fn links_document_types_and_processes_both_ways() {
        let all = load().unwrap();
        let processes = &all["lists"][2]["entries"];
        let billing = processes.as_array().unwrap().iter().find(|e| e["code"] == "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0").unwrap();
        let used = billing["details"].as_array().unwrap().iter().find(|d| d["label"].as_str().unwrap().starts_with("Used by")).unwrap();
        assert!(used["links"].as_array().unwrap().len() > 1);
        assert_eq!(used["links"][0]["list"], "document-types");
    }

    #[test]
    fn names_countries_and_filters_as_the_java_page() {
        assert_eq!(country_label("DE"), "DE - Germany");
        assert_eq!(country_label("international"), "international");
        assert_eq!(all_label("Category"), "All categories");
        assert_eq!(all_label("Scheme"), "All schemes");
        let all = load().unwrap();
        let country = &all["lists"][1]["facets"][0];
        assert_eq!(country["all"], "All countries");
        assert!(country["values"].as_array().unwrap().iter().any(|v| v["label"] == "BE - Belgium"));
    }
}
