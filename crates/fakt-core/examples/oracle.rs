//! Reads `command<TAB>input<TAB>output[<TAB>language]` lines and writes what the core returns, in the format of
//! `tools/java-oracle/Oracle.java`, so the two can be compared file by file.

use std::io::BufRead;

fn test_inv_all(dir: &str) -> Result<String, String> {
    use fakt_core::date::Date;
    use fakt_core::test_invoice::*;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let d = |s: &str| s.parse::<fakt_core::decimal::Decimal>().unwrap();
    let mut log = String::new();
    for &c in Country::ALL {
        for &f in c.formats() {
            for cn in [false, true] {
                for p in processes(c, f, cn) {
                    for variant in 0..3 {
                        let rates = c.vat_rates();
                        let mut lines = c.sample_lines();
                        let mut adj = Vec::new();
                        let r = (|| -> fakt_core::Result<TestInvoice> {
                            if variant >= 1 {
                                adj.push(Adjustment::new(false, 0, d("12.5"), None)?);
                                adj.push(Adjustment::new(true, WHOLE_INVOICE, d("7.35"), Some(*rates.last().unwrap()))?);
                            }
                            if variant == 2 {
                                lines.push(Line::new("Odd & <item> \"q\"", d("1.125"), d("3.3333"), rates[1])?);
                                adj.push(Adjustment::new(false, WHOLE_INVOICE, d("1"), Some(rates[0]))?);
                                adj.push(Adjustment::new(true, 2, d("0.99"), None)?);
                            }
                            TestInvoice::new(
                                c,
                                f,
                                p,
                                cn,
                                &format!("TI-{variant}/A"),
                                Date::new(2026, 12, 8),
                                if cn { "ORIG-1" } else { "" },
                                if cn { Date::new(2026, 11, 2) } else { None },
                                lines.clone(),
                                adj.clone(),
                            )
                        })();
                        let name = format!("{}_{}_{}_{}_{}", c.java_name(), f.java_name(), p.java_name(), if cn { "CN" } else { "INV" }, variant);
                        match r {
                            Ok(t) => {
                                std::fs::write(format!("{dir}/{name}.xml"), t.to_xml()).map_err(|e| e.to_string())?;
                                log.push_str(&format!("{name} ok\n"));
                            }
                            Err(e) => log.push_str(&format!("{name} ERROR: {e}\n")),
                        }
                    }
                }
            }
        }
    }
    Ok(log)
}

/// The language of the pages, the fourth column of a line; English without it.
fn language(tag: Option<&&str>) -> fakt_core::visualize::Locale {
    use fakt_core::visualize::Locale;
    [Locale::Fr, Locale::De, Locale::Es, Locale::Nl].into_iter().find(|l| Some(&l.tag()) == tag).unwrap_or_default()
}

fn run(cmd: &str, input: &str, language: fakt_core::visualize::Locale) -> Result<String, String> {
    if cmd == "testinvall" {
        return test_inv_all(input);
    }
    let read = || std::fs::read(input).map_err(|e| e.to_string());
    match cmd {
        "pretty" => fakt_core::dom::pretty_print_xml(&read()?).map_err(|e| e.to_string()),
        "decode" => fakt_core::dom::reserialize(&read()?, false).map_err(|e| e.to_string()),
        "u2c" => fakt_core::convert::convert_ubl_to_cii_content(std::path::Path::new(input), &read()?)
            .map(|r| String::from_utf8_lossy(&r.xml).to_string())
            .map_err(|e| e.to_string()),
        "c2u" => fakt_core::convert::convert_cii_to_ubl_content(std::path::Path::new(input), &read()?)
            .map(|r| String::from_utf8_lossy(&r.xml).to_string())
            .map_err(|e| e.to_string()),
        "vissub" => fakt_core::visualize::markdown_for_oracle(&read()?, language).map_err(|e| e.to_string()),
        "visast" => fakt_core::visualize::ast_for_oracle(&read()?, language).map_err(|e| e.to_string()),
        "anon" => fakt_core::anonymize::anonymize_xml(&read()?).map(|x| String::from_utf8_lossy(&x.bytes).to_string()).map_err(|e| e.to_string()),
        "pep" => {
            let xml = read()?;
            let mut out = String::new();
            let endpoints = fakt_core::peppol::find_endpoints(&xml).map_err(|e| e.to_string())?;
            for e in endpoints {
                out.push_str(&format!(
                    "{}|{}|{}|{}|{:?}|{}|{}\n",
                    e.party.label(),
                    e.address,
                    e.scheme,
                    e.scheme_name,
                    e.state,
                    e.participant_id.map(|p| p.display_value()).unwrap_or_default(),
                    e.message
                ));
            }
            let doctype = fakt_core::peppol::determine_document_type_identifier(&xml).map_err(|e| e.to_string())?;
            out.push_str(&format!("{doctype}\n"));
            out.push_str(&format!("{}\n", fakt_core::peppol::determine_process_identifier(&xml).map_err(|e| e.to_string())?));
            out.push_str(&fakt_core::peppol::format_document_type(&doctype));
            Ok(out)
        }
        "analyze" => {
            let a = fakt_core::analyze::analyze_xml(&read()?).map_err(|e| e.to_string())?;
            let m = &a.summary;
            let mut out = format!(
                "InvoiceSummary[invoiceId={}, typeCode={}, issueDate={}, sellerName={}, buyerName={}, currency={}, lineCount={}, taxTotal={}, grandTotal={}, duePayable={}, guidelineId={}, syntaxId={}, profileName={}, vesId={}]\n",
                m.invoice_id,
                m.type_code,
                m.issue_date,
                m.seller_name,
                m.buyer_name,
                m.currency,
                m.line_count,
                m.tax_total,
                m.grand_total,
                m.due_payable,
                m.guideline_id,
                m.syntax_id,
                m.profile_name,
                m.ves_id
            );
            for e in &a.peppol_endpoints {
                let state = format!("{:?}", e.state);
                let mut java = String::new();
                for (i, c) in state.chars().enumerate() {
                    if c.is_uppercase() && i > 0 {
                        java.push('_');
                    }
                    java.push(c.to_ascii_uppercase());
                }
                out.push_str(&format!("{}|{}|{}|{java}\n", e.party.label(), e.address, e.scheme));
            }
            out.push_str(&format!("{}\n{} {} {}\n{}\n", a.peppol_document_type, a.cdar, a.cii, a.ubl, a.peppol_process));
            for d in &a.parties {
                out.push_str(&format!("{}|{}|{}|{}\n", format!("{:?}", d.party).to_uppercase(), d.vat_id, d.tax_registration_id, d.country_code));
            }
            Ok(out)
        }
        "u2closs" => {
            let src = read()?;
            let c = fakt_core::convert::convert_ubl_to_cii_content(std::path::Path::new(input), &src).map_err(|e| e.to_string())?;
            fakt_core::convert::loss::content_lost_by_conversion(&src, &c.xml).map(|l| l.join("\n")).map_err(|e| e.to_string())
        }
        "c2uloss" => {
            let src = read()?;
            let c = fakt_core::convert::convert_cii_to_ubl_content(std::path::Path::new(input), &src).map_err(|e| e.to_string())?;
            fakt_core::convert::loss::content_lost_by_conversion(&src, &c.xml).map(|l| l.join("\n")).map_err(|e| e.to_string())
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let p: Vec<&str> = line.split('\t').collect();
        if matches!(p[0], "vispdf" | "tofx" | "toxr" | "anonfx") {
            let f: fn(&[u8], fakt_core::visualize::Locale) -> fakt_core::Result<Vec<u8>> = match p[0] {
                "tofx" => fakt_core::facturx_pdf::convert_to_facturx_in,
                "toxr" => fakt_core::facturx_pdf::convert_to_zugferd_xrechnung_in,
                "anonfx" => |xml, locale| Ok(fakt_core::facturx_pdf::anonymize_to_facturx_in(xml, locale)?.bytes),
                _ => fakt_core::visualize::visualize_in,
            };
            match std::fs::read(p[1]).map_err(|e| e.to_string()).and_then(|x| f(&x, language(p.get(3))).map_err(|e| e.to_string())) {
                Ok(b) => std::fs::write(p[2], b).unwrap(),
                Err(e) => std::fs::write(p[2], format!("ERROR: {e}")).unwrap(),
            }
            continue;
        }
        let out = match run(p[0], p[1], language(p.get(3))) {
            Ok(s) => s,
            Err(e) => format!("ERROR: FacturxException: {e}"),
        };
        std::fs::write(p[2], out).unwrap();
    }
}
