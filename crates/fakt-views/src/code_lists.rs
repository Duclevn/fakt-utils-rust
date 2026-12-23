//! Bundled OpenPeppol lists. Only the resource reader sees JSON.
use crate::Language;
use serde_json::Value;
use std::collections::BTreeMap;

pub const VERSION: &str = "9.8";
pub const RELEASE_DATE: &str = "2026-11-26";
pub const SOURCE_URL: &str = "https://docs.peppol.eu/edelivery/codelists/";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ListId {
    DocumentTypes,
    ParticipantSchemes,
    Processes,
    TransportProfiles,
    SpisUseCases,
}
use ListId::*;

const COUNTRY_NAMES: &str = include_str!("../codelists/country-names.txt");
fn resource(lang: Language, id: ListId) -> Result<Vec<Value>, String> {
    let text = match id {
        DocumentTypes => include_str!("../codelists/document-types-v9.8.json"),
        ParticipantSchemes => include_str!("../codelists/participant-identifier-schemes-v9.8.json"),
        Processes => include_str!("../codelists/processes-v9.8.json"),
        TransportProfiles => include_str!("../codelists/transport-profiles-v9.8.json"),
        SpisUseCases => include_str!("../codelists/spis-use-cases-v9.8.json"),
    };
    let path = format!("{id:?}");
    let mut root: Value = serde_json::from_str(text)
        .map_err(|e| format!("{} {e}", lang.format("catalog.load", &[&path])))?;
    if root["version"].as_str() != Some(VERSION) {
        return Err(lang.format("catalog.versionMismatch", &[&path, VERSION]));
    }
    match root["values"].take() {
        Value::Array(rows) => Ok(rows),
        _ => Err(lang.format("catalog.load", &[&path])),
    }
}

pub fn country_name(lang: Language, code: &str) -> Option<&'static str> {
    let key = code.trim().to_ascii_uppercase();
    let english = COUNTRY_NAMES.lines().find_map(|line| {
        line.split_once('=')
            .filter(|(c, _)| *c == key)
            .map(|(_, name)| name)
    })?;
    Some(if lang == Language::En {
        english
    } else {
        lang.text(&format!("region.{key}"))
    })
}

/// `CountryNames.codesByName`: every (code, name), ordered by English name.
pub fn countries_by_name(lang: Language) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = COUNTRY_NAMES
        .lines()
        .filter_map(|l| {
            l.split_once('=')
                .map(|(c, n)| (c.trim().to_string(), n.trim().to_string()))
        })
        .filter(|(c, _)| !c.is_empty() && !c.starts_with('#'))
        .collect();
    all.sort_by_cached_key(|entry| entry.1.to_lowercase());
    for (code, name) in &mut all {
        if let Some(local) = country_name(lang, code) {
            *name = local.into();
        }
    }
    all
}

/// `CountryNames.label`: "DE - Germany", or the code as it is.
pub fn country_label(lang: Language, code: &str) -> String {
    match country_name(lang, code) {
        Some(name) => format!("{} - {name}", code.trim()),
        None => code.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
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

    pub fn label(self, lang: Language) -> &'static str {
        lang.text(match self {
            Self::Active => "catalog.active",
            Self::Deprecated => "catalog.deprecated",
            Self::Removed => "catalog.removed",
        })
    }

    pub fn meaning(self, lang: Language) -> &'static str {
        lang.text(match self {
            Self::Active => "catalog.may.be.used",
            Self::Deprecated => "catalog.do.not.use.for.new",
            Self::Removed => "catalog.no.longer.accepted.in.the",
        })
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

fn yes_no(lang: Language, node: &Value, field: &str) -> String {
    match node.get(field) {
        None | Some(Value::Null) => String::new(),
        Some(v) => {
            if v.as_bool().unwrap_or(false) {
                lang.text("catalog.yes").into()
            } else {
                lang.text("catalog.no").into()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Link {
    pub text: String,
    pub list: ListId,
    pub query: String,
}

#[derive(Debug, Clone)]
pub struct Detail {
    pub label: String,
    pub value: String,
    pub monospace: bool,
    pub links: Vec<Link>,
}

fn detail(label: &str, value: String) -> Detail {
    Detail {
        label: label.into(),
        value,
        monospace: false,
        links: Vec::new(),
    }
}

fn code(label: &str, value: String) -> Detail {
    Detail {
        label: label.into(),
        value,
        monospace: true,
        links: Vec::new(),
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub code: String,
    pub name: String,
    pub state: State,
    pub cells: BTreeMap<&'static str, String>,
    pub details: Vec<Detail>,
    search: String,
}

fn entry(
    code: String,
    name: String,
    state: &str,
    cells: Vec<(&'static str, String)>,
    details: Vec<Detail>,
) -> Entry {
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
    let details = details
        .into_iter()
        .filter(|d| !d.value.trim().is_empty() || !d.links.is_empty())
        .collect();
    Entry {
        code,
        name,
        state: State::of(state),
        cells: cells.into_iter().collect(),
        details,
        search: search.to_lowercase(),
    }
}

fn lifecycle(lang: Language, details: &mut Vec<Detail>, node: &Value) {
    details.push(detail(
        lang.text("catalog.since.release"),
        text(node, "initial-release"),
    ));
    details.push(detail(
        lang.text("catalog.deprecated.in.release"),
        text(node, "deprecation-release"),
    ));
    details.push(detail(
        lang.text("catalog.removal.date"),
        text(node, "removal-date"),
    ));
}

impl Entry {
    pub fn matches(&self, query: &str) -> bool {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| self.search.contains(word))
    }
}

#[derive(Debug, Clone)]
pub struct Column {
    pub key: &'static str,
    pub header: &'static str,
    pub width: u32,
    pub monospace: bool,
}
#[derive(Debug, Clone)]
pub struct Facet {
    pub key: &'static str,
    pub label: &'static str,
    pub all: &'static str,
    /// Raw value and display label.
    pub values: Vec<(String, String)>,
}
#[derive(Debug, Clone)]
pub struct CodeList {
    pub id: ListId,
    pub title: &'static str,
    pub description: &'static str,
    pub columns: Vec<Column>,
    pub facets: Vec<Facet>,
    pub entries: Vec<Entry>,
}

fn facet(lang: Language, entries: &[Entry], key: &'static str, label: &'static str) -> Facet {
    let all = lang.text(match key {
        "category" => "category.all",
        "community" => "community.all",
        "scheme" => "scheme.all",
        "country" => "all.countries",
        _ => unreachable!(),
    });
    let mut values = BTreeMap::new();
    for entry in entries {
        let v = &entry.cells[key];
        if !v.is_empty() {
            values.entry(v.to_lowercase()).or_insert_with(|| {
                (
                    v.clone(),
                    if key == "country" {
                        country_label(lang, v)
                    } else {
                        v.clone()
                    },
                )
            });
        }
    }
    Facet {
        key,
        label,
        all,
        values: values.into_values().collect(),
    }
}

fn document_types(lang: Language, values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let scheme = text(node, "scheme");
        let value = text(node, "value");
        let links: Vec<Link> = node["process-ids"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| Link {
                text: format!("{}::{}", text(p, "scheme"), text(p, "value")),
                list: Processes,
                query: text(p, "value"),
            })
            .collect();
        let mut details = vec![
            code(lang.text("catalog.identifier"), value.clone()),
            code(lang.text("catalog.scheme"), scheme.clone()),
            code(
                lang.text("catalog.full.identifier"),
                format!("{scheme}::{value}"),
            ),
            Detail {
                label: lang.text("catalog.processes").into(),
                value: if links.is_empty() {
                    lang.text("catalog.none").into()
                } else {
                    String::new()
                },
                monospace: true,
                links,
            },
            detail(lang.text("catalog.category"), text(node, "category")),
            detail(
                lang.text("catalog.community"),
                text(node, "domain-community"),
            ),
            detail(lang.text("catalog.bis.version"), text(node, "bis-version")),
            detail(
                lang.text("catalog.abstract"),
                yes_no(lang, node, "abstract"),
            ),
            detail(
                lang.text("catalog.issued.by.openpeppol"),
                yes_no(lang, node, "issued-by-openpeppol"),
            ),
        ];
        lifecycle(lang, &mut details, node);
        details.push(detail(lang.text("catalog.comment"), text(node, "comment")));
        let cells = vec![
            ("name", text(node, "name")),
            ("category", text(node, "category")),
            ("community", text(node, "domain-community")),
            ("bis", text(node, "bis-version")),
            (
                "state",
                State::of(&text(node, "state")).label(lang).to_string(),
            ),
            ("since", text(node, "initial-release")),
        ];
        entries.push(entry(
            value,
            text(node, "name"),
            &text(node, "state"),
            cells,
            details,
        ));
    }
    CodeList {
        id: DocumentTypes,
        title: lang.text("catalog.document.types"),
        description: lang.text("catalog.the.document.type.identifiers.a"),
        columns: vec![
            Column {
                key: "name",
                header: lang.text("catalog.name"),
                width: 300,
                monospace: false,
            },
            Column {
                key: "category",
                header: lang.text("catalog.category"),
                width: 150,
                monospace: false,
            },
            Column {
                key: "community",
                header: lang.text("catalog.community"),
                width: 120,
                monospace: false,
            },
            Column {
                key: "bis",
                header: "BIS",
                width: 60,
                monospace: false,
            },
            Column {
                key: "state",
                header: lang.text("catalog.state"),
                width: 100,
                monospace: false,
            },
            Column {
                key: "since",
                header: lang.text("catalog.since"),
                width: 70,
                monospace: false,
            },
        ],
        facets: vec![
            facet(lang, &entries, "category", lang.text("catalog.category")),
            facet(lang, &entries, "community", lang.text("catalog.community")),
        ],
        entries,
    }
}

fn participant_schemes(lang: Language, values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let icd = text(node, "iso6523");
        let mut details = vec![
            code("ICD (ISO 6523)", icd.clone()),
            code(lang.text("catalog.scheme.id"), text(node, "schemeid")),
            code(
                lang.text("catalog.participant.identifier"),
                format!("iso6523-actorid-upis::{icd}:…"),
            ),
            detail(
                lang.text("catalog.country"),
                country_label(lang, &text(node, "country")),
            ),
            detail(
                lang.text("catalog.issuing.agency"),
                text(node, "issuing-agency"),
            ),
            detail(lang.text("catalog.structure"), text(node, "structure")),
            detail(lang.text("catalog.display"), text(node, "display")),
            code(lang.text("catalog.examples"), text(node, "examples")),
            code(
                lang.text("catalog.validation.rules"),
                text(node, "validation-rules"),
            ),
            detail(lang.text("catalog.usage"), text(node, "usage")),
            detail(
                lang.text("catalog.registrable.in.smp"),
                yes_no(lang, node, "registrable"),
            ),
        ];
        lifecycle(lang, &mut details, node);
        let cells = vec![
            ("icd", icd.clone()),
            ("schemeid", text(node, "schemeid")),
            ("name", text(node, "scheme-name")),
            ("country", text(node, "country")),
            (
                "state",
                State::of(&text(node, "state")).label(lang).to_string(),
            ),
        ];
        entries.push(entry(
            icd,
            text(node, "scheme-name"),
            &text(node, "state"),
            cells,
            details,
        ));
    }
    CodeList {
        id: ParticipantSchemes,
        title: lang.text("catalog.participant.identifier.schemes"),
        description: lang.text("catalog.the.iso.6523.schemes.icd"),
        columns: vec![
            Column {
                key: "icd",
                header: "ICD",
                width: 70,
                monospace: true,
            },
            Column {
                key: "schemeid",
                header: lang.text("catalog.scheme.id"),
                width: 140,
                monospace: true,
            },
            Column {
                key: "name",
                header: lang.text("catalog.name"),
                width: 340,
                monospace: false,
            },
            Column {
                key: "country",
                header: lang.text("catalog.country"),
                width: 100,
                monospace: false,
            },
            Column {
                key: "state",
                header: lang.text("catalog.state"),
                width: 100,
                monospace: false,
            },
        ],
        facets: vec![facet(
            lang,
            &entries,
            "country",
            lang.text("catalog.country"),
        )],
        entries,
    }
}

fn processes(lang: Language, values: &[Value], document_types: &[Value]) -> CodeList {
    let mut used_by: Vec<(String, Vec<Link>)> = Vec::new();
    for dt in document_types {
        for p in dt["process-ids"].as_array().into_iter().flatten() {
            let key = format!("{}::{}", text(p, "scheme"), text(p, "value"));
            let link = Link {
                text: text(dt, "name"),
                list: DocumentTypes,
                query: text(dt, "value"),
            };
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
        let documents = used_by
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let count = documents.len();
        let details = vec![
            code(lang.text("catalog.identifier"), value.clone()),
            code(lang.text("catalog.scheme"), scheme.clone()),
            code(lang.text("catalog.full.identifier"), key.clone()),
            Detail {
                label: lang.format("catalog.used.by", &[&lang.count("count.types", count)]),
                value: if documents.is_empty() {
                    lang.text("catalog.none").into()
                } else {
                    String::new()
                },
                monospace: false,
                links: documents,
            },
        ];
        let cells = vec![
            ("value", value.clone()),
            ("scheme", scheme),
            ("used", count.to_string()),
            (
                "state",
                State::of(&text(node, "state")).label(lang).to_string(),
            ),
        ];
        entries.push(entry(
            value.clone(),
            value,
            &text(node, "state"),
            cells,
            details,
        ));
    }
    CodeList {
        id: Processes,
        title: lang.text("catalog.processes"),
        description: lang.text("catalog.the.process.identifiers.a.document"),
        columns: vec![
            Column {
                key: "value",
                header: lang.text("catalog.identifier"),
                width: 420,
                monospace: true,
            },
            Column {
                key: "scheme",
                header: lang.text("catalog.scheme"),
                width: 150,
                monospace: true,
            },
            Column {
                key: "used",
                header: lang.text("catalog.document.types"),
                width: 110,
                monospace: false,
            },
            Column {
                key: "state",
                header: lang.text("catalog.state"),
                width: 100,
                monospace: false,
            },
        ],
        facets: vec![facet(lang, &entries, "scheme", lang.text("catalog.scheme"))],
        entries,
    }
}

fn transport_profiles(lang: Language, values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let id = text(node, "profile-id");
        let mut details = vec![
            code(lang.text("catalog.profile.id"), id.clone()),
            detail(lang.text("catalog.protocol"), text(node, "protocol")),
            detail(
                lang.text("catalog.profile.version"),
                text(node, "profile-version"),
            ),
        ];
        lifecycle(lang, &mut details, node);
        details.push(detail(lang.text("catalog.comment"), text(node, "comment")));
        let cells = vec![
            ("protocol", text(node, "protocol")),
            ("version", text(node, "profile-version")),
            ("id", id.clone()),
            (
                "state",
                State::of(&text(node, "state")).label(lang).to_string(),
            ),
            ("since", text(node, "initial-release")),
        ];
        let name = format!(
            "{} {}",
            text(node, "protocol"),
            text(node, "profile-version")
        );
        entries.push(entry(id, name, &text(node, "state"), cells, details));
    }
    CodeList {
        id: TransportProfiles,
        title: lang.text("catalog.transport.profiles"),
        description: lang.text("catalog.the.transport.protocols.an.access"),
        columns: vec![
            Column {
                key: "protocol",
                header: lang.text("catalog.protocol"),
                width: 90,
                monospace: false,
            },
            Column {
                key: "version",
                header: lang.text("catalog.version"),
                width: 80,
                monospace: false,
            },
            Column {
                key: "id",
                header: lang.text("catalog.profile.id"),
                width: 300,
                monospace: true,
            },
            Column {
                key: "state",
                header: lang.text("catalog.state"),
                width: 100,
                monospace: false,
            },
            Column {
                key: "since",
                header: lang.text("catalog.since"),
                width: 70,
                monospace: false,
            },
        ],
        facets: vec![],
        entries,
    }
}

fn spis_use_cases(lang: Language, values: &[Value]) -> CodeList {
    let mut entries = Vec::new();
    for node in values {
        let id = text(node, "use-case-id");
        let mut details = vec![code(lang.text("catalog.use.case.id"), id.clone())];
        lifecycle(lang, &mut details, node);
        details.push(detail(lang.text("catalog.comment"), text(node, "comment")));
        let cells = vec![
            ("id", id.clone()),
            (
                "state",
                State::of(&text(node, "state")).label(lang).to_string(),
            ),
            ("since", text(node, "initial-release")),
            ("comment", text(node, "comment")),
        ];
        entries.push(entry(id.clone(), id, &text(node, "state"), cells, details));
    }
    CodeList {
        id: SpisUseCases,
        title: lang.text("catalog.spis.use.cases"),
        description: lang.text("catalog.the.use.case.identifiers.of"),
        columns: vec![
            Column {
                key: "id",
                header: lang.text("catalog.use.case.id"),
                width: 120,
                monospace: true,
            },
            Column {
                key: "state",
                header: lang.text("catalog.state"),
                width: 100,
                monospace: false,
            },
            Column {
                key: "since",
                header: lang.text("catalog.since"),
                width: 70,
                monospace: false,
            },
            Column {
                key: "comment",
                header: lang.text("catalog.comment"),
                width: 200,
                monospace: false,
            },
        ],
        facets: vec![],
        entries,
    }
}

/// Tab order, then active, deprecated and removed in publication order.
pub fn load(lang: Language) -> Result<Vec<CodeList>, String> {
    let docs = resource(lang, DocumentTypes)?;
    let mut lists = vec![
        document_types(lang, &docs),
        participant_schemes(lang, &resource(lang, ParticipantSchemes)?),
        processes(lang, &resource(lang, Processes)?, &docs),
        transport_profiles(lang, &resource(lang, TransportProfiles)?),
        spis_use_cases(lang, &resource(lang, SpisUseCases)?),
    ];
    for list in &mut lists {
        list.entries.sort_by_key(|e| e.state);
    }
    Ok(lists)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::En;

    #[test]
    fn reads_every_bundled_list() {
        let lists = load(En).unwrap();
        assert_eq!(
            lists
                .iter()
                .map(|l| (l.title, l.entries.len()))
                .collect::<Vec<_>>(),
            [
                ("Document types", 351),
                ("Participant identifier schemes", 106),
                ("Processes", 126),
                ("Transport profiles", 5),
                ("SPIS use cases", 2)
            ]
        );
        for list in lists {
            assert!(list.entries.windows(2).all(|w| w[0].state <= w[1].state));
            for entry in list.entries {
                assert!(list.columns.iter().all(|c| entry.cells.contains_key(c.key)));
            }
        }
    }

    #[test]
    fn links_document_types_and_processes_both_ways() {
        let lists = load(En).unwrap();
        let billing = lists[2]
            .entries
            .iter()
            .find(|e| e.code == "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0")
            .unwrap();
        let used = billing
            .details
            .iter()
            .find(|d| d.label.starts_with("Used by"))
            .unwrap();
        assert!(used.links.len() > 1);
        let link = &used.links[0];
        assert_eq!(link.list, DocumentTypes);
        assert!(lists[0].entries.iter().any(|e| {
            e.code == link.query
                && e.details
                    .iter()
                    .any(|d| d.links.iter().any(|l| l.query == billing.code))
        }));
        assert!(billing.matches("BILLING   cenbii"));
        assert!(!billing.matches("billing no-such-term"));
    }

    #[test]
    fn names_countries_and_filters_as_the_java_page() {
        assert_eq!(country_label(En, "DE"), "DE - Germany");
        assert_eq!(country_label(En, "international"), "international");
        assert_eq!(country_label(Language::De, "DE"), "DE - Deutschland");
        let lists = load(En).unwrap();
        assert_eq!(lists[0].facets[0].all, "All categories");
        assert_eq!(lists[2].facets[0].all, "All schemes");
        let country = &lists[1].facets[0];
        assert_eq!(country.all, "All countries");
        assert!(
            country
                .values
                .iter()
                .any(|(_, label)| label == "BE - Belgium")
        );
    }
}
