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

#[test]
fn match_failures_propagate_in_both_pattern_paths() {
    let doc = roxmltree::Document::parse("<Invoice/>").unwrap();
    for pattern in [
        "Invoice[1 div 0]",
        "descendant::Invoice[1 div 0]",
        "descendant-or-self::Invoice[1 div 0]",
        "descendant-or-self::node()[1 div 0]",
        "key('bad', 'value')",
        "Invoice[(1,2)]",
    ] {
        let sheet = format!(
            r#"<xsl:stylesheet version="2.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
            xmlns:svrl="http://purl.oclc.org/dsdl/svrl">
            <xsl:key name="bad" match="1" use="'value'"/>
            <xsl:template match="/"><svrl:schematron-output>
              <xsl:apply-templates select="/" mode="M"/>
            </svrl:schematron-output></xsl:template>
            <xsl:template match="{pattern}" mode="M"/>
        </xsl:stylesheet>"#
        );
        let program = CompiledSchematron::load(&sheet).unwrap();
        assert!(program.validate(&doc, "test.xml").is_err(), "{pattern}");
    }
}
