use helger_phive::CompiledSchematron;
use helger_phive_rules::{self as rules, Executor, Prerequisite, VesDef};
use std::collections::BTreeSet;

#[test]
fn every_registered_program_loads() {
    let mut seen = BTreeSet::new();
    let mut errors = Vec::new();
    for e in rules::all().iter().flat_map(|v| v.executors) {
        let p = e.resource().trim_start_matches('/');
        if !seen.insert(p) {
            continue;
        }
        let result = match e.inner() {
            Executor::Partial { .. } => panic!("nested partial execution: {p}"),
            Executor::Xsd { .. } => {
                let sources = e
                    .schema_sources()
                    .into_iter()
                    .map(|(p, s)| (p, s.to_string()))
                    .collect::<Vec<_>>();
                fakt_xsd::SchemaSet::from_sources(&sources)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            Executor::Schematron { .. } => {
                let dir = p.rsplit_once('/').unwrap().0;
                CompiledSchematron::load_with_resolver(&rules::file(p).unwrap(), &|name| {
                    rules::file(&format!("{dir}/{name}")).map(|s| s.to_string())
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            }
        };
        if let Err(err) = result {
            errors.push(format!("{p}: {err}"));
        }
    }
    println!(
        "Loaded {} distinct entry points, {} errors",
        seen.len(),
        errors.len()
    );
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

// Synthetic fault injection. No invoice verdict is inferred from these checks.
#[test]
fn broken_precondition_must_not_mean_ignored() {
    static VES: VesDef = VesDef {
        group: "test",
        artifact: "guard",
        version: "1",
        name: "guard",
        deprecated: false,
        valid_from: None,
        executors: &[Executor::Schematron {
            resource: "external/schematron/1.3.17/ubl/EN16931-UBL-validation.xslt",
            levels: &[],
            prerequisite: Some(Prerequisite {
                xpath: "(",
                namespaces: &[],
            }),
        }],
    };
    let xml = roxmltree::Document::parse("<Invoice/>").unwrap();
    assert!(
        helger_phive::execute(&VES, &xml, "test.xml").is_err(),
        "malformed XPath silently skipped the executor"
    );
}

#[test]
fn unimplemented_pattern_function_must_not_hide_a_check() {
    let sheet = r#"<xsl:stylesheet version="2.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
        xmlns:svrl="http://purl.oclc.org/dsdl/svrl">
        <xsl:template match="/"><svrl:schematron-output>
          <xsl:apply-templates select="/" mode="M"/>
        </svrl:schematron-output></xsl:template>
        <xsl:template match="Invoice[exists(insert-before((),1,1))]" mode="M">
          <xsl:choose><xsl:when test="false()"/><xsl:otherwise>
            <svrl:failed-assert id="GUARD" test="false()"><svrl:text>guard</svrl:text></svrl:failed-assert>
          </xsl:otherwise></xsl:choose>
        </xsl:template>
    </xsl:stylesheet>"#;
    let xml = roxmltree::Document::parse("<Invoice/>").unwrap();
    let run = |s: &str| {
        CompiledSchematron::load(s).and_then(|program| program.validate(&xml, "test.xml"))
    };
    assert_eq!(
        run(&sheet.replace("exists(insert-before((),1,1))", "true()"))
            .unwrap()
            .len(),
        1
    );
    if let Ok(findings) = run(sheet) {
        assert_eq!(
            findings.len(),
            1,
            "unsupported match predicate silently treated as false"
        );
    }
}
