//! The renderable objects of ph-pdf-layout and their three phases: prepare (measure for an
//! available size), split (cut at a page end) and render.
//!
//! Java shares one object between the two halves of a split where it can (the header rows of a
//! table); here the halves get clones, which render the same.

use crate::font::LoadedFont;
use crate::richtext::{self, Annotation, Line, Run};
use crate::spec::*;

/// Where an element draws: the drawing operations of a page.
pub trait Canvas {
    fn fill_rect(&mut self, color: Color, x: f32, y: f32, w: f32, h: f32);
    fn line(&mut self, color: Color, width: f32, x1: f32, y1: f32, x2: f32, y2: f32);
    fn text(&mut self, font: &FontSpec, x: f32, y: f32, char_spacing: f32, text: &str);
    fn image(&mut self, image: usize, x: f32, y: f32, w: f32, h: f32);
    fn link(&mut self, uri: &str, x: f32, y: f32, w: f32, h: f32);
}

/// The fonts of a document, by the index that a `FontSpec` names.
pub struct Fonts<'a> {
    pub fonts: &'a [LoadedFont],
    pub regular: usize,
}

/// `PLRichText`'s prepared state.
#[derive(Debug, Clone)]
pub struct RichText {
    pub runs: Vec<Run>,
    pub line_spacing: f32,
    /// `PLRichText.setReplacePlaceholder` of ph-pdf-layout 8.4.5: `${...}` placeholders in the run
    /// texts are laid out by their estimation and replaced with the page's values before rendering.
    pub replace_placeholder: bool,
    lines: Option<Vec<Line>>,
    text_height: f32,
    descent: f32,
}

/// A line of `AbstractPLText` (`TextAndWidthSpec`).
#[derive(Debug, Clone)]
struct TextLine {
    text: String,
    width: f32,
    #[allow(dead_code)]
    display_as_newline: bool,
}

/// `PLText`'s prepared state.
#[derive(Debug, Clone)]
pub struct Text {
    pub text: String,
    pub font: FontSpec,
    pub line_spacing: f32,
    lines: Vec<TextLine>,
    text_height: f32,
    descent: f32,
}

#[derive(Debug, Clone)]
pub enum Kind {
    /// `PLBox`, or `PLTableCell` when `cell` (a cell keeps its basic data in empty split parts).
    Box {
        child: Option<std::boxed::Box<Element>>,
        child_size: Option<Size>,
        cell: bool,
    },
    VBox {
        rows: Vec<Element>,
        header_rows: usize,
        full_width: bool,
        row_sizes: Vec<Size>,
        elem_sizes: Vec<Size>,
    },
    /// `PLHBox`, or `PLTableRow` when `table_row`.
    HBox {
        cols: Vec<(Element, WidthSpec)>,
        col_sizes: Vec<Size>,
        elem_sizes: Vec<Size>,
        table_row: bool,
    },
    Table {
        widths: Vec<WidthSpec>,
        rows: std::boxed::Box<Element>,
    },
    RichText(RichText),
    Text(Text),
    SpacerX {
        w: f32,
    },
    SpacerY {
        h: f32,
    },
    SpacerXY {
        w: f32,
        h: f32,
    },
    PageBreak {
        force: bool,
    },
    Image {
        image: usize,
        w: f32,
        h: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Element {
    pub kind: Kind,
    prepared: Option<Size>,
    prepare_avail: Size,
    pub min: Size,
    pub max: Size,
    pub margin: Sides,
    pub padding: Sides,
    pub border: Border,
    pub fill: Option<Color>,
    pub halign: HAlign,
    pub valign: VAlign,
    pub vert_splittable: bool,
    /// phlox's `PdfKeepTogether`: not splittable unless prepared taller than this.
    pub keep_together: Option<f32>,
}

/// `PLElementWithSize`.
#[derive(Debug, Clone)]
pub struct Sized {
    pub el: Element,
    pub size: Size,
}

impl Sized {
    pub fn height_full(&self) -> f32 {
        self.size.h + self.el.outline_y()
    }
    pub fn size_full(&self) -> Size {
        Size::new(self.size.w + self.el.outline_x(), self.size.h + self.el.outline_y())
    }
}

/// `PLSplitResult`.
#[derive(Debug)]
pub enum Split {
    AllOnFirst,
    AllOnSecond,
    Split(Sized, Sized),
}

impl Element {
    fn new(kind: Kind) -> Self {
        Element {
            kind,
            prepared: None,
            prepare_avail: Size::ZERO,
            min: Size::ZERO,
            max: Size::MAX,
            margin: Sides::default(),
            padding: Sides::default(),
            border: Border::default(),
            fill: None,
            halign: HAlign::Left,
            valign: VAlign::Top,
            vert_splittable: true,
            keep_together: None,
        }
    }

    pub fn boxed(child: Element) -> Self {
        Self::new(Kind::Box { child: Some(std::boxed::Box::new(child)), child_size: None, cell: false })
    }
    pub fn cell(child: Option<Element>) -> Self {
        Self::new(Kind::Box { child: child.map(std::boxed::Box::new), child_size: None, cell: true })
    }
    pub fn vbox() -> Self {
        Self::new(Kind::VBox { rows: Vec::new(), header_rows: 0, full_width: true, row_sizes: Vec::new(), elem_sizes: Vec::new() })
    }
    pub fn hbox() -> Self {
        Self::new(Kind::HBox { cols: Vec::new(), col_sizes: Vec::new(), elem_sizes: Vec::new(), table_row: false })
    }
    pub fn table_row() -> Self {
        Self::new(Kind::HBox { cols: Vec::new(), col_sizes: Vec::new(), elem_sizes: Vec::new(), table_row: true })
    }
    pub fn table(widths: Vec<WidthSpec>) -> Self {
        Self::new(Kind::Table { widths, rows: std::boxed::Box::new(Self::vbox()) })
    }
    pub fn rich_text(runs: Vec<Run>) -> Self {
        Self::new(Kind::RichText(RichText { runs, line_spacing: 1.0, replace_placeholder: false, lines: None, text_height: 0.0, descent: 0.0 }))
    }
    pub fn text(text: &str, font: FontSpec) -> Self {
        let cleaned = text.replace("\r\n", "\n").replace('\r', "\n");
        Self::new(Kind::Text(Text { text: cleaned, font, line_spacing: 1.0, lines: Vec::new(), text_height: 0.0, descent: 0.0 }))
    }
    pub fn spacer_x(w: f32) -> Self {
        Self::new(Kind::SpacerX { w })
    }
    pub fn spacer_y(h: f32) -> Self {
        Self::new(Kind::SpacerY { h })
    }
    pub fn page_break(force: bool) -> Self {
        Self::new(Kind::PageBreak { force })
    }
    pub fn image(image: usize, w: f32, h: f32) -> Self {
        Self::new(Kind::Image { image, w, h })
    }

    /// Adds a row to a `PLVBox` (or the rows of a table).
    pub fn add_row(&mut self, row: Element) {
        match &mut self.kind {
            Kind::VBox { rows, .. } => rows.push(row),
            Kind::Table { rows, .. } => rows.add_row(row),
            _ => panic!("add_row on {:?}", self.kind_name()),
        }
    }
    /// Adds a column to a `PLHBox` or a cell to a `PLTableRow`.
    pub fn add_column(&mut self, col: Element, width: WidthSpec) {
        match &mut self.kind {
            Kind::HBox { cols, .. } => cols.push((col, width)),
            _ => panic!("add_column on {:?}", self.kind_name()),
        }
    }
    pub fn set_header_row_count(&mut self, n: usize) {
        match &mut self.kind {
            Kind::VBox { header_rows, .. } => *header_rows = n,
            Kind::Table { rows, .. } => rows.set_header_row_count(n),
            _ => {}
        }
    }
    pub fn row_count(&self) -> usize {
        match &self.kind {
            Kind::VBox { rows, .. } => rows.len(),
            Kind::Table { rows, .. } => rows.row_count(),
            _ => 0,
        }
    }
    pub fn is_page_break(&self) -> Option<bool> {
        match self.kind {
            Kind::PageBreak { force } => Some(force),
            _ => None,
        }
    }

    fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Box { .. } => "Box",
            Kind::VBox { .. } => "VBox",
            Kind::HBox { .. } => "HBox",
            Kind::Table { .. } => "Table",
            Kind::RichText(_) => "RichText",
            Kind::Text(_) => "Text",
            Kind::SpacerX { .. } => "SpacerX",
            Kind::SpacerY { .. } => "SpacerY",
            Kind::SpacerXY { .. } => "SpacerXY",
            Kind::PageBreak { .. } => "PageBreak",
            Kind::Image { .. } => "Image",
        }
    }

    /// An `AbstractPLElement`: has margin, border, padding, fill and a minimum and maximum size.
    fn is_element(&self) -> bool {
        matches!(self.kind, Kind::Box { .. } | Kind::RichText(_) | Kind::Text(_) | Kind::Image { .. })
    }

    /// Implements `IPLSplittableObject`.
    fn is_splittable_type(&self) -> bool {
        !matches!(self.kind, Kind::Image { .. } | Kind::PageBreak { .. })
    }

    pub fn is_vert_splittable(&self) -> bool {
        match &self.kind {
            Kind::Box { child, .. } => self.vert_splittable && child.as_ref().is_some_and(|c| c.is_vert_splittable()),
            Kind::Table { rows, .. } => rows.vert_splittable,
            Kind::Image { .. } | Kind::PageBreak { .. } => false,
            _ => self.vert_splittable,
        }
    }

    pub fn can_split_vert(&self, force: bool) -> bool {
        if force { self.is_splittable_type() } else { self.is_vert_splittable() }
    }

    pub fn outline_top(&self) -> f32 {
        if self.is_element() {
            self.margin.top + self.border.top_width() + self.padding.top
        } else if matches!(self.kind, Kind::Table { .. }) {
            self.margin.top
        } else {
            0.0
        }
    }
    pub fn outline_left(&self) -> f32 {
        if self.is_element() {
            self.margin.left + self.border.left_width() + self.padding.left
        } else if matches!(self.kind, Kind::Table { .. }) {
            self.margin.left
        } else {
            0.0
        }
    }
    pub fn outline_x(&self) -> f32 {
        if self.is_element() {
            self.margin.x_sum() + self.border.x_sum() + self.padding.x_sum()
        } else if matches!(self.kind, Kind::Table { .. }) {
            self.margin.x_sum()
        } else {
            0.0
        }
    }
    pub fn outline_y(&self) -> f32 {
        if self.is_element() {
            self.margin.y_sum() + self.border.y_sum() + self.padding.y_sum()
        } else if matches!(self.kind, Kind::Table { .. }) {
            self.margin.y_sum()
        } else {
            0.0
        }
    }

    pub fn prepared_size(&self) -> Size {
        self.prepared.expect("element not prepared")
    }

    /// `getRenderSize` of the prepared size.
    pub fn render_size(&self) -> Size {
        let p = self.prepared_size();
        if !self.is_element() {
            return p;
        }
        let mut w = self.min.w.max(p.w);
        let mut h = self.min.h.max(p.h);
        w = self.max.w.min(w);
        h = self.max.h.min(h);
        if matches!(self.kind, Kind::Box { .. }) {
            // full width
            w = self.prepare_avail.w - self.outline_x();
        }
        Size::new(w, h)
    }

    fn mark_prepared(&mut self, s: Size) {
        self.prepared = Some(s);
    }

    pub fn set_min_size(&mut self, w: f32, h: f32) {
        self.min = Size::new(w, h);
    }

    /// `prepare`: measures the element for the available size and returns its render size.
    /// `IPLRenderableObject.beforeRender` of ph-pdf-layout 8.4.5, for this element and the elements
    /// inside it: a rich text that replaces placeholders is laid out again with the values of the
    /// page; its prepared size stays the one of the preparation.
    pub fn before_render(&mut self, fonts: &Fonts, values: &[(String, String)]) {
        let avail_w = self.prepare_avail.w - self.outline_x();
        match &mut self.kind {
            Kind::Box { child: Some(c), .. } => c.before_render(fonts, values),
            Kind::VBox { rows, .. } => rows.iter_mut().for_each(|r| r.before_render(fonts, values)),
            Kind::HBox { cols, .. } => cols.iter_mut().for_each(|(c, _)| c.before_render(fonts, values)),
            Kind::Table { rows, .. } => rows.before_render(fonts, values),
            Kind::RichText(rt) if rt.replace_placeholder && rt.lines.is_some() => {
                if let Some(runs) = richtext::runs_with_replacements(&rt.runs, values) {
                    rt.lines = Some(richtext::layout(&runs, avail_w, fonts.fonts));
                }
            }
            _ => {}
        }
    }

    pub fn prepare(&mut self, fonts: &Fonts, avail_w: f32, avail_h: f32) -> Size {
        self.prepare_avail = Size::new(avail_w, avail_h);
        let s = self.on_prepare(fonts, avail_w, avail_h);
        self.prepared = Some(s);
        if let Some(max) = self.keep_together {
            self.vert_splittable = s.h > max;
        }
        self.render_size()
    }

    fn on_prepare(&mut self, fonts: &Fonts, avail_w: f32, avail_h: f32) -> Size {
        let ow = self.outline_x();
        let oh = self.outline_y();
        match &mut self.kind {
            Kind::Box { child, child_size, .. } => {
                let Some(c) = child else { return Size::ZERO };
                let cs = c.prepare(fonts, avail_w - ow, avail_h - oh);
                *child_size = Some(cs);
                Size::new(cs.w + c.outline_x(), cs.h + c.outline_y())
            }
            Kind::VBox { rows, full_width, row_sizes, elem_sizes, .. } => {
                let ew = avail_w - ow;
                let eh = avail_h - oh;
                let n = rows.len();
                *row_sizes = vec![Size::ZERO; n];
                *elem_sizes = vec![Size::ZERO; n];
                let mut max_net = 0f32;
                let mut max_full = 0f32;
                let mut used_full = 0f32;
                // All rows are auto height.
                let rest = eh;
                let avail_auto = if n == 0 { 0.0 } else { rest / n as f32 };
                let avail_auto_all = avail_auto * n as f32;
                let mut too_high = vec![None; n];
                let mut remaining_auto = 0f32;
                let mut used_auto_too_high = 0f32;
                for (i, row) in rows.iter_mut().enumerate() {
                    let ps = row.prepare(fonts, ew, avail_auto_all);
                    let hf = ps.h + row.outline_y();
                    if hf <= avail_auto {
                        used_full += hf;
                        remaining_auto += avail_auto - hf;
                        max_net = max_net.max(ps.w);
                        let wf = ps.w + row.outline_x();
                        max_full = max_full.max(wf);
                        row_sizes[i] = Size::new(if *full_width { ew } else { wf }, hf);
                        elem_sizes[i] = ps;
                    } else {
                        too_high[i] = Some(ps);
                        remaining_auto += avail_auto;
                        used_auto_too_high += hf;
                    }
                }
                for (i, row) in rows.iter_mut().enumerate() {
                    let Some(ps) = too_high[i] else { continue };
                    // Java prepares the row again for its share of the height; the size of these
                    // elements does not depend on the available height.
                    let hf = ps.h + row.outline_y();
                    max_net = max_net.max(ps.w);
                    let wf = ps.w + row.outline_x();
                    max_full = max_full.max(wf);
                    used_full += hf;
                    row_sizes[i] = Size::new(if *full_width { ew } else { wf }, hf);
                    elem_sizes[i] = ps;
                }
                let _ = (remaining_auto, used_auto_too_high);
                for (i, row) in rows.iter_mut().enumerate() {
                    if row.is_element() {
                        let w = if *full_width { ew - row.outline_x() } else { max_net };
                        let h = row_sizes[i].h - row.outline_y();
                        row.set_min_size(w, h);
                    }
                }
                Size::new(max_full, used_full)
            }
            Kind::HBox { cols, col_sizes, elem_sizes, .. } => {
                let ew = avail_w - ow;
                let eh = avail_h - oh;
                let n = cols.len();
                *col_sizes = vec![Size::ZERO; n];
                *elem_sizes = vec![Size::ZERO; n];
                let mut used_w = 0f32;
                let mut max_col_h_full = 0f32;
                let mut max_h_net = 0f32;
                let stars = cols.iter().filter(|(_, w)| *w == WidthSpec::Star).count();
                let mut rest_w = ew;
                for (i, (el, ws)) in cols.iter_mut().enumerate() {
                    if ws.is_absolute() {
                        let cw = ws.effective(ew);
                        let ps = el.prepare(fonts, cw, eh);
                        used_w += cw;
                        rest_w -= cw;
                        max_h_net = max_h_net.max(ps.h);
                        let hf = ps.h + el.outline_y();
                        max_col_h_full = max_col_h_full.max(hf);
                        col_sizes[i] = Size::new(cw, hf);
                        elem_sizes[i] = ps;
                    }
                }
                let _ = rest_w;
                // Auto columns are not used by phlox.
                let rest_w = ew - used_w;
                for (i, (el, ws)) in cols.iter_mut().enumerate() {
                    if *ws == WidthSpec::Star {
                        let cw = rest_w / stars as f32;
                        let ps = el.prepare(fonts, cw, eh);
                        used_w += cw;
                        max_h_net = max_h_net.max(ps.h);
                        let hf = ps.h + el.outline_y();
                        max_col_h_full = max_col_h_full.max(hf);
                        col_sizes[i] = Size::new(cw, hf);
                        elem_sizes[i] = ps;
                    }
                }
                for (i, (el, _)) in cols.iter_mut().enumerate() {
                    if el.is_element() {
                        let w = col_sizes[i].w - el.outline_x();
                        el.set_min_size(w, max_h_net);
                    }
                }
                Size::new(used_w, max_col_h_full)
            }
            Kind::Table { rows, .. } => {
                let s = rows.prepare(fonts, avail_w - ow, avail_h - oh);
                Size::new(s.w + rows.outline_x(), s.h + rows.outline_y())
            }
            Kind::RichText(rt) => {
                let ew = avail_w - ow;
                let mut th = 0f32;
                let mut ds = 0f32;
                for r in &rt.runs {
                    let f = &fonts.fonts[r.font.font];
                    th = th.max(f.text_height(r.font.size));
                    ds = ds.max(f.descent(r.font.size));
                }
                rt.text_height = th;
                rt.descent = ds;
                let estimated = if rt.replace_placeholder { richtext::runs_with_replacements(&rt.runs, &richtext::estimation_replacements()) } else { None };
                let lines = richtext::layout(estimated.as_deref().unwrap_or(&rt.runs), ew, fonts.fonts);
                let mut mw = 0f32;
                for l in &lines {
                    mw = mw.max(l.width);
                }
                let h = height_of_lines(lines.len(), th, rt.line_spacing, false);
                rt.lines = Some(lines);
                Size::new(mw, h)
            }
            Kind::Text(t) => {
                let ew = avail_w - ow;
                let f = &fonts.fonts[t.font.font];
                t.text_height = f.text_height(t.font.size);
                t.descent = f.descent(t.font.size);
                if t.text.is_empty() {
                    t.lines.clear();
                    return Size::new(0.0, t.text_height);
                }
                t.lines = fit_to_width(f, &t.text, t.font.size, ew);
                let mut mw = f32::MIN_POSITIVE;
                for l in &t.lines {
                    mw = mw.max(l.width);
                }
                Size::new(mw, height_of_lines(t.lines.len(), t.text_height, t.line_spacing, false))
            }
            Kind::SpacerX { w } => Size::new(if *w > 0.0 { *w } else { avail_w - ow }, 0.0),
            Kind::SpacerY { h } => Size::new(0.0, if *h > 0.0 { *h } else { avail_h - oh }),
            Kind::SpacerXY { w, h } => Size::new(w.min(avail_w - ow), h.min(avail_h - oh)),
            Kind::PageBreak { .. } => Size::ZERO,
            Kind::Image { w, h, .. } => Size::new(*w, *h),
        }
    }

    /// A copy for a split part: the basic data that `setBasicDataFrom` copies.
    fn basic_copy(&self, kind: Kind) -> Element {
        let mut e = Element::new(kind);
        e.prepare_avail = self.prepare_avail;
        if self.is_element() || matches!(self.kind, Kind::Table { .. }) {
            e.margin = self.margin;
        }
        if self.is_element() {
            e.border = self.border;
            e.padding = self.padding;
            e.fill = self.fill;
            e.halign = self.halign;
            e.valign = self.valign;
        }
        e.vert_splittable = self.vert_splittable;
        e
    }

    /// `splitElementVert`. On `Split::Split` the element is left emptied, because its parts
    /// were moved into the result; on the other results it is unchanged.
    pub fn split_vert(&mut self, fonts: &Fonts, avail_w: f32, avail_h: f32, force: bool) -> Split {
        let shell = self.basic_copy(Kind::SpacerX { w: 0.0 });
        let with = |kind: Kind| {
            let mut e = shell.clone();
            e.kind = kind;
            e
        };
        let (smin, smax, psize) = (self.min, self.max, self.prepared);
        let spacer = match self.kind {
            Kind::SpacerXY { w, .. } => Some((true, w)),
            Kind::SpacerY { .. } => Some((false, 0.0)),
            _ => None,
        };
        match &mut self.kind {
            Kind::Box { child, child_size, cell } => {
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                if psize.expect("element not prepared").h <= avail_h {
                    return Split::AllOnFirst;
                }
                let cell = *cell;
                let Some(c) = child.as_mut() else { return Split::AllOnSecond };
                if !c.can_split_vert(force) {
                    return Split::AllOnSecond;
                }
                let split_w = child_size.expect("box not prepared").w;
                let split_h = avail_h - c.outline_y();
                match c.split_vert(fonts, split_w, split_h, force) {
                    Split::Split(a, b) => {
                        let mk = |part: Sized, splittable: bool| {
                            let hf = part.height_full();
                            let mut e = with(Kind::Box { child: Some(std::boxed::Box::new(part.el)), child_size: Some(part.size), cell });
                            e.vert_splittable = splittable;
                            e.min = Size::new(smin.w, 0.0);
                            e.max = Size::new(smax.w, f32::MAX);
                            let s = Size::new(avail_w, hf);
                            e.mark_prepared(s);
                            Sized { el: e, size: s }
                        };
                        Split::Split(mk(a, false), mk(b, true))
                    }
                    other => other,
                }
            }
            Kind::VBox { rows, header_rows, full_width, row_sizes, elem_sizes } => {
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                let any_splittable = rows.iter().any(|r| r.is_vert_splittable());
                if !force && !any_splittable && rows.len() - *header_rows <= 1 {
                    return Split::AllOnSecond;
                }
                let hr = *header_rows;
                let fw = *full_width;
                let n = rows.len();
                let mut hsum = 0f32;
                for s in &row_sizes[..hr] {
                    hsum += s.h;
                }
                // The rows k.. do not fit completely on the first part.
                let mut used1 = hsum;
                let mut k = hr;
                while k < n && used1 + row_sizes[k].h <= avail_h {
                    used1 += row_sizes[k].h;
                    k += 1;
                }
                if k == n {
                    return if k == hr { Split::AllOnSecond } else { Split::AllOnFirst };
                }
                let force_row = force && k == hr;
                let mut parts = None;
                if rows[k].can_split_vert(force_row) {
                    let sw = elem_sizes[k].w;
                    let sh = avail_h - used1 - rows[k].outline_y();
                    if let Split::Split(a, b) = rows[k].split_vert(fonts, sw, sh, force_row) {
                        parts = Some((a, b));
                    }
                }
                if parts.is_none() && k == hr {
                    return Split::AllOnSecond;
                }
                let mut r1 = std::mem::take(rows);
                let mut rs1 = std::mem::take(row_sizes);
                let mut es1 = std::mem::take(elem_sizes);
                let tail_r = r1.split_off(k);
                let tail_rs = rs1.split_off(k);
                let tail_es = es1.split_off(k);
                let mut r2: Vec<Element> = r1[..hr].to_vec();
                let mut rs2: Vec<Size> = rs1[..hr].to_vec();
                let mut es2: Vec<Size> = es1[..hr].to_vec();
                r2.extend(tail_r);
                rs2.extend(tail_rs);
                es2.extend(tail_es);
                if let Some((a, b)) = parts {
                    used1 += a.height_full();
                    rs1.push(a.size_full());
                    es1.push(a.size);
                    r1.push(a.el);
                    rs2[hr] = b.size_full();
                    es2[hr] = b.size;
                    r2[hr] = b.el;
                }
                let mut used2 = hsum;
                for s in &rs2[hr..] {
                    used2 += s.h;
                }
                let mk = |rows: Vec<Element>, rs: Vec<Size>, es: Vec<Size>, used: f32, splittable: bool| {
                    let mut e = with(Kind::VBox { rows, header_rows: hr, full_width: fw, row_sizes: rs, elem_sizes: es });
                    e.vert_splittable = splittable;
                    let s = Size::new(avail_w, used);
                    e.mark_prepared(s);
                    Sized { el: e, size: s }
                };
                Split::Split(mk(r1, rs1, es1, used1, false), mk(r2, rs2, es2, used2, true))
            }
            Kind::HBox { cols, col_sizes, elem_sizes, table_row } => {
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                let n = cols.len();
                let necessary = (0..n).any(|i| cols[i].0.can_split_vert(force) && col_sizes[i].h > avail_h);
                if !necessary {
                    return Split::AllOnFirst;
                }
                let table_row = *table_row;
                let empty = |i: usize| -> Element {
                    let src = &cols[i].0;
                    if table_row {
                        let mut c = src.basic_copy(Kind::Box { child: None, child_size: None, cell: true });
                        c.prepare(fonts, col_sizes[i].w, avail_h);
                        c
                    } else {
                        let mut c = Element::new(Kind::SpacerXY { w: col_sizes[i].w, h: avail_h });
                        c.prepare(fonts, col_sizes[i].w, avail_h);
                        c
                    }
                };
                let mut c1: Vec<(Element, WidthSpec)> = (0..n).map(|i| (empty(i), cols[i].1)).collect();
                let mut c2: Vec<(Element, WidthSpec)> = (0..n).map(|i| (empty(i), cols[i].1)).collect();
                let (mut net1, mut net2, mut full1, mut full2) = (0f32, 0f32, 0f32, 0f32);
                let mut cs1 = vec![Size::ZERO; n];
                let mut cs2 = vec![Size::ZERO; n];
                let mut es1 = vec![Size::ZERO; n];
                let mut es2 = vec![Size::ZERO; n];
                let (mut on_first, mut on_second) = (0, 0);
                // 0 = all on first, 1 = all on second, 2 = split (parts already placed).
                let mut placed = vec![0u8; n];
                for i in 0..n {
                    let el = &cols[i].0;
                    let cw = col_sizes[i].w;
                    let ch = col_sizes[i].h;
                    let ewn = elem_sizes[i].w;
                    let res = if ch > avail_h {
                        if el.can_split_vert(force) {
                            // Split a copy, because the whole row may still go on one part.
                            let mut tmp = el.clone();
                            tmp.split_vert(fonts, ewn, avail_h - el.outline_y(), force)
                        } else {
                            Split::AllOnSecond
                        }
                    } else {
                        Split::AllOnFirst
                    };
                    match res {
                        Split::Split(a, b) => {
                            cs1[i] = Size::new(cw, a.height_full());
                            cs2[i] = Size::new(cw, b.height_full());
                            es1[i] = Size::new(ewn, a.size.h);
                            es2[i] = Size::new(ewn, b.size.h);
                            c1[i].0 = a.el;
                            c2[i].0 = b.el;
                            placed[i] = 2;
                        }
                        Split::AllOnFirst => {
                            cs1[i] = Size::new(cw, el.prepared_size().h + el.outline_y());
                            cs2[i] = Size::new(cw, 0.0);
                            es1[i] = Size::new(ewn, el.prepared_size().h);
                            es2[i] = Size::new(ewn, 0.0);
                            on_first += 1;
                        }
                        Split::AllOnSecond => {
                            cs1[i] = Size::new(cw, 0.0);
                            cs2[i] = Size::new(cw, el.prepared_size().h + el.outline_y());
                            es1[i] = Size::new(ewn, 0.0);
                            es2[i] = Size::new(ewn, el.prepared_size().h);
                            placed[i] = 1;
                            on_second += 1;
                        }
                    }
                    net1 = net1.max(es1[i].h);
                    net2 = net2.max(es2[i].h);
                    full1 = full1.max(cs1[i].h);
                    full2 = full2.max(cs2[i].h);
                }
                if n == on_first || net2 <= 0.0 {
                    return Split::AllOnFirst;
                }
                if n == on_second || net1 <= 0.0 {
                    return Split::AllOnSecond;
                }
                for (i, (el, _)) in std::mem::take(cols).into_iter().enumerate() {
                    match placed[i] {
                        0 => c1[i].0 = el,
                        1 => c2[i].0 = el,
                        _ => {}
                    }
                }
                for i in 0..n {
                    for (cols_x, net, full, cs, es) in [(&mut c1, net1, full1, &mut cs1, &mut es1), (&mut c2, net2, full2, &mut cs2, &mut es2)] {
                        let e = &mut cols_x[i].0;
                        if e.is_element() {
                            let w = col_sizes[i].w - e.outline_x();
                            e.set_min_size(w, net);
                        } else if let Kind::SpacerXY { h, .. } = &mut e.kind {
                            *h = net;
                            es[i].h = net;
                            cs[i].h = full;
                        }
                    }
                }
                let mk = |cols: Vec<(Element, WidthSpec)>, cs: Vec<Size>, es: Vec<Size>, full: f32, splittable: bool| {
                    let mut e = with(Kind::HBox { cols, col_sizes: cs, elem_sizes: es, table_row });
                    e.vert_splittable = splittable;
                    let s = Size::new(avail_w, full);
                    e.mark_prepared(s);
                    Sized { el: e, size: s }
                };
                Split::Split(mk(c1, cs1, es1, full1, false), mk(c2, cs2, es2, full2, true))
            }
            Kind::Table { widths, rows } => {
                let header_rows = match &rows.kind {
                    Kind::VBox { header_rows, .. } => *header_rows,
                    _ => 0,
                };
                // The first row's borders, for the first row of the second part.
                let first_row = match &rows.kind {
                    Kind::VBox { rows: r, .. } if header_rows == 0 => r.first().cloned(),
                    _ => None,
                };
                match rows.split_vert(fonts, avail_w, avail_h, force) {
                    Split::Split(a, b) => {
                        let mut t1 = with(Kind::Table { widths: widths.clone(), rows: std::boxed::Box::new(a.el) });
                        t1.mark_prepared(a.size);
                        let mut b_el = b.el;
                        let mut t2_size = b.size;
                        if let (Kind::VBox { rows: rows2, row_sizes: rs2, elem_sizes: es2, .. }, Some(orig0)) = (&mut b_el.kind, &first_row)
                            && let Some(new_first) = rows2[0].copy_with_border_top_from(orig0)
                        {
                            let old_full = es2[0].h + rows2[0].outline_y();
                            let new_full = new_first.prepared_size().h + new_first.outline_y();
                            let delta = new_full - old_full;
                            rs2[0].h += delta;
                            es2[0] = new_first.prepared_size();
                            rows2[0] = new_first;
                            if let Some(p) = &mut b_el.prepared {
                                p.h += delta;
                            }
                            t2_size.h += delta;
                        }
                        let mut t2 = with(Kind::Table { widths: widths.clone(), rows: std::boxed::Box::new(b_el) });
                        t2.mark_prepared(t2_size);
                        Split::Split(Sized { el: t1, size: a.size }, Sized { el: t2, size: t2_size })
                    }
                    other => other,
                }
            }
            Kind::RichText(rt) => {
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                let Some(lines) = &rt.lines else { return Split::AllOnSecond };
                let n = lines.len();
                if n == 0 {
                    return Split::AllOnFirst;
                }
                let mut fit = ((avail_h + (rt.line_spacing - 1f32) * rt.text_height) / (rt.text_height * rt.line_spacing)) as i32;
                if fit <= 0 {
                    return Split::AllOnSecond;
                }
                if height_of_lines(fit as usize, rt.text_height, rt.line_spacing, false) > avail_h {
                    fit -= 1;
                }
                if fit <= 0 {
                    return Split::AllOnSecond;
                }
                let fit = fit as usize;
                if fit >= n {
                    return Split::AllOnFirst;
                }
                let mk = |ls: &[Line], splittable: bool| {
                    let runs = richtext::runs_from_lines(ls, fonts.regular);
                    let mut e = with(Kind::RichText(RichText {
                        runs,
                        line_spacing: rt.line_spacing,
                        replace_placeholder: rt.replace_placeholder,
                        lines: Some(ls.to_vec()),
                        text_height: rt.text_height,
                        descent: rt.descent,
                    }));
                    e.vert_splittable = splittable;
                    e.keep_together = None;
                    let mut mw = 0f32;
                    for l in ls {
                        mw = mw.max(l.width);
                    }
                    let s = Size::new(mw, height_of_lines(ls.len(), rt.text_height, rt.line_spacing, false));
                    e.mark_prepared(s);
                    Sized { el: e, size: s }
                };
                Split::Split(mk(&lines[..fit], false), mk(&lines[fit..], true))
            }
            Kind::Text(t) => {
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                let n = t.lines.len();
                let mut cnt = ((avail_h + (t.line_spacing - 1f32) * t.text_height) / (t.text_height * t.line_spacing)) as i32;
                if cnt <= 0 {
                    return Split::AllOnSecond;
                }
                if cnt as usize >= n {
                    return Split::AllOnFirst;
                }
                if height_of_lines(cnt as usize, t.text_height, t.line_spacing, true) > avail_h {
                    cnt -= 1;
                    if cnt <= 0 {
                        return Split::AllOnSecond;
                    }
                }
                let cnt = cnt as usize;
                let mk = |ls: &[TextLine], splittable: bool| {
                    let text = ls.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
                    let mut e = with(Kind::Text(Text {
                        text,
                        font: t.font,
                        line_spacing: t.line_spacing,
                        lines: ls.to_vec(),
                        text_height: t.text_height,
                        descent: t.descent,
                    }));
                    e.vert_splittable = splittable;
                    e.min = Size::new(smin.w, 0.0);
                    e.max = Size::new(smax.w, f32::MAX);
                    let s = Size::new(avail_w, height_of_lines(ls.len(), t.text_height, t.line_spacing, true));
                    e.mark_prepared(s);
                    Sized { el: e, size: s }
                };
                Split::Split(mk(&t.lines[..cnt], false), mk(&t.lines[cnt..], true))
            }
            Kind::SpacerX { .. } => Split::AllOnFirst,
            Kind::SpacerY { .. } | Kind::SpacerXY { .. } => {
                let ph = psize.expect("element not prepared").h;
                if ph <= avail_h {
                    return Split::AllOnFirst;
                }
                if avail_h <= 0.0 {
                    return Split::AllOnSecond;
                }
                let (xy, w) = spacer.expect("spacer");
                let mk = |h: f32| {
                    let mut e = Element::new(if xy { Kind::SpacerXY { w, h } } else { Kind::SpacerY { h } });
                    let s = Size::new(w, h);
                    e.mark_prepared(s);
                    Sized { el: e, size: s }
                };
                Split::Split(mk(avail_h), mk(0.0))
            }
            Kind::PageBreak { .. } | Kind::Image { .. } => Split::AllOnSecond,
        }
    }

    /// `PLTableRow.internalCreatePreparedCopyWithBorderTopFrom`.
    fn copy_with_border_top_from(&self, reference: &Element) -> Option<Element> {
        let (Kind::HBox { cols, col_sizes, elem_sizes, table_row }, Kind::HBox { cols: ref_cols, .. }) = (&self.kind, &reference.kind) else {
            return None;
        };
        let mut new_cols = cols.clone();
        let mut new_cs = col_sizes.clone();
        let mut any = false;
        let mut max_h = 0f32;
        for i in 0..cols.len() {
            let cell = &cols[i].0;
            if cell.border.top.is_none()
                && let Some(rc) = ref_cols.get(i)
                && let Some(bt) = rc.0.border.top
            {
                let mut nc = cell.clone();
                nc.border.top = Some(bt);
                new_cs[i].h += nc.outline_y() - cell.outline_y();
                new_cols[i].0 = nc;
                any = true;
            }
            max_h = max_h.max(new_cs[i].h);
        }
        if !any {
            return None;
        }
        let mut e = self.basic_copy(Kind::HBox { cols: new_cols, col_sizes: new_cs, elem_sizes: elem_sizes.clone(), table_row: *table_row });
        e.vert_splittable = self.vert_splittable;
        let p = self.prepared_size();
        e.mark_prepared(Size::new(p.w, p.h.max(max_h)));
        Some(e)
    }

    /// `PLRenderHelper.fillAndRenderBorder` at the element's position.
    fn fill_and_border(&self, c: &mut dyn Canvas, left: f32, top: f32) {
        let rs = self.render_size();
        let fl = left + self.margin.left;
        let ft = top - self.margin.top;
        let fw = rs.w + self.border.x_sum() + self.padding.x_sum();
        let fh = rs.h + self.border.y_sum() + self.padding.y_sum();
        render_fill_border(c, self.fill, &self.border, fl, ft, fw, fh);
    }

    /// `render`.
    pub fn render(&self, fonts: &Fonts, c: &mut dyn Canvas, left: f32, top: f32, width: f32, height: f32) {
        match &self.kind {
            Kind::Box { child, child_size, .. } => {
                self.fill_and_border(c, left, top);
                if let Some(ch) = child {
                    let rs = self.render_size();
                    let p = self.prepared_size();
                    let off_x = self.halign.indent(rs.w, p.w);
                    let off_y = self.valign.indent(rs.h, p.h);
                    let _ = child_size;
                    ch.render(fonts, c, left + self.outline_left() + off_x, top - self.outline_top() - off_y, rs.w, rs.h);
                }
            }
            Kind::VBox { rows, row_sizes, .. } => {
                let x = left;
                let mut y = top;
                for (i, r) in rows.iter().enumerate() {
                    r.render(fonts, c, x, y, row_sizes[i].w, row_sizes[i].h);
                    y -= row_sizes[i].h;
                }
            }
            Kind::HBox { cols, col_sizes, .. } => {
                let mut x = left;
                for (i, (el, _)) in cols.iter().enumerate() {
                    el.render(fonts, c, x, top, col_sizes[i].w, col_sizes[i].h);
                    x += col_sizes[i].w;
                }
            }
            Kind::Table { rows, .. } => {
                rows.render(fonts, c, left + self.margin.left, top - self.margin.top, width - self.margin.x_sum(), height - self.margin.y_sum());
            }
            Kind::RichText(rt) => self.render_rich_text(rt, fonts, c, left, top),
            Kind::Text(t) => {
                if t.text.is_empty() {
                    return;
                }
                self.fill_and_border(c, left, top);
                let rl = left + self.outline_left();
                let rt = top - self.outline_top();
                let pw = self.prepared_size().w;
                let mut y = rt - t.text_height - t.descent;
                for l in &t.lines {
                    let ix = self.halign.indent(pw, l.width);
                    c.text(&t.font, rl + ix, y, 0.0, &l.text);
                    y -= t.text_height * t.line_spacing;
                }
            }
            Kind::Image { image, w, h } => {
                self.fill_and_border(c, left, top);
                c.image(*image, left + self.outline_left(), top - self.outline_top() - h, *w, *h);
            }
            _ => {}
        }
    }

    fn render_rich_text(&self, rt: &RichText, fonts: &Fonts, c: &mut dyn Canvas, left: f32, top: f32) {
        let Some(lines) = &rt.lines else { return };
        if lines.is_empty() {
            return;
        }
        self.fill_and_border(c, left, top);
        let rl = left + self.outline_left();
        let rtop = top - self.outline_top();
        let pw = self.prepared_size().w;
        let justify = self.halign == HAlign::Justify;
        let block = self.halign == HAlign::Block;
        let n = lines.len();
        for (li, line) in lines.iter().enumerate() {
            let ix = self.halign.indent(pw, line.width);
            let base = rtop - rt.text_height - rt.descent - li as f32 * rt.text_height * rt.line_spacing;
            let last = li == n - 1;
            let mut line_descent = 0f32;
            for s in &line.segments {
                let d = fonts.fonts[s.font.font].descent(s.font.size);
                if d < line_descent {
                    line_descent = d;
                }
            }
            let mut cs = 0f32;
            let nchars: usize = line.segments.iter().map(|s| s.text.encode_utf16().count()).sum();
            if ((justify && !last) || (block && !line.ends_with_hard_break)) && nchars > 1 {
                cs = (pw - line.width) / (nchars - 1) as f32;
            }
            let mut x = rl + ix;
            for s in &line.segments {
                let sx = x;
                let nseg = s.text.encode_utf16().count();
                let full = s.width + nseg as f32 * cs;
                let fs = s.font.size;
                let sy = base - fs * s.baseline_offset_scale;
                if nseg > 0 && full > 0.0 {
                    for a in &s.annotations {
                        if let Annotation::Background { color, line: lh } = a {
                            let (by, bh) = if *lh {
                                (base + line_descent, if last { rt.text_height } else { rt.text_height * rt.line_spacing })
                            } else {
                                let f = &fonts.fonts[s.font.font];
                                (sy + f.descent(fs), f.text_height(fs))
                            };
                            c.fill_rect(*color, sx, by, full, bh);
                        }
                    }
                }
                if nseg > 0 {
                    c.text(&s.font, sx, sy, cs, &s.text);
                }
                for a in &s.annotations {
                    match a {
                        Annotation::Underline { offset, weight } | Annotation::Strikethrough { offset, weight } => {
                            let ly = sy + fs * offset;
                            let lw = fs * weight / 10f32;
                            c.line(s.font.color, lw, sx, ly, sx + full, ly);
                        }
                        Annotation::Hyperlink(uri) => {
                            if !uri.starts_with('#') {
                                c.link(uri, sx, sy, full, fs);
                            }
                        }
                        _ => {}
                    }
                }
                x += full;
            }
        }
    }
}

fn height_of_lines(n: usize, th: f32, spacing: f32, spacing_on_last: bool) -> f32 {
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return th;
    }
    if spacing_on_last {
        return n as f32 * th * spacing;
    }
    (n - 1) as f32 * th * spacing + th
}

/// `LoadedFont.getFitToWidth` / `_getLineFitToWidthForward`.
fn fit_to_width(f: &LoadedFont, text: &str, size: f32, max_w: f32) -> Vec<TextLine> {
    let mut ret = Vec::new();
    for line in text.split('\n') {
        let mut cur: Vec<char> = line.chars().collect();
        let mut sum = 0f32;
        let mut off = 0usize;
        let mut ws_off = 0usize;
        let mut ws_sum = 0f32;
        let mut ws_nl = false;
        while off < cur.len() {
            let cp = cur[off];
            let cw = f.code_point_width(cp as u32) * size / 1000f32;
            if cp.is_whitespace() && !matches!(cp, '\u{a0}' | '\u{2007}' | '\u{202f}') {
                ws_off = off;
                ws_sum = sum;
                ws_nl = cp == '\r' || cp == '\n';
            }
            let nw = sum + cw;
            let mut split = nw > max_w;
            if split && off == 0 {
                split = false;
            }
            if split {
                if ws_off > 0 {
                    ret.push(TextLine { text: cur[..ws_off].iter().collect(), width: ws_sum, display_as_newline: ws_nl });
                    cur.drain(..ws_off + 1);
                } else {
                    ret.push(TextLine { text: cur[..off].iter().collect(), width: sum, display_as_newline: false });
                    cur.drain(..off);
                }
                sum = 0.0;
                off = 0;
                ws_sum = 0.0;
                ws_off = 0;
            } else {
                off += 1;
                sum = nw;
            }
        }
        ret.push(TextLine { text: cur.iter().collect(), width: sum, display_as_newline: true });
    }
    ret
}

/// Fill and border of a rectangle (`PLRenderHelper.fillAndRenderBorder` and `renderBorder`).
pub fn render_fill_border(c: &mut dyn Canvas, fill: Option<Color>, border: &Border, left: f32, top: f32, w: f32, h: f32) {
    if let Some(f) = fill {
        c.fill_rect(f, left, top - h, w, h);
    }
    if !border.has_any() {
        return;
    }
    let right = left + w;
    let bottom = top - h;
    if border.has_all_equal() {
        let b = border.left.unwrap();
        let hw = b.width / 2f32;
        // A rectangle as four lines.
        let (x0, y0, x1, y1) = (left + hw, bottom + hw, left + hw + (w - b.width), bottom + hw + (h - b.width));
        c.line(b.color, b.width, x0, y0, x1, y0);
        c.line(b.color, b.width, x1, y0, x1, y1);
        c.line(b.color, b.width, x1, y1, x0, y1);
        c.line(b.color, b.width, x0, y1, x0, y0);
        return;
    }
    let tw = border.top_width();
    let rw = border.right_width();
    let bw = border.bottom_width();
    let lw = border.left_width();
    if let Some(b) = border.top {
        let d = tw / 2f32;
        c.line(b.color, tw, left, top - d, right - rw, top - d);
    }
    if let Some(b) = border.right {
        let d = rw / 2f32;
        c.line(b.color, rw, right - d, top, right - d, bottom + bw);
    }
    if let Some(b) = border.bottom {
        let d = bw / 2f32;
        c.line(b.color, bw, left + lw, bottom + d, right, bottom + d);
    }
    if let Some(b) = border.left {
        let d = lw / 2f32;
        c.line(b.color, lw, left + d, top - tw, left + d, bottom);
    }
}
