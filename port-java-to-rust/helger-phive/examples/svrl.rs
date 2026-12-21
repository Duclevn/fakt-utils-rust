//! `cargo run -p helger-phive --example svrl -- <rules.xslt> <invoice.xml|dir> [outdir]`
//! Prints findings as tab-separated lines: kind, id, flag, location, text.
use std::path::Path;
use std::time::Instant;

fn line(f: &helger_phive::SvrlFinding) -> String {
    format!(
        "{:?}\t{}\t{}\t{}\t{}",
        f.kind,
        f.id.as_deref().unwrap_or(""),
        f.flag.as_deref().unwrap_or(""),
        f.location,
        f.text.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

fn run(rules: &helger_phive::CompiledSchematron, file: &Path) -> String {
    let xml = std::fs::read_to_string(file).expect("read invoice");
    let doc = match roxmltree::Document::parse(&xml) {
        Ok(d) => d,
        Err(e) => return format!("PARSE-ERROR\t{e}\n"),
    };
    match rules.validate(&doc, "") {
        Ok(fs) => fs.iter().map(|f| line(f) + "\n").collect(),
        Err(e) => format!("RUN-ERROR\t{e}\n"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let xslt = std::fs::read_to_string(&args[0]).expect("read rules");
    let t0 = Instant::now();
    let dir = Path::new(&args[0]).parent().unwrap().to_path_buf();
    let rules = helger_phive::CompiledSchematron::load_with_resolver(&xslt, &|n| std::fs::read_to_string(dir.join(n)).ok())
        .unwrap_or_else(|e| panic!("load: {e}"));
    let t1 = Instant::now();
    let input = Path::new(&args[1]);
    if input.is_dir() {
        let out = Path::new(&args[2]);
        std::fs::create_dir_all(out).unwrap();
        let mut n = 0;
        let mut files: Vec<_> = std::fs::read_dir(input).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for f in files {
            let res = run(&rules, &f);
            std::fs::write(out.join(f.file_name().unwrap()).with_extension("tsv"), res).unwrap();
            n += 1;
        }
        eprintln!("{n} files; load {:?}, run {:?}", t1 - t0, t1.elapsed());
    } else {
        print!("{}", run(&rules, input));
        eprintln!("load {:?}, run {:?}", t1 - t0, t1.elapsed());
    }
}
