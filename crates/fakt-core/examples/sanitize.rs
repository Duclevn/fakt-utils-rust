//! Runs `sanitize_pdf_for_reembedding` on pairs of files, one `IN<TAB>OUT` per line of standard
//! input, to compare with the Java `FacturxPdfRepairSupport` (tools/java-oracle).

fn main() {
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let pair: Vec<&str> = line.split('\t').collect();
        let r = lopdf::Document::load(&pair[0]).map_err(|e| e.to_string()).and_then(|mut doc| {
            fakt_core::pdf_repair::sanitize_pdf_for_reembedding(&mut doc).map_err(|e| e.to_string())?;
            doc.save(&pair[1]).map(|_| ()).map_err(|e| e.to_string())
        });
        if let Err(e) = r {
            eprintln!("{}: {e}", pair[0]);
        }
    }
}
