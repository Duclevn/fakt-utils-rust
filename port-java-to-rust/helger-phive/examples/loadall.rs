//! Loads every `.xslt` under a directory and reports the ones that fail.
fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "xslt") {
            out.push(p);
        }
    }
}

fn main() {
    let mut files = Vec::new();
    for d in std::env::args().skip(1) {
        walk(std::path::Path::new(&d), &mut files);
    }
    files.sort();
    let mut bad = 0;
    for f in &files {
        let s = std::fs::read_to_string(f).unwrap();
        let dir = f.parent().unwrap().to_path_buf();
        if let Err(e) = helger_phive::CompiledSchematron::load_with_resolver(&s, &|n| std::fs::read_to_string(dir.join(n)).ok()) {
            bad += 1;
            println!("{}: {e}", f.display());
        }
    }
    println!("{} of {} stylesheets failed to load", bad, files.len());
}
