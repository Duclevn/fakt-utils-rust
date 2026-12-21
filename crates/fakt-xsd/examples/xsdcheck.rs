//! `xsdcheck <schema.xsd>... <docdir> <outdir>`: one file of errors (or VALID) per document.
fn walk(p: &std::path::Path) -> Vec<(String, String)> {
    vec![(p.display().to_string(), std::fs::read_to_string(p).unwrap())]
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = a.len() - 2;
    let mut sources = Vec::new();
    for s in &a[..n] {
        let p = std::path::Path::new(s);
        if p.is_dir() {
            for e in std::fs::read_dir(p).unwrap() {
                let f = e.unwrap().path();
                if f.extension().is_some_and(|x| x == "xsd") {
                    sources.extend(walk(&f));
                }
            }
        } else {
            sources.extend(walk(p));
        }
    }
    let t0 = std::time::Instant::now();
    let set = fakt_xsd::SchemaSet::from_sources(&sources).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{} schema documents loaded in {:?}", sources.len(), t0.elapsed());
    let out = std::path::Path::new(&a[n + 1]);
    std::fs::create_dir_all(out).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&a[n]).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let t1 = std::time::Instant::now();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let lines = match roxmltree::Document::parse_with_options(&text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }) {
            Err(e) => vec![format!("FATAL {e}")],
            Ok(doc) => {
                let errs = set.validate(&doc);
                if errs.is_empty() { vec!["VALID".to_string()] } else { errs.iter().map(|e| format!("{}:{}\t{}", e.line, e.column, e.message)).collect() }
            }
        };
        std::fs::write(out.join(f.file_name().unwrap()).with_extension("txt"), lines.join("\n") + "\n").unwrap();
    }
    eprintln!("validated in {:?}", t1.elapsed());
}
