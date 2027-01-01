//! Validating invoice XML: `FacturxValidationSupport` of the Java core.

use helger_phive::{ExecutorResult, Validity};
use helger_phive_rules::{Level, VesDef};
use roxmltree::Document;

use crate::Severity;
use crate::ebinterface;
use crate::identity::{self, HybridIdentity};
use crate::registry::{self, FRANCE_CTC_GROUP, RuleSetVersions, UNAVAILABLE_CODE};
use crate::report::{BASE_RULES_ONLY_CODE, IssueDetails, RULES_NOT_RUN_CODE, ValidationLayer, ValidationReport, XSD_CODE};
use crate::xml::{MAX_XML_BYTES, XmlDocument};

/// Which rules a validation runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValidationProfile {
    /// The rule set of the document's own format.
    #[default]
    Default,
    /// That rule set and then the France CTC rules.
    FranceCtc,
}

/// Validates invoice XML. `rule_set_version`, when not empty, is a version of the detected rule
/// set to run instead of its default one (under France CTC, a release of the France CTC rules).
pub fn validate_xml(xml_bytes: &[u8], system_id: &str, profile: ValidationProfile, rule_set_version: &str) -> ValidationReport {
    let mut report = validate_xml_with(xml_bytes, system_id, profile, &HybridIdentity::default(), rule_set_version);
    report.add_ok_if_empty();
    report
}

/// [`validate_xml`] for the XML of a hybrid PDF, whose identity picks the rules. It can be given up: `None` soon after
/// `stop` says so. It is asked often, from the thread that validates.
pub fn validate_xml_of_until(
    xml_bytes: &[u8],
    system_id: &str,
    hybrid: &HybridIdentity,
    profile: ValidationProfile,
    rule_set_version: &str,
    stop: &dyn Fn() -> bool,
) -> Option<ValidationReport> {
    let mut report = validate_checked(xml_bytes, system_id, profile, hybrid, rule_set_version, stop).ok()?;
    report.add_ok_if_empty();
    Some(report)
}

/// A validation was told to stop and has no report.
pub(crate) struct Stopped;

pub(crate) fn validate_xml_with(
    xml_bytes: &[u8],
    system_id: &str,
    profile: ValidationProfile,
    hybrid: &HybridIdentity,
    rule_set_version: &str,
) -> ValidationReport {
    match validate_checked(xml_bytes, system_id, profile, hybrid, rule_set_version, &|| false) {
        Ok(report) => report,
        Err(Stopped) => unreachable!("nothing told it to stop"),
    }
}

pub(crate) fn validate_checked(
    xml_bytes: &[u8],
    system_id: &str,
    profile: ValidationProfile,
    hybrid: &HybridIdentity,
    rule_set_version: &str,
    stop: &dyn Fn() -> bool,
) -> Result<ValidationReport, Stopped> {
    let mut report = ValidationReport::new();
    if xml_bytes.len() > MAX_XML_BYTES {
        let m = format!("XML content exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024));
        report.add(Severity::Fatal, ValidationLayer::Xml, "XML-LIMIT", &m, system_id);
        return Ok(report);
    }
    let parsed = match XmlDocument::parse(xml_bytes) {
        Ok(p) => p,
        Err(e) => {
            report.add(Severity::Fatal, ValidationLayer::Xml, "XML-MALFORMED", &e.to_string(), system_id);
            return Ok(report);
        }
    };
    let doc = parsed.doc();
    let identity = match identity::checked_identity(doc, hybrid) {
        Ok(identity) => identity,
        Err(e) => {
            report.add(Severity::Fatal, ValidationLayer::Ddd, "DDD-ERROR", &e.to_string(), system_id);
            return Ok(report);
        }
    };
    identity::add_ddd_profile_info(&mut report, &identity, system_id);

    if identity.syntax_id == ebinterface::SYNTAX {
        add_ebinterface_validation(&mut report, doc, &identity, system_id, stop)?;
        return Ok(report);
    }

    // DDD does not identify the France PPF Flux 1 or Flux 10 formats; they run one rule set
    // under either profile.
    if identity::is_france_flux_ves_id(&identity.ves_id) {
        let Some(ves) = registry::find_ves(&identity.ves_id) else {
            not_registered(&mut report, &identity.ves_id, system_id);
            return Ok(report);
        };
        let Some(ves) = choose_rule_set_version(&mut report, ves, None, rule_set_version, system_id) else {
            return Ok(report);
        };
        add_phive_validation(&mut report, doc, system_id, ves, ValidationLayer::Phive, false, false, true, stop)?;
        report.add_ok_if_empty();
        return Ok(report);
    }

    if profile == ValidationProfile::FranceCtc {
        add_france_ctc_validation(&mut report, doc, &identity, system_id, rule_set_version, stop)?;
        report.add_ok_if_empty();
        return Ok(report);
    }

    let Some(ves) = registry::find_ves(&identity.ves_id).or_else(|| en16931_base_ves(&mut report, doc, system_id)) else {
        if identity.ves_id.is_empty() {
            report.add(Severity::Fatal, ValidationLayer::Ddd, "VESID-NOT-DETERMINED", "DDD could not determine a VESID for this XML payload.", system_id);
        } else {
            not_registered(&mut report, &identity.ves_id, system_id);
        }
        return Ok(report);
    };
    let Some(ves) = choose_rule_set_version(&mut report, ves, None, rule_set_version, system_id) else {
        return Ok(report);
    };
    add_phive_validation(&mut report, doc, system_id, ves, ValidationLayer::Phive, false, false, true, stop)?;
    report.add_ok_if_empty();
    Ok(report)
}

/// ebInterface has one rule set per version, its schema, under either profile. The content rules of the Austrian
/// public sector follow when the schema is met, as warnings.
fn add_ebinterface_validation<'d>(
    report: &mut ValidationReport,
    doc: &'d Document<'d>,
    identity: &identity::DocumentIdentity,
    system_id: &str,
    stop: &dyn Fn() -> bool,
) -> Result<(), Stopped> {
    let Some(ves) = registry::find_ves(&identity.ves_id) else {
        let m = format!("{} is not supported. e-Rechnung.gv.at accepts the versions {}.", identity.profile_name, ebinterface::VERSIONS.join(", "));
        report.add(Severity::Fatal, ValidationLayer::Phive, "EBINTERFACE-VERSION", &m, system_id);
        return Ok(());
    };
    // The document names its version, so there is no other one to choose. The report still says which rules ran.
    let Some(ves) = choose_rule_set_version(report, ves, Some(vec![ves]), "", system_id) else { return Ok(()) };
    if add_phive_validation(report, doc, system_id, ves, ValidationLayer::Phive, false, false, true, stop)? {
        let m = "The business rules were not run because the XML does not match the schema. Correct the XSD errors and validate again.";
        report.add(Severity::Info, ValidationLayer::AtGov, RULES_NOT_RUN_CODE, m, system_id);
        return Ok(());
    }
    ebinterface::add_public_sector_rules(report, doc);
    let m = format!("Checked: the {} schema and the content rules of e-Rechnung.gv.at. The amounts were not recalculated.", identity.profile_name);
    report.add(Severity::Info, ValidationLayer::AtGov, "EBINTERFACE-SCOPE", &m, system_id);
    Ok(())
}

/// The EN 16931 rules for a national or sector specification that has no rule set here. A warning says that the
/// specification's own rules were not checked, so a clean result cannot be taken for more than it is.
fn en16931_base_ves(report: &mut ValidationReport, doc: &Document<'_>, system_id: &str) -> Option<&'static VesDef> {
    let specification = identity::specification(doc);
    let ves = registry::find_ves(&identity::en16931_base_vesid(doc, &specification)?)?;
    let m = format!("Only the EN 16931 rules were checked. Fakt-utils has no rule set for {specification}");
    report.add(Severity::Warning, ValidationLayer::Phive, BASE_RULES_ONLY_CODE, &m, system_id);
    Some(ves)
}

fn not_registered(report: &mut ValidationReport, ves_id: &str, system_id: &str) {
    let m = format!("No phive rule set is registered for VESID {ves_id}.");
    report.add(Severity::Fatal, ValidationLayer::Phive, "VESID-NOT-REGISTERED", &m, system_id);
}

/// The version to run: the requested one, or the detected one. States the rule set and its
/// versions in the report; a version the rule set does not register is a fatal finding.
fn choose_rule_set_version(
    report: &mut ValidationReport,
    detected: &'static VesDef,
    versions: Option<Vec<&'static VesDef>>,
    rule_set_version: &str,
    system_id: &str,
) -> Option<&'static VesDef> {
    let versions = versions.unwrap_or_else(|| registry::versions_of(detected.group, detected.artifact));
    let rule_set = format!("{}:{}", detected.group, detected.artifact);
    let wanted = rule_set_version.trim_matches(java_compat::is_whitespace);
    let mut chosen = detected;
    if !wanted.is_empty() {
        match versions.iter().find(|v| v.version == wanted) {
            Some(v) => chosen = v,
            None => {
                let list: Vec<&str> = versions.iter().map(|v| v.version).collect();
                let m = format!("Version {wanted} of rule set {rule_set} is not registered. Registered versions, newest first: {}.", list.join(", "));
                report.add(Severity::Fatal, ValidationLayer::Phive, UNAVAILABLE_CODE, &m, system_id);
                return None;
            }
        }
    }
    let names: Vec<String> = versions.iter().map(|v| v.version.to_string()).collect();
    if !names.is_empty() && names.iter().any(|n| n == chosen.version) {
        let display: Vec<String> = versions.iter().map(|v| v.name.to_string()).collect();
        RuleSetVersions::new(&format!("{}:{}", detected.group, chosen.artifact), chosen.version, names, display, Some(detected.version))
            .add_to(report, system_id);
    }
    Some(chosen)
}

fn add_france_ctc_validation<'d>(
    report: &mut ValidationReport,
    doc: &'d Document<'d>,
    identity: &identity::DocumentIdentity,
    system_id: &str,
    rule_set_version: &str,
    stop: &dyn Fn() -> bool,
) -> Result<(), Stopped> {
    let france_artifact = identity::france_ctc_artifact_id(doc, identity);
    let Some(france_ves) = registry::latest_ves(FRANCE_CTC_GROUP, &france_artifact) else {
        report.add(
            Severity::Fatal,
            ValidationLayer::FrCtc,
            "FR-CTC-ROUTE-UNSUPPORTED",
            "Helger phive France CTC validation is not available for this XML profile.",
            system_id,
        );
        return Ok(());
    };
    // A Factur-X profile has its own France CTC set only from 1.4-04 on: an older release runs
    // its CII set.
    let mut versions = registry::versions_of(FRANCE_CTC_GROUP, &france_artifact);
    let older = identity::france_ctc_older_release_artifact_id(doc, &france_artifact);
    if !older.is_empty()
        && let Some(oldest) = versions.last().map(|v| helger_phive_rules::Version::parse(v.version))
    {
        for v in registry::versions_of(FRANCE_CTC_GROUP, &older) {
            if helger_phive_rules::Version::parse(v.version) < oldest {
                versions.push(v);
            }
        }
    }
    let Some(france_ves) = choose_rule_set_version(report, france_ves, Some(versions), rule_set_version, system_id) else {
        return Ok(());
    };

    let mut compliance = registry::find_ves(&identity.ves_id);
    if compliance.is_none()
        && let Some(fallback) = identity::france_ctc_cius_compliance_vesid(doc, &identity::summarize_guideline(doc))
    {
        compliance = registry::find_ves(&fallback.ves_id);
        if compliance.is_some() {
            let m = format!("France CIUS fallback selected compliance VESID {}.", fallback.ves_id);
            report.add_with_artefact(Severity::Info, ValidationLayer::Phive, "COMPLIANCE-VESID-FALLBACK", &m, system_id, &fallback.ves_id);
        }
    }
    let older_stand_in = france_ves.artifact != france_artifact;
    if !older_stand_in && identity::is_france_composite_profile(france_ves.artifact) {
        compliance = Some(france_ves);
    }
    let Some(compliance) = compliance else {
        let m = if identity.ves_id.is_empty() {
            "No layer-1 compliance VESID could be determined for this XML profile.".to_string()
        } else {
            format!("No layer-1 phive rule set is registered for VESID {}.", identity.ves_id)
        };
        report.add(Severity::Fatal, ValidationLayer::Phive, "COMPLIANCE-VESID-NOT-REGISTERED", &m, system_id);
        return Ok(());
    };
    let (cid, fid) = (compliance.id(), france_ves.id());
    report.add_with_artefact(Severity::Info, ValidationLayer::Phive, "COMPLIANCE-VESID", &cid, system_id, &cid);
    report.add_with_artefact(Severity::Info, ValidationLayer::FrCtc, "FR-CTC-VESID", &fid, system_id, &fid);
    if std::ptr::eq(compliance, france_ves) {
        add_phive_validation(report, doc, system_id, france_ves, ValidationLayer::Phive, false, true, true, stop)?;
    } else {
        let schema_errors = add_phive_validation(report, doc, system_id, compliance, ValidationLayer::Phive, false, false, true, stop)?;
        // The France sets can use another schema than layer 1; an error of it is dropped only when
        // layer 1 has schema errors too.
        add_phive_validation(report, doc, system_id, france_ves, ValidationLayer::FrCtc, true, false, !schema_errors, stop)?;
    }
    Ok(())
}

fn is_france_ctc_rule_artefact(artefact: &str) -> bool {
    let a = artefact.to_lowercase();
    a.contains("br-fr-flux2") || a.contains("br-fr-cdv")
}

/// Runs a rule set (its XSD first, then its Schematron, which phive skips after an XSD error) and
/// adds its findings. With `france_only` the inherited EN 16931 rules are left out, and the XSD
/// errors too unless `with_schema_errors`. Returns whether the document failed the set's XSD.
#[allow(clippy::too_many_arguments)]
fn add_phive_validation<'d>(
    report: &mut ValidationReport,
    doc: &'d Document<'d>,
    system_id: &str,
    ves: &'static VesDef,
    default_layer: ValidationLayer,
    france_only: bool,
    split_france: bool,
    with_schema_errors: bool,
    stop: &dyn Fn() -> bool,
) -> Result<bool, Stopped> {
    let results: Vec<ExecutorResult> = match helger_phive::execute_until(ves, doc, system_id, stop) {
        Ok(r) => r,
        Err(e) if e.is_stopped() => return Err(Stopped),
        Err(e) => {
            let code = if default_layer == ValidationLayer::FrCtc { "FR-CTC-PHIVE-ERROR" } else { "PHIVE-ERROR" };
            report.add(Severity::Fatal, default_layer, code, &e.to_string(), system_id);
            return Ok(false);
        }
    };
    let mut schema_failed = false;
    let mut skipped: Vec<ValidationLayer> = Vec::new();
    let mut positions = Positions::default();
    for result in &results {
        let artefact = result.executor.resource();
        let france_artefact = is_france_ctc_rule_artefact(artefact);
        let schema = result.is_xsd();
        schema_failed |= schema && result.errors.iter().any(|e| e.is_error());
        if france_only && !france_artefact && !(schema && with_schema_errors) {
            continue;
        }
        let layer = if split_france && france_artefact { ValidationLayer::FrCtc } else { default_layer };
        if result.validity == Validity::Skipped && !skipped.contains(&layer) {
            skipped.push(layer);
        }
        for error in &result.errors {
            if stop() {
                return Err(Stopped);
            }
            let location =
                if schema { error.node.and_then(|n| doc.get_node(n)).map(|n| element_path(n, &mut positions)).unwrap_or_default() } else { String::new() };
            let location = if location.is_empty() { normalize_location(error.field.as_deref().unwrap_or(system_id)) } else { location };
            let unnamed = if schema {
                XSD_CODE
            } else if result.validity == Validity::Invalid {
                "invalid"
            } else {
                "valid"
            };
            let code = error.id.as_deref().filter(|i| !i.trim().is_empty()).unwrap_or(unnamed);
            let details = IssueDetails {
                source_location: system_id.to_string(),
                test: error.test.clone().unwrap_or_default(),
                role: level_name(error.level).to_string(),
            };
            report.add_full(severity_of(error.level), layer, code, &error.text, &location, artefact, details);
        }
    }
    // phive's skipped results come in enum order of their layers: PHIVE before FR_CTC.
    skipped.sort();
    for layer in skipped {
        let lead = if layer == ValidationLayer::FrCtc { "The France CTC rules" } else { "The business rules" };
        let m = format!("{lead} were not run because the XML does not match the schema. Correct the XSD errors and validate again.");
        report.add_with_artefact(Severity::Info, layer, RULES_NOT_RUN_CODE, &m, system_id, &ves.id());
    }
    Ok(schema_failed)
}

fn severity_of(level: Level) -> Severity {
    match level {
        Level::Error | Level::FatalError => Severity::Error,
        Level::Info | Level::Warn => Severity::Warning,
        Level::Success => Severity::Info,
    }
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Success => "SUCCESS",
        Level::Info => "INFO",
        Level::Warn => "WARN",
        Level::Error => "ERROR",
        Level::FatalError => "FATAL_ERROR",
    }
}

/// Which element of its name each child of a parent is, from 1; worked out for all children at once.
#[derive(Default)]
pub(crate) struct Positions {
    known: std::collections::HashMap<roxmltree::NodeId, usize>,
}

impl Positions {
    fn of(&mut self, e: roxmltree::Node<'_, '_>) -> usize {
        if !self.known.contains_key(&e.id()) {
            let mut counts = std::collections::HashMap::new();
            for s in e.parent().into_iter().flat_map(|p| p.children()).filter(|s| s.is_element()) {
                let count = counts.entry((s.tag_name().namespace(), s.tag_name().name())).or_insert(0);
                *count += 1;
                self.known.insert(s.id(), *count);
            }
        }
        self.known.get(&e.id()).copied().unwrap_or(1)
    }
}

/// The element's path as the Schematron findings write it: `/ubl:Invoice[1]/cbc:ID[1]`.
pub(crate) fn element_path(n: roxmltree::Node<'_, '_>, positions: &mut Positions) -> String {
    let mut steps = Vec::new();
    for e in n.ancestors().filter(|a| a.is_element()) {
        let local = e.tag_name().name();
        let ns = e.tag_name().namespace();
        let position = positions.of(e);
        steps.push(match ns {
            None => format!("/{local}[{position}]"),
            Some(ns) => format!("/*:{local}[namespace-uri()='{ns}'][{position}]"),
        });
    }
    steps.reverse();
    normalize_location(&steps.concat())
}

/// `ValidationLocation.normalize`: `/*:local[namespace-uri()='…']` steps of the usual invoice
/// namespaces become `/prefix:local`.
pub fn normalize_location(location: &str) -> String {
    const PREFIXES: &[(&str, &str)] = &[
        ("urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100", "rsm"),
        ("urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100", "ram"),
        ("urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100", "udt"),
        ("urn:un:unece:uncefact:data:standard:QualifiedDataType:100", "qdt"),
        ("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2", "ubl"),
        ("urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2", "ubl"),
        ("urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2", "cac"),
        ("urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2", "cbc"),
    ];
    let mut out = String::with_capacity(location.len());
    let mut rest = location;
    while let Some(i) = rest.find("/*:") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match parse_namespace_step(tail) {
            Some((local, ns, len)) => {
                // ebInterface has a namespace for each version.
                let known = PREFIXES.iter().find(|(u, _)| *u == ns).map(|(_, p)| *p);
                match known.or(ns.starts_with(ebinterface::NAMESPACE).then_some("eb")) {
                    Some(p) => {
                        out.push('/');
                        out.push_str(p);
                        out.push(':');
                        out.push_str(local);
                    }
                    None => out.push_str(&tail[..len]),
                }
                rest = &tail[len..];
            }
            None => {
                out.push_str("/*:");
                rest = &tail[3..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `/*:NAME[namespace-uri()='NS']` (either quote, spaces around `=`): (NAME, NS, length).
fn parse_namespace_step(s: &str) -> Option<(&str, &str, usize)> {
    let body = &s[3..];
    let name_len = body
        .char_indices()
        .take_while(|&(i, c)| if i == 0 { c.is_ascii_alphabetic() || c == '_' } else { c.is_ascii_alphanumeric() || "_.-".contains(c) })
        .count();
    if name_len == 0 {
        return None;
    }
    let local = &body[..name_len];
    let after = body[name_len..].strip_prefix("[namespace-uri()")?;
    let trimmed = after.trim_start();
    let after_eq = trimmed.strip_prefix('=')?.trim_start();
    let quote = after_eq.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let inner = &after_eq[1..];
    let close = inner.find(&format!("{quote}]"))?;
    let ns = &inner[..close];
    let consumed = s.len() - (inner.len() - close - 2);
    Some((local, ns, consumed))
}

/// `validateXmlWithFacturxFormat`: XML validated as the invoice of `source_pdf`, when it is a PDF
/// (its hybrid identity picks the rules), and the "no findings" line when nothing was found.
pub fn validate_xml_with_facturx_format(
    xml_bytes: &[u8],
    system_id: &str,
    source_pdf: Option<&std::path::Path>,
    profile: ValidationProfile,
    rule_set_version: &str,
) -> ValidationReport {
    let hybrid = match source_pdf {
        Some(p) if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) => crate::pdf::detect_hybrid_identity(p),
        _ => HybridIdentity::default(),
    };
    let mut report = validate_xml_with(xml_bytes, system_id, profile, &hybrid, rule_set_version);
    report.add_ok_if_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_locations() {
        assert_eq!(
            normalize_location("/*:Invoice[namespace-uri()='urn:oasis:names:specification:ubl:schema:xsd:Invoice-2'][1]/*:X[namespace-uri()='urn:x'][2]"),
            "/ubl:Invoice[1]/*:X[namespace-uri()='urn:x'][2]"
        );
        assert_eq!(normalize_location("/a[1]"), "/a[1]");
    }

    #[test]
    fn schema_errors_name_the_place_of_their_element() {
        let xml = "<Invoice xmlns='urn:oasis:names:specification:ubl:schema:xsd:Invoice-2' xmlns:a='urn:a' xmlns:b='urn:b'><a:x/><b:x/><a:x><y/><z/><y/></a:x></Invoice>";
        let doc = roxmltree::Document::parse(xml).unwrap();
        let mut positions = Positions::default();
        let paths: Vec<_> = doc.root_element().descendants().map(|n| element_path(n, &mut positions)).collect();
        let x = "/ubl:Invoice[1]/*:x[namespace-uri()='urn:a']";
        assert_eq!(paths[1], format!("{x}[1]"));
        assert_eq!(paths[2], "/ubl:Invoice[1]/*:x[namespace-uri()='urn:b'][1]");
        assert_eq!(paths[3], format!("{x}[2]"));
        assert_eq!(paths[6], format!("{x}[2]/ubl:y[2]"));
    }
}
