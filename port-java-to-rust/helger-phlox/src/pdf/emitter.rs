//! `PdfTemplateEmitter`: turns the post-parsed tree into ph-pdf-layout elements on a page set.

use std::collections::HashMap;

use helger_pdflayout::element::Element;
use helger_pdflayout::pageset::PageSet;
use helger_pdflayout::pdf::RgbImage;
use helger_pdflayout::richtext;
use helger_pdflayout::spec::*;

use super::ast::{Align, NodeKind, Tree};
use super::postparse::{self, PostParsed, java_strip};

const PARAGRAPH_GAP: f32 = 4.0;
const ROW_GAP: f32 = 14.0;
const CELL_PADDING: f32 = 3.0;
const MIN_COLUMN_WIDTH: f32 = 14.0;
const LOGO_HEIGHT: f32 = 40.0;
const MAX_IMAGE_WIDTH: f32 = 200.0;
const POINTS_PER_CSS_PIXEL: f32 = 0.75;
const BULLET_WIDTH: f32 = 10.0;
const NUMBER_WIDTH: f32 = 16.0;
const MAX_KEEP_TOGETHER_RATIO: f32 = 0.9;

/// `PdfBlockStyle`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockStyle {
    pub fill: Option<Color>,
    pub text: Option<Color>,
    pub padding: f32,
    pub border_top: Option<Color>,
    pub border_bottom: Option<Color>,
    pub border_width: f32,
    pub font_size: Option<f32>,
    pub bold: bool,
    pub width_percent: Option<f32>,
    pub keep_together: bool,
}

impl Default for BlockStyle {
    fn default() -> Self {
        BlockStyle {
            fill: None,
            text: None,
            padding: 0.0,
            border_top: None,
            border_bottom: None,
            border_width: 0.75,
            font_size: None,
            bold: false,
            width_percent: None,
            keep_together: false,
        }
    }
}

impl BlockStyle {
    /// `getOverlaidWith`.
    pub fn overlaid_with(&self, o: &BlockStyle) -> BlockStyle {
        let mut r = self.clone();
        if o.fill.is_some() {
            r.fill = o.fill;
        }
        if o.text.is_some() {
            r.text = o.text;
        }
        if o.padding > 0.0 {
            r.padding = o.padding;
        }
        if o.border_top.is_some() {
            r.border_top = o.border_top;
        }
        if o.border_bottom.is_some() {
            r.border_bottom = o.border_bottom;
        }
        if o.border_width != 0.75 {
            r.border_width = o.border_width;
        }
        if o.font_size.is_some() {
            r.font_size = o.font_size;
        }
        if o.bold {
            r.bold = true;
        }
        if o.width_percent.is_some() {
            r.width_percent = o.width_percent;
        }
        if o.keep_together {
            r.keep_together = true;
        }
        r
    }
}

/// `PdfPalette`.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub ink: Color,
    pub muted: Color,
    pub faint: Color,
    pub rule: Color,
    pub wash: Color,
    pub accent: Color,
    pub accent_wash: Color,
}

/// `PdfRenderContext`: what the theme set.
#[derive(Debug, Clone)]
pub struct RenderContext {
    pub page_size: Size,
    pub margins: Sides,
    pub family: FontFamily,
    pub body_font: FontSpec,
    pub header_font: FontSpec,
    pub table_header_font: FontSpec,
    pub palette: Palette,
    pub block_styles: HashMap<String, BlockStyle>,
    pub show_page_header: bool,
    pub show_page_header_on_first_page: bool,
    pub show_page_footer: bool,
    pub show_page_footer_on_first_page: bool,
}

/// Unicode general category Sc (Unicode 15, as Java 21 knows it).
fn is_currency_symbol(c: char) -> bool {
    matches!(c as u32,
        0x24 | 0xA2..=0xA5 | 0x58F | 0x60B | 0x7FE..=0x7FF | 0x9F2..=0x9F3 | 0x9FB | 0xAF1 | 0xBF9 | 0xE3F | 0x17DB
        | 0x20A0..=0x20C0 | 0xA838 | 0xFDFC | 0xFE69 | 0xFF04 | 0xFFE0..=0xFFE1 | 0xFFE5..=0xFFE6
        | 0x11FDD..=0x11FE0 | 0x1E2FF | 0x1ECB0)
}

/// `PdfTextSupport.separateCurrencySymbol`: a no-break space between a currency sign and a digit.
fn separate_currency_symbol(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut after = false;
    for c in s.chars() {
        if after && crate::format::is_decimal_digit(c) {
            out.push('\u{a0}');
        }
        out.push(c);
        after = is_currency_symbol(c);
    }
    out
}

/// `PdfTextSupport.escapeMarkup`.
pub fn escape_markup(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    for i in 0..c.len() {
        let ch = c[i];
        if matches!(ch, '\\' | '*' | '_' | '`' | '{' | '}') || (ch == '~' && i + 1 < c.len() && c[i + 1] == '~') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn is_safe_link(d: &str) -> bool {
    ["http://", "https://", "mailto:"].iter().any(|p| d.len() > p.len() && d.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p)))
}

fn encode_link_destination(d: &str) -> String {
    d.replace('[', "%5B").replace(']', "%5D").replace('{', "%7B").replace('}', "%7D")
}

fn is_br_tag(s: &str) -> bool {
    // <br\s*/?>, case-insensitive, the whole literal
    let l = s.to_ascii_lowercase();
    let Some(rest) = l.strip_prefix("<br") else { return false };
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}');
    rest == ">" || rest == "/>"
}

/// Java's `Math.round(float)`.
fn java_round(v: f32) -> i32 {
    (v + 0.5f32).floor() as i32
}

pub struct Emitter<'a> {
    ctx: &'a RenderContext,
    tree: &'a Tree,
    post: &'a PostParsed,
    upper: bool,
    content_width: f32,
    max_keep: f32,
    inherited: Option<BlockStyle>,
    text_color: String,
    bg_color: Option<String>,
    in_margin: bool,
    header: Option<Element>,
    footer: Option<Element>,
    page_elements: Vec<Element>,
    pub images: Vec<RgbImage>,
    image_index: HashMap<usize, usize>,
}

/// Where a block goes: the page set itself, or a list of rows.
enum Sink<'s> {
    Page,
    Rows(&'s mut Vec<Element>),
}

impl<'a> Emitter<'a> {
    pub fn new(ctx: &'a RenderContext, tree: &'a Tree, post: &'a PostParsed) -> Self {
        Emitter {
            ctx,
            tree,
            post,
            upper: false,
            content_width: ctx.page_size.w - ctx.margins.x_sum(),
            max_keep: (ctx.page_size.h - ctx.margins.y_sum()) * MAX_KEEP_TOGETHER_RATIO,
            inherited: None,
            text_color: String::new(),
            bg_color: None,
            in_margin: false,
            header: None,
            footer: None,
            page_elements: Vec::new(),
            images: Vec::new(),
            image_index: HashMap::new(),
        }
    }

    fn sink(&mut self, sink: &mut Sink, e: Element) {
        match sink {
            Sink::Page => self.page_elements.push(e),
            Sink::Rows(v) => v.push(e),
        }
    }

    fn styled(&self, font: FontSpec, style: Option<&BlockStyle>, inherit_size: bool) -> FontSpec {
        let eff = match (style, &self.inherited) {
            (None, i) => i.clone(),
            (Some(s), None) => Some(s.clone()),
            (Some(s), Some(i)) => Some(i.overlaid_with(s)),
        };
        let mut r = font;
        if let Some(e) = &eff {
            if let Some(c) = e.text {
                r = r.with_color(c);
            }
            let size_style = if inherit_size { Some(e) } else { style };
            if let Some(sz) = size_style.and_then(|s| s.font_size) {
                r = r.with_size(sz);
            }
            if e.bold {
                r = r.with_font(self.ctx.family.bold);
            }
        }
        r
    }

    fn with_inherited<R>(&mut self, style: &Option<BlockStyle>, f: impl FnOnce(&mut Self) -> R) -> R {
        let old = self.inherited.clone();
        if let Some(s) = style {
            self.inherited = Some(match &old {
                None => s.clone(),
                Some(o) => o.overlaid_with(s),
            });
        }
        let r = f(self);
        self.inherited = old;
        r
    }

    fn decorate(e: &mut Element, style: &Option<BlockStyle>) {
        let Some(s) = style else { return };
        if let Some(f) = s.fill {
            e.fill = Some(f);
        }
        if s.padding > 0.0 {
            e.padding = Sides::all(s.padding);
        } else if s.fill.is_some() {
            e.padding = Sides::all(2.0);
        }
        if let Some(c) = s.border_top {
            e.border.top = Some(BorderStyle::new(c, s.border_width));
        }
        if let Some(c) = s.border_bottom {
            e.border.bottom = Some(BorderStyle::new(c, s.border_width));
        }
    }

    fn style_of(&self, n: usize) -> Option<BlockStyle> {
        let mut ret: Option<BlockStyle> = None;
        for c in self.post.block_classes(n) {
            if let Some(s) = self.ctx.block_styles.get(&c) {
                ret = Some(match ret {
                    None => s.clone(),
                    Some(r) => r.overlaid_with(s),
                });
            }
        }
        ret
    }

    fn font_family(&self, base: &FontSpec) -> FontFamily {
        let f = self.ctx.family;
        if base.font == f.bold { FontFamily { regular: f.bold, bold: f.bold, italic: f.bold_italic, bold_italic: f.bold_italic } } else { f }
    }

    fn protected(&self, markup: String) -> String {
        if !self.in_margin {
            return markup;
        }
        markup.replace('$', &format!("${{color:#{}}}", self.text_color))
    }

    fn last<'v>(lines: &'v mut Vec<String>) -> &'v mut String {
        lines.last_mut().unwrap()
    }

    fn wrapped(&mut self, n: usize, lines: &mut Vec<String>, open: &str, close: &str) {
        Self::last(lines).push_str(open);
        self.visit_inline_children(n, lines);
        Self::last(lines).push_str(close);
    }

    fn visit_inline_children(&mut self, n: usize, lines: &mut Vec<String>) {
        for c in self.tree.children(n) {
            self.visit_inline(c, lines);
        }
    }

    fn visit_inline(&mut self, n: usize, lines: &mut Vec<String>) {
        match self.tree.kind(n).clone() {
            NodeKind::Text(lit) => {
                let s = lit.replace('\t', " ");
                let s = if self.upper { s.to_uppercase() } else { s };
                let m = self.protected(escape_markup(&separate_currency_symbol(&s)));
                Self::last(lines).push_str(&m);
            }
            NodeKind::SoftBreak | NodeKind::HardBreak => lines.push(String::new()),
            NodeKind::Strong => self.wrapped(n, lines, "**", "**"),
            NodeKind::Emphasis => self.wrapped(n, lines, "*", "*"),
            NodeKind::Strikethrough => self.wrapped(n, lines, "~~", "~~"),
            NodeKind::Code(lit) => {
                let m = self.protected(escape_markup(&lit));
                let l = Self::last(lines);
                l.push('`');
                l.push_str(&m);
                l.push('`');
            }
            NodeKind::Link { dest, .. } => {
                if is_safe_link(&dest) {
                    let open = format!("{{link[{}]}}", escape_markup(&encode_link_destination(&dest)));
                    self.wrapped(n, lines, &open, "{link}");
                } else {
                    self.visit_inline_children(n, lines);
                }
            }
            NodeKind::Image { .. } => {}
            NodeKind::HtmlInline(lit) => {
                if is_br_tag(&lit) {
                    lines.push(String::new());
                } else {
                    let m = self.protected(escape_markup(&lit));
                    Self::last(lines).push_str(&m);
                }
            }
            NodeKind::Span { text_color, bg_color } => {
                let old_text = self.text_color.clone();
                let old_bg = self.bg_color.clone();
                let mut open = String::new();
                let mut close = String::new();
                if let Some(bg) = &bg_color {
                    self.bg_color = Some(bg.clone());
                    open = format!("{}{{bg:#{}}}", if old_bg.is_some() { "{bg}" } else { "" }, bg);
                    close = format!("{{bg}}{}", old_bg.as_ref().map(|o| format!("{{bg:#{o}}}")).unwrap_or_default());
                }
                if let Some(tc) = &text_color {
                    self.text_color = tc.clone();
                    open.push_str(&format!("{{color:#{tc}}}"));
                    close = format!("{{color:#{old_text}}}{close}");
                }
                self.wrapped(n, lines, &open, &close);
                self.text_color = old_text;
                self.bg_color = old_bg;
            }
            NodeKind::PageNumber { count } => {
                if self.in_margin {
                    let var = if count { "${total-page-count}" } else { "${total-page-number}" };
                    Self::last(lines).push_str(&escape_markup(var));
                }
            }
            _ => self.visit_inline_children(n, lines),
        }
    }

    fn inline_block(&mut self, parent: usize, base: FontSpec, align: HAlign, keep: bool) -> Option<Element> {
        let mut lines = vec![String::new()];
        self.text_color = base.color.hex();
        self.bg_color = None;
        self.visit_inline_children(parent, &mut lines);
        let non_blank: Vec<&str> = lines.iter().map(|l| java_strip(l)).filter(|l| !l.is_empty()).collect();
        if non_blank.is_empty() {
            return None;
        }
        let family = self.font_family(&base);
        let tokens = richtext::parse_markup(&non_blank.join("\\\n"));
        let runs = richtext::build_runs(&tokens, &family, &family, base.size, base.color);
        let mut rt = Element::rich_text(runs);
        if let helger_pdflayout::element::Kind::RichText(r) = &mut rt.kind {
            // PdfTemplateEmitter: the page number placeholders of a page margin are replaced.
            r.replace_placeholder = self.in_margin;
        }
        if keep {
            rt.keep_together = Some(self.max_keep);
            rt.vert_splittable = false;
        }
        rt.halign = align;
        Some(rt)
    }

    fn add_heading(&mut self, n: usize, level: u8, sink: &mut Sink) {
        let style = self.style_of(n);
        let body = self.ctx.body_font;
        let font = match level {
            1 => FontSpec::new(self.ctx.family.bold, 18.0, Color::BLACK),
            2 => self.ctx.header_font,
            _ => body.with_font(self.ctx.family.bold).with_size(body.size + if level == 3 { 1.0 } else { 0.0 }),
        };
        self.upper = level == 2;
        let f = self.styled(font, style.as_ref(), false);
        let content = self.inline_block(n, f, HAlign::Left, true);
        self.upper = false;
        let Some(content) = content else { return };
        let mut b = Element::boxed(content);
        match level {
            1 => b.margin.bottom = 6.0,
            2 => {
                b.margin.top = 8.0;
                b.margin.bottom = 3.0;
            }
            _ => {
                b.margin.top = 3.0;
                b.margin.bottom = 2.0;
            }
        }
        Self::decorate(&mut b, &style);
        self.sink(sink, b);
    }

    fn add_image(&mut self, n: usize, sink: &mut Sink) {
        let NodeKind::Image { dest, title } = self.tree.kind(n).clone() else { return };
        let Some(img) = self.post.images.get(&n) else { return };
        let ratio = img.width as f32 / img.height as f32;
        let mut h = if dest == "attachment:logo" { LOGO_HEIGHT } else { img.height as f32 };
        let hpx = postparse::image_height_px(&dest, &title).unwrap_or(0);
        if hpx > 0 {
            h = hpx as f32 * POINTS_PER_CSS_PIXEL;
        }
        let mut w = h * ratio;
        let max_w = if hpx > 0 { self.content_width } else { MAX_IMAGE_WIDTH };
        if w > max_w {
            w = max_w;
            h = w / ratio;
        }
        if h > self.max_keep {
            h = self.max_keep;
            w = h * ratio;
        }
        let idx = *self.image_index.entry(n).or_insert_with(|| {
            self.images.push(img.clone());
            self.images.len() - 1
        });
        let mut e = Element::image(idx, w, h);
        e.margin.bottom = PARAGRAPH_GAP;
        self.sink(sink, e);
    }

    fn add_paragraph(&mut self, n: usize, sink: &mut Sink) {
        if let Some(f) = self.tree.first(n)
            && matches!(self.tree.kind(f), NodeKind::Image { .. })
            && self.tree.next(f).is_none()
        {
            self.add_image(f, sink);
            return;
        }
        let style = self.style_of(n);
        let f = self.styled(self.ctx.body_font, style.as_ref(), true);
        let Some(content) = self.inline_block(n, f, HAlign::Left, false) else { return };
        let mut b = Element::boxed(content);
        b.margin.bottom = PARAGRAPH_GAP;
        Self::decorate(&mut b, &style);
        self.sink(sink, b);
    }

    fn create_cell(&mut self, cell: usize, font: FontSpec, align: HAlign, padding: f32) -> Element {
        let content = self.inline_block(cell, font, align, false).unwrap_or_else(|| Element::spacer_x(1.0));
        let mut b = Element::boxed(content);
        b.padding = Sides::all(padding);
        b.halign = align;
        b
    }

    fn text_length(&self, n: usize) -> usize {
        self.tree
            .children(n)
            .into_iter()
            .map(|c| match self.tree.kind(c) {
                NodeKind::Text(s) => s.encode_utf16().count(),
                _ => self.text_length(c),
            })
            .sum()
    }

    fn word_lengths(&self, n: usize, longest: &mut usize) {
        for c in self.tree.children(n) {
            match self.tree.kind(c) {
                NodeKind::Text(s) => {
                    for w in s.split(' ') {
                        *longest = (*longest).max(w.encode_utf16().count());
                    }
                }
                _ => self.word_lengths(c, longest),
            }
        }
    }

    fn column_widths(&self, table: usize, ncols: usize) -> Vec<f32> {
        let mut weights = vec![9f32; ncols];
        let mut longest = vec![0i32; ncols];
        let header_scale = self.ctx.table_header_font.size * 1.1f32 / self.ctx.body_font.size;
        for part in self.tree.children(table) {
            let is_head = matches!(self.tree.kind(part), NodeKind::TableHead);
            for row in self.tree.children(part) {
                for (col, cell) in self.tree.children(row).into_iter().enumerate() {
                    if col >= ncols {
                        break;
                    }
                    weights[col] = weights[col].max((self.text_length(cell) as f32).min(40.0));
                    let mut w = 0usize;
                    self.word_lengths(cell, &mut w);
                    let wl = if is_head { java_round(w as f32 * header_scale) } else { w as i32 };
                    longest[col] = longest[col].max(wl);
                }
            }
        }
        let char_w = self.ctx.body_font.size * 0.56f32;
        let mut min = vec![0f32; ncols];
        let mut min_sum = 0f32;
        let mut weight_sum = 0f32;
        for i in 0..ncols {
            min[i] = longest[i] as f32 * char_w + 8f32;
            min_sum += min[i];
            weight_sum += weights[i];
        }
        let rest = (self.content_width - min_sum).max(0.0);
        let mut ret = vec![0f32; ncols];
        let mut sum = 0f32;
        for i in 0..ncols {
            ret[i] = min[i] + rest * weights[i] / weight_sum;
            sum += ret[i];
        }
        for r in ret.iter_mut() {
            *r = *r * 100f32 / sum;
        }
        let min_percent = MIN_COLUMN_WIDTH * 100f32 / self.content_width;
        let mut s2 = 0f32;
        for r in &ret {
            s2 += r.max(min_percent);
        }
        if s2 > 100.001f32 {
            for r in ret.iter_mut() {
                *r = r.max(min_percent) * 100f32 / s2;
            }
        }
        ret
    }

    fn add_table_content(&mut self, table: usize, table_style: &Option<BlockStyle>, sink: &mut Sink) {
        let Some(head) = self.tree.first(table) else { return };
        let Some(first_row) = self.tree.first(head) else { return };
        let ncols = self.tree.children(first_row).len();
        if ncols == 0 {
            return;
        }
        let widths = self.column_widths(table, ncols);
        let mut tbl = Element::table(widths.iter().map(|w| WidthSpec::Perc(*w)).collect());
        let show_header = self.text_length(first_row) > 0;
        if show_header {
            tbl.set_header_row_count(1);
        }
        for part in self.tree.children(table) {
            let is_head = matches!(self.tree.kind(part), NodeKind::TableHead);
            if !is_head && !matches!(self.tree.kind(part), NodeKind::TableBody) {
                continue;
            }
            if is_head && !show_header {
                continue;
            }
            for row_node in self.tree.children(part) {
                if !matches!(self.tree.kind(row_node), NodeKind::TableRow) {
                    break;
                }
                let style = self.style_of(row_node);
                let base = if is_head { self.ctx.table_header_font } else { self.ctx.body_font };
                let padding = match &style {
                    Some(s) if s.padding > 0.0 => s.padding,
                    _ => CELL_PADDING,
                };
                let mut row = Element::table_row();
                row.keep_together = Some(self.max_keep);
                row.vert_splittable = false;
                let mut col = 0;
                for cell_node in self.tree.children(row_node) {
                    let NodeKind::TableCell(al) = self.tree.kind(cell_node).clone() else { break };
                    let align = match al {
                        Some(Align::Right) => HAlign::Right,
                        Some(Align::Center) => HAlign::Center,
                        _ => HAlign::Left,
                    };
                    self.upper = is_head;
                    let f = self.styled(base, style.as_ref(), !is_head);
                    let content = self.create_cell(cell_node, f, align, padding);
                    self.upper = false;
                    let mut cell = Element::cell(Some(content));
                    match &style {
                        Some(s) if s.border_top.is_some() => cell.border.top = Some(BorderStyle::new(s.border_top.unwrap(), s.border_width)),
                        _ => {}
                    }
                    if let Some(s) = style.as_ref().filter(|s| s.border_bottom.is_some()) {
                        cell.border.bottom = Some(BorderStyle::new(s.border_bottom.unwrap(), s.border_width));
                    } else if is_head {
                        cell.border.bottom = Some(BorderStyle::new(self.ctx.palette.ink, 1.0));
                    } else {
                        cell.border.bottom = Some(BorderStyle::new(self.ctx.palette.rule, 0.5));
                    }
                    if let Some(f) = style.as_ref().and_then(|s| s.fill) {
                        cell.fill = Some(f);
                    }
                    row.add_column(cell, WidthSpec::Perc(widths[col]));
                    col += 1;
                }
                while col < ncols {
                    row.add_column(Element::cell(Some(Element::spacer_x(-1.0))), WidthSpec::Perc(widths[col]));
                    col += 1;
                }
                tbl.add_row(row);
            }
        }
        let out = match table_style {
            None => tbl,
            Some(_) => {
                let mut b = Element::boxed(tbl);
                Self::decorate(&mut b, table_style);
                b
            }
        };
        self.sink(sink, out);
    }

    fn add_code_block(&mut self, n: usize, literal: &str, sink: &mut Sink) {
        let style = self.style_of(n);
        let font = self.styled(FontSpec::new(self.ctx.family.regular, self.ctx.body_font.size - 1.0, Color::BLACK), style.as_ref(), true);
        let mut lines = Element::vbox();
        let lit = literal.trim_end_matches(postparse::java_is_whitespace);
        for l in lit.split('\n') {
            lines.add_row(Element::text(if l.is_empty() { " " } else { l }, font));
        }
        let mut b = Element::boxed(lines);
        b.fill = Some(Color::gray(0xf5));
        b.padding = Sides::all(4.0);
        b.margin.bottom = PARAGRAPH_GAP;
        Self::decorate(&mut b, &style);
        self.sink(sink, b);
    }

    fn add_list(&mut self, n: usize, ordered: Option<u64>, sink: &mut Sink) {
        let style = self.style_of(n);
        self.with_inherited(&style, |me| {
            let width = if ordered.is_some() { NUMBER_WIDTH } else { BULLET_WIDTH };
            let mut tbl = Element::table(vec![WidthSpec::Abs(width), WidthSpec::Star]);
            let font = me.styled(me.ctx.body_font, None, true);
            let family = me.font_family(&font);
            for (i, item) in me.tree.children(n).into_iter().enumerate() {
                if !matches!(me.tree.kind(item), NodeKind::ListItem) {
                    break;
                }
                let marker = match ordered {
                    Some(start) => format!("{}.", start as i64 + i as i64),
                    None => "\u{2022}".to_string(),
                };
                let runs = richtext::build_runs(&richtext::parse_markup(&escape_markup(&marker)), &family, &family, font.size, font.color);
                let mut content = Vec::new();
                for c in me.tree.children(item) {
                    me.visit_block(c, &mut Sink::Rows(&mut content));
                }
                let mut vb = Element::vbox();
                for c in content {
                    vb.add_row(c);
                }
                let mut row = Element::table_row();
                row.add_column(Element::cell(Some(Element::rich_text(runs))), WidthSpec::Abs(width));
                row.add_column(Element::cell(Some(vb)), WidthSpec::Star);
                tbl.add_row(row);
            }
            let mut b = Element::boxed(tbl);
            b.margin.bottom = PARAGRAPH_GAP;
            Self::decorate(&mut b, &style);
            me.sink(sink, b);
        });
    }

    fn group_box(content: Element, style: &Option<BlockStyle>) -> Element {
        let mut b = Element::boxed(content);
        b.margin.bottom = PARAGRAPH_GAP;
        Self::decorate(&mut b, style);
        b
    }

    fn group_content(&self, style: &Option<BlockStyle>) -> Element {
        let mut v = Element::vbox();
        if style.as_ref().is_some_and(|s| s.keep_together) {
            v.keep_together = Some(self.max_keep);
            v.vert_splittable = false;
        }
        v
    }

    fn has_page_break(&self, g: usize) -> bool {
        self.tree.children(g).into_iter().any(|c| match self.tree.kind(c) {
            NodeKind::PageBreak => true,
            NodeKind::Group { row: false } => self.has_page_break(c),
            _ => false,
        })
    }

    fn stacked_parts(&mut self, g: usize, style: &Option<BlockStyle>) -> Vec<Vec<Element>> {
        let mut parts: Vec<Vec<Element>> = vec![Vec::new()];
        let _ = style;
        for c in self.tree.children(g) {
            match self.tree.kind(c) {
                NodeKind::PageBreak => parts.push(Vec::new()),
                NodeKind::Group { row: false } if self.has_page_break(c) => {
                    let cs = self.style_of(c);
                    let sub = self.with_inherited(&cs, |me| me.stacked_parts(c, &cs));
                    let mut first = true;
                    for part in sub {
                        if !first {
                            parts.push(Vec::new());
                        }
                        first = false;
                        if !part.is_empty() {
                            let mut v = self.group_content(&cs);
                            for e in part {
                                v.add_row(e);
                            }
                            parts.last_mut().unwrap().push(Self::group_box(v, &cs));
                        }
                    }
                }
                _ => {
                    let mut rows = std::mem::take(parts.last_mut().unwrap());
                    self.visit_block(c, &mut Sink::Rows(&mut rows));
                    *parts.last_mut().unwrap() = rows;
                }
            }
        }
        parts
    }

    fn add_stacked_group(&mut self, g: usize, style: &Option<BlockStyle>, sink: &mut Sink) {
        if matches!(sink, Sink::Page) && self.has_page_break(g) {
            let mut first = true;
            for part in self.stacked_parts(g, style) {
                if !first {
                    self.sink(sink, Element::page_break(true));
                }
                first = false;
                if !part.is_empty() {
                    let mut v = self.group_content(style);
                    for e in part {
                        v.add_row(e);
                    }
                    let b = Self::group_box(v, style);
                    self.sink(sink, b);
                }
            }
        } else {
            let mut rows = Vec::new();
            for c in self.tree.children(g) {
                self.visit_block(c, &mut Sink::Rows(&mut rows));
            }
            let mut v = self.group_content(style);
            for e in rows {
                v.add_row(e);
            }
            let b = Self::group_box(v, style);
            self.sink(sink, b);
        }
    }

    fn add_row_group(&mut self, g: usize, style: &Option<BlockStyle>, sink: &mut Sink) {
        let mut row = Element::hbox();
        row.keep_together = Some(self.max_keep);
        row.vert_splittable = false;
        let row_width = self.content_width;
        let mut fixed = 0f32;
        let mut stars = 0;
        let cells = self.tree.children(g);
        for &c in &cells {
            let cs = if matches!(self.tree.kind(c), NodeKind::Group { .. }) { self.style_of(c) } else { None };
            match cs.and_then(|s| s.width_percent) {
                Some(w) => fixed += w,
                None => stars += 1,
            }
        }
        for (i, &c) in cells.iter().enumerate() {
            let is_group = matches!(self.tree.kind(c), NodeKind::Group { .. });
            let cs = if is_group { self.style_of(c) } else { None };
            let pct = cs.as_ref().and_then(|s| s.width_percent).unwrap_or((100f32 - fixed) / stars.max(1) as f32);
            self.content_width = row_width * pct / 100f32 - ROW_GAP;
            let cell_group = matches!(self.tree.kind(c), NodeKind::Group { row: false });
            let mut rows = Vec::new();
            if cell_group {
                self.with_inherited(&cs, |me| {
                    for ch in me.tree.children(c) {
                        me.visit_block(ch, &mut Sink::Rows(&mut rows));
                    }
                });
            } else {
                self.visit_block(c, &mut Sink::Rows(&mut rows));
            }
            self.content_width = row_width;
            let mut v = Element::vbox();
            for e in rows {
                v.add_row(e);
            }
            let mut b = Element::boxed(v);
            Self::decorate(&mut b, if cell_group { &cs } else { &None });
            if i + 1 < cells.len() {
                b.margin.right = ROW_GAP;
            }
            let w = cs.as_ref().and_then(|s| s.width_percent);
            row.add_column(b, w.map(WidthSpec::Perc).unwrap_or(WidthSpec::Star));
        }
        let b = Self::group_box(row, style);
        self.sink(sink, b);
    }

    fn visit_block(&mut self, n: usize, sink: &mut Sink) {
        match self.tree.kind(n).clone() {
            NodeKind::Heading(l) => self.add_heading(n, l, sink),
            NodeKind::Paragraph => self.add_paragraph(n, sink),
            NodeKind::BulletList => self.add_list(n, None, sink),
            NodeKind::OrderedList(s) => self.add_list(n, Some(s), sink),
            NodeKind::BlockQuote => {
                let style = self.style_of(n);
                self.with_inherited(&style, |me| {
                    let mut rows = Vec::new();
                    for c in me.tree.children(n) {
                        me.visit_block(c, &mut Sink::Rows(&mut rows));
                    }
                    let mut v = Element::vbox();
                    for e in rows {
                        v.add_row(e);
                    }
                    let mut b = Element::boxed(v);
                    Self::decorate(&mut b, &style);
                    b.padding.left = b.padding.left.max(6.0);
                    b.border.left = Some(BorderStyle::new(Color::GRAY, 2.0));
                    b.margin.bottom = PARAGRAPH_GAP;
                    me.sink(sink, b);
                });
            }
            NodeKind::FencedCode(lit) | NodeKind::IndentedCode(lit) => self.add_code_block(n, &lit, sink),
            NodeKind::ThematicBreak => {
                let style = self.style_of(n);
                let styled = style.as_ref().filter(|s| s.border_top.is_some());
                let mut b = Element::boxed(Element::spacer_y(1.0));
                b.border.top = Some(match styled {
                    Some(s) => BorderStyle::new(s.border_top.unwrap(), s.border_width),
                    None => BorderStyle::new(Color::GRAY, 0.75),
                });
                b.margin.top = 4.0;
                b.margin.bottom = 4.0;
                self.sink(sink, b);
            }
            NodeKind::Table => {
                let style = self.style_of(n);
                self.with_inherited(&style, |me| me.add_table_content(n, &style, sink));
            }
            NodeKind::Image { .. } => self.add_image(n, sink),
            NodeKind::HtmlBlock(lit) => {
                let style = self.style_of(n);
                let f = self.styled(self.ctx.body_font, style.as_ref(), true);
                self.sink(sink, Element::text(java_strip(&lit), f));
            }
            NodeKind::Group { row } => {
                let style = self.style_of(n);
                self.with_inherited(&style, |me| {
                    if row {
                        me.add_row_group(n, &style, sink);
                    } else {
                        me.add_stacked_group(n, &style, sink);
                    }
                });
            }
            NodeKind::PageBreak => {
                if matches!(sink, Sink::Page) {
                    self.sink(sink, Element::page_break(true));
                }
            }
            NodeKind::PageMargin { header } => {
                if if header { !self.ctx.show_page_header } else { !self.ctx.show_page_footer } {
                    return;
                }
                let style = self.style_of(n);
                let mut rows = Vec::new();
                self.in_margin = true;
                self.with_inherited(&style, |me| {
                    for c in me.tree.children(n) {
                        me.visit_block(c, &mut Sink::Rows(&mut rows));
                    }
                });
                self.in_margin = false;
                if !rows.is_empty() {
                    let mut v = Element::vbox();
                    for e in rows {
                        v.add_row(e);
                    }
                    let mut b = Element::boxed(v);
                    if header {
                        b.margin.top = self.ctx.margins.top / 2f32;
                        b.margin.bottom = PARAGRAPH_GAP;
                        Self::decorate(&mut b, &style);
                        self.header = Some(b);
                    } else {
                        b.margin.top = PARAGRAPH_GAP;
                        Self::decorate(&mut b, &style);
                        self.footer = Some(b);
                    }
                }
            }
            _ => {
                for c in self.tree.children(n) {
                    self.visit_block(c, sink);
                }
            }
        }
    }

    /// `emit`: the page set of the tree.
    pub fn emit(mut self) -> Result<(PageSet, Vec<RgbImage>), String> {
        for c in self.tree.children(0) {
            self.visit_block(c, &mut Sink::Page);
        }
        let mut ps = PageSet::new(self.ctx.page_size, self.ctx.margins);
        ps.elements = std::mem::take(&mut self.page_elements);
        if let Some(h) = self.header.take() {
            ps.page_header = Some(h);
            ps.different_first_page_header = !self.ctx.show_page_header_on_first_page;
        }
        if let Some(f) = self.footer.take() {
            ps.page_footer = Some(f);
            ps.different_first_page_footer = !self.ctx.show_page_footer_on_first_page;
        }
        if ps.elements.is_empty() {
            return Err(
                "The template produced no content for the PDF. The reason may be an image that could not be resolved or that PDF cannot show, like SVG.".into(),
            );
        }
        Ok((ps, self.images))
    }
}
