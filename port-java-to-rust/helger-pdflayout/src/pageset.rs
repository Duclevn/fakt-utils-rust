//! `PLPageSet`: the elements of a run of pages with one page size, margins, header and footer;
//! `prepareAllPages` distributes them over pages and `renderAllPages` draws them.

use crate::element::{Canvas, Element, Fonts, Sized, Split};
use crate::spec::{Sides, Size};

pub struct PageSet {
    pub page_size: Size,
    pub margin: Sides,
    pub elements: Vec<Element>,
    pub page_header: Option<Element>,
    pub page_footer: Option<Element>,
    pub different_first_page_header: bool,
    pub different_first_page_footer: bool,
    pub first_page_header: Option<Element>,
    pub first_page_footer: Option<Element>,
}

/// `PLPageSetPrepareResult`.
pub struct Prepared {
    pub pages: Vec<Vec<Sized>>,
    pub first_page_margin: Sides,
    pub header_height: f32,
    pub footer_height: f32,
    pub first_header_height: f32,
    pub first_footer_height: f32,
}

impl Prepared {
    fn header_height(&self, page: usize, different: bool) -> f32 {
        if page == 0 && different { self.first_header_height } else { self.header_height }
    }
    fn footer_height(&self, page: usize, different: bool) -> f32 {
        if page == 0 && different { self.first_footer_height } else { self.footer_height }
    }
}

impl PageSet {
    pub fn new(page_size: Size, margin: Sides) -> Self {
        PageSet {
            page_size,
            margin,
            elements: Vec::new(),
            page_header: None,
            page_footer: None,
            different_first_page_header: false,
            different_first_page_footer: false,
            first_page_header: None,
            first_page_footer: None,
        }
    }

    pub fn prepare(&mut self, fonts: &Fonts) -> Prepared {
        let mut first = self.margin;
        let mut ret = Prepared {
            pages: Vec::new(),
            first_page_margin: first,
            header_height: 0.0,
            footer_height: 0.0,
            first_header_height: 0.0,
            first_footer_height: 0.0,
        };
        let pw = self.page_size.w;
        if self.different_first_page_header
            && let Some(h) = &mut self.first_page_header
        {
            let s = h.prepare(fonts, pw - first.x_sum(), first.top);
            ret.first_header_height = s.h;
            let eff = s.h + h.outline_y();
            if eff > first.top {
                first.top = eff;
            }
        }
        if let Some(h) = &mut self.page_header {
            let s = h.prepare(fonts, pw - self.margin.x_sum(), self.margin.top);
            ret.header_height = s.h;
            let eff = s.h + h.outline_y();
            if eff > self.margin.top {
                self.margin.top = eff;
            }
        }
        if self.different_first_page_footer
            && let Some(f) = &mut self.first_page_footer
        {
            let s = f.prepare(fonts, pw - first.x_sum(), first.bottom);
            ret.first_footer_height = s.h;
            let eff = s.h + f.outline_y();
            if eff > first.bottom {
                first.bottom = eff;
            }
        }
        if let Some(f) = &mut self.page_footer {
            let s = f.prepare(fonts, pw - self.margin.x_sum(), self.margin.bottom);
            ret.footer_height = s.h;
            let eff = s.h + f.outline_y();
            if eff > self.margin.bottom {
                self.margin.bottom = eff;
            }
        }
        ret.first_page_margin = first;
        let ph = self.page_size.h;
        let avail_w = (pw - first.x_sum()).min(pw - self.margin.x_sum());
        let avail_h = (ph - first.y_sum()).min(ph - self.margin.y_sum());
        let mut queue: Vec<Sized> = Vec::new();
        for mut e in std::mem::take(&mut self.elements) {
            let s = e.prepare(fonts, avail_w, avail_h);
            queue.push(Sized { el: e, size: s });
        }
        queue.reverse();
        let mut cur: Vec<Sized> = Vec::new();
        let mut cur_y = ph - first.top;
        while let Some(mut ews) = queue.pop() {
            let el = &ews.el;
            let mut pagebreak = el.is_page_break().is_some();
            if pagebreak && cur.is_empty() && el.is_page_break() != Some(true) {
                pagebreak = false;
            }
            let full_h = ews.height_full();
            let y_least = if ret.pages.is_empty() { first.bottom } else { self.margin.bottom };
            let avail = cur_y - y_least;
            if cur_y - full_h < y_least || pagebreak {
                let splittable = el.is_vert_splittable();
                let can_force = cur.is_empty() && !pagebreak && el.can_split_vert(true);
                if splittable || can_force {
                    let split_h = avail - el.outline_y();
                    if split_h > 0.0 {
                        let w = ews.size.w;
                        let mut res = None;
                        if splittable {
                            res = Some(ews.el.split_vert(fonts, w, split_h, false));
                        }
                        if !matches!(res, Some(Split::Split(..))) && can_force {
                            res = Some(ews.el.split_vert(fonts, w, split_h, true));
                        }
                        if let Some(Split::Split(a, b)) = res {
                            queue.push(b);
                            queue.push(a);
                            continue;
                        }
                    }
                }
                if !cur.is_empty() {
                    ret.pages.push(std::mem::take(&mut cur));
                    queue.push(ews);
                    cur_y = ph - self.margin.top;
                    continue;
                }
            }
            cur_y -= full_h;
            cur.push(ews);
        }
        if !cur.is_empty() {
            ret.pages.push(cur);
        }
        ret
    }

    /// Renders the pages of a prepared page set; `new_page` gives the canvas of each page.
    pub fn render<C: Canvas>(&self, prepared: &Prepared, fonts: &Fonts, mut new_page: impl FnMut(usize) -> C, mut done: impl FnMut(C)) {
        let pw = self.page_size.w;
        let ph = self.page_size.h;
        for (pi, page) in prepared.pages.iter().enumerate() {
            let first = pi == 0;
            let mbp = if first { prepared.first_page_margin } else { self.margin };
            let mut c = new_page(pi);
            let header = if first && self.different_first_page_header { self.first_page_header.as_ref() } else { self.page_header.as_ref() };
            let footer = if first && self.different_first_page_footer { self.first_page_footer.as_ref() } else { self.page_footer.as_ref() };
            // PagePreRenderContext: one page set, so the page set's pages are all pages.
            let n = prepared.pages.len();
            let values: Vec<(String, String)> = [
                ("${pageset-index}", "0".to_string()),
                ("${pageset-number}", "1".to_string()),
                ("${pageset-count}", "1".to_string()),
                ("${pageset-page-index}", pi.to_string()),
                ("${pageset-page-number}", (pi + 1).to_string()),
                ("${pageset-page-count}", n.to_string()),
                ("${total-page-index}", pi.to_string()),
                ("${total-page-number}", (pi + 1).to_string()),
                ("${total-page-count}", n.to_string()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
            let header = header.map(|h| {
                let mut h = h.clone();
                h.before_render(fonts, &values);
                h
            });
            let footer = footer.map(|f| {
                let mut f = f.clone();
                f.before_render(fonts, &values);
                f
            });
            if let Some(h) = &header {
                let hh = prepared.header_height(pi, self.different_first_page_header);
                h.render(fonts, &mut c, mbp.left, ph, pw - mbp.x_sum(), hh);
            }
            let mut y = ph - mbp.top;
            for e in page {
                e.el.render(fonts, &mut c, self.margin.left, y, pw - mbp.x_sum(), e.height_full());
                y -= e.height_full();
            }
            if let Some(f) = &footer {
                let fh = prepared.footer_height(pi, self.different_first_page_footer);
                f.render(fonts, &mut c, mbp.left, mbp.bottom, pw - mbp.x_sum(), fh);
            }
            done(c);
        }
    }
}
