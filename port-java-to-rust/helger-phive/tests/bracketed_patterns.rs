//! A match pattern that starts with a bracketed union, as 20 of the shipped rule files have them.
use helger_phive::CompiledSchematron;

fn findings(pattern: &str) -> usize {
    let xslt = format!(
        r#"<xsl:stylesheet xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:svrl="http://purl.oclc.org/dsdl/svrl" xmlns:a="urn:a" version="2.0">
<xsl:template match="/"><svrl:schematron-output><svrl:active-pattern id="p"/><xsl:apply-templates select="/" mode="M1"/></svrl:schematron-output></xsl:template>
<xsl:template match="{pattern}" mode="M1" priority="1000"><svrl:fired-rule context="x"/><xsl:choose><xsl:when test="false()"/><xsl:otherwise><svrl:failed-assert test="false()"><xsl:attribute name="id">R</xsl:attribute></svrl:failed-assert></xsl:otherwise></xsl:choose><xsl:apply-templates select="@*|*" mode="M1"/></xsl:template>
<xsl:template match="@*|node()" mode="M1" priority="-2"><xsl:apply-templates select="@*|*" mode="M1"/></xsl:template>
</xsl:stylesheet>"#
    );
    let rules = CompiledSchematron::load(&xslt).unwrap();
    let doc = roxmltree::Document::parse(r#"<a:root xmlns:a="urn:a"><a:line><a:id/></a:line><a:note/><a:other><a:line/></a:other></a:root>"#).unwrap();
    rules.validate(&doc, "x.xml").unwrap().len()
}

#[test]
fn bracketed_patterns_match_what_their_parts_match() {
    for (pattern, expected) in [
        ("a:line", 2),
        ("(a:line|a:note)", 3),
        ("(a:line | a:note)", 3),
        ("(a:line)", 2),
        ("(a:line|a:note)/a:id", 1),
        ("(a:root/a:line|a:other/a:line)", 2),
        ("(/a:root|/a:none)/a:line", 1),
        ("(a:line|a:note)[not(a:id)]", 2),
        ("((a:line|a:note))", 3),
    ] {
        assert_eq!(findings(pattern), expected, "{pattern}");
    }
}
