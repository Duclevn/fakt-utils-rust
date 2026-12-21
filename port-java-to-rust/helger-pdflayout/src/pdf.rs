//! Writes laid-out pages as a PDF, the way PDFBox does for ph-pdf-layout: TrueType fonts as
//! subset CID fonts with the identity encoding, compressed content, RGB images.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};

use crate::element::Canvas;
use crate::font::LoadedFont;
use crate::spec::{Color, FontSpec};

/// A raster image: RGB samples, three bytes a pixel, row by row.
#[derive(Debug, Clone)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The drawing of one page.
#[derive(Default)]
pub struct PageContent {
    ops: String,
    fonts: BTreeSet<usize>,
    images: BTreeSet<usize>,
    links: Vec<(String, [f32; 4])>,
    glyphs: BTreeMap<usize, BTreeSet<(u16, u32)>>,
}

/// A canvas that writes PDF content operators.
pub struct PdfCanvas<'a> {
    fonts: &'a [LoadedFont],
    page: PageContent,
}

fn num(out: &mut String, v: f32) {
    if v == v.trunc() && v.abs() < 1e9 {
        let _ = write!(out, "{}", v as i64);
        return;
    }
    let mut s = format!("{:.5}", v);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    out.push_str(&s);
}

fn color_op(out: &mut String, c: Color, op: &str) {
    for v in [c.r, c.g, c.b] {
        num(out, v as f32 / 255f32);
        out.push(' ');
    }
    out.push_str(op);
    out.push('\n');
}

impl<'a> PdfCanvas<'a> {
    pub fn new(fonts: &'a [LoadedFont]) -> Self {
        PdfCanvas { fonts, page: PageContent::default() }
    }
    pub fn finish(self) -> PageContent {
        self.page
    }
    fn nums(&mut self, vals: &[f32], op: &str) {
        for v in vals {
            num(&mut self.page.ops, *v);
            self.page.ops.push(' ');
        }
        self.page.ops.push_str(op);
        self.page.ops.push('\n');
    }
}

impl Canvas for PdfCanvas<'_> {
    fn fill_rect(&mut self, color: Color, x: f32, y: f32, w: f32, h: f32) {
        color_op(&mut self.page.ops, color, "rg");
        self.nums(&[x, y, w, h], "re");
        self.page.ops.push_str("f\n");
    }

    fn line(&mut self, color: Color, width: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        color_op(&mut self.page.ops, color, "RG");
        self.page.ops.push_str("[] 0 d\n");
        self.nums(&[width], "w");
        self.nums(&[x1, y1], "m");
        self.nums(&[x2, y2], "l");
        self.page.ops.push_str("S\n");
    }

    fn text(&mut self, font: &FontSpec, x: f32, y: f32, char_spacing: f32, text: &str) {
        let f = &self.fonts[font.font];
        self.page.fonts.insert(font.font);
        let used = self.page.glyphs.entry(font.font).or_default();
        let mut hex = String::with_capacity(text.len() * 4 + 2);
        hex.push('<');
        for c in text.chars() {
            let (gid, cp) = f.encode(c as u32);
            used.insert((gid, cp));
            let _ = write!(hex, "{:04X}", gid);
        }
        hex.push('>');
        self.page.ops.push_str("BT\n");
        let _ = write!(self.page.ops, "/F{} ", font.font);
        self.nums(&[font.size], "Tf");
        color_op(&mut self.page.ops, font.color, "rg");
        self.nums(&[char_spacing], "Tc");
        self.nums(&[x, y], "Td");
        self.page.ops.push_str(&hex);
        self.page.ops.push_str(" Tj\nET\n");
    }

    fn image(&mut self, image: usize, x: f32, y: f32, w: f32, h: f32) {
        self.page.images.insert(image);
        self.page.ops.push_str("q\n");
        self.nums(&[w, 0.0, 0.0, h, x, y], "cm");
        let _ = writeln!(self.page.ops, "/Im{image} Do");
        self.page.ops.push_str("Q\n");
    }

    fn link(&mut self, uri: &str, x: f32, y: f32, w: f32, h: f32) {
        self.page.links.push((uri.to_string(), [x, y, x + w, y + h]));
    }
}

/// The document information and catalog entries.
#[derive(Debug, Default, Clone)]
pub struct DocInfo {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub language: Option<String>,
}

fn text_string(s: &str) -> Object {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut b = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            b.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(b, StringFormat::Literal)
    }
}

/// A float as PDFBox's `COSFloat` writes it: the shortest decimal that reads back as the same `f32`.
fn real(v: f32) -> Object {
    Object::Real(format!("{v}").parse().unwrap_or(v as f64))
}

fn subset_tag(name: &str, glyphs: &BTreeSet<(u16, u32)>) -> String {
    // A stable tag from the glyphs, like PDFBox's hash-based prefix.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    for (g, _) in glyphs {
        for b in g.to_be_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    let mut tag = String::new();
    for _ in 0..6 {
        tag.push((b'A' + (h % 26) as u8) as char);
        h /= 26;
    }
    tag
}

fn to_unicode(map: &BTreeMap<u16, u32>) -> Vec<u8> {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo\n<< /Registry (Adobe)\n/Ordering (UCS)\n/Supplement 0\n>> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = map.iter().collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, cp) in chunk {
            let mut u = String::new();
            if let Some(c) = char::from_u32(**cp) {
                let mut buf = [0u16; 2];
                for x in c.encode_utf16(&mut buf) {
                    let _ = write!(u, "{:04X}", x);
                }
            }
            let _ = writeln!(s, "<{:04X}> <{}>", g, u);
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s.into_bytes()
}

/// Builds the PDF of the pages.
pub fn write_pdf(pages: Vec<PageContent>, page_w: f32, page_h: f32, fonts: &[LoadedFont], images: &[RgbImage], info: &DocInfo) -> Vec<u8> {
    let mut doc = Document::with_version("1.6");
    let pages_id = doc.new_object_id();
    // Glyphs of each font over all pages.
    let mut all_glyphs: BTreeMap<usize, BTreeSet<(u16, u32)>> = BTreeMap::new();
    let mut used_images = BTreeSet::new();
    for p in &pages {
        for (f, g) in &p.glyphs {
            all_glyphs.entry(*f).or_default().extend(g.iter().copied());
        }
        used_images.extend(p.images.iter().copied());
    }
    let mut font_ids: BTreeMap<usize, ObjectId> = BTreeMap::new();
    for (fi, glyphs) in &all_glyphs {
        let f = &fonts[*fi];
        let gids: BTreeSet<u16> = glyphs.iter().map(|(g, _)| *g).collect();
        let mut uni: BTreeMap<u16, u32> = BTreeMap::new();
        for (g, cp) in glyphs {
            uni.entry(*g).or_insert(*cp);
        }
        let name = format!("{}+{}", subset_tag(f.post_script_name(), glyphs), f.post_script_name());
        let sub = f.subset(&gids);
        let len1 = sub.len() as i64;
        let mut ff = Stream::new(Dictionary::from_iter([("Length1", Object::Integer(len1))]), sub);
        let _ = ff.compress();
        let ff_id = doc.add_object(ff);
        let bb = f.bbox_scaled();
        let fd = Dictionary::from_iter([
            ("Type", Object::Name(b"FontDescriptor".to_vec())),
            ("FontName", Object::Name(name.as_bytes().to_vec())),
            ("Flags", Object::Integer(f.flags() as i64)),
            ("FontBBox", Object::Array(bb.iter().map(|v| real(*v)).collect())),
            ("ItalicAngle", real(f.italic_angle())),
            ("Ascent", real(f.ascent_scaled())),
            ("Descent", real(f.descent_scaled())),
            ("CapHeight", real(f.cap_height_scaled())),
            ("StemV", Object::Integer(0)),
            ("FontFile2", Object::Reference(ff_id)),
        ]);
        let fd_id = doc.add_object(fd);
        let mut w = Vec::new();
        for g in &gids {
            w.push(Object::Integer(*g as i64));
            w.push(Object::Array(vec![real(f.advance(*g))]));
        }
        let cid = Dictionary::from_iter([
            ("Type", Object::Name(b"Font".to_vec())),
            ("Subtype", Object::Name(b"CIDFontType2".to_vec())),
            ("BaseFont", Object::Name(name.as_bytes().to_vec())),
            (
                "CIDSystemInfo",
                Object::Dictionary(Dictionary::from_iter([
                    ("Registry", Object::String(b"Adobe".to_vec(), StringFormat::Literal)),
                    ("Ordering", Object::String(b"Identity".to_vec(), StringFormat::Literal)),
                    ("Supplement", Object::Integer(0)),
                ])),
            ),
            ("FontDescriptor", Object::Reference(fd_id)),
            ("W", Object::Array(w)),
            ("CIDToGIDMap", Object::Name(b"Identity".to_vec())),
        ]);
        let cid_id = doc.add_object(cid);
        let mut tu = Stream::new(Dictionary::new(), to_unicode(&uni));
        let _ = tu.compress();
        let tu_id = doc.add_object(tu);
        let t0 = Dictionary::from_iter([
            ("Type", Object::Name(b"Font".to_vec())),
            ("Subtype", Object::Name(b"Type0".to_vec())),
            ("BaseFont", Object::Name(name.as_bytes().to_vec())),
            ("Encoding", Object::Name(b"Identity-H".to_vec())),
            ("DescendantFonts", Object::Array(vec![Object::Reference(cid_id)])),
            ("ToUnicode", Object::Reference(tu_id)),
        ]);
        font_ids.insert(*fi, doc.add_object(t0));
    }
    let mut image_ids = BTreeMap::new();
    for i in used_images {
        let img = &images[i];
        let d = Dictionary::from_iter([
            ("Type", Object::Name(b"XObject".to_vec())),
            ("Subtype", Object::Name(b"Image".to_vec())),
            ("Width", Object::Integer(img.width as i64)),
            ("Height", Object::Integer(img.height as i64)),
            ("ColorSpace", Object::Name(b"DeviceRGB".to_vec())),
            ("BitsPerComponent", Object::Integer(8)),
        ]);
        let mut s = Stream::new(d, img.rgb.clone());
        let _ = s.compress();
        image_ids.insert(i, doc.add_object(s));
    }
    let mut kids = Vec::new();
    for p in pages {
        let mut fdict = Dictionary::new();
        for f in &p.fonts {
            fdict.set(format!("F{f}").into_bytes(), Object::Reference(font_ids[f]));
        }
        let mut res = Dictionary::new();
        if !fdict.is_empty() {
            res.set("Font", Object::Dictionary(fdict));
        }
        if !p.images.is_empty() {
            let mut x = Dictionary::new();
            for i in &p.images {
                x.set(format!("Im{i}").into_bytes(), Object::Reference(image_ids[i]));
            }
            res.set("XObject", Object::Dictionary(x));
        }
        let mut content = Stream::new(Dictionary::new(), p.ops.into_bytes());
        let _ = content.compress();
        let content_id = doc.add_object(content);
        let mut page = Dictionary::from_iter([
            ("Type", Object::Name(b"Page".to_vec())),
            ("Parent", Object::Reference(pages_id)),
            ("MediaBox", Object::Array(vec![real(0.0), real(0.0), real(page_w), real(page_h)])),
            ("Contents", Object::Reference(content_id)),
            ("Resources", Object::Dictionary(res)),
        ]);
        if !p.links.is_empty() {
            let mut annots = Vec::new();
            for (uri, r) in p.links {
                let a = Dictionary::from_iter([
                    ("Type", Object::Name(b"Annot".to_vec())),
                    ("Subtype", Object::Name(b"Link".to_vec())),
                    ("Rect", Object::Array(r.iter().map(|v| real(*v)).collect())),
                    ("BS", Object::Dictionary(Dictionary::from_iter([("W", Object::Integer(0))]))),
                    (
                        "A",
                        Object::Dictionary(Dictionary::from_iter([
                            ("S", Object::Name(b"URI".to_vec())),
                            ("URI", Object::String(uri.into_bytes(), StringFormat::Literal)),
                        ])),
                    ),
                ]);
                annots.push(Object::Reference(doc.add_object(a)));
            }
            page.set("Annots", Object::Array(annots));
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(Dictionary::from_iter([
            ("Type", Object::Name(b"Pages".to_vec())),
            ("Kids", Object::Array(kids)),
            ("Count", Object::Integer(count)),
        ])),
    );
    let mut catalog = Dictionary::from_iter([
        ("Type", Object::Name(b"Catalog".to_vec())),
        ("Pages", Object::Reference(pages_id)),
        ("ViewerPreferences", Object::Dictionary(Dictionary::from_iter([("DisplayDocTitle", Object::Boolean(true))]))),
    ]);
    if let Some(l) = &info.language {
        catalog.set("Lang", text_string(l));
    }
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut idict = Dictionary::new();
    for (k, v) in [
        ("Title", &info.title),
        ("Author", &info.author),
        ("Subject", &info.subject),
        ("Keywords", &info.keywords),
        ("Creator", &info.creator),
        ("Producer", &info.producer),
    ] {
        if let Some(v) = v
            && !v.is_empty()
        {
            idict.set(k, text_string(v));
        }
    }
    let info_id = doc.add_object(idict);
    doc.trailer.set("Info", Object::Reference(info_id));
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("writing to memory");
    out
}
