//! Ported from `InputLimitsTest`, `BoundedPdfStreamTest`, `CoreValueTypesTest` and
//! `PhiveRulePruningTest` of the Java core.

use fakt_core::dom::pretty_print_xml;
use fakt_core::pdf_save::SaveOptions;
use fakt_core::xml::{MAX_SOURCE_FILE_BYTES, MAX_XML_BYTES};
use fakt_core::{FaktError, IssueDetails, Severity, ValidationLayer, ValidationProfile, ValidationReport};
use lopdf::{Document, Object, Stream, StringFormat, dictionary};

const CII: &str = "<rsm:CrossIndustryInvoice xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\"/>";

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{name}", env!("CARGO_CRATE_NAME")));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn message(r: fakt_core::Result<impl std::fmt::Debug>) -> String {
    match r {
        Err(FaktError::Facturx(m)) => m.text,
        other => panic!("{other:?}"),
    }
}

/// A one-page PDF with `files` (name, subtype, content, compressed) in its embedded files name
/// tree, in that order, as PDFBox writes them.
fn pdf_with_attachments(files: &[(&str, &str, Vec<u8>, bool)]) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()] });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let mut names = Vec::new();
    for (name, subtype, content, compressed) in files {
        let mut stream = Stream::new(dictionary! { "Type" => "EmbeddedFile", "Subtype" => Object::Name(subtype.as_bytes().to_vec()) }, content.clone());
        if *compressed {
            stream.compress().unwrap();
        }
        let file = doc.add_object(stream);
        let s = |t: &str| Object::String(t.as_bytes().to_vec(), StringFormat::Literal);
        let spec = doc.add_object(dictionary! { "Type" => "Filespec", "F" => s(name), "UF" => s(name), "EF" => dictionary! { "F" => file, "UF" => file } });
        names.push(s(name));
        names.push(spec.into());
    }
    let catalog = doc
        .add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id, "Names" => dictionary! { "EmbeddedFiles" => dictionary! { "Names" => names } } });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn attachment_fallback_skips_an_unrelated_attachment_over_the_xml_limit() {
    let dir = temp("large-attachment");
    let pdf = dir.join("large-attachment.pdf");
    // Name-tree order puts the large scan before the invoice XML.
    std::fs::write(
        &pdf,
        pdf_with_attachments(&[
            ("a-scan.bin", "application/octet-stream", vec![0; MAX_XML_BYTES + 1024], false),
            ("factur-x.xml", "text/xml", CII.as_bytes().to_vec(), false),
        ]),
    )
    .unwrap();
    assert_eq!(CII.as_bytes(), fakt_core::pdf::extract_primary_xml_from_attachments(&pdf).unwrap());
}

#[test]
fn a_name_tree_whose_nodes_are_shared_is_walked_once() {
    let dir = temp("shared-tree");
    let mut doc = Document::load_mem(&pdf_with_attachments(&[("factur-x.xml", "text/xml", CII.as_bytes().to_vec(), false)])).unwrap();
    let catalog = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let leaf = doc.get_dictionary(catalog).unwrap().get(b"Names").unwrap().as_dict().unwrap().get(b"EmbeddedFiles").unwrap().clone();
    let mut tree = doc.add_object(leaf);
    // Each node has the next one as its kid twice: 2^30 ways lead to the invoice.
    for _ in 0..30 {
        tree = doc.add_object(dictionary! { "Kids" => vec![tree.into(), tree.into()] });
    }
    let names = dictionary! { "EmbeddedFiles" => tree };
    doc.get_dictionary_mut(catalog).unwrap().set("Names", names);
    let pdf = dir.join("tree.pdf");
    doc.save(&pdf).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(CII.as_bytes(), fakt_core::pdf::extract_primary_xml_from_attachments(&pdf).unwrap());
    let _ = fakt_core::pdf::inspect_pdf(&pdf).unwrap();
    let _ = fakt_core::pdf_save::overwrite_pdf(&pdf, CII.as_bytes(), SaveOptions::ALLOW_INVALID_XML);
    assert!(started.elapsed().as_secs() < 30);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attachment_fallback_still_refuses_an_invoice_xml_over_the_limit() {
    let dir = temp("large-xml");
    let pdf = dir.join("large-xml.pdf");
    std::fs::write(&pdf, pdf_with_attachments(&[("factur-x.xml", "text/xml", vec![0; MAX_XML_BYTES + 1024], false)])).unwrap();
    let m = message(fakt_core::pdf::extract_primary_xml_from_attachments(&pdf));
    assert!(m.contains("MiB limit"), "{m}");
}

#[test]
fn pdf_entry_points_check_the_source_limit_before_loading() {
    let dir = temp("oversized");
    let pdf = dir.join("oversized.pdf");
    let f = std::fs::File::create(&pdf).unwrap();
    f.set_len(MAX_SOURCE_FILE_BYTES + 1).unwrap();
    let m = message(fakt_core::pdf::inspect_pdf(&pdf));
    assert!(m.contains("100 MiB limit"), "{m}");
    assert_eq!(fakt_core::identity::HybridStandard::None, fakt_core::pdf::detect_hybrid_identity(&pdf).standard);
    let m = message(fakt_core::pdf_save::save_unsigned_facturx_copy(&pdf, CII.as_bytes(), &dir.join("copy.pdf"), SaveOptions::ALLOW_INVALID_SCHEMATRON));
    assert!(m.contains("100 MiB limit"), "{m}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn formatted_xml_is_held_to_the_limit_too() {
    // Every one of the inner elements is indented by the depth it stands at.
    let deep = |children: usize| format!("{}{}{}", "<a>".repeat(90), "<b/>".repeat(children), "</a>".repeat(90));
    assert!(fakt_core::dom::pretty_print_xml(deep(1000).as_bytes()).unwrap().len() > 200_000);
    let input = deep(100_000);
    assert!(input.len() < MAX_XML_BYTES / 20);
    let error = fakt_core::dom::pretty_print_xml(input.as_bytes()).unwrap_err();
    assert_eq!(error.code(), Some(fakt_core::MessageCode::XML_LIMIT));
}

#[test]
fn save_xml_checks_its_input_like_overwrite_xml() {
    // The Java test also passes null XML; a Rust caller cannot.
    let dir = temp("save-xml-limit");
    let target = dir.join("saved.xml");
    let too_large = vec![b' '; MAX_XML_BYTES + 1];
    let error = fakt_core::document::save_xml(&target, &too_large, SaveOptions::ALLOW_INVALID_XML, ValidationProfile::Default).unwrap_err();
    assert_eq!(error.code(), Some(fakt_core::MessageCode::XML_LIMIT));
    assert_eq!(error.params(), ["10"]);
    assert_eq!(error.to_string(), "XML content exceeds the 10 MiB limit.");
    let wrapped = fakt_core::document::save_xml_without_validation(&target, &too_large).unwrap_err();
    assert_eq!(wrapped.code(), Some(fakt_core::MessageCode::SAVE_XML));
    assert_eq!(wrapped.params(), [error.to_string()]);
    assert_eq!(wrapped.to_string(), "Could not save XML file: XML content exceeds the 10 MiB limit.");
    assert!(!target.exists());
}

// --- BoundedPdfStream: an embedded XML that decodes to 64 MiB of spaces.

const BOMB_BYTES: usize = 64 * 1024 * 1024;

fn bomb(dir: &std::path::Path) -> std::path::PathBuf {
    let pdf = dir.join("bomb.pdf");
    std::fs::write(&pdf, pdf_with_attachments(&[("factur-x.xml", "text/xml", vec![b' '; BOMB_BYTES], true)])).unwrap();
    pdf
}

#[test]
fn an_embedded_xml_that_decodes_past_the_limit_is_refused_without_being_decoded_in_memory() {
    let dir = temp("bomb-extract");
    let m = message(fakt_core::pdf::extract_primary_xml(&bomb(&dir)));
    assert!(m.contains("exceeds the 10 MiB limit"), "{m}");
}

#[test]
fn validating_the_same_pdf_reports_a_finding_instead_of_failing() {
    let dir = temp("bomb-validate");
    let report = fakt_core::pdf::validate_pdf(&bomb(&dir), ValidationProfile::Default, "", None, None);
    assert!(report.has_blocking_errors());
    assert!(report.issues().iter().any(|i| i.message.contains("exceeds the 10 MiB limit")), "{:?}", report.issues());
}

#[test]
fn a_small_attachment_still_reads_back() {
    let xml = b"<?xml version=\"1.0\"?><root>ok</root>";
    let dir = temp("small-attachment");
    let pdf = dir.join("small.pdf");
    std::fs::write(&pdf, pdf_with_attachments(&[("notes.xml", "text/xml", xml.to_vec(), true)])).unwrap();
    let doc = Document::load(&pdf).unwrap();
    let stream = doc
        .objects
        .values()
        .find_map(|o| o.as_stream().ok().filter(|s| s.dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"EmbeddedFile".as_slice())))
        .unwrap();
    assert_eq!(xml.to_vec(), fakt_core::pdf::bounded(stream, 1024, "test").unwrap());
    let error = fakt_core::pdf::bounded(stream, 8, "test").unwrap_err();
    assert_eq!(error.code(), Some(fakt_core::MessageCode::PDF_LIMIT));
    assert_eq!(error.params(), ["test", "0"]);
    assert_eq!(error.to_string(), "test exceeds the 0 MiB limit.");
    fakt_core::pdf::require_pdf_attachments_within_limits(&pdf).unwrap();
}

// --- CoreValueTypes. A FacturxDocument owns its bytes and a report's issues are borrowed, so
// the defensive copies the Java test checks are what Rust's ownership gives; the merge is checked.

#[test]
fn validation_report_preserves_technical_details_when_merged() {
    let mut source = ValidationReport::new();
    source.add_full(
        Severity::Fatal,
        ValidationLayer::Phive,
        "BR-CL-08",
        "Invalid subject code.",
        "/rsm:CrossIndustryInvoice/ram:SubjectCode[1]",
        "EN16931-CII-validation.xslt",
        IssueDetails { source_location: "invoice.xml".into(), test: "normalize-space(.) = ('AAI', 'AAB')".into(), role: "fatal".into() },
    );
    let mut target = ValidationReport::new();
    target.add_all(source);
    let copied = &target.issues()[0];
    assert_eq!("invoice.xml", copied.details.source_location);
    assert_eq!("normalize-space(.) = ('AAI', 'AAB')", copied.details.test);
    assert_eq!("fatal", copied.details.role);
}

#[test]
fn validation_report_publishes_snapshots() {
    let mut report = ValidationReport::new();
    report.add(Severity::Warning, ValidationLayer::Xml, "FIRST", "First issue", "");
    let snapshot = report.issues().to_vec();
    report.add(Severity::Fatal, ValidationLayer::Xml, "SECOND", "Second issue", "");
    assert_eq!(1, snapshot.len());
    assert_eq!(2, report.issues().len());
}

// --- PhiveRulePruning: the Java test also guards the desktop JAR's shade excludes, which the Rust
// build does not have; the rule sets that validation resolves are checked here.

#[test]
fn keeps_the_rule_sets_that_validation_resolves() {
    assert!(!fakt_core::registry::latest_ves_id("eu.cen.en16931", "cii").is_empty());
    assert!(fakt_core::registry::find_ves("eu.cen.en16931:cii:latest").is_some());
    assert!(fakt_core::registry::find_ves("de.xrechnung:cii:2.0.1").is_some());
}

#[test]
fn the_en16931_latest_alias_is_the_newest_registered_version() {
    for syntax in ["cii", "ubl"] {
        let newest = fakt_core::registry::latest_ves_id("eu.cen.en16931", syntax);
        assert!(!newest.is_empty(), "{syntax}");
        for alias in ["latest", "latest-active"] {
            let resolved = fakt_core::registry::find_ves(&format!("eu.cen.en16931:{syntax}:{alias}")).map(|v| v.id());
            assert_eq!(Some(newest.clone()), resolved, "{syntax} {alias}");
        }
    }
}

/// Each with its own, a long namespace of ten thousand short elements would take twenty gigabytes.
#[test]
fn elements_share_the_text_of_their_namespace() {
    use fakt_core::dom::{Document, Node};
    let xml = "<a xmlns='urn:a' xmlns:long='urn:b'><b/><c><long:d long:e='1'/></c></a>";
    let parsed = roxmltree::Document::parse(xml).unwrap();
    let tree = Document::from_roxmltree(&parsed);
    let root = tree.root().unwrap();
    let [Node::Element(b), Node::Element(c)] = &root.children[..] else { panic!("two elements") };
    let [Node::Element(d)] = &c.children[..] else { panic!("one element") };
    assert_eq!((root.ns.as_ptr(), root.ns.as_ptr()), (b.ns.as_ptr(), c.ns.as_ptr()));
    assert_eq!(d.ns.as_ptr(), d.attributes[0].ns.as_ptr());
    assert_eq!(d.ns.as_ptr(), root.declarations[1].1.as_ptr());
}

/// As the Java app's serializer does.
#[test]
fn formatting_leaves_blanks_that_are_to_be_kept() {
    let formatted = |xml: &str| pretty_print_xml(xml.as_bytes()).unwrap().split_once('\n').unwrap().1.to_string();
    assert_eq!(
        formatted("<a><b xml:space='preserve'> <c><x/> <y>t</y></c> <f xml:space='default'> <g/></f></b><d><e/></d></a>"),
        "<a>\n   <b xml:space=\"preserve\"> <c><x/> <y>t</y></c> <f xml:space=\"default\"> <g/></f></b>\n   <d>\n      <e/>\n   </d>\n</a>\n"
    );
    assert_eq!(formatted("<a xml:space='preserve'><b><c/></b> <d/></a>"), "<a xml:space=\"preserve\"><b><c/></b> <d/></a>\n");
    // Many attributes stay on one line there, as in Java.
    let long = format!("x=\"{}\"", "x".repeat(90));
    let kept = format!("<a y=\"\" {long}><b {long} xml:space=\"preserve\"><c {long} y=\"\"/></b></a>");
    let wrapped = format!("<a {long}\n   y=\"\">\n   <b {long} xml:space=\"preserve\"><c {long} y=\"\"/></b>\n</a>\n");
    assert_eq!(formatted(&kept), wrapped);
}

/// Many declarations and deep nesting: the names in force are there once, not for every element.
#[test]
fn many_namespaces_and_deep_nesting_take_little_memory_and_time() {
    let declarations: String = (0..150).map(|i| format!(" xmlns:n{i}='u{i}'")).collect();
    let xml = format!("<a{declarations}>{}{}</a>", "<b xmlns='d'><c xmlns=''>".repeat(40), "</c></b>".repeat(40));
    let formatted = pretty_print_xml(xml.as_bytes()).unwrap();
    assert_eq!(formatted.matches("xmlns:n149=").count(), 1);
    assert_eq!(formatted.matches("<c xmlns=\"\"").count(), 40);
}
