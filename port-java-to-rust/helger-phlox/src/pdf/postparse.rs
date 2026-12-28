//! `PhloxTemplatePostParser`: turns the sentinels that the template left in the Markdown into
//! groups, rows, page header and footer, page breaks, block classes, coloured spans and page
//! numbers, and resolves the images.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::ast::{NodeKind, Tree};
use crate::template::SENTINEL_MARKER;

pub const QRCODE_URL_PREFIX: &str = "qrcode:";
pub const DEFAULT_QRCODE_HEIGHT_PX: i32 = 120;
const MAX_GROUP_DEPTH: usize = 16;

static CLASS_SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{FDD0}PHLOX:CLASS=([^\u{FDD0}]+)\u{FDD0}").unwrap());
static GROUP_SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("^\u{FDD0}PHLOX:(GROUP|ROW)=([^\u{FDD0}]+)\u{FDD0}$").unwrap());
static SPAN_SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{FDD0}PHLOX:(?:(COLOR|BG)=([0-9A-Fa-f]{6})|END(COLOR|BG))\u{FDD0}").unwrap());
static PAGE_SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{FDD0}PHLOX:PAGE(S?)\u{FDD0}").unwrap());
static ANY_SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{FDD0}PHLOX:[^\u{FDD0}]*\u{FDD0}").unwrap());
static HEIGHT_PX_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^height-px:([1-9][0-9]{0,4})$").unwrap());

fn sentinel(body: &str) -> String {
    format!("{SENTINEL_MARKER}PHLOX:{body}{SENTINEL_MARKER}")
}

/// `Character.isWhitespace`.
pub fn java_is_whitespace(c: char) -> bool {
    match c {
        '\u{a0}' | '\u{2007}' | '\u{202f}' => false,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{1c}'..='\u{1f}' => true,
        ' ' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}' => true,
        _ => false,
    }
}

/// `String.strip`.
pub fn java_strip(s: &str) -> &str {
    s.trim_matches(java_is_whitespace)
}

/// `String.isBlank`.
pub fn java_is_blank(s: &str) -> bool {
    s.chars().all(java_is_whitespace)
}

/// The resolved images of the tree, by node.
pub type ImageMap = HashMap<usize, helger_pdflayout::pdf::RgbImage>;

pub struct PostParsed {
    pub classes: HashMap<usize, String>,
    pub images: ImageMap,
}

impl PostParsed {
    /// `PhloxTemplateAst.getBlockClasses`.
    pub fn block_classes(&self, n: usize) -> Vec<String> {
        match self.classes.get(&n) {
            Some(s) => s.split(' ').filter(|c| !c.is_empty()).map(String::from).collect(),
            None => Vec::new(),
        }
    }
}

struct Post {
    classes: HashMap<usize, String>,
}

impl Post {
    fn attach(&mut self, target: usize, classes: &[String]) {
        if classes.is_empty() {
            return;
        }
        let joined = classes.join(" ");
        let v = match self.classes.get(&target) {
            Some(e) => format!("{e} {joined}"),
            None => joined,
        };
        self.classes.insert(target, v);
    }

    fn process_paragraph(&mut self, t: &mut Tree, p: usize) {
        let mut found: Vec<String> = Vec::new();
        let mut has_break = false;
        let mut content = false;
        let pagebreak = sentinel("PAGEBREAK");
        let mut inline = t.first(p);
        while let Some(n) = inline {
            let next = t.next(n);
            if let Some(orig) = t.text_of(n).map(String::from) {
                let mut rem = String::new();
                let mut last = 0;
                for m in CLASS_SENTINEL.captures_iter(&orig) {
                    let all = m.get(0).unwrap();
                    rem.push_str(&orig[last..all.start()]);
                    found.push(m[1].to_string());
                    last = all.end();
                }
                rem.push_str(&orig[last..]);
                let mut cleaned = rem;
                if cleaned.contains(&pagebreak) {
                    has_break = true;
                    cleaned = cleaned.replace(&pagebreak, "");
                }
                if cleaned.is_empty() {
                    t.unlink(n);
                } else {
                    if !java_is_blank(&cleaned) {
                        content = true;
                    }
                    *t.kind_mut(n) = NodeKind::Text(cleaned);
                }
            } else {
                content = true;
            }
            inline = next;
        }
        if has_break && !content {
            let b = t.create(NodeKind::PageBreak);
            t.insert_before(p, b);
            t.unlink(p);
            self.attach(b, &found);
            return;
        }
        if !content && t.first(p).is_none() {
            let next = t.next(p);
            t.unlink(p);
            if let Some(nx) = next {
                self.attach(nx, &found);
            }
            return;
        }
        self.attach(p, &found);
    }

    fn process_class_row(&mut self, t: &mut Tree, row: usize) -> bool {
        let mut found = Vec::new();
        let mut first = true;
        for cell in t.children(row) {
            if !matches!(t.kind(cell), NodeKind::TableCell(_)) {
                break;
            }
            if first {
                first = false;
                for inline in t.children(cell) {
                    let Some(lit) = t.text_of(inline) else { return false };
                    let mut last = 0;
                    for m in CLASS_SENTINEL.captures_iter(lit) {
                        let all = m.get(0).unwrap();
                        if !java_is_blank(&lit[last..all.start()]) {
                            return false;
                        }
                        found.push(m[1].to_string());
                        last = all.end();
                    }
                    if !java_is_blank(&lit[last..]) {
                        return false;
                    }
                }
            } else if t.first(cell).is_some() {
                return false;
            }
        }
        if found.is_empty() {
            return false;
        }
        if let Some(nx) = t.next(row) {
            self.attach(nx, &found);
        }
        t.unlink(row);
        true
    }

    fn process_sentinels(&mut self, t: &mut Tree, root: usize) {
        let mut c = t.first(root);
        while let Some(n) = c {
            let next = t.next(n);
            let is_para = matches!(t.kind(n), NodeKind::Paragraph);
            let is_row = matches!(t.kind(n), NodeKind::TableRow);
            if is_para {
                self.process_paragraph(t, n);
            } else if !(is_row && self.process_class_row(t, n)) {
                self.process_sentinels(t, n);
            }
            c = next;
        }
    }

    fn build_groups(&mut self, t: &mut Tree, root: usize) -> Result<(), String> {
        let children = t.children(root);
        let any = children.iter().any(|&c| layout_sentinels(t, c).is_some());
        if !any {
            return Ok(());
        }
        for &c in &children {
            t.unlink(c);
        }
        let mut stack: Vec<usize> = Vec::new();
        let mut cur = root;
        let header = sentinel("HEADER");
        let footer = sentinel("FOOTER");
        let (mut has_header, mut has_footer) = (false, false);
        for c in children {
            let Some(sents) = layout_sentinels(t, c) else {
                t.append_child(cur, c);
                continue;
            };
            for s in sents {
                if s == header || s == footer {
                    let is_header = s == header;
                    let tag = if is_header { "header" } else { "footer" };
                    if !stack.is_empty() {
                        return Err(format!("'{{{{{tag}}}}}' must not be inside a group or row"));
                    }
                    if (is_header && has_header) || (!is_header && has_footer) {
                        return Err(format!("a template can only have one '{{{{{tag}}}}}'"));
                    }
                    if is_header {
                        has_header = true;
                    } else {
                        has_footer = true;
                    }
                    let m = t.create(NodeKind::PageMargin { header: is_header });
                    self.classes.insert(m, if is_header { "page-header" } else { "page-footer" }.into());
                    t.append_child(cur, m);
                    stack.push(cur);
                    cur = m;
                } else if let Some(cap) = GROUP_SENTINEL.captures(&s) {
                    if stack.len() >= MAX_GROUP_DEPTH {
                        return Err(format!("groups nest deeper than {MAX_GROUP_DEPTH}"));
                    }
                    let g = t.create(NodeKind::Group { row: &cap[1] == "ROW" });
                    self.classes.insert(g, crate::pdf::postparse::java_strip(&cap[2]).to_string());
                    t.append_child(cur, g);
                    stack.push(cur);
                    cur = g;
                } else if let Some(p) = stack.pop() {
                    cur = p;
                }
            }
        }
        Ok(())
    }
}

fn plain_lines(t: &Tree, n: usize) -> Option<Vec<String>> {
    if !matches!(t.kind(n), NodeKind::Paragraph) {
        return None;
    }
    let mut ret = Vec::new();
    let mut sb = String::new();
    for c in t.children(n) {
        match t.kind(c) {
            NodeKind::Text(s) => sb.push_str(s),
            NodeKind::SoftBreak => {
                ret.push(java_strip(&sb).to_string());
                sb.clear();
            }
            _ => return None,
        }
    }
    ret.push(java_strip(&sb).to_string());
    Some(ret)
}

fn layout_sentinels(t: &Tree, n: usize) -> Option<Vec<String>> {
    let lines = plain_lines(t, n)?;
    let (end, header, footer) = (sentinel("END"), sentinel("HEADER"), sentinel("FOOTER"));
    for l in &lines {
        if !(*l == end || *l == header || *l == footer || GROUP_SENTINEL.is_match(l)) {
            return None;
        }
    }
    Some(lines)
}

fn split_page_numbers(t: &mut Tree, n: usize, in_margin: bool) {
    let in_margin = in_margin || matches!(t.kind(n), NodeKind::PageMargin { .. });
    for c in t.children(n) {
        match t.kind(c).clone() {
            NodeKind::Image { .. } => {}
            NodeKind::Text(lit) => {
                if !in_margin || !lit.contains(SENTINEL_MARKER) {
                    continue;
                }
                let mut last = 0;
                for m in PAGE_SENTINEL.captures_iter(&lit) {
                    let all = m.get(0).unwrap();
                    if all.start() > last {
                        let tx = t.create(NodeKind::Text(lit[last..all.start()].to_string()));
                        t.insert_before(c, tx);
                    }
                    let pn = t.create(NodeKind::PageNumber { count: !m[1].is_empty() });
                    t.insert_before(c, pn);
                    last = all.end();
                }
                if last > 0 {
                    if last < lit.len() {
                        *t.kind_mut(c) = NodeKind::Text(lit[last..].to_string());
                    } else {
                        t.unlink(c);
                    }
                }
            }
            _ => split_page_numbers(t, c, in_margin),
        }
    }
}

fn split_span_tags(t: &mut Tree, n: usize, parents: &mut Vec<usize>) {
    for c in t.children(n) {
        match t.kind(c).clone() {
            NodeKind::Image { .. } => {}
            NodeKind::Text(lit) => {
                if !lit.contains(SENTINEL_MARKER) {
                    continue;
                }
                let mut last = 0;
                for m in SPAN_SENTINEL.captures_iter(&lit) {
                    let all = m.get(0).unwrap();
                    if all.start() > last {
                        let tx = t.create(NodeKind::Text(lit[last..all.start()].to_string()));
                        t.insert_before(c, tx);
                    }
                    let tag = if let Some(k) = m.get(1) {
                        NodeKind::SpanTag { kind: k.as_str().into(), color: Some(m[2].to_string()) }
                    } else {
                        NodeKind::SpanTag { kind: m[3].to_string(), color: None }
                    };
                    let tn = t.create(tag);
                    t.insert_before(c, tn);
                    last = all.end();
                }
                if last > 0 {
                    if let Some(p) = t.parent(c)
                        && !parents.contains(&p)
                    {
                        parents.push(p);
                    }
                    if last < lit.len() {
                        *t.kind_mut(c) = NodeKind::Text(lit[last..].to_string());
                    } else {
                        t.unlink(c);
                    }
                }
            }
            _ => split_span_tags(t, c, parents),
        }
    }
}

fn build_spans(t: &mut Tree, parent: usize) {
    let mut open: Vec<usize> = Vec::new();
    let mut c = t.first(parent);
    while let Some(n) = c {
        let next = t.next(n);
        if let NodeKind::SpanTag { kind, color } = t.kind(n).clone() {
            if let Some(col) = color {
                let is_color = kind == "COLOR";
                let span =
                    t.create(NodeKind::Span { text_color: if is_color { Some(col.clone()) } else { None }, bg_color: if is_color { None } else { Some(col) } });
                if let Some(&top) = open.last() {
                    t.append_child(top, span);
                } else {
                    t.insert_before(n, span);
                }
                open.push(span);
            } else if let Some(&top) = open.last() {
                let closing = match t.kind(top) {
                    NodeKind::Span { text_color, bg_color } => {
                        if kind == "COLOR" {
                            text_color.is_some()
                        } else {
                            bg_color.is_some()
                        }
                    }
                    _ => false,
                };
                if closing {
                    open.pop();
                }
            }
            t.unlink(n);
        } else if let Some(&top) = open.last() {
            t.append_child(top, n);
        }
        c = next;
    }
}

fn remove_stray_sentinels(t: &mut Tree, n: usize) {
    for c in t.children(n) {
        match t.kind(c).clone() {
            NodeKind::Text(lit) => {
                if !lit.contains(SENTINEL_MARKER) {
                    continue;
                }
                let cleaned = ANY_SENTINEL.replace_all(&lit, "").to_string();
                if !cleaned.is_empty() {
                    *t.kind_mut(c) = NodeKind::Text(cleaned);
                } else {
                    let p = t.parent(c);
                    t.unlink(c);
                    if let Some(p) = p
                        && matches!(t.kind(p), NodeKind::Paragraph)
                        && t.first(p).is_none()
                    {
                        t.unlink(p);
                    }
                }
            }
            NodeKind::Code(lit) => {
                if lit.contains(SENTINEL_MARKER) {
                    *t.kind_mut(c) = NodeKind::Code(ANY_SENTINEL.replace_all(&lit, "").to_string());
                }
            }
            _ => remove_stray_sentinels(t, c),
        }
    }
}

fn has_content(t: &Tree, n: usize) -> bool {
    for c in t.children(n) {
        match t.kind(c) {
            NodeKind::Group { .. } => {
                if has_content(t, c) {
                    return true;
                }
            }
            NodeKind::PageBreak | NodeKind::PageMargin { .. } => {}
            _ => return true,
        }
    }
    false
}

fn remove_edge_breaks(t: &mut Tree, parent: usize, start: bool) {
    let mut n = if start { t.first(parent) } else { t.last(parent) };
    while let Some(x) = n {
        let next = if start { t.next(x) } else { t.prev(x) };
        match t.kind(x) {
            NodeKind::PageMargin { .. } => {
                n = next;
                continue;
            }
            NodeKind::Group { row: false } => {
                remove_edge_breaks(t, x, start);
                if t.first(x).is_some() {
                    return;
                }
            }
            NodeKind::PageBreak => {}
            _ => return,
        }
        t.unlink(x);
        n = next;
    }
}

/// `PhloxTemplatePostParser.getImageHeightPx`.
pub fn image_height_px(dest: &str, title: &str) -> Result<i32, String> {
    if title.is_empty() {
        return Ok(if dest.starts_with(QRCODE_URL_PREFIX) { DEFAULT_QRCODE_HEIGHT_PX } else { 0 });
    }
    match HEIGHT_PX_TITLE.captures(java_strip(title)) {
        Some(c) => Ok(c[1].parse().unwrap_or(0)),
        None => Err(format!("{dest}: the image title must be like 'height-px:120'")),
    }
}

fn percent_decode(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let hex = |c: u8| (c as char).to_digit(16);
        let (h, l) = if i + 2 < b.len() { (hex(b[i + 1]), hex(b[i + 2])) } else { (None, None) };
        match (h, l) {
            (Some(h), Some(l)) => out.push((h * 16 + l) as u8),
            _ => return Err("invalid percent encoding in the image URL".into()),
        }
        i += 3;
    }
    Ok(out)
}

fn resolve_images(t: &Tree, n: usize, images: &mut ImageMap) -> Result<(), String> {
    for c in t.children(n) {
        if let NodeKind::Image { dest, title } = t.kind(c) {
            if !dest.is_empty() {
                image_height_px(dest, title)?;
                if let Some(enc) = dest.strip_prefix(QRCODE_URL_PREFIX) {
                    let text = String::from_utf8_lossy(&percent_decode(enc)?).to_string();
                    if !text.is_empty()
                        && let Some(img) = super::qr::image(&text)
                    {
                        images.insert(c, img);
                    }
                } else if dest == "attachment:logo" {
                    // The app sets no logo.
                } else {
                    return Err(format!("{dest}: unsupported image URL"));
                }
            }
        }
        resolve_images(t, c, images)?;
    }
    Ok(())
}

/// `PhloxTemplatePostParser.process`.
pub fn process(t: &mut Tree) -> Result<PostParsed, String> {
    let mut post = Post { classes: HashMap::new() };
    post.build_groups(t, 0)?;
    post.process_sentinels(t, 0);
    split_page_numbers(t, 0, false);
    let mut parents = Vec::new();
    split_span_tags(t, 0, &mut parents);
    for p in parents {
        build_spans(t, p);
    }
    remove_stray_sentinels(t, 0);
    remove_edge_breaks(t, 0, true);
    remove_edge_breaks(t, 0, false);
    if !has_content(t, 0) {
        return Err("the template produced no content for this invoice".into());
    }
    let mut images = HashMap::new();
    resolve_images(t, 0, &mut images)?;
    Ok(PostParsed { classes: post.classes, images })
}
