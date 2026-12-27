//! Java 2.5.1 differential tests. Run tools/feature-parity/audit.mjs for the full corpus.
use fakt_core::{Severity, ValidationProfile, date::Date, pdf, test_invoice::*};
use helger_kaltblut::pdf::{embedded_files_root, name_tree_node};
use lopdf::Document;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn work() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/feature")
}

fn sample(credit: bool) -> Vec<u8> {
    let date = Date::new(2026, 12, 8);
    let country = Country::Germany;
    let format = Format::PeppolBis;
    TestInvoice::new(
        country,
        format,
        processes(country, format, credit)[0],
        credit,
        "TEST-1",
        date,
        "TEST-0",
        date,
        country.sample_lines(),
        vec![],
    )
    .unwrap()
    .to_ubl()
}

fn mutants(base: &[u8], mut emit: impl FnMut(&str, Vec<u8>)) {
    let doc = Document::load_mem(base).unwrap();
    let fs = name_tree_node(&doc, embedded_files_root(&doc).unwrap()).0[0]
        .1
        .as_reference()
        .unwrap();
    for (name, key) in [
        ("no-af", "AF"),
        ("no-names", "Names"),
        ("no-xmp", "Metadata"),
        ("no-colour", "OutputIntents"),
    ] {
        let mut d = doc.clone();
        assert!(d.catalog_mut().unwrap().remove(key.as_bytes()).is_some());
        emit(name, save(d));
    }
    for rel in ["Data", "Source", "Invalid", "Unspecified", "Supplement", "missing"] {
        let mut d = doc.clone();
        let spec = d.get_dictionary_mut(fs).unwrap();
        if rel == "missing" {
            spec.remove(b"AFRelationship");
        } else {
            spec.set("AFRelationship", rel);
        }
        emit(&format!("rel-{rel}"), save(d));
    }
    for (name, a, b) in [
        ("level", "EN 16931", "BASIC"),
        ("version", ">1.0</fx:", ">9.0</fx:"),
        ("type", ">INVOICE<", ">BAD<"),
        ("part", ">3</pdfaid:", ">1</pdfaid:"),
        ("file", "factur-x.xml", "bad.xml"),
        ("bad-xmp", "</rdf:RDF>", ""),
        ("conformance", ">U</pdfaid:", ">Z</pdfaid:"),
    ] {
        let mut d = doc.clone();
        let id = d.catalog().unwrap().get(b"Metadata").unwrap().as_reference().unwrap();
        let stream = d.get_object_mut(id).unwrap().as_stream_mut().unwrap();
        let x = String::from_utf8(stream.get_plain_content().unwrap()).unwrap();
        assert!(x.contains(a), "{name}");
        stream.set_plain_content(x.replace(a, b).into_bytes());
        emit(name, save(d));
    }
    for key in ["FontFile2", "ToUnicode", "CIDToGIDMap", "EF", "UF"] {
        let mut d = doc.clone();
        let mut removed = false;
        for o in d.objects.values_mut() {
            if let Ok(dict) = o.as_dict_mut() {
                removed |= dict.remove(key.as_bytes()).is_some();
            }
        }
        assert!(removed, "{key}");
        if key == "ToUnicode" {
            let id = d.catalog().unwrap().get(b"Metadata").unwrap().as_reference().unwrap();
            let mut b = d.clone();
            let stream = b.get_object_mut(id).unwrap().as_stream_mut().unwrap();
            let x = String::from_utf8(stream.get_plain_content().unwrap()).unwrap();
            stream.set_plain_content(x.replace(">U</pdfaid:", ">B</pdfaid:").into_bytes());
            emit("no-map-3b", save(b));
        }
        emit(key, save(d));
    }
    for (name, unicode) in [("map-partial", "0041"), ("map-null", "0000")] {
        let mut d = doc.clone();
        let ids: Vec<_> = d
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok()?.get(b"ToUnicode").ok()?.as_reference().ok())
            .collect();
        for id in ids {
            let stream = d.get_object_mut(id).unwrap().as_stream_mut().unwrap();
            let x = String::from_utf8(stream.get_plain_content().unwrap()).unwrap();
            let start = x.find("endcodespacerange").unwrap() + "endcodespacerange".len();
            let end = x.find("endcmap").unwrap();
            let text = format!(
                "{}\n1 beginbfchar\n<0003> <{}>\nendbfchar\n{}",
                &x[..start],
                unicode,
                &x[end..]
            );
            stream.set_plain_content(text.into_bytes());
        }
        emit(name, save(d));
    }
    for (name, bytes) in [("bad-xml", b"<bad>".as_slice()), ("empty-xml", b"")] {
        let mut d = doc.clone();
        let mut changed = false;
        for o in d.objects.values_mut() {
            if let Ok(s) = o.as_stream_mut() {
                if s.dict
                    .get(b"Type")
                    .and_then(|t| t.as_name())
                    .is_ok_and(|n| n == b"EmbeddedFile")
                {
                    s.set_plain_content(bytes.to_vec());
                    changed = true;
                }
            }
        }
        assert!(changed);
        emit(name, save(d));
    }
    let mut d = doc.clone();
    let af = d.catalog().unwrap().get(b"AF").unwrap();
    let file = helger_kaltblut::pdf::as_array(&d, af).unwrap()[0].clone();
    d.catalog_mut().unwrap().set("AF", vec![file.clone(), file]);
    emit("double-af", save(d));
    let mut d = doc;
    d.catalog_mut().unwrap().remove(b"AF");
    d.catalog_mut().unwrap().remove(b"Names");
    d.prune_objects();
    emit("no-xml", save(d));
}
fn save(mut d: Document) -> Vec<u8> {
    let mut v = vec![];
    d.save_to(&mut v).unwrap();
    v
}

#[test]
#[ignore = "exports inputs for Java"]
fn export_pdf() {
    let dir = work().join("pdf");
    fs::write(work().join("xr.xml"), sample(false)).unwrap();
    mutants(&fs::read(dir.join("good.pdf")).unwrap(), |name, b| {
        fs::write(dir.join(format!("{name}.pdf")), b).unwrap()
    });
}

fn findings(path: &Path) -> String {
    let r = pdf::validate_pdf(path, ValidationProfile::Default, "", None, None);
    let codes: BTreeSet<_> = r
        .issues()
        .iter()
        .filter(|i| i.layer.name() == "KALTBLUT" || i.severity != Severity::Info)
        .map(|i| format!("{}:{}:{}", i.layer.name(), format!("{:?}", i.severity).to_uppercase(), i.code))
        .collect();
    format!(
        "{}\t{}",
        !r.has_blocking_errors(),
        codes.into_iter().collect::<Vec<_>>().join(",")
    )
}

#[test]
#[ignore = "requires the Java oracle"]
fn compare_pdf() {
    let dir = work();
    let mut differences = vec![];
    let mut rows = vec![];
    for line in fs::read_to_string(dir.join("java.tsv")).unwrap().lines() {
        let (file, expected) = line.split_once('\t').unwrap();
        let actual = findings(&dir.join("pdf").join(file));
        rows.push(format!("{file}\t{actual}"));
        if actual != expected {
            differences.push(format!("{file}\njava {expected}\nrust {actual}"));
        }
    }
    fs::write(dir.join("rust.tsv"), rows.join("\n")).unwrap();
    assert!(!rows.is_empty() && differences.is_empty(), "{}", differences.join("\n"));
}

fn metadata(path: &Path) -> String {
    use helger_kaltblut::pdf::*;
    let d = Document::load(path).unwrap();
    let xmp = dict_get(&d, d.catalog().unwrap(), b"Metadata")
        .and_then(|o| as_stream(&d, o))
        .unwrap();
    let mut info = String::from_utf8(decoded(xmp).unwrap()).unwrap();
    let dict = as_dict(&d, d.trailer.get(b"Info").unwrap()).unwrap();
    let mut fields = vec![];
    for (key, _) in dict.iter() {
        let k = String::from_utf8_lossy(key);
        if !matches!(k.as_ref(), "CreationDate" | "ModDate") {
            fields.push(format!("{k}={:?}", get_string(&d, dict, key)));
        }
    }
    fields.sort();
    info.push_str(&fields.join("\n"));
    if let Some(tree) = embedded_files_root(&d) {
        for (name, o) in name_tree_node(&d, tree).0 {
            let spec = as_dict(&d, o).unwrap();
            info.push_str(&format!(
                "{name}:{:?}:{:?}",
                file_spec_filename(&d, spec),
                get_name_as_string(&d, spec, b"AFRelationship")
            ));
        }
    }
    for pat in [
        r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[-+]\d\d:\d\d)",
        r"uuid:[0-9a-fA-F-]+",
        r"mustangproject|fakt-utils R[0-9a-zA-Z.-]+",
        r"_ \(via _\.org [0-9.]+\)",
    ] {
        info = regex::Regex::new(pat).unwrap().replace_all(&info, "_").into_owned();
    }
    info
}

const BASE: &[u8] = include_bytes!("../../../tools/feature-parity/base.xml");

#[test]
#[ignore = "requires Java-produced PDFs"]
fn cross_write() {
    use fakt_core::{facturx_pdf::*, pdf_save::*};
    let dir = work();
    let out = dir.join("rout");
    fs::create_dir_all(&out).unwrap();
    let xr = fs::read(dir.join("xr.xml")).unwrap();
    let edit = fs::read(dir.join("edit.xml")).unwrap();
    let mut differences = vec![];
    for line in fs::read_to_string(dir.join("writes.tsv")).unwrap().lines() {
        let (file, expected) = line.split_once('\t').unwrap();
        let java = dir.join("jout").join(file);
        let target = out.join(file);
        let source = dir.join("pdf").join(if file == "invalid.pdf" { "good.pdf" } else { file });
        if target.exists() {
            fs::remove_file(&target).unwrap();
        }
        let make = || -> fakt_core::Result<()> {
            let bytes = match file {
                "fx.pdf" => convert_to_facturx(BASE)?,
                "zug.pdf" => convert_to_zugferd_xrechnung(&xr)?,
                "ubl.pdf" => convert_to_facturx(&xr)?,
                "anon.pdf" => anonymize_to_facturx(BASE)?.bytes,
                "unsigned.pdf" => {
                    return save_unsigned_facturx_copy(
                        &dir.join("pdf/s01_signature.pdf"),
                        &edit,
                        &target,
                        SaveOptions::STRICT,
                    )
                    .map(drop);
                }
                _ => {
                    fs::copy(&source, &target)?;
                    return overwrite_pdf(
                        &target,
                        if file == "invalid.pdf" { b"<bad/>" } else { &edit },
                        SaveOptions::STRICT,
                    )
                    .map(drop);
                }
            };
            fs::write(&target, bytes)?;
            Ok(())
        };
        if let Err(e) = make() {
            if target.exists() {
                assert_eq!(fs::read(&source).unwrap(), fs::read(&target).unwrap());
                fs::remove_file(&target).unwrap();
            }
            if expected != "refused" {
                differences.push(format!("{file} refused {e}"));
            }
            continue;
        }
        if expected == "refused" {
            differences.push(format!("{file} accepted"));
            continue;
        }
        let embedded = fs::read(java.with_extension("xml")).unwrap();
        for p in [&target, &java] {
            let codes = findings(p);
            if codes != expected {
                differences.push(format!("{} {codes} vs {expected}", p.display()));
            }
            let xml = pdf::extract_primary_xml(p).unwrap();
            if xml != embedded {
                differences.push(format!("{} XML", p.display()));
            }
            if !matches!(file, "fx.pdf" | "zug.pdf" | "ubl.pdf" | "anon.pdf") && xml != edit {
                differences.push(format!("{file} edited bytes"));
            }
            if file == "anon.pdf" {
                let meta = metadata(p);
                let contents = String::from_utf8(xml).unwrap();
                for key in PERSONAL {
                    assert!(!meta.contains(key) && !contents.contains(key), "{key} in {}", p.display());
                }
            }
            fs::write(p.with_extension("meta"), metadata(p)).unwrap();
        }
        if metadata(&target) != metadata(&java) {
            differences.push(format!("{file} metadata"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
#[ignore = "exports the conversion corpus"]
fn export_business() {
    let dir = work().join("business");
    fs::create_dir_all(&dir).unwrap();
    let date = Date::new(2026, 12, 8);
    for &country in Country::ALL {
        for &format in country.formats() {
            for credit in [false, true] {
                let invoice = TestInvoice::new(
                    country,
                    format,
                    processes(country, format, credit)[0],
                    credit,
                    "DOC-831",
                    date,
                    "DOC-17",
                    date,
                    country.sample_lines(),
                    vec![],
                )
                .unwrap();
                fs::write(
                    dir.join(format!("sample-{country:?}-{format:?}-{credit}.xml")),
                    invoice.to_ubl(),
                )
                .unwrap();
            }
        }
    }
}

// Compare expanded names, sibling order, each text and attribute, including
// whitespace in leaf values. Ignore prefix choice and pretty-print indentation.
fn values(xml: &[u8]) -> Vec<String> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(xml).unwrap()).unwrap();
    let mut out = vec![];
    for n in doc.descendants() {
        match n {
            n if n.is_element() => {
                out.push(format!("{}:{:?}", n.ancestors().count(), n.tag_name()));
                let mut attrs: Vec<_> = n
                    .attributes()
                    .map(|a| format!("@{:?}:{}={:?}", a.namespace(), a.name(), a.value()))
                    .collect();
                attrs.sort();
                out.extend(attrs);
            }
            n if n.is_text() => {
                if !n.text().unwrap().trim().is_empty() || !n.parent().unwrap().children().any(|c| c.is_element()) {
                    out.push(format!("{:?}", n.text().unwrap()));
                }
            }
            _ => {}
        }
    }
    out
}

#[test]
#[ignore = "requires the conversion probe"]
fn compare_conversion() {
    use fakt_core::convert::*;
    let mut diffs = vec![];
    let mut extra = vec![];
    for (group, converted_count, refused_count) in [("business", 523, 251), ("reverse", 521, 2), ("variants", 510, 10)] {
        let mut same = 0;
        let mut refused = 0;
        let mut exact = 0;
        for row in fs::read_to_string(work().join(format!("{group}.tsv"))).unwrap().lines() {
            let f: Vec<_> = row.split('\t').collect();
            let path = work().join(group).join(f[0]);
            let source = fs::read(&path).unwrap();
            let result = if f[1] == "ubl" {
                convert_ubl_to_cii_content(&path, &source).map(|x| x.xml)
            } else {
                convert_cii_to_ubl_content(&path, &source).map(|x| x.xml)
            };
            let id = format!("{group}/{}", f[0]);
            if f[2] == "refused" {
                if result.is_ok() {
                    diffs.push(format!("{id} Rust accepted"));
                }
                refused += 1;
                continue;
            }
            let Ok(xml) = result else {
                diffs.push(format!("{id} Rust refused"));
                continue;
            };
            let expected = fs::read(path.with_extension("xml.java")).unwrap();
            let lost = loss::content_lost_by_conversion(&source, &xml).unwrap().join("\n");
            let java_loss = fs::read_to_string(path.with_extension("xml.loss")).unwrap();
            if xml == expected {
                exact += 1;
            }
            let a = values(&xml);
            let b = values(&expected);
            let added = lost
                .strip_prefix(&java_loss)
                .filter(|s| s.is_empty() || java_loss.is_empty() || s.starts_with('\n'));
            if let Some(s) = added.filter(|s| !s.is_empty()) {
                extra.push(format!("{id}\t{}", s.trim_start().replace('\n', "|")));
            }
            if a != b || added.is_none() {
                fs::write(path.with_extension("xml.rust"), xml).unwrap();
                fs::write(path.with_extension("xml.rloss"), &lost).unwrap();
                let change = a.iter().zip(&b).find(|(x, y)| x != y);
                diffs.push(format!("{id} {change:?} loss differs {}", lost != java_loss));
            } else {
                same += 1;
            }
        }
        println!("{group}: {same} equal ({exact} bytes), {refused} Java refusals");
        if diffs.is_empty() {
            assert_eq!((same, refused), (converted_count, refused_count), "{group} coverage changed");
            assert_eq!(exact, same, "{group} serialization changed");
        }
    }
    fs::write(work().join("extra.tsv"), extra.join("\n")).unwrap();
    assert_eq!(
        extra.join("\n"),
        include_str!("../../../tools/feature-parity/extra.tsv")
            .trim_end()
            .replace("\r\n", "\n")
    );
    fs::write(work().join("differences.txt"), diffs.join("\n")).unwrap();
    assert!(
        diffs.is_empty(),
        "{} differences {:?}",
        diffs.len(),
        &diffs[..diffs.len().min(8)]
    );
}

#[test]
fn conversion_preserves_java_precision_and_warns_about_unmapped_qualifiers() {
    use fakt_core::convert::*;
    let full = include_str!("data/complete-ubl-invoice.xml").replace("\r\n", "\n");
    let precise = full.replace("501.01", "99999999999999999999.12345678901234567890");
    let convert = |text: &str| {
        convert_ubl_to_cii_content(Path::new("invoice.xml"), text.as_bytes())
            .unwrap()
            .xml
    };
    let cii = convert(&precise);
    assert_eq!(
        values(&cii),
        values(include_bytes!("../../../tools/feature-parity/precise-cii.xml"))
    );
    let ubl = convert_cii_to_ubl_content(Path::new("invoice.xml"), &cii).unwrap().xml;
    assert_eq!(
        values(&ubl),
        values(include_bytes!("../../../tools/feature-parity/precise-ubl.xml"))
    );
    for (from, to, missing) in [
        (
            "schemeID=\"0060\"",
            "schemeID=\"0060\" schemeAgencyID=\"AGENCY998\"",
            "AGENCY998",
        ),
        ("currencyID=\"EUR\">11.11", "currencyID=\"USD\">11.11", "USD"),
        (">VAT<", ">OTHER_TAX<", "OTHER_TAX"),
    ] {
        let source = full.replacen(from, to, 1);
        let lost = loss::content_lost_by_conversion(source.as_bytes(), &convert(&source)).unwrap();
        assert!(lost.iter().any(|s| s.contains(missing)), "{lost:?}");
    }
}

const PERSONAL: &[&str] = &[
    "PRIV",
    "UFJJVnNlY3JldA==",
    "Ateliers Dupont",
    "Boulangerie Moreau",
    "rue des Lilas",
    "Claire Martin",
    "Jean Moreau",
    "claire.martin",
    "784301772",
    "FR32123456789",
    "FR7630006000011234567890189",
    "PO-778899",
    "INV-2026-0042",
];
#[test]
#[ignore = "requires the redaction probe"]
fn compare_redaction() {
    let mut report = vec![];
    let mut leaks = vec![];
    for row in fs::read_to_string(work().join("redact.tsv")).unwrap().lines() {
        let (file, _) = row.split_once('\t').unwrap();
        let path = work().join("redact").join(file);
        let result = fakt_core::anonymize::anonymize_xml(&fs::read(&path).unwrap());
        let java = if row.ends_with("refused") {
            None
        } else {
            Some(fs::read_to_string(path.with_extension("xml.java")).unwrap())
        };
        let is_told = result.as_ref().is_ok_and(|x| !x.review.is_empty());
        let rust = result.ok().map(|x| String::from_utf8(x.bytes).unwrap());
        if let Some(s) = &rust {
            fs::write(path.with_extension("xml.rust"), s).unwrap();
            let account_and_line_data = [
                "TESTBIC",
                "DE111122",
                "FR1397",
                "MANDATE-4",
                "ACCOUNT-83",
                "card-1234",
                "sepa-creditor",
                "seller-legalform",
                "item-buyer",
                "item-seller",
                "order-line",
                "line-id",
                "FR55987654321",
                "98765432100017",
                "+33 4 72 00 00 00",
                "Livraison au quai",
                "Lyon",
                "69003",
            ];
            // What stays is told to the user.
            if !is_told && PERSONAL.iter().chain(&account_and_line_data).any(|key| s.contains(key)) {
                leaks.push(file.to_owned());
            }
        }
        let outcome = if rust == java {
            "same"
        } else if rust.is_none() {
            "refused"
        } else if java
            .as_ref()
            .is_some_and(|s| values(s.as_bytes()) == values(rust.as_ref().unwrap().as_bytes()))
        {
            "same values"
        } else {
            "changed"
        };
        let exposed = java.as_ref().is_some_and(|s| PERSONAL.iter().any(|key| s.contains(key)));
        report.push(format!("{file}\t{outcome}{}\t{exposed}", if is_told { ", told" } else { "" }));
    }
    fs::write(work().join("redaction.tsv"), report.join("\n")).unwrap();
    assert!(leaks.is_empty(), "{leaks:?}");
    assert_eq!(
        report.join("\n"),
        include_str!("../../../tools/feature-parity/redaction.tsv")
            .trim_end()
            .replace("\r\n", "\n")
    );
}

#[test]
fn personal_data_in_metadata_or_longer_strings_goes_or_is_told() {
    for source in [include_str!("data/anonymize-ubl.xml"), include_str!("data/anonymize-cii.xml")] {
        for case in [
            source.replace("Consulting service", "Project ATELIERS DUPONT SARL, Paris"),
            source.replace("Consulting service", "Account FR7630006000011234567890189 / EUR"),
            source.replace("schemeID=\"0002\"", "schemeID=\"0002\" schemeURI=\"https://PRIV.example/\""),
            source.replace("Consulting service", "Service<!--PRIV--><?info PRIV?>"),
            source.replace("Consulting service", "<x:Client xmlns:x=\"urn:custom\">PRIV</x:Client>"),
        ] {
            let copy = fakt_core::anonymize::anonymize_xml(case.as_bytes()).unwrap();
            let output = String::from_utf8(copy.bytes).unwrap().to_uppercase();
            let stays = PERSONAL.iter().any(|key| output.contains(&key.to_uppercase()));
            assert_eq!(stays, !copy.review.is_empty(), "{:?}", copy.review);
        }
    }
    let src = include_str!("data/anonymize-ubl.xml").replace("<cbc:ID>1</cbc:ID>", "<cbc:ID>INV-2026-0042</cbc:ID>");
    let copy = fakt_core::anonymize::anonymize_xml(src.as_bytes()).unwrap();
    assert!(copy.review.is_empty() && !String::from_utf8(copy.bytes).unwrap().contains("INV-2026-0042"));
}

// Fast regression subset using the Java-generated fixtures, without a JVM.
#[test]
fn java_pdf_regressions() {
    use fakt_core::pdf_save::{SaveOptions, overwrite_pdf};
    // Java's answers are those of the rules before 2027-01-04.
    // SAFETY: the other tests that are not ignored do not depend on the day.
    unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, "2026-12-24") };
    let golden = include_str!("../../../tools/feature-parity/pdf.tsv");
    let dir = work().join(format!("regressions-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let check = |name: &str, bytes: &[u8]| {
        let path = dir.join(format!("{name}.pdf"));
        fs::write(&path, bytes).unwrap();
        let expected = golden
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}.pdf\t")))
            .unwrap();
        assert_eq!(findings(&path), expected, "{name}");
        if matches!(name, "encrypted" | "ToUnicode") {
            assert!(overwrite_pdf(&path, BASE, SaveOptions::STRICT).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::remove_file(path).unwrap();
    };
    let good = include_bytes!("../../../tools/feature-parity/good.pdf");
    check("good", good);
    check("encrypted", include_bytes!("../../../tools/feature-parity/encrypted.pdf"));
    mutants(good, |name, bytes| check(name, &bytes));
    fs::remove_dir(dir).unwrap();
}
