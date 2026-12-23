//! Running a validation executor set, as phive's `ValidationExecutionManager` does: the
//! executors in order, each one skipped once an earlier executor that stops on error (the XSD)
//! has found an error.

use helger_phive_rules::{Executor, Level, VesDef};

use crate::schematron::CompiledSchematron;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Valid,
    Invalid,
    /// Not run because an earlier executor failed.
    Skipped,
    /// Not run because its prerequisite does not hold.
    Ignored,
}

/// One error of an executor, as phive's `IError` carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct PhiveError {
    pub level: Level,
    /// The Schematron assertion's id; none for an XSD error.
    pub id: Option<String>,
    /// The location of a Schematron finding (`/rsm:CrossIndustryInvoice[1]/...`).
    pub field: Option<String>,
    /// For an XSD error: the element it is about, as Xerces' current element.
    pub node: Option<roxmltree::NodeId>,
    pub text: String,
    pub test: Option<String>,
}

impl PhiveError {
    pub fn is_error(&self) -> bool {
        self.level >= Level::Error
    }
}

#[derive(Debug)]
pub struct ExecutorResult {
    pub executor: &'static Executor,
    pub validity: Validity,
    pub errors: Vec<PhiveError>,
}

impl ExecutorResult {
    pub fn is_xsd(&self) -> bool {
        matches!(self.executor, Executor::Xsd { .. })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VesError {
    #[error("{0}")]
    Schema(String),
    #[error(transparent)]
    Schematron(#[from] crate::SchematronError),
}

impl VesError {
    /// Whether [`execute_until`] was told to stop.
    pub fn is_stopped(&self) -> bool {
        matches!(self, VesError::Schematron(crate::SchematronError::Stopped))
    }
}

/// Runs every executor of `ves` on `doc`. `system_id` is the document's name, as XSLT sees it.
pub fn execute<'d>(ves: &'static VesDef, doc: &'d roxmltree::Document<'d>, system_id: &str) -> Result<Vec<ExecutorResult>, VesError> {
    execute_until(ves, doc, system_id, &|| false)
}

/// [`execute`] that gives up soon after `stop` says so, with an error that [`VesError::is_stopped`].
pub fn execute_until<'d>(ves: &'static VesDef, doc: &'d roxmltree::Document<'d>, system_id: &str, stop_now: &dyn Fn() -> bool) -> Result<Vec<ExecutorResult>, VesError> {
    let mut results = Vec::new();
    let mut stop = false;
    for executor in ves.executors {
        if stop_now() {
            return Err(crate::SchematronError::Stopped.into());
        }
        if stop {
            results.push(ExecutorResult { executor, validity: Validity::Skipped, errors: Vec::new() });
            continue;
        }
        let (validity, errors) = match executor {
            Executor::Xsd { .. } => {
                let sources: Vec<(String, String)> =
                    executor.schema_sources().into_iter().map(|(p, t)| (p, t.to_string())).collect();
                let set = fakt_xsd::SchemaSet::from_sources(&sources).map_err(|e| VesError::Schema(e.to_string()))?;
                let errors: Vec<PhiveError> = set
                    .validate_until(doc, stop_now)
                    .ok_or(crate::SchematronError::Stopped)?
                    .into_iter()
                    .map(|e| PhiveError {
                        level: Level::Error,
                        id: None,
                        field: None,
                        node: Some(e.node),
                        // phive puts "[SAX] " before the schema validator's message.
                        text: format!("[SAX] {}", e.message),
                        test: None,
                    })
                    .collect();
                // An XSD executor stops the set on error.
                stop = errors.iter().any(PhiveError::is_error);
                (if stop { Validity::Invalid } else { Validity::Valid }, errors)
            }
            Executor::Schematron { resource, prerequisite, .. } => {
                if let Some(p) = prerequisite
                    && !prerequisite_holds(doc, p)
                {
                    results.push(ExecutorResult { executor, validity: Validity::Ignored, errors: Vec::new() });
                    continue;
                }
                let xslt = helger_phive_rules::file(resource).ok_or_else(|| VesError::Schema(format!("{resource} is not embedded")))?;
                let dir = resource.trim_start_matches('/').rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let program = CompiledSchematron::load_with_resolver(&xslt, &|name: &str| {
                    helger_phive_rules::file(&format!("{dir}/{name}")).map(|t| t.to_string())
                })?;
                // phive lists every failed assertion first, then every successful report.
                let mut findings = program.validate_until(doc, system_id, stop_now)?;
                findings.sort_by_key(|f| f.kind != crate::FindingKind::FailedAssert);
                let errors: Vec<PhiveError> = findings
                    .into_iter()
                    .map(|f| {
                        let flag_level = level_of_flag(f.flag.as_deref());
                        let custom = f.id.as_deref().and_then(|id| executor.custom_level(id));
                        PhiveError {
                            level: custom.unwrap_or(flag_level),
                            field: Some(beautify_location(&f.location)),
                            node: None,
                            text: java_trim(&f.text).to_string(),
                            // An error with custom details is rebuilt without its test.
                            test: if custom.is_some() { None } else { Some(f.test.split_whitespace().collect::<Vec<_>>().join(" ")) },
                            id: f.id,
                        }
                    })
                    .collect();
                let invalid = errors.iter().any(PhiveError::is_error);
                (if invalid { Validity::Invalid } else { Validity::Valid }, errors)
            }
        };
        results.push(ExecutorResult { executor, validity, errors });
    }
    Ok(results)
}

/// ph-schematron's `DefaultSVRLErrorLevelDeterminator`: the level a Schematron `flag` names, and
/// ERROR for a missing or unknown one.
pub fn level_of_flag(flag: Option<&str>) -> Level {
    let Some(f) = flag else { return Level::Error };
    let f = f.to_ascii_lowercase();
    match f.as_str() {
        "information" | "info" | "notice" | "note" | "caution" | "hint" | "trace" | "debug" => Level::Info,
        "warning" | "warn" => Level::Warn,
        "error" | "err" | "nonfatal" => Level::Error,
        "fatal" | "fatal_error" | "fatal-error" | "fatalerror" => Level::FatalError,
        _ => Level::Error,
    }
}

fn prerequisite_holds<'d>(doc: &'d roxmltree::Document<'d>, p: &helger_phive_rules::Prerequisite) -> bool {
    let mut ns = fakt_xpath::Namespaces::new();
    for (prefix, uri) in p.namespaces {
        ns.bind(prefix, uri);
    }
    match fakt_xpath::evaluate(doc, p.xpath, &ns) {
        Ok(seq) => fakt_xpath::eval::ebv(&seq).unwrap_or(false),
        Err(_) => false,
    }
}

fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// The prefixes phive's `SchematronNamespaceBeautifier` holds once every phive-rules rule set is
/// registered (later registrations replace earlier ones, which leaves some namespaces with the
/// empty prefix).
const BEAUTIFIER_PREFIXES: &[(&str, &str)] = &[
    ("http://www.unece.org/cefact/namespaces/StandardBusinessDocumentHeader", "sh"),
    ("http://www.w3.org/2000/09/xmldsig#", "ds"),
    ("http://www.w3.org/2001/XMLSchema", "xs"),
    ("http://www.w3.org/2001/XMLSchema-instance", "xsi"),
    ("http://www.w3.org/XML/1998/namespace", "xml"),
    ("urn:fdc:peppol:end-user-statistics-report:1.1", ""),
    ("urn:fdc:peppol:transaction-statistics-report:1.0", ""),
    ("urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2", "cac"),
    ("urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2", "cbc"),
    ("urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2", "cec"),
    ("urn:oasis:names:specification:ubl:schema:xsd:CommonSignatureComponents-2", "csc"),
    ("urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2", ""),
    ("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2", ""),
    ("urn:oasis:names:specification:ubl:schema:xsd:Order-2", ""),
    ("urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100", "rsm"),
    ("urn:un:unece:uncefact:data:standard:QualifiedDataType:100", "qdt"),
    ("urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100", "ram"),
    ("urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100", "udt"),
];

/// ph-schematron's `SVRLHelper.getBeautifiedLocation`: each `*:name[namespace-uri()='ns']` of a
/// namespace with a known prefix becomes `prefix:name`.
pub fn beautify_location(location: &str) -> String {
    let mut out = location.to_string();
    let mut rest = location;
    while let Some(i) = rest.find("*:") {
        let tail = &rest[i + 2..];
        let name_len = tail.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
        let after = &tail[name_len..];
        if name_len > 0
            && let Some(q) = after.strip_prefix("[namespace-uri()='")
            && let Some(end) = q.find('\'')
            && q[end..].starts_with("']")
            && end > 0
        {
            let ns = &q[..end];
            let whole = &rest[i..i + 2 + name_len + "[namespace-uri()='".len() + end + 2];
            if let Some((_, prefix)) = BEAUTIFIER_PREFIXES.iter().find(|(u, _)| *u == ns) {
                out = out.replace(whole, &format!("{prefix}:{}", &tail[..name_len]));
            }
            rest = &rest[i + whole.len()..];
        } else {
            rest = &rest[i + 2..];
        }
    }
    out
}
