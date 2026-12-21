//! `cargo run -p fakt-xpath --example xp -- <file.xml> <expr> [prefix=uri ...]`
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&a[0]).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let mut ns = fakt_xpath::Namespaces::new();
    for b in &a[2..] {
        let (p, u) = b.split_once('=').unwrap();
        ns.bind(p, u);
    }
    match fakt_xpath::evaluate(&doc, &a[1], &ns) {
        Ok(v) => {
            for i in v {
                println!("{}", i.string_value().chars().take(200).collect::<String>());
            }
        }
        Err(e) => println!("ERROR {e}"),
    }
}
