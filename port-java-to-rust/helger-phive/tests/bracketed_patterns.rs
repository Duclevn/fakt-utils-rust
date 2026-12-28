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

fn ids(body: &str, document: &str) -> Vec<String> {
    let xslt = format!(
        r#"<xsl:stylesheet xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:svrl="http://purl.oclc.org/dsdl/svrl" xmlns:a="urn:a" version="2.0">
<xsl:template match="/"><svrl:schematron-output><svrl:active-pattern id="p"/><xsl:apply-templates select="/" mode="M1"/></svrl:schematron-output></xsl:template>
<xsl:template match="a:root" mode="M1" priority="1000"><svrl:fired-rule context="x"/>{body}</xsl:template>
<xsl:template match="@*|node()" mode="M1" priority="-2"><xsl:apply-templates select="@*|*" mode="M1"/></xsl:template>
</xsl:stylesheet>"#
    );
    let rules = CompiledSchematron::load(&xslt).unwrap();
    let doc = roxmltree::Document::parse(document).unwrap();
    rules.validate(&doc, "x.xml").unwrap().into_iter().filter_map(|f| f.id).collect()
}

fn check(id: &str, test: &str) -> String {
    format!(
        r#"<xsl:choose><xsl:when test="{test}"/><xsl:otherwise><svrl:failed-assert test="x"><xsl:attribute name="id">{id}</xsl:attribute></svrl:failed-assert></xsl:otherwise></xsl:choose>"#
    )
}

#[test]
fn name_is_the_name_as_written() {
    let document = r#"<a:root xmlns:a="urn:a" xmlns:b="urn:a"><b:x/></a:root>"#;
    assert_eq!(ids(&check("R", "name(*) = 'b:x'"), document), Vec::<String>::new());
}

#[test]
fn a_variable_that_is_not_read_cannot_end_the_rules() {
    let document = r#"<a:root xmlns:a="urn:a"><a:x>1</a:x><a:x>2</a:x></a:root>"#;
    let body = format!(r#"<xsl:variable name="v" select="string(a:x)"/>{}"#, check("R", "false()"));
    assert_eq!(ids(&body, document), ["R"]);
}

#[test]
fn a_date_without_a_timezone_is_in_the_computers() {
    let zone = fakt_xpath::value::implicit_timezone();
    let written = format!("{}{:02}:{:02}", if zone < 0 { '-' } else { '+' }, zone.abs() / 60, zone.abs() % 60);
    let body = check("R", &format!("xs:date('2026-01-15') = xs:date('2026-01-15{written}')"));
    let body = body.replace("<xsl:choose>", r#"<xsl:choose xmlns:xs="http://www.w3.org/2001/XMLSchema">"#);
    assert_eq!(ids(&body, r#"<a:root xmlns:a="urn:a"/>"#), Vec::<String>::new());
}
