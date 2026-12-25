//! What Java's XML parser takes and refuses, from tools/rule-parity (written by Parsing.java, never by this test).
use fakt_core::xml::{ByteOrderMark, XmlDocument};

fn table(name: &str) -> Vec<Vec<String>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/rule-parity").join(name);
    std::fs::read_to_string(path).unwrap().lines().map(|l| l.split('\t').map(String::from).collect()).collect()
}

fn unescape(text: &str) -> Vec<u8> {
    let (bytes, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// The text of the root element, or nothing when the document is refused.
fn parse(bytes: &[u8]) -> Option<String> {
    let parsed = XmlDocument::parse(bytes).ok()?;
    Some(parsed.doc().root_element().descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect())
}

/// Where Rust reads or refuses on purpose what Java reads in another way. It never takes what Java refuses.
const KNOWN: [&str; 14] = [
    // Tables no invoice is written in. Rust refuses them, and says to save the file as UTF-8.
    "table-IBM850",
    "table-CESU-8",
    "table-MACROMAN",
    // After the mark of UTF-8, Java goes on in the encoding declared and garbles the letters.
    "mark8-wide-ISO-8859-1",
    "mark8-wide-windows-1252",
    // Java replaces the bytes windows-1252 does not have. Rust keeps them, so that saving writes them back.
    "bytes-windows-1252-F4908080",
    "bytes-windows-1252-81",
    // An element of the namespace of "xml:lang". No format has one.
    "namespace-22",
    // The line breaks and control characters that only XML 1.1 has.
    "one-one-3",
    "one-one-10",
    "one-one-14",
    "one-one-15",
    "one-one-16",
    "one-one-17",
];

#[test]
fn rare_forms_java_takes() {
    let long = format!("<?xml version=\"1.1\"{}encoding=\"windows-1252\"?><a>", " ".repeat(300));
    assert_eq!(parse(&[long.as_bytes(), b"\xC2\x80</a>"].concat()).as_deref(), Some("\u{c2}\u{20ac}"));
    for break_ in ['\u{85}', '\u{2028}'] {
        assert!(parse(format!("<?xml version=\"1.1\"?><?note{break_}delivery?><a>x</a>").as_bytes()).is_some());
    }
    assert_eq!(parse(b"<?xml version=\"1.0\" encoding=\"ISO_8859-1\"?><a>\xE9</a>").as_deref(), Some("\u{e9}"));
}

#[test]
fn documents() {
    let mut wrong = Vec::new();
    for row in table("parsing.tsv") {
        let (id, java, rust) = (&row[0], (row[2] == "ok").then(|| String::from_utf8(unescape(&row[3])).unwrap()), parse(&unescape(&row[1])));
        assert!(java.is_some() || rust.is_none() || !KNOWN.contains(&id.as_str()), "{id}");
        // These differ in the letters read only, never in whether the file is taken.
        if id.starts_with("mark8-") || id.starts_with("bytes-") {
            assert_eq!(java.is_some(), rust.is_some(), "{id}");
        }
        if java != rust && !KNOWN.contains(&id.as_str()) {
            wrong.push(format!("{id}\t{}\n\tJava {java:?}\tRust {rust:?}", &row[1]));
        }
    }
    assert!(wrong.is_empty(), "{} differences\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn encoding_names() {
    let mut wrong = Vec::new();
    for row in table("encodings.tsv") {
        for name in [row[0].clone(), row[0].to_lowercase()] {
            let xml = format!("<?xml version=\"1.0\" encoding=\"{name}\"?><a>x</a>");
            let wide = |bytes: fn(u16) -> [u8; 2]| format!("\u{feff}{xml}").encode_utf16().flat_map(bytes).collect::<Vec<u8>>();
            let files = [xml.clone().into_bytes(), format!("\u{feff}{xml}").into_bytes(), wide(u16::to_le_bytes), wide(u16::to_be_bytes)];
            for (java, file) in row[1..].iter().zip(files) {
                // Two of them have other letters in place of the ASCII ones, so no invoice is valid in them.
                let java = java == "ok";
                if parse(&file).is_some() != java {
                    wrong.push(format!("{name}: Java {java}, {:?}", ByteOrderMark::of(&file)));
                }
            }
            // A byte that ASCII and UTF-8 do not have. Java replaces what other encodings do not have, Rust refuses it.
            let file = [xml.replace("x</a>", "").as_bytes(), b"\xE9</a>"].concat();
            if row[5] == "refused" && parse(&file).is_some() {
                wrong.push(format!("{name}: accepts E9"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} differences\n{}", wrong.len(), wrong.join("\n"));
}
