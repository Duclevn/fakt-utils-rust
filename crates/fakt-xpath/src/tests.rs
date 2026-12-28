use super::*;

const DOC: &str = r#"<?xml version="1.0"?>
<ubl:Invoice xmlns:ubl="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
  xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2"
  xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2">
  <cbc:ID>INV-1</cbc:ID>
  <cbc:IssueDate>2026-12-21</cbc:IssueDate>
  <cac:InvoiceLine><cbc:ID>1</cbc:ID><cbc:LineExtensionAmount currencyID="EUR">10.10</cbc:LineExtensionAmount></cac:InvoiceLine>
  <cac:InvoiceLine><cbc:ID>2</cbc:ID><cbc:LineExtensionAmount currencyID="EUR">20.20</cbc:LineExtensionAmount></cac:InvoiceLine>
  <cac:LegalMonetaryTotal><cbc:LineExtensionAmount currencyID="EUR">30.30</cbc:LineExtensionAmount></cac:LegalMonetaryTotal>
</ubl:Invoice>"#;

fn ns() -> Namespaces {
    let mut n = Namespaces::new();
    n.bind("ubl", "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2");
    n.bind("cbc", "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2");
    n.bind("cac", "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2");
    n
}

fn eval_str(expr: &str) -> String {
    let doc = roxmltree::Document::parse(DOC).unwrap();
    let v = evaluate(&doc, expr, &ns()).unwrap_or_else(|e| panic!("{expr}: {e}"));
    v.iter().map(|i| i.string_value()).collect::<Vec<_>>().join(",")
}

#[test]
fn paths_and_predicates() {
    assert_eq!(eval_str("/ubl:Invoice/cbc:ID"), "INV-1");
    assert_eq!(eval_str("count(//cac:InvoiceLine)"), "2");
    assert_eq!(eval_str("//cac:InvoiceLine[2]/cbc:ID"), "2");
    assert_eq!(eval_str("//cac:InvoiceLine[cbc:ID = '1']/cbc:LineExtensionAmount/@currencyID"), "EUR");
    assert_eq!(eval_str("(//cbc:ID)[last()]"), "2");
    assert_eq!(eval_str("name(/*)"), "ubl:Invoice");
    assert_eq!(eval_str("local-name((//cbc:ID)[1]/..)"), "Invoice");
    assert_eq!(eval_str("count(//*:InvoiceLine/ancestor::*)"), "1");
}

#[test]
fn numbers_and_decimals() {
    assert_eq!(eval_str("sum(//cac:InvoiceLine/xs:decimal(cbc:LineExtensionAmount))"), "30.3");
    assert_eq!(
        eval_str(
            "xs:decimal(//cac:LegalMonetaryTotal/cbc:LineExtensionAmount) = round(sum(//cac:InvoiceLine/xs:decimal(cbc:LineExtensionAmount)) * 10 * 10) div 100"
        ),
        "true"
    );
    assert_eq!(eval_str("round(2.5)"), "3");
    assert_eq!(eval_str("round(-2.5)"), "-2");
    assert_eq!(eval_str("round-half-to-even(2.5)"), "2");
    assert_eq!(eval_str("10 div 4"), "2.5");
    assert_eq!(eval_str("7 idiv 2"), "3");
    assert_eq!(eval_str("-7 mod 3"), "-1");
    assert_eq!(eval_str("1 to 3"), "1,2,3");
    assert_eq!(eval_str("0.1 + 0.2"), "0.3");
    assert_eq!(eval_str("number('abc') = number('abc')"), "false");
}

#[test]
fn exact_numbers_across_casts_and_operations() {
    let huge = "9".repeat(85);
    let tiny = "0.000000000000000000000000000000000001";
    assert_eq!(eval_str(&format!("xs:integer('{huge}') + 1")), format!("1{}", "0".repeat(85)));
    assert_eq!(eval_str(&format!("xs:decimal({huge}) + {tiny} - {huge}")), tiny);
    assert_eq!(eval_str(&format!("xs:integer({huge}.1 * 10)")), format!("{huge}1"));
    assert_eq!(eval_str(&format!("({huge}.01 * 3) div 3")), format!("{huge}.01"));
    assert_eq!(eval_str(&format!("-{huge}.1 mod 1")), "-0.1");
    assert_eq!(eval_str(&format!("-{huge}.1 idiv 1")), format!("-{huge}"));
    assert_eq!(eval_str("1.0 div 2000000000000000000.0"), "0.0000000000000000005");
    assert_eq!(eval_str("round-half-to-even(-125.0, -1)"), "-120");
    assert_eq!(eval_str("floor(-1.0000000000000000000000000000000001)"), "-2");
    assert_eq!(eval_str("//cbc:ID[1.0000000000000000000000000000000001]"), "");
}

#[test]
fn xml_whitespace_in_regex_tokenization_and_casts() {
    assert_eq!(eval_str("matches('a #b', '^a [ ] # b$', 'x')"), "true");
    assert_eq!(eval_str("xs:token(' a \t b\u{a0} ')"), "a b\u{a0}");
    assert_eq!(eval_str("xs:normalizedString(' a\tb ')"), " a b ");
    for c in ['\u{a0}', '\u{2003}', '\u{202f}'] {
        assert_eq!(eval_str(&format!(r"matches('{c}', '[\s]')")), "false");
        assert_eq!(eval_str(&format!(r"matches('{c}', '\S')")), "true");
        assert_eq!(eval_str(&format!("count(tokenize('a{c}b c'))")), "2");
        for (value, ty) in [("1", "boolean"), ("2", "integer"), ("3", "decimal"), ("4", "double"), ("2026-12-24", "date")] {
            assert_eq!(eval_str(&format!("'{value}{c}' castable as xs:{ty}")), "false");
        }
    }
}

#[test]
fn comparisons_with_untyped() {
    assert_eq!(eval_str("//cbc:LineExtensionAmount > 15"), "true");
    assert_eq!(eval_str("//cbc:ID = 'INV-1'"), "true");
    assert_eq!(eval_str("xs:date(//cbc:IssueDate) < xs:date('2027-01-04')"), "true");
    assert_eq!(eval_str("'abc' castable as xs:integer"), "false");
    assert_eq!(eval_str("'12' castable as xs:integer"), "true");
}

#[test]
fn flwor_quantifiers_and_strings() {
    assert_eq!(eval_str("for $i in (1, 2, 3) return $i * 2"), "2,4,6");
    assert_eq!(eval_str("every $l in //cac:InvoiceLine satisfies exists($l/cbc:ID)"), "true");
    assert_eq!(eval_str("some $l in //cac:InvoiceLine satisfies $l/cbc:ID = '3'"), "false");
    assert_eq!(eval_str("if (1 = 1) then 'y' else 'n'"), "y");
    assert_eq!(eval_str("normalize-space('  a   b ')"), "a b");
    assert_eq!(eval_str("substring('12345', 2, 3)"), "234");
    assert_eq!(eval_str("substring('12345', 0, 3)"), "12");
    assert_eq!(eval_str("translate('abc', 'abc', 'AB')"), "AB");
    assert_eq!(eval_str("tokenize('a,b,,c', ',')"), "a,b,,c");
    assert_eq!(eval_str("matches('DE123', '^[A-Z]{2}[0-9]+$')"), "true");
    assert_eq!(eval_str("reverse(string-to-codepoints('ab'))"), "98,97");
    assert_eq!(eval_str("format-integer(5, '00')"), "05");
    assert_eq!(eval_str("distinct-values(('a', 'b', 'a'))"), "a,b");
    assert_eq!(eval_str("upper-case('eur') = 'EUR'"), "true");
}

#[test]
fn reverse_axes_give_document_order() {
    assert_eq!(eval_str("(//cbc:LineExtensionAmount)[1]/ancestor::*/local-name()"), "Invoice,InvoiceLine");
    assert_eq!(eval_str("(//cbc:LineExtensionAmount)[1]/ancestor::*[1]/local-name()"), "InvoiceLine");
    assert_eq!(eval_str("//cac:LegalMonetaryTotal/preceding-sibling::cac:InvoiceLine[1]/cbc:ID"), "2");
    assert_eq!(eval_str("count(//cac:InvoiceLine/cbc:ID | //cbc:ID)"), "3");
}

/// "Positive zero and negative zero compare equal" (XPath functions 4.3.1). Saxon does not hold to that when it compares
/// an untyped value with a number, and so refuses invoices whose sums are right (BR-CO-10, BR-CO-11).
#[test]
fn negative_zero_equals_zero() {
    let doc = roxmltree::Document::parse("<r><a>-0.00</a><b>0.00</b></r>").unwrap();
    for expression in ["/r/a = 0", "/r/a = 0.0", "/r/a >= 0", "not(/r/a < 0)", "/r/b = -0e0", "/r/b = round(sum((0.1e0, 0.2e0, -0.3e0, -0.1e-1)) * 10) div 100"]
    {
        let answer = evaluate(&doc, expression, &Namespaces::new()).unwrap();
        assert!(ebv(&answer).unwrap(), "{expression}");
    }
}

/// An XSLT function gets variables of its own while the caller's wait.
#[test]
fn a_variable_that_failed_stays_so_after_a_function_call() {
    let doc = roxmltree::Document::parse(DOC).unwrap();
    let mut ev = Evaluator::new(&doc, &NoHost);
    ev.push_var("a".into(), Vec::new());
    ev.push_failed_var("b".into(), XPathError::Dynamic("no value".into()));
    let caller = std::mem::take(&mut ev.vars);
    ev.push_var("c".into(), Vec::new());
    ev.vars = caller;
    assert!(ev.lookup_var("a").is_ok());
    assert!(ev.lookup_var("b").is_err());
}

/// What Saxon answers, as tools/rule-parity/Expressions.java recorded it.
#[test]
fn expressions_answer_as_in_java() {
    const DOCUMENT: &str = "<r xmlns:p='urn:p'><a n='01'>1</a><a n='02'>2</a><b>02</b><c/><d> 7 </d><e>1.50</e><p:f>x</p:f><g> a  b </g><!--c--><?pi ok?><h>2024-02-29</h><i>1e2</i><j>true</j><k>-0.00</k><l>0.00</l><m>1,5</m><n>384</n></r>";
    let doc = roxmltree::Document::parse(DOCUMENT).unwrap();
    let unescape = |text: &str| {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            out.push(match c {
                '\\' => match chars.next() {
                    Some('t') => '\t',
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some(o) => o,
                    None => c,
                },
                c => c,
            });
        }
        out
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/rule-parity/expressions.tsv");
    let text = std::fs::read_to_string(path).unwrap();
    let mut wrong = Vec::new();
    for line in text.lines() {
        let (expression, java) = line.split_once('\t').unwrap();
        let (expression, java) = (unescape(expression), unescape(java));
        let items = evaluate(&doc, &expression, &Namespaces::new());
        let rust = items.map_or("error".into(), |items| {
            let of = |item: &Item<'_>| match item {
                Item::Node(n) => format!("node {}", n.string_value()),
                Item::Atomic(a) => format!("{} {}", value::type_name(a).trim_start_matches("xs:"), a.to_xs_string()),
            };
            items.iter().map(of).collect::<Vec<_>>().join(" | ")
        });
        // Saxon writes the last digit of some large doubles otherwise, which stand only in texts.
        let large = |answer: &str| answer.strip_prefix("double ").filter(|d| d.contains('E')).and_then(|d| d.parse::<f64>().ok());
        let is_close = matches!((large(&java), large(&rust)), (Some(a), Some(b)) if ((a - b) / a).abs() < 1e-15);
        if rust != java.replace("anyURI ", "string ") && !is_close {
            wrong.push(format!("{expression}\t{java}\t{rust}"));
        }
    }
    assert!(wrong.is_empty(), "{} differences\n{}", wrong.len(), wrong.join("\n"));
}
