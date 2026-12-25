//! The TrueType fonts installed on this computer, found by PostScript name as PDFBox's
//! `FileSystemFontProvider` and `FontMapperImpl` find them (`getTrueTypeFont`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Where a font is: its file, and for a collection the font's index in it.
#[derive(Debug, Clone)]
pub struct FontFile {
    pub path: PathBuf,
    pub collection: bool,
    pub index: u32,
}

fn font_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(windows) {
        let windir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        dirs.push(windir.join("FONTS"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = &home {
            dirs.push(h.join("Library/Fonts"));
        }
        for d in ["/Library/Fonts/", "/System/Library/Fonts/", "/Network/Library/Fonts/"] {
            dirs.push(PathBuf::from(d));
        }
    } else {
        if let Some(h) = &home {
            dirs.push(h.join(".fonts"));
        }
        for d in ["/usr/local/fonts", "/usr/local/share/fonts", "/usr/share/fonts", "/usr/X11R6/lib/X11/fonts", "/usr/share/X11/fonts"] {
            dirs.push(PathBuf::from(d));
        }
    }
    dirs
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if depth < 16 {
                walk(&p, out, depth + 1);
            }
        } else {
            out.push(p);
        }
    }
}

fn be16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}
fn be32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The table directory of the font at `offset` of `data`: tag to (offset, length).
pub fn tables(data: &[u8], offset: usize) -> Option<HashMap<[u8; 4], (usize, usize)>> {
    let n = be16(data, offset + 4)? as usize;
    let mut out = HashMap::new();
    for i in 0..n {
        let r = offset + 12 + i * 16;
        let tag: [u8; 4] = data.get(r..r + 4)?.try_into().ok()?;
        out.insert(tag, (be32(data, r + 8)? as usize, be32(data, r + 12)? as usize));
    }
    Some(out)
}

/// The PostScript name (name ID 6) of the font at `offset`.
pub fn postscript_name(data: &[u8], offset: usize) -> Option<String> {
    let t = tables(data, offset)?;
    let (o, _) = *t.get(b"name")?;
    let count = be16(data, o + 2)? as usize;
    let strings = o + be16(data, o + 4)? as usize;
    let mut found: Option<String> = None;
    for i in 0..count {
        let r = o + 6 + i * 12;
        let (platform, encoding, id) = (be16(data, r)?, be16(data, r + 2)?, be16(data, r + 6)?);
        if id != 6 {
            continue;
        }
        let (len, off) = (be16(data, r + 8)? as usize, be16(data, r + 10)? as usize);
        let raw = data.get(strings + off..strings + off + len)?;
        let s = if platform == 3 || platform == 0 {
            let u: Vec<u16> = raw.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u)
        } else {
            raw.iter().map(|&b| b as char).collect()
        };
        // PDFBox prefers the Windows Unicode name, then Mac Roman.
        if platform == 3 && encoding == 1 {
            return Some(s.trim().to_string());
        }
        found.get_or_insert(s.trim().to_string());
    }
    found
}

/// The lower-case name index of the installed TrueType fonts: later files replace earlier ones.
fn index() -> &'static HashMap<String, FontFile> {
    static INDEX: OnceLock<HashMap<String, FontFile>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut files = Vec::new();
        for d in font_dirs() {
            walk(&d, &mut files, 0);
        }
        let mut map = HashMap::new();
        for path in files {
            let lower = path.to_string_lossy().to_lowercase();
            let collection = lower.ends_with(".ttc") || lower.ends_with(".otc");
            if !(collection || lower.ends_with(".ttf") || lower.ends_with(".otf")) {
                continue;
            }
            let Ok(data) = std::fs::read(&path) else { continue };
            let offsets: Vec<usize> = if collection && data.starts_with(b"ttcf") {
                let n = be32(&data, 8).unwrap_or(0) as usize;
                (0..n.min(256)).filter_map(|i| be32(&data, 12 + i * 4).map(|o| o as usize)).collect()
            } else {
                vec![0]
            };
            for (number, off) in offsets.into_iter().enumerate() {
                let Some(t) = tables(&data, off) else { continue };
                // PostScript-flavoured OpenType is another format; a font without a head table is skipped.
                if t.contains_key(b"CFF ") || !t.contains_key(b"head") {
                    continue;
                }
                let Some(name) = postscript_name(&data, off) else { continue };
                if name.contains('|') {
                    continue;
                }
                let file = FontFile { path: path.clone(), collection, index: number as u32 };
                map.insert(name.to_lowercase(), file.clone());
                map.insert(name.replace('-', "").to_lowercase(), file);
            }
        }
        map
    })
}

fn substitutes(name: &str) -> &'static [&'static str] {
    match name.replace(' ', "").to_lowercase().as_str() {
        "courier" => &["CourierNew", "CourierNewPSMT", "LiberationMono", "NimbusMonL-Regu"],
        "courier-bold" => &["CourierNewPS-BoldMT", "CourierNew-Bold", "LiberationMono-Bold", "NimbusMonL-Bold"],
        "courier-oblique" => &["CourierNewPS-ItalicMT", "CourierNew-Italic", "LiberationMono-Italic", "NimbusMonL-ReguObli"],
        "courier-boldoblique" => &["CourierNewPS-BoldItalicMT", "CourierNew-BoldItalic", "LiberationMono-BoldItalic", "NimbusMonL-BoldObli"],
        "helvetica" => &["ArialMT", "Arial", "LiberationSans", "NimbusSanL-Regu"],
        "helvetica-bold" => &["Arial-BoldMT", "Arial-Bold", "LiberationSans-Bold", "NimbusSanL-Bold"],
        "helvetica-oblique" => &["Arial-ItalicMT", "Arial-Italic", "Helvetica-Italic", "LiberationSans-Italic", "NimbusSanL-ReguItal"],
        "helvetica-boldoblique" => &["Arial-BoldItalicMT", "Helvetica-BoldItalic", "LiberationSans-BoldItalic", "NimbusSanL-BoldItal"],
        "times-roman" => &["TimesNewRomanPSMT", "TimesNewRoman", "TimesNewRomanPS", "LiberationSerif", "NimbusRomNo9L-Regu"],
        "times-bold" => &["TimesNewRomanPS-BoldMT", "TimesNewRomanPS-Bold", "TimesNewRoman-Bold", "LiberationSerif-Bold", "NimbusRomNo9L-Medi"],
        "times-italic" => {
            &["TimesNewRomanPS-ItalicMT", "TimesNewRomanPS-Italic", "TimesNewRoman-Italic", "LiberationSerif-Italic", "NimbusRomNo9L-ReguItal"]
        }
        "times-bolditalic" => &[
            "TimesNewRomanPS-BoldItalicMT",
            "TimesNewRomanPS-BoldItalic",
            "TimesNewRoman-BoldItalic",
            "LiberationSerif-BoldItalic",
            "NimbusRomNo9L-MediItal",
        ],
        _ => &[],
    }
}

fn get(name: &str) -> Option<FontFile> {
    let name = match name.find('+') {
        Some(i) => &name[i + 1..],
        None => name,
    };
    index().get(&name.to_lowercase()).cloned()
}

/// `FontMapperImpl.findFont` for a TrueType font.
pub fn find(postscript_name: &str) -> Option<FontFile> {
    let named = get(postscript_name).or_else(|| get(&postscript_name.replace('-', "")));
    // A Mac has Helvetica, Times and Courier in collections, which cannot be embedded; Arial and its like can.
    // PDFBox gives up there.
    let of_collection = named.as_ref().is_some_and(|f| f.collection);
    if named.is_some() && !of_collection {
        return named;
    }
    for s in substitutes(postscript_name) {
        if let Some(f) = get(s).filter(|f| !(of_collection && f.collection)) {
            return Some(f);
        }
    }
    if named.is_some() {
        return named;
    }
    if let Some(f) = get(&postscript_name.replace(',', "-")) {
        return Some(f);
    }
    let mut name = postscript_name.to_string();
    if let Some(i) = name.find(',') {
        name.truncate(i);
        if let Some(f) = get(&name) {
            return Some(f);
        }
    }
    get(&format!("{name}-Regular"))
}

/// `FontMapperImpl.getFallbackFontName`: a standard font name from the descriptor's flags.
pub fn fallback_name(descriptor: Option<(&str, bool, bool, bool)>) -> String {
    let Some((name, fixed, serif, italic)) = descriptor else { return "Times-Roman".into() };
    let lower = name.to_lowercase();
    let bold = lower.contains("bold") || lower.contains("black") || lower.contains("heavy");
    let (base, bi, b, i, plain) = if fixed {
        ("Courier", "-BoldOblique", "-Bold", "-Oblique", "")
    } else if serif {
        ("Times", "-BoldItalic", "-Bold", "-Italic", "-Roman")
    } else {
        ("Helvetica", "-BoldOblique", "-Bold", "-Oblique", "")
    };
    let suffix = if bold && italic {
        bi
    } else if bold {
        b
    } else if italic {
        i
    } else {
        plain
    };
    format!("{base}{suffix}")
}
