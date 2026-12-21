//! The font and AcroForm repair tests of the Java `FacturxServiceTest`
//! (`FacturxPdfRepairSupport.sanitizePdfForReembedding`). They need an installed TrueType font
//! for Helvetica and Times (Arial, Liberation or Nimbus), as the Java tests do.

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};

fn helvetica(doc: &mut Document, encoding: Option<Object>) -> ObjectId {
    let mut d = dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" };
    if let Some(e) = encoding {
        d.set("Encoding", e);
    }
    doc.add_object(d)
}

fn differences(pairs: &[(i64, &str)]) -> Object {
    let mut diffs = Vec::new();
    for (code, name) in pairs {
        diffs.push(Object::Integer(*code));
        diffs.push(Object::Name(name.as_bytes().to_vec()));
    }
    Object::Dictionary(dictionary! { "Type" => "Encoding", "Differences" => diffs })
}

/// `setPdfDocDegreeAndEacuteEncoding`.
fn degree_and_eacute() -> Object {
    differences(&[(176, "degree"), (233, "eacute")])
}

fn breve_at_24() -> Object {
    differences(&[(24, "breve")])
}

fn form(doc: &mut Document, resources: Dictionary, content: &[u8]) -> ObjectId {
    let dict = dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()], "Resources" => resources };
    doc.add_object(Stream::new(dict, content.to_vec()))
}

/// A one-page document with `resources` and `content`.
fn document(build: impl FnOnce(&mut Document) -> (Dictionary, Vec<u8>)) -> (Document, ObjectId) {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let (resources, content) = build(&mut doc);
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => resources, "Contents" => content_id
    });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    (doc, page)
}

fn text(prefix: &str, codes: &[u8]) -> Vec<u8> {
    let mut c = b"BT /F 12 Tf 20 700 Td (".to_vec();
    c.extend_from_slice(prefix.as_bytes());
    c.extend_from_slice(codes);
    c.extend_from_slice(b") Tj ET");
    c
}

fn inherited_form_text(code: u8) -> Vec<u8> {
    let mut c = b"BT 20 20 Td (".to_vec();
    c.push(code);
    c.extend_from_slice(b") Tj ET");
    c
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap(),
        o => o,
    }
}

/// The font dictionary named `name` in the resources of `owner` (a page or a form).
fn font<'a>(doc: &'a Document, owner: ObjectId, name: &[u8]) -> &'a Dictionary {
    let o = doc.get_object(owner).unwrap();
    let d = match o {
        Object::Stream(s) => &s.dict,
        o => o.as_dict().unwrap(),
    };
    let res = resolve(doc, d.get(b"Resources").unwrap()).as_dict().unwrap();
    let fonts = resolve(doc, res.get(b"Font").unwrap()).as_dict().unwrap();
    resolve(doc, fonts.get(name).unwrap()).as_dict().unwrap()
}

fn subtype(d: &Dictionary) -> &[u8] {
    d.get(b"Subtype").unwrap().as_name().unwrap()
}

fn embedded(doc: &Document, d: &Dictionary) -> bool {
    d.get(b"FontDescriptor").ok().map(|f| resolve(doc, f).as_dict().unwrap()).is_some_and(|fd| fd.get(b"FontFile2").is_ok())
}

fn sanitize(doc: &mut Document) {
    // Saved and loaded again, as the Java tests save the document before sanitizing it.
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    // To compare with the Java app: FAKT_REPAIR_INPUTS=<dir> keeps each input document.
    if let Some(dir) = std::env::var_os("FAKT_REPAIR_INPUTS") {
        let name = std::thread::current().name().unwrap_or("input").to_string();
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.pdf")), &bytes).unwrap();
    }
    *doc = Document::load_mem(&bytes).unwrap();
    fakt_core::pdf_repair::sanitize_pdf_for_reembedding(doc).unwrap();
}

fn page_of(doc: &Document) -> ObjectId {
    *doc.get_pages().values().next().unwrap()
}

fn form_of(doc: &Document, page: ObjectId, name: &[u8]) -> ObjectId {
    let d = doc.get_dictionary(page).unwrap();
    let res = resolve(doc, d.get(b"Resources").unwrap()).as_dict().unwrap();
    resolve(doc, res.get(b"XObject").unwrap()).as_dict().unwrap().get(name).unwrap().as_reference().unwrap()
}

#[test]
fn sanitizes_empty_acro_form_and_unembedded_standard14_fonts_in_nested_forms() {
    let (mut doc, _) = document(|doc| {
        let helv = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "StandardEncoding",
            "FirstChar" => 32, "LastChar" => 32, "Widths" => vec![600.into()]
        });
        let times = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Times-Roman", "Encoding" => "StandardEncoding" });
        let nested = form(doc, dictionary! { "Font" => dictionary! { "Times" => times } }, b"BT /Times 12 Tf 20 20 Td (Nested Times) Tj ET");
        let resources = dictionary! { "Font" => dictionary! { "Helv" => helv }, "XObject" => dictionary! { "Nested" => nested } };
        (resources, b"BT /Helv 12 Tf 20 700 Td (Page Helvetica) Tj ET q /Nested Do Q".to_vec())
    });
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let facturx_file = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "Subtype" => "text/xml" }, b"<invoice/>".to_vec()));
    let facturx = doc.add_object(dictionary! { "Type" => "Filespec", "F" => Object::string_literal("factur-x.xml"), "UF" => Object::string_literal("factur-x.xml"), "EF" => dictionary! { "F" => facturx_file, "UF" => facturx_file } });
    let other_file = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "Subtype" => "application/octet-stream" }, vec![1, 2, 3]));
    let other = doc.add_object(dictionary! { "Type" => "Filespec", "F" => Object::string_literal("supporting.bin"), "UF" => Object::string_literal("supporting.bin"), "EF" => dictionary! { "F" => other_file, "UF" => other_file } });
    let child = doc.add_object(dictionary! { "Names" => vec![Object::string_literal("factur-x.xml"), facturx.into(), Object::string_literal("supporting.bin"), other.into()], "Limits" => vec![Object::string_literal("factur-x.xml"), Object::string_literal("supporting.bin")] });
    let tree = doc.add_object(dictionary! { "Kids" => vec![child.into()] });
    {
        let c = doc.get_dictionary_mut(root).unwrap();
        c.set("AcroForm", dictionary! { "Fields" => Vec::<Object>::new(), "NeedAppearances" => true });
        c.set("AF", vec![facturx.into(), other.into()]);
        c.set(
            "Names",
            dictionary! {
                "EmbeddedFiles" => tree,
                "Dests" => dictionary! { "Names" => vec![Object::string_literal("keep-destination"), 0.into()] },
                "Other" => dictionary! { "Marker" => Object::string_literal("preserve") }
            },
        );
    }
    sanitize(&mut doc);

    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary(root).unwrap();
    assert!(catalog.get(b"AcroForm").is_err());
    let page = page_of(&doc);
    let helv = font(&doc, page, b"Helv");
    assert_eq!(b"TrueType", subtype(helv));
    assert!(embedded(&doc, helv));
    assert_eq!(32, helv.get(b"FirstChar").unwrap().as_i64().unwrap());
    assert_eq!(32, helv.get(b"LastChar").unwrap().as_i64().unwrap());
    assert_eq!(600, resolve(&doc, helv.get(b"Widths").unwrap()).as_array().unwrap()[0].as_i64().unwrap());
    let nested = form_of(&doc, page, b"Nested");
    let times = font(&doc, nested, b"Times");
    assert_eq!(b"TrueType", subtype(times));
    assert!(embedded(&doc, times));

    let af = resolve(&doc, catalog.get(b"AF").unwrap()).as_array().unwrap();
    assert_eq!(1, af.len());
    let kept = resolve(&doc, &af[0]).as_dict().unwrap();
    assert_eq!(b"supporting.bin", kept.get(b"F").unwrap().as_str().unwrap());
    let names = resolve(&doc, catalog.get(b"Names").unwrap()).as_dict().unwrap();
    assert!(names.get(b"Dests").is_ok());
    assert_eq!(b"preserve", resolve(&doc, names.get(b"Other").unwrap()).as_dict().unwrap().get(b"Marker").unwrap().as_str().unwrap());
    let tree = resolve(&doc, names.get(b"EmbeddedFiles").unwrap()).as_dict().unwrap();
    let kid = resolve(&doc, &resolve(&doc, tree.get(b"Kids").unwrap()).as_array().unwrap()[0]).as_dict().unwrap();
    let listed: Vec<&[u8]> = resolve(&doc, kid.get(b"Names").unwrap()).as_array().unwrap().iter().filter_map(|o| o.as_str().ok()).collect();
    assert!(!listed.contains(&b"factur-x.xml".as_slice()));
    assert!(listed.contains(&b"supporting.bin".as_slice()));
}

#[test]
fn normalizes_used_pdf_doc_encoding_to_win_ansi_across_nested_forms() {
    let (mut doc, _) = document(|doc| {
        let f = helvetica(doc, Some(degree_and_eacute()));
        let nested = form(doc, dictionary! { "Font" => dictionary! { "F" => f } }, &text("Nested ", &[176, 233]));
        let mut content = text("Page ", &[176, 233]);
        content.extend_from_slice(b" q /Nested Do Q");
        (dictionary! { "Font" => dictionary! { "F" => f }, "XObject" => dictionary! { "Nested" => nested } }, content)
    });
    sanitize(&mut doc);
    let page = page_of(&doc);
    let f = font(&doc, page, b"F");
    assert_eq!(b"TrueType", subtype(f));
    assert!(embedded(&doc, f));
    assert_eq!(b"WinAnsiEncoding", f.get(b"Encoding").unwrap().as_name().unwrap());
    let nested = font(&doc, form_of(&doc, page, b"Nested"), b"F");
    assert_eq!(b"TrueType", subtype(nested));
    assert!(embedded(&doc, nested));
    assert_eq!(b"WinAnsiEncoding", nested.get(b"Encoding").unwrap().as_name().unwrap());
}

#[test]
fn leaves_pdf_doc_font_untouched_when_used_code_differs_from_win_ansi() {
    let (mut doc, _) = document(|doc| {
        let f = helvetica(doc, Some(breve_at_24()));
        (dictionary! { "Font" => dictionary! { "F" => f } }, text("Unsafe ", &[24]))
    });
    sanitize(&mut doc);
    let f = font(&doc, page_of(&doc), b"F");
    assert_eq!(b"Type1", subtype(f));
    assert!(resolve(&doc, f.get(b"Encoding").unwrap()).as_dict().is_ok());
}

#[test]
fn inherits_active_font_into_form_without_leaking_form_state() {
    let (mut doc, _) = document(|doc| {
        let f = helvetica(doc, Some(breve_at_24()));
        let inherited = form(doc, Dictionary::new(), &inherited_form_text(24));
        (
            dictionary! { "Font" => dictionary! { "F" => f }, "XObject" => dictionary! { "Inherited" => inherited } },
            b"BT /F 12 Tf 20 700 Td (Caller) Tj ET q /Inherited Do Q ".to_vec(),
        )
    });
    sanitize(&mut doc);
    let f = font(&doc, page_of(&doc), b"F");
    assert_eq!(b"Type1", subtype(f));
    assert!(resolve(&doc, f.get(b"Encoding").unwrap()).as_dict().is_ok());
}

#[test]
fn rescans_shared_form_for_each_inherited_font_context() {
    let (mut doc, _) = document(|doc| {
        let safe = helvetica(doc, Some(degree_and_eacute()));
        let unsafe_font = helvetica(doc, Some(breve_at_24()));
        let shared = form(doc, Dictionary::new(), &inherited_form_text(24));
        (
            dictionary! { "Font" => dictionary! { "Safe" => safe, "Unsafe" => unsafe_font }, "XObject" => dictionary! { "Shared" => shared } },
            b"BT /Safe 12 Tf 20 700 Td (Safe) Tj ET q /Shared Do Q BT /Unsafe 12 Tf 20 650 Td (Unsafe) Tj ET q /Shared Do Q".to_vec(),
        )
    });
    sanitize(&mut doc);
    let page = page_of(&doc);
    assert_eq!(b"TrueType", subtype(font(&doc, page, b"Safe")));
    assert_eq!(b"Type1", subtype(font(&doc, page, b"Unsafe")));
}

#[test]
fn leaves_fonts_untouched_when_ext_g_state_font_cannot_be_resolved() {
    let (mut doc, page) = document(|doc| {
        let f = helvetica(doc, Some(degree_and_eacute()));
        (dictionary! { "Font" => dictionary! { "F" => f } }, b"BT /F 12 Tf 20 700 Td (Safe) Tj ET /Missing gs".to_vec())
    });
    fakt_core::pdf_repair::sanitize_pdf_for_reembedding(&mut doc).unwrap();
    assert_eq!(b"Type1", subtype(font(&doc, page, b"F")));
}

#[test]
fn leaves_fonts_untouched_when_text_font_state_cannot_be_resolved() {
    let (mut doc, page) = document(|doc| {
        let f = helvetica(doc, Some(degree_and_eacute()));
        (
            dictionary! { "Font" => dictionary! { "Safe" => f } },
            b"BT /Safe 12 Tf 20 700 Td (Safe) Tj ET BT /Missing 12 Tf 20 650 Td (Unknown) Tj ET".to_vec(),
        )
    });
    fakt_core::pdf_repair::sanitize_pdf_for_reembedding(&mut doc).unwrap();
    assert_eq!(b"Type1", subtype(font(&doc, page, b"Safe")));
}

#[test]
fn does_not_remove_acro_form_when_widget_annotation_exists() {
    let (mut doc, page) = document(|_| (Dictionary::new(), Vec::new()));
    doc.get_dictionary_mut(page).unwrap().set("Annots", vec![Object::Dictionary(dictionary! { "Subtype" => "Widget" })]);
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root).unwrap().set("AcroForm", dictionary! { "Fields" => Vec::<Object>::new(), "NeedAppearances" => true });
    fakt_core::pdf_repair::sanitize_pdf_for_reembedding(&mut doc).unwrap();
    assert!(doc.get_dictionary(root).unwrap().get(b"AcroForm").is_ok());
}
