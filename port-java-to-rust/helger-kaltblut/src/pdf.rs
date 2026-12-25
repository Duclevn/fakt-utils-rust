//! Reading a PDF with lopdf the way Kaltblut reads it with PDFBox: objects, text strings, name
//! trees, file specifications and decoded streams.

use lopdf::{Dictionary, Document, Object, Stream};

/// Follows references (at most a few levels, against loops).
pub fn resolve<'a>(doc: &'a Document, mut o: &'a Object) -> &'a Object {
    for _ in 0..16 {
        match o {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(next) => o = next,
                Err(_) => return &Object::Null,
            },
            _ => return o,
        }
    }
    &Object::Null
}

pub fn dict_get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o)).filter(|o| !matches!(o, Object::Null))
}

pub fn as_dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match resolve(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub fn as_stream<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Stream> {
    match resolve(doc, o) {
        Object::Stream(s) => Some(s),
        _ => None,
    }
}

pub fn as_array<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Vec<Object>> {
    match resolve(doc, o) {
        Object::Array(a) => Some(a),
        _ => None,
    }
}

/// PDFBox `COSDictionary.getString`: the value if it is a string, decoded as a PDF text string.
pub fn get_string(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    match dict_get(doc, d, key)? {
        Object::String(b, _) => Some(text_string(b)),
        _ => None,
    }
}

/// PDFBox `getNameAsString`: a name, or a string.
pub fn get_name_as_string(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    match dict_get(doc, d, key)? {
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        Object::String(b, _) => Some(text_string(b)),
        _ => None,
    }
}

/// A PDF text string: UTF-16 with a byte order mark, UTF-8 with one, or PDFDocEncoding.
pub fn text_string(b: &[u8]) -> String {
    if b.len() >= 2 && (b[0] == 0xFE && b[1] == 0xFF || b[0] == 0xFF && b[1] == 0xFE) {
        let be = b[0] == 0xFE;
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| {
                let (x, y) = (c[0], *c.get(1).unwrap_or(&0));
                if be { u16::from_be_bytes([x, y]) } else { u16::from_le_bytes([x, y]) }
            })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = b.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    b.iter().map(|&c| pdf_doc_char(c)).collect()
}

fn pdf_doc_char(c: u8) -> char {
    const HIGH: [char; 32] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž',
        'ı', 'ł', 'œ', 'š', 'ž', '\u{FFFD}',
    ];
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    match c {
        0x18..=0x1F => LOW[(c - 0x18) as usize],
        0x80..=0x9F => HIGH[(c - 0x80) as usize],
        0xA0 => '€',
        _ => c as char,
    }
}

/// No stream of an invoice comes near this. A small file that unpacks to more is made to use up the memory.
pub const MAX_DECODED: usize = 256 << 20;

/// A stream's content with its filters applied.
pub fn decoded(stream: &Stream) -> Result<Vec<u8>, String> {
    if stream.dict.get(b"Filter").is_err() {
        return Ok(stream.content.clone());
    }
    stream.decompressed_content_with_limit(MAX_DECODED).map_err(|e| e.to_string())
}

/// The nodes of a name tree in their order. One that is its own kid, or that of many, comes once.
pub fn name_tree_nodes<'a>(doc: &'a Document, root: &'a Dictionary) -> Vec<&'a Dictionary> {
    let (mut nodes, mut waiting, mut seen) = (vec![], vec![root], std::collections::HashSet::new());
    while let Some(node) = waiting.pop() {
        if seen.insert(std::ptr::from_ref(node)) {
            waiting.extend(name_tree_node(doc, node).1.into_iter().rev());
            nodes.push(node);
        }
    }
    nodes
}

/// `PDEmbeddedFilesNameTreeNode.getNames ()`: the file specifications of one node by their names, or the error PDFBox
/// ends with at a name that is no string and a value that is no dictionary. The last of the same name takes the
/// place of the first.
pub fn embedded_file_names<'a>(doc: &'a Document, node: &'a Dictionary) -> Result<Vec<(String, &'a Object)>, String> {
    let mut names: Vec<(String, &Object)> = Vec::new();
    let Some(entries) = dict_get(doc, node, b"Names").and_then(|o| as_array(doc, o)) else { return Ok(names) };
    for (i, pair) in entries.chunks_exact(2).enumerate() {
        let Object::String(key, _) = resolve(doc, &pair[0]) else {
            return Err(format!("Expected string, found {:?} in name tree at index {}", resolve(doc, &pair[0]), 2 * i));
        };
        if as_dict(doc, &pair[1]).is_none() && !matches!(resolve(doc, &pair[1]), Object::Null) {
            return Err(format!("dictionary expected here, but got {:?}", resolve(doc, &pair[1])));
        }
        let key = text_string(key);
        match names.iter_mut().find(|(name, _)| *name == key) {
            Some(known) => known.1 = &pair[1],
            None => names.push((key, &pair[1])),
        }
    }
    Ok(names)
}

/// The entries of a name tree node (`/Names`) in their order, and its kids.
pub fn name_tree_node<'a>(doc: &'a Document, node: &'a Dictionary) -> (Vec<(String, &'a Object)>, Vec<&'a Dictionary>) {
    let mut names = Vec::new();
    if let Some(arr) = dict_get(doc, node, b"Names").and_then(|o| as_array(doc, o)) {
        for pair in arr.chunks(2) {
            if let [k, v] = pair
                && let Object::String(b, _) = resolve(doc, k)
            {
                names.push((text_string(b), v));
            }
        }
    }
    let kids = dict_get(doc, node, b"Kids")
        .and_then(|o| as_array(doc, o))
        .map(|a| a.iter().filter_map(|k| as_dict(doc, k)).collect())
        .unwrap_or_default();
    (names, kids)
}

/// The /Names/EmbeddedFiles tree's root of the catalog.
pub fn embedded_files_root<'a>(doc: &'a Document) -> Option<&'a Dictionary> {
    let cat = doc.catalog().ok()?;
    let names = dict_get(doc, cat, b"Names").and_then(|o| as_dict(doc, o))?;
    dict_get(doc, names, b"EmbeddedFiles").and_then(|o| as_dict(doc, o))
}

/// PDFBox `PDComplexFileSpecification.getFilename`: /UF, /F, /DOS, /Mac, /Unix.
pub fn file_spec_filename(doc: &Document, spec: &Dictionary) -> Option<String> {
    [b"UF".as_slice(), b"F", b"DOS", b"Mac", b"Unix"].iter().find_map(|k| get_string(doc, spec, k))
}

/// The embedded file stream of a file specification: EF /UF, /F, /DOS, /Mac, /Unix.
pub fn embedded_file<'a>(doc: &'a Document, spec: &'a Dictionary, keys: &[&[u8]]) -> Option<&'a Stream> {
    let ef = dict_get(doc, spec, b"EF").and_then(|o| as_dict(doc, o))?;
    keys.iter().find_map(|k| dict_get(doc, ef, k).and_then(|o| as_stream(doc, o)))
}

/// PDFBox `getNumberOfPages`: the /Count of the page tree root.
pub fn page_count(doc: &Document) -> usize {
    doc.catalog()
        .ok()
        .and_then(|c| dict_get(doc, c, b"Pages"))
        .and_then(|p| as_dict(doc, p))
        .and_then(|p| dict_get(doc, p, b"Count"))
        .and_then(|c| c.as_i64().ok())
        .map(|c| c.max(0) as usize)
        .unwrap_or(0)
}
