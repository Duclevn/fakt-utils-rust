//! Validating again and again leaves no memory behind. The Factur-X rules open their code lists with
//! `document('…')`; those documents were once leaked by every validation (about 2 MB each).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const XSLT: &str = r#"<xsl:stylesheet xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:svrl="http://purl.oclc.org/dsdl/svrl" version="2.0">
  <xsl:template match="/">
    <svrl:schematron-output title="t">
      <svrl:active-pattern><xsl:attribute name="id">P1</xsl:attribute></svrl:active-pattern>
      <xsl:apply-templates select="/" mode="M1"/>
    </svrl:schematron-output>
  </xsl:template>
  <xsl:template match="code" priority="1000" mode="M1">
    <xsl:choose>
      <xsl:when test=". = document('codes.xml')//c"/>
      <xsl:otherwise><svrl:failed-assert test="known"><xsl:attribute name="id">R1</xsl:attribute><svrl:text>unknown code</svrl:text></svrl:failed-assert></xsl:otherwise>
    </xsl:choose>
  </xsl:template>
</xsl:stylesheet>"#;

fn validate(codes: &str) -> usize {
    let program = helger_phive::CompiledSchematron::load_with_resolver(XSLT, &|name| (name == "codes.xml").then(|| codes.to_string())).unwrap();
    let doc = roxmltree::Document::parse("<i><code>A7</code><code>nope</code></i>").unwrap();
    program.validate(&doc, "i.xml").unwrap().len()
}

#[test]
fn repeated_validation_keeps_nothing() {
    let codes = format!("<l>{}</l>", (0..2000).map(|i| format!("<c>A{i}</c>")).collect::<String>());
    assert_eq!(validate(&codes), 1, "A7 is in the list, nope is not");
    let before = LIVE.load(Relaxed);
    for _ in 0..20 {
        validate(&codes);
    }
    let grown = LIVE.load(Relaxed) - before;
    assert!(grown < 10_000, "20 validations kept {grown} bytes");
}
