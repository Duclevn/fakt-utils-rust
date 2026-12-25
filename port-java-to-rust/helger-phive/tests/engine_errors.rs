use helger_phive::{CompiledSchematron, Validity, execute};
use helger_phive_rules::{Executor, Prerequisite, VesDef};

#[test]
fn a_false_guard_differs_from_an_evaluation_failure() {
    macro_rules! guarded {
        ($xpath:literal) => {
            &VesDef {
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
                        xpath: $xpath,
                        namespaces: &[],
                    }),
                }],
            }
        };
    }
    let doc = roxmltree::Document::parse("<Invoice/>").unwrap();
    let result = execute(guarded!("false()"), &doc, "test.xml").unwrap();
    assert_eq!(result[0].validity, Validity::Ignored);
    assert!(execute(guarded!("(1,2)"), &doc, "test.xml").is_err());
    assert!(execute(guarded!("1 div 0"), &doc, "test.xml").is_err());
    assert!(execute(guarded!("missing:unknown()"), &doc, "test.xml").is_err());
}

/// Saxon takes a pattern that fails for one that does not match, and tries the next rule.
#[test]
fn a_pattern_that_fails_does_not_match() {
    let doc = roxmltree::Document::parse("<Invoice>x</Invoice>").unwrap();
    for pattern in [
        "Invoice[1 div 0]",
        "descendant::Invoice[1 div 0]",
        "descendant-or-self::Invoice[1 div 0]",
        "descendant-or-self::node()[1 div 0]",
        "key('bad', 'value')",
        "Invoice[$bad = 1]",
    ] {
        let sheet = format!(
            r#"<xsl:stylesheet version="2.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
            xmlns:svrl="http://purl.oclc.org/dsdl/svrl" xmlns:xs="http://www.w3.org/2001/XMLSchema">
            <xsl:key name="bad" match="Invoice" use="1 div 0"/>
            <xsl:variable name="bad" select="xs:decimal(/Invoice)"/>
            <xsl:template match="/"><svrl:schematron-output>
              <xsl:apply-templates select="/" mode="M"/>
            </svrl:schematron-output></xsl:template>
            <xsl:template match="{pattern}" mode="M" priority="2"/>
            <xsl:template match="Invoice" mode="M" priority="1">
              <xsl:choose><xsl:when test="false()"/><xsl:otherwise><svrl:failed-assert test="false()"><xsl:attribute name="id">NEXT</xsl:attribute><svrl:text>next</svrl:text></svrl:failed-assert></xsl:otherwise></xsl:choose>
            </xsl:template>
        </xsl:stylesheet>"#
        );
        let findings = CompiledSchematron::load(&sheet).unwrap().validate(&doc, "test.xml").unwrap();
        let ids: Vec<_> = findings.iter().filter_map(|f| f.id.as_deref()).collect();
        assert_eq!(ids, ["NEXT"], "{pattern}");
    }
}
