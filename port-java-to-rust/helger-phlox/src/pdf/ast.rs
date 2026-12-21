//! The CommonMark tree of a substituted template, with the node types of commonmark-java (and
//! its table and strikethrough extensions) and the custom nodes of phlox. The tree is built from
//! pulldown-cmark's events and shaped like commonmark-java's: table rows in a head and a body,
//! paragraphs in tight list items, adjacent text merged into one node.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Document,
    Paragraph,
    Heading(u8),
    BlockQuote,
    BulletList,
    OrderedList(u64),
    ListItem,
    FencedCode(String),
    IndentedCode(String),
    HtmlBlock(String),
    ThematicBreak,
    Table,
    TableHead,
    TableBody,
    TableRow,
    TableCell(Option<Align>),
    Text(String),
    SoftBreak,
    HardBreak,
    Emphasis,
    Strong,
    Strikethrough,
    Code(String),
    Link { dest: String, title: String },
    Image { dest: String, title: String },
    HtmlInline(String),
    // phlox
    Group { row: bool },
    PageBreak,
    PageMargin { header: bool },
    PageNumber { count: bool },
    Span { text_color: Option<String>, bg_color: Option<String> },
    SpanTag { kind: String, color: Option<String> },
}

#[derive(Debug, Clone)]
pub struct NodeData {
    pub kind: NodeKind,
    pub parent: Option<usize>,
    pub first: Option<usize>,
    pub last: Option<usize>,
    pub prev: Option<usize>,
    pub next: Option<usize>,
}

/// The tree; node 0 is the document.
#[derive(Debug, Clone)]
pub struct Tree {
    pub nodes: Vec<NodeData>,
}

impl Tree {
    pub fn new() -> Self {
        Tree { nodes: vec![NodeData { kind: NodeKind::Document, parent: None, first: None, last: None, prev: None, next: None }] }
    }

    pub fn create(&mut self, kind: NodeKind) -> usize {
        self.nodes.push(NodeData { kind, parent: None, first: None, last: None, prev: None, next: None });
        self.nodes.len() - 1
    }

    pub fn kind(&self, n: usize) -> &NodeKind {
        &self.nodes[n].kind
    }
    pub fn kind_mut(&mut self, n: usize) -> &mut NodeKind {
        &mut self.nodes[n].kind
    }
    pub fn first(&self, n: usize) -> Option<usize> {
        self.nodes[n].first
    }
    pub fn last(&self, n: usize) -> Option<usize> {
        self.nodes[n].last
    }
    pub fn next(&self, n: usize) -> Option<usize> {
        self.nodes[n].next
    }
    pub fn prev(&self, n: usize) -> Option<usize> {
        self.nodes[n].prev
    }
    pub fn parent(&self, n: usize) -> Option<usize> {
        self.nodes[n].parent
    }

    pub fn children(&self, n: usize) -> Vec<usize> {
        let mut v = Vec::new();
        let mut c = self.first(n);
        while let Some(x) = c {
            v.push(x);
            c = self.next(x);
        }
        v
    }

    pub fn unlink(&mut self, n: usize) {
        let (p, prev, next) = (self.nodes[n].parent, self.nodes[n].prev, self.nodes[n].next);
        if let Some(pr) = prev {
            self.nodes[pr].next = next;
        } else if let Some(pa) = p {
            self.nodes[pa].first = next;
        }
        if let Some(nx) = next {
            self.nodes[nx].prev = prev;
        } else if let Some(pa) = p {
            self.nodes[pa].last = prev;
        }
        self.nodes[n].parent = None;
        self.nodes[n].prev = None;
        self.nodes[n].next = None;
    }

    pub fn append_child(&mut self, parent: usize, child: usize) {
        self.unlink(child);
        self.nodes[child].parent = Some(parent);
        if let Some(l) = self.nodes[parent].last {
            self.nodes[l].next = Some(child);
            self.nodes[child].prev = Some(l);
        } else {
            self.nodes[parent].first = Some(child);
        }
        self.nodes[parent].last = Some(child);
    }

    /// Inserts `sibling` before `n`.
    pub fn insert_before(&mut self, n: usize, sibling: usize) {
        self.unlink(sibling);
        let prev = self.nodes[n].prev;
        let parent = self.nodes[n].parent;
        self.nodes[sibling].parent = parent;
        self.nodes[sibling].prev = prev;
        self.nodes[sibling].next = Some(n);
        self.nodes[n].prev = Some(sibling);
        if let Some(p) = prev {
            self.nodes[p].next = Some(sibling);
        } else if let Some(pa) = parent {
            self.nodes[pa].first = Some(sibling);
        }
    }

    pub fn text_of(&self, n: usize) -> Option<&str> {
        match &self.nodes[n].kind {
            NodeKind::Text(s) => Some(s),
            _ => None,
        }
    }

    /// A readable dump of the tree, for comparing with the Java AST.
    pub fn dump(&self, n: usize, depth: usize, classes: &dyn Fn(usize) -> String, out: &mut String) {
        let k = &self.nodes[n].kind;
        let mut line = "  ".repeat(depth);
        let esc = |s: &str| s.replace('\n', "\\n").replace('\u{FDD0}', "§");
        match k {
            NodeKind::Text(s) => line.push_str(&format!("Text[{}]", esc(s))),
            NodeKind::Code(s) => line.push_str(&format!("Code[{}]", esc(s))),
            NodeKind::HtmlInline(s) => line.push_str(&format!("HtmlInline[{}]", esc(s))),
            NodeKind::HtmlBlock(s) => line.push_str(&format!("HtmlBlock[{}]", esc(s))),
            NodeKind::FencedCode(s) => line.push_str(&format!("FencedCodeBlock[{}]", esc(s))),
            NodeKind::IndentedCode(s) => line.push_str(&format!("IndentedCodeBlock[{}]", esc(s))),
            NodeKind::Heading(l) => line.push_str(&format!("Heading[{l}]")),
            NodeKind::OrderedList(s) => line.push_str(&format!("OrderedList[{s}]")),
            NodeKind::TableCell(a) => line.push_str(&format!(
                "TableCell[{}]",
                match a {
                    Some(Align::Left) => "LEFT",
                    Some(Align::Center) => "CENTER",
                    Some(Align::Right) => "RIGHT",
                    None => "null",
                }
            )),
            NodeKind::Link { dest, title } => line.push_str(&format!("Link[{}|{}]", esc(dest), esc(title))),
            NodeKind::Image { dest, title } => line.push_str(&format!("Image[{}|{}]", esc(dest), esc(title))),
            NodeKind::Group { row } => line.push_str(&format!("PhloxGroupNode[{row}]")),
            NodeKind::PageMargin { header } => line.push_str(&format!("PhloxPageMarginNode[{header}]")),
            NodeKind::PageNumber { count } => line.push_str(&format!("PhloxPageNumberNode[{count}]")),
            NodeKind::Span { text_color, bg_color } => line.push_str(&format!(
                "PhloxSpanNode[{}|{}]",
                text_color.as_deref().unwrap_or("null"),
                bg_color.as_deref().unwrap_or("null")
            )),
            other => line.push_str(match other {
                NodeKind::Document => "Document",
                NodeKind::Paragraph => "Paragraph",
                NodeKind::BlockQuote => "BlockQuote",
                NodeKind::BulletList => "BulletList",
                NodeKind::ListItem => "ListItem",
                NodeKind::ThematicBreak => "ThematicBreak",
                NodeKind::Table => "TableBlock",
                NodeKind::TableHead => "TableHead",
                NodeKind::TableBody => "TableBody",
                NodeKind::TableRow => "TableRow",
                NodeKind::SoftBreak => "SoftLineBreak",
                NodeKind::HardBreak => "HardLineBreak",
                NodeKind::Emphasis => "Emphasis",
                NodeKind::Strong => "StrongEmphasis",
                NodeKind::Strikethrough => "Strikethrough",
                NodeKind::PageBreak => "PhloxPageBreakNode",
                NodeKind::SpanTag { .. } => "SpanTag",
                _ => "?",
            }),
        }
        let c = classes(n);
        if !c.is_empty() {
            line.push_str(&format!(" {{{c}}}"));
        }
        out.push_str(&line);
        out.push('\n');
        for ch in self.children(n) {
            self.dump(ch, depth + 1, classes, out);
        }
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

fn is_inline_event(e: &Event) -> bool {
    match e {
        Event::Text(_) | Event::Code(_) | Event::InlineHtml(_) | Event::SoftBreak | Event::HardBreak => true,
        Event::Start(t) => matches!(t, Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }),
        _ => false,
    }
}

/// Gives the lines of a table that hold only a sentinel (phlox's class rows, which
/// commonmark-java reads as lazy continuation rows of one cell) all their cells, so that
/// pulldown-cmark, which stops filling missing cells after 2^18 of them, reads long tables whole.
fn complete_class_rows(markdown: &str) -> std::borrow::Cow<'_, str> {
    if !markdown.contains("\n\u{FDD0}PHLOX:CLASS=") {
        return std::borrow::Cow::Borrowed(markdown);
    }
    let mut out = String::with_capacity(markdown.len() + markdown.len() / 8);
    let mut cols = 0usize;
    let mut prev_row = false;
    for line in markdown.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let t = body.trim_start_matches([' ', '\t']);
        let is_sep = t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t')) && t.contains('-');
        if is_sep {
            cols = t.trim_matches(|c| c == ' ' || c == '\t').trim_start_matches('|').trim_end_matches('|').split('|').count();
        }
        if prev_row
            && cols > 1
            && body.starts_with('\u{FDD0}')
            && body.ends_with('\u{FDD0}')
            && !body.contains('|')
            && body.matches('\u{FDD0}').count() % 2 == 0
        {
            out.push_str("| ");
            out.push_str(body);
            out.push_str(" |");
            for _ in 1..cols {
                out.push_str(" |");
            }
            out.push_str(&line[body.len()..]);
            continue;
        }
        prev_row = t.starts_with('|') || (prev_row && !body.trim().is_empty());
        out.push_str(line);
    }
    std::borrow::Cow::Owned(out)
}

/// Parses Markdown with the tables and strikethrough extensions.
pub fn parse(markdown: &str) -> Tree {
    let markdown = &*complete_class_rows(markdown);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let mut tree = Tree::new();
    let mut stack: Vec<usize> = vec![0];
    // Per open table: its alignments, the body node, and whether the head is open.
    let mut tables: Vec<(Vec<Alignment>, Option<usize>, bool)> = Vec::new();
    let mut cell_index = 0usize;
    // A paragraph that was opened for the inline content of a tight list item.
    let mut implicit_para: Vec<bool> = Vec::new();
    let mut code_text: Option<String> = None;
    let mut html_block: Option<String> = None;
    for ev in Parser::new_ext(markdown, opts) {
        if let Some(buf) = &mut code_text {
            match &ev {
                Event::Text(t) => {
                    buf.push_str(t);
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {}
                _ => continue,
            }
        }
        if let Some(buf) = &mut html_block {
            match &ev {
                Event::Html(t) | Event::Text(t) => {
                    buf.push_str(t);
                    continue;
                }
                Event::End(TagEnd::HtmlBlock) => {}
                _ => continue,
            }
        }
        let top = *stack.last().unwrap();
        if matches!(tree.kind(top), NodeKind::ListItem) && is_inline_event(&ev) {
            let p = tree.create(NodeKind::Paragraph);
            tree.append_child(top, p);
            stack.push(p);
            if let Some(last) = implicit_para.last_mut() {
                *last = true;
            }
        } else if !is_inline_event(&ev)
            && !matches!(ev, Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image))
            && implicit_para.last() == Some(&true)
            && matches!(tree.kind(top), NodeKind::Paragraph)
        {
            stack.pop();
            *implicit_para.last_mut().unwrap() = false;
        }
        let top = *stack.last().unwrap();
        match ev {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Paragraph => NodeKind::Paragraph,
                    Tag::Heading { level, .. } => NodeKind::Heading(level as u8),
                    Tag::BlockQuote(_) => NodeKind::BlockQuote,
                    Tag::CodeBlock(k) => {
                        code_text = Some(String::new());
                        match k {
                            CodeBlockKind::Fenced(_) => NodeKind::FencedCode(String::new()),
                            CodeBlockKind::Indented => NodeKind::IndentedCode(String::new()),
                        }
                    }
                    Tag::HtmlBlock => {
                        html_block = Some(String::new());
                        NodeKind::HtmlBlock(String::new())
                    }
                    Tag::List(Some(start)) => NodeKind::OrderedList(start),
                    Tag::List(None) => NodeKind::BulletList,
                    Tag::Item => {
                        implicit_para.push(false);
                        NodeKind::ListItem
                    }
                    Tag::Table(al) => {
                        tables.push((al, None, false));
                        NodeKind::Table
                    }
                    Tag::TableHead => {
                        let head = tree.create(NodeKind::TableHead);
                        tree.append_child(top, head);
                        let row = tree.create(NodeKind::TableRow);
                        tree.append_child(head, row);
                        stack.push(head);
                        stack.push(row);
                        cell_index = 0;
                        if let Some(t) = tables.last_mut() {
                            t.2 = true;
                        }
                        continue;
                    }
                    Tag::TableRow => {
                        let table = top;
                        let body = match tables.last().and_then(|t| t.1) {
                            Some(b) => b,
                            None => {
                                let b = tree.create(NodeKind::TableBody);
                                tree.append_child(table, b);
                                if let Some(t) = tables.last_mut() {
                                    t.1 = Some(b);
                                }
                                b
                            }
                        };
                        let row = tree.create(NodeKind::TableRow);
                        tree.append_child(body, row);
                        stack.push(row);
                        cell_index = 0;
                        continue;
                    }
                    Tag::TableCell => {
                        let al = tables.last().and_then(|t| t.0.get(cell_index)).copied();
                        cell_index += 1;
                        NodeKind::TableCell(match al {
                            Some(Alignment::Left) => Some(Align::Left),
                            Some(Alignment::Center) => Some(Align::Center),
                            Some(Alignment::Right) => Some(Align::Right),
                            _ => None,
                        })
                    }
                    Tag::Emphasis => NodeKind::Emphasis,
                    Tag::Strong => NodeKind::Strong,
                    Tag::Strikethrough => NodeKind::Strikethrough,
                    Tag::Link { dest_url, title, .. } => NodeKind::Link { dest: dest_url.to_string(), title: title.to_string() },
                    Tag::Image { dest_url, title, .. } => NodeKind::Image { dest: dest_url.to_string(), title: title.to_string() },
                    _ => NodeKind::Paragraph,
                };
                let n = tree.create(kind);
                tree.append_child(top, n);
                stack.push(n);
            }
            Event::End(end) => {
                match end {
                    TagEnd::CodeBlock => {
                        let lit = code_text.take().unwrap_or_default();
                        match tree.kind_mut(top) {
                            NodeKind::FencedCode(s) | NodeKind::IndentedCode(s) => *s = lit,
                            _ => {}
                        }
                    }
                    TagEnd::HtmlBlock => {
                        let lit = html_block.take().unwrap_or_default();
                        let lit = lit.strip_suffix('\n').unwrap_or(&lit).to_string();
                        if let NodeKind::HtmlBlock(s) = tree.kind_mut(top) {
                            *s = lit;
                        }
                    }
                    TagEnd::TableHead => {
                        stack.pop(); // row
                        stack.pop(); // head
                        if let Some(t) = tables.last_mut() {
                            t.2 = false;
                        }
                        continue;
                    }
                    TagEnd::Table => {
                        tables.pop();
                    }
                    TagEnd::Item => {
                        implicit_para.pop();
                    }
                    _ => {}
                }
                stack.pop();
            }
            Event::Text(t) => push_text(&mut tree, top, &t),
            Event::Code(t) => {
                let n = tree.create(NodeKind::Code(t.to_string()));
                tree.append_child(top, n);
            }
            Event::InlineHtml(t) | Event::Html(t) => {
                let n = tree.create(NodeKind::HtmlInline(t.to_string()));
                tree.append_child(top, n);
            }
            Event::SoftBreak => {
                let n = tree.create(NodeKind::SoftBreak);
                tree.append_child(top, n);
            }
            Event::HardBreak => {
                let n = tree.create(NodeKind::HardBreak);
                tree.append_child(top, n);
            }
            Event::Rule => {
                let n = tree.create(NodeKind::ThematicBreak);
                tree.append_child(top, n);
            }
            _ => {}
        }
    }
    tree
}

fn push_text(tree: &mut Tree, parent: usize, t: &str) {
    if let Some(l) = tree.last(parent)
        && let NodeKind::Text(s) = tree.kind_mut(l)
    {
        s.push_str(t);
        return;
    }
    let n = tree.create(NodeKind::Text(t.to_string()));
    tree.append_child(parent, n);
}
