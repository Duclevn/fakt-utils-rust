//! `unpack FOLDER`: writes the PDFs of tests/cases.bin, for `PdfA.java` to say what veraPDF finds in them.

use std::io::Read;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (now, rest) = self.0.split_at(n);
        self.0 = rest;
        now
    }

    fn number(&mut self) -> usize {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap()) as usize
    }
}

/// The names and the contents. A file is what is new in it, and copies from the ones before.
pub fn cases() -> Vec<(String, Vec<u8>)> {
    let mut packed = Vec::new();
    flate2::read::ZlibDecoder::new(&include_bytes!("../tests/cases.bin")[..]).read_to_end(&mut packed).unwrap();
    let mut from = Reader(&packed);
    let (mut all, mut out) = (Vec::<u8>::new(), Vec::new());
    for _ in 0..from.number() {
        let length = usize::from(from.bytes(1)[0]);
        let name = String::from_utf8(from.bytes(length).to_vec()).unwrap();
        let mut file = Vec::new();
        for _ in 0..from.number() {
            let length = from.number();
            file.extend_from_slice(from.bytes(length));
            let (at, count) = (from.number(), from.number());
            file.extend_from_slice(&all[at..at + count]);
        }
        all.extend_from_slice(&file);
        out.push((name, file));
    }
    out
}

#[allow(dead_code)]
fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, file) in cases() {
        std::fs::write(std::path::Path::new(&folder).join(name), file).unwrap();
    }
}
