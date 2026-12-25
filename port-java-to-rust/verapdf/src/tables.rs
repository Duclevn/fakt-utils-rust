//! The encodings, glyph names and character collections veraPDF has built in (`data/fonts.tsv`).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

type Names = Vec<&'static str>;

pub struct Tables {
    lists: HashMap<&'static str, Names>,
    /// `AdobeGlyphList`.
    pub glyphs: HashMap<&'static str, String>,
    /// `MAC_OS_ROMAN_ENCODING_MAP`.
    pub mac_codes: HashMap<&'static str, i32>,
    symbols: HashSet<&'static str>,
    /// The fonts that need not be embedded elsewhere, with their encoding.
    pub standard: HashMap<&'static str, &'static str>,
    collections: HashMap<&'static str, [(&'static str, &'static str, i64); 2]>,
    pub cff_standard: Vec<usize>,
    pub cff_expert: Vec<usize>,
}

pub const NOTDEF: &str = ".notdef";

pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables {
            lists: HashMap::new(),
            glyphs: HashMap::new(),
            mac_codes: HashMap::new(),
            symbols: HashSet::new(),
            standard: HashMap::new(),
            collections: HashMap::new(),
            cff_standard: Vec::new(),
            cff_expert: Vec::new(),
        };
        for line in include_str!("../data/fonts.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let numbers = || f[1].split(' ').filter_map(|n| n.parse().ok()).collect();
            match f[0] {
                "glyph" => {
                    let mut words = f[1].split(' ');
                    let name = words.next().unwrap_or_default();
                    let text = words.filter_map(|w| char::from_u32(u32::from_str_radix(w, 16).ok()?)).collect();
                    t.glyphs.insert(name, text);
                }
                "standard" => {
                    t.standard.insert(f[1], f[2]);
                }
                "collection" => {
                    let info = |i: usize| (f[i], f[i + 1], f[i + 2].parse().unwrap_or(0));
                    t.collections.insert(f[1], [info(2), info(5)]);
                }
                "ZapfDingbats" | "SymbolSet" => t.symbols.extend(f[1].split(' ')),
                "t.MAC_OS_ROMAN_ENCODING_MAP" => {
                    let pairs = f[1].split(' ').filter_map(|p| p.split_once('='));
                    t.mac_codes = pairs.filter_map(|(n, c)| Some((n, c.parse().ok()?))).collect();
                }
                "c.STANDARD_ENCODING" => t.cff_standard = numbers(),
                "c.EXPERT_ENCODING" => t.cff_expert = numbers(),
                name => {
                    t.lists.insert(name, f[1].split(' ').collect());
                }
            }
        }
        t
    })
}

impl Tables {
    pub fn list(&self, name: &str) -> &[&'static str] {
        self.lists.get(name).map_or(&[], |l| l)
    }

    /// An encoding by its name in a PDF file. An unknown one is empty.
    pub fn encoding(&self, name: &str) -> &[&'static str] {
        match name {
            "MacRomanEncoding" => self.list("t.MAC_ROMAN_ENCODING"),
            "MacExpertEncoding" => self.list("t.MAC_EXPERT_ENCODING"),
            "WinAnsiEncoding" => self.list("t.WIN_ANSI_ENCODING"),
            _ => &[],
        }
    }

    /// Whether a glyph of that name is one of Symbol or ZapfDingbats.
    pub fn is_symbol(&self, glyph: &str) -> bool {
        self.symbols.contains(glyph)
    }

    /// `CharacterCollections`: registry, ordering and supplement of a predefined character map.
    pub fn collection(&self, cmap: &str, flavour: &str) -> Option<(&'static str, &'static str, i64)> {
        self.collections.get(cmap).map(|c| c[usize::from(flavour.starts_with('4'))])
    }
}
