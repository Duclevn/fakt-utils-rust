//! Where the pages lie: one column, scrolled as a whole. Everything is counted in the display's own pixels,
//! so that a picture is shown exactly as it was drawn.

/// Points in an inch, and pixels in an inch at scale 1.
const POINTS: f64 = 72.;
const PIXELS: f64 = 96.;
/// Around the column, and between two pages.
const PADDING: f64 = 20.;
const GAP: f64 = 14.;
/// The scroll bar takes this much at the view's right, which is not a part of the view. The pages stand in
/// the middle of both.
const BAR: f64 = 16.;
/// A sheet leaves this much of the view's width free at 100%.
const SIDES: f64 = 48.;
/// The current page is the one under this share of the view's height.
const PROBE: f64 = 0.33;
/// A jump to a page leaves this much above it.
const JUMP_MARGIN: f64 = 8.;
/// A page larger than this is drawn in several bands, so that a zoomed page costs no more memory than
/// what is seen of it.
const BAND_PIXELS: f64 = 2_000_000.;
/// Bands next to the view are drawn ahead while all of them stay below this.
const AHEAD_PIXELS: f64 = 6_000_000.;

pub const LEAST_ZOOM: u32 = 50;
pub const MOST_ZOOM: u32 = 250;

/// The size of a page as it is seen, in points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// Names a picture: a band of a page at one size. At another size it is another picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct BandId {
    pub page: usize,
    pub band: u32,
    /// The size of the whole page, in pixels.
    pub width: u32,
    pub height: u32,
}

impl BandId {
    fn count(width: u32, height: u32) -> u32 {
        (width as f64 * height as f64 / BAND_PIXELS).ceil().max(1.) as u32
    }
    /// The band's first row in the page, and its number of rows.
    pub fn rows(&self) -> (u32, u32) {
        let count = Self::count(self.width, self.height).min(self.height);
        let high = self.height.div_ceil(count);
        let top = (self.band * high).min(self.height);
        (top, high.min(self.height - top))
    }
    fn pixels(&self) -> f64 {
        self.width as f64 * self.rows().1 as f64
    }
}

/// A band and where it lies in the view.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub id: BandId,
    pub x: i32,
    pub y: i32,
}

/// A sheet in sight.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shown {
    pub page: usize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// A place in the document that stays when sizes change.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Place {
    page: usize,
    /// How far down that page the view starts, as a share of its height. Below 0 in the gap above it.
    down: f64,
    /// Which part of the column's width is in the middle of the view.
    middle: f64,
}

pub struct Stack {
    pages: Vec<PageSize>,
    zoom: u32,
    scale: f64,
    view: (f64, f64),
    sheets: Vec<Sheet>,
    high: f64,
    wide: f64,
    x: f64,
    y: f64,
    forward: bool,
    /// The page the user went to, and where that put the view. Pages that cannot come to the top count too.
    gone_to: Option<(usize, f64)>,
}

#[derive(Clone, Copy)]
struct Sheet {
    top: f64,
    width: u32,
    height: u32,
}

impl Stack {
    pub fn new(pages: Vec<PageSize>) -> Stack {
        let mut stack = Stack { pages, zoom: 100, scale: 1., view: (0., 0.), sheets: vec![], high: 0., wide: 0., x: 0., y: 0., forward: true, gone_to: None };
        stack.lay_out();
        stack
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// Takes the pages of another version of the document. The view stays where it is.
    pub fn set_pages(&mut self, pages: Vec<PageSize>) {
        let mut place = self.place();
        place.page = place.page.min(pages.len().saturating_sub(1));
        self.pages = pages;
        self.lay_out();
        self.restore(place);
    }
    pub fn zoom(&self) -> u32 {
        self.zoom
    }

    fn lay_out(&mut self) {
        let free = (self.view.0 - SIDES * self.scale).max(1.);
        let mut y = (PADDING * self.scale).round();
        self.wide = 0.;
        self.sheets.clear();
        for p in &self.pages {
            let (width, height) = (f64::from(p.width).max(1.), f64::from(p.height).max(1.));
            let shown = ((width * PIXELS / POINTS * self.scale).min(free) * f64::from(self.zoom) / 100.).round().max(1.);
            // A page can be a roll of paper; no picture side may pass what the drawing library counts to.
            let shown = shown.min(f64::from(u16::MAX));
            let sheet = Sheet { top: y, width: shown as u32, height: (shown * height / width).round().clamp(1., 1e9) as u32 };
            y += f64::from(sheet.height) + (GAP * self.scale).round();
            self.wide = self.wide.max(shown);
            self.sheets.push(sheet);
        }
        self.high = y - (GAP * self.scale).round() + (PADDING * self.scale).round();
        self.wide += (2. * PADDING + BAR) * self.scale;
    }

    fn place(&self) -> Place {
        let page = self.page_at(self.y);
        let Some(sheet) = self.sheets.get(page) else { return Place::default() };
        // A column that is narrower than the view stands in its middle.
        let middle = if self.most().0 > 0. { (self.x + self.view.0 / 2.) / self.wide } else { 0.5 };
        Place { page, down: (self.y - sheet.top) / f64::from(sheet.height), middle }
    }

    fn restore(&mut self, place: Place) {
        if let Some(sheet) = self.sheets.get(place.page) {
            self.y = sheet.top + place.down * f64::from(sheet.height);
            self.x = place.middle * self.wide - self.view.0 / 2.;
        }
        self.keep_inside();
    }

    fn most(&self) -> (f64, f64) {
        ((self.wide - self.view.0).max(0.), (self.high - self.view.1).max(0.))
    }

    fn keep_inside(&mut self) {
        let (x, y) = self.most();
        self.x = self.x.clamp(0., x).round();
        self.y = self.y.clamp(0., y).round();
    }

    /// The view's size in pixels, and how many of them make one unit of length. What is at the top stays
    /// there. True when that changed anything.
    pub fn set_view(&mut self, width: f32, height: f32, scale: f32) -> bool {
        let view = (f64::from(width).max(0.).floor(), f64::from(height).max(0.).floor());
        if view == self.view && f64::from(scale) == self.scale {
            return false;
        }
        let first = self.view.0 == 0.;
        let place = self.place();
        self.view = view;
        self.scale = f64::from(scale);
        self.lay_out();
        self.restore(if first { Place { middle: 0.5, down: -1e-9, page: 0 } } else { place });
        // The first page starts at the top; the room above it is a turn of the wheel away.
        if first && let Some(sheet) = self.sheets.first() {
            self.y = sheet.top;
            self.keep_inside();
        }
        true
    }

    pub fn set_zoom(&mut self, percent: u32) {
        let place = Place { middle: 0.5, ..self.place() };
        self.zoom = percent.clamp(LEAST_ZOOM, MOST_ZOOM);
        self.lay_out();
        self.restore(place);
    }

    /// Moves the view over the pages, by pixels.
    pub fn scroll_by(&mut self, x: f32, y: f32) {
        self.forward = if y == 0. { self.forward } else { y > 0. };
        self.x += f64::from(x);
        self.y += f64::from(y);
        self.keep_inside();
    }

    pub fn view_height(&self) -> f32 {
        self.view.1 as f32
    }

    /// To a share of the way, from 0 to 1, as a scroll bar says it.
    pub fn scroll_to(&mut self, down: f32) {
        self.scroll_by(0., (f64::from(down) * self.most().1 - self.y) as f32);
    }
    pub fn scroll_across_to(&mut self, across: f32) {
        self.scroll_by((f64::from(across) * self.most().0 - self.x) as f32, 0.);
    }
    /// For the scroll bars, down and across: the share of the way, and the share that is in view. That is 1
    /// for a bar nobody needs.
    pub fn thumbs(&self) -> [(f32, f32); 2] {
        let thumb = |at: f64, most: f64, view: f64| if most <= 0. { (0., 1.) } else { ((at / most) as f32, (view / (view + most)) as f32) };
        let (x, y) = self.most();
        [thumb(self.y, y, self.view.1), thumb(self.x, x, self.view.0)]
    }

    /// Shows the start of a page.
    pub fn go_to(&mut self, page: usize) {
        let page = page.min(self.sheets.len().saturating_sub(1));
        if let Some(sheet) = self.sheets.get(page) {
            self.y = sheet.top - JUMP_MARGIN * self.scale;
            self.keep_inside();
            self.gone_to = Some((page, self.y));
        }
    }

    /// The last page that starts at `y` or above it.
    fn page_at(&self, y: f64) -> usize {
        self.sheets.partition_point(|s| s.top <= y).saturating_sub(1)
    }

    /// The page the user looks at.
    pub fn current(&self) -> usize {
        if let Some((page, _)) = self.gone_to.filter(|g| g.1 == self.y && g.0 < self.sheets.len()) {
            return page;
        }
        let most = self.most().1;
        if most > 0. && self.y >= most - 1. {
            return self.sheets.len().saturating_sub(1);
        }
        self.page_at(self.y + self.view.1 * PROBE)
    }

    fn left(&self, sheet: &Sheet) -> i32 {
        let column = self.wide.max(self.view.0);
        ((column - f64::from(sheet.width) + BAR * self.scale) / 2. - self.x).round() as i32
    }

    fn in_sight(&self) -> std::ops::Range<usize> {
        if self.view.1 <= 0. || self.view.0 <= 0. {
            return 0..0;
        }
        let first = self.sheets.partition_point(|s| s.top + f64::from(s.height) <= self.y);
        let end = self.sheets.partition_point(|s| s.top < self.y + self.view.1);
        first..end.max(first)
    }

    /// The sheets in sight.
    pub fn shown(&self) -> Vec<Shown> {
        self.in_sight()
            .map(|page| {
                let s = &self.sheets[page];
                Shown { page, x: self.left(s), y: (s.top - self.y) as i32, width: s.width, height: s.height }
            })
            .collect()
    }

    fn bands(&self, page: usize) -> impl Iterator<Item = Band> + '_ {
        let s = &self.sheets[page];
        (0..BandId::count(s.width, s.height)).map(move |band| {
            let id = BandId { page, band, width: s.width, height: s.height };
            Band { id, x: self.left(s), y: (s.top - self.y) as i32 + id.rows().0 as i32 }
        })
    }

    /// The bands to have pictures of, in the order to draw them: what is in sight, the largest part first,
    /// then what comes next.
    pub fn wanted(&self) -> Vec<Band> {
        let high = self.view.1 as i32;
        let seen = |b: &Band| (b.y + b.id.rows().1 as i32).min(high) - b.y.max(0);
        let sight = self.in_sight();
        if sight.is_empty() {
            return vec![];
        }
        let around = sight.start.saturating_sub(1)..(sight.end + 1).min(self.sheets.len());
        let (mut bands, near): (Vec<Band>, Vec<Band>) = around.flat_map(|p| self.bands(p)).filter(|b| b.id.rows().1 > 0).partition(|b| seen(b) > 0);
        bands.sort_by_key(|b| std::cmp::Reverse(seen(b)));
        let mut pixels: f64 = bands.iter().map(|b| b.id.pixels()).sum();
        let after = near.iter().find(|b| b.y >= high);
        let before = near.iter().rev().find(|b| b.y < 0);
        for band in if self.forward { [after, before] } else { [before, after] }.into_iter().flatten() {
            pixels += band.id.pixels();
            if pixels > AHEAD_PIXELS {
                break;
            }
            bands.push(*band);
        }
        bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: PageSize = PageSize { width: 595., height: 842. };

    fn stack(pages: usize) -> Stack {
        let mut s = Stack::new(vec![A4; pages]);
        s.set_view(1200., 800., 1.);
        s
    }

    #[test]
    fn every_page_can_be_gone_to_also_when_all_are_in_sight() {
        let mut s = stack(3);
        s.set_zoom(50);
        s.set_view(800., 1500., 1.);
        for page in [2, 1, 0, 1, 2, 1] {
            s.go_to(page);
            assert_eq!(s.current(), page);
        }
        s.set_view(800., 700., 1.);
        s.go_to(1);
        s.scroll_by(0., -5000.);
        assert_eq!(s.current(), 0, "scrolling decides again");
    }

    #[test]
    fn a_page_is_as_large_as_on_paper_and_no_wider_than_the_view() {
        let mut s = stack(2);
        assert_eq!(s.shown()[0], Shown { page: 0, x: 212, y: 0, width: 793, height: 1122 });
        s.set_view(600., 800., 1.);
        assert_eq!(s.shown()[0].width, 552);
        s.set_view(2400., 1600., 2.);
        assert_eq!(s.shown()[0].width, 1587, "a dense display has more pixels for the same size");
        s.set_view(600., 800., 1.);
        s.set_zoom(200);
        assert_eq!(s.shown()[0].width, 1104);
        assert!(s.thumbs()[1].1 < 1., "it can be scrolled across");
    }

    #[test]
    fn the_place_stays_when_sizes_change() {
        let mut s = stack(12);
        assert_eq!(s.current(), 0);
        s.go_to(4);
        assert_eq!((s.current(), s.shown()[0].page), (4, 4));
        s.scroll_by(0., 500.);
        let share = |s: &Stack| {
            let p = s.shown()[0];
            (p.page, (-p.y as f32 / p.height as f32 * 100.).round())
        };
        let before = share(&s);
        for zoom in [110, 250, 50, 100] {
            s.set_zoom(zoom);
            assert_eq!(share(&s), before, "{zoom}%");
        }
        s.set_view(500., 700., 1.5);
        assert_eq!(share(&s), before);
        assert!(!s.set_view(500., 700., 1.5));

        // Across, a page that no longer fits is still in the middle.
        let mut s = stack(1);
        s.set_zoom(120);
        assert_eq!(s.thumbs()[1], (0., 1.));
        s.set_view(700., 800., 1.);
        assert_eq!(s.thumbs()[1].0, 0.5);
    }

    #[test]
    fn scrolling_stays_within_the_pages() {
        let mut s = stack(3);
        s.scroll_by(-50., -50.);
        assert_eq!(s.shown()[0].y, 20);
        s.scroll_by(0., 1e9);
        assert_eq!(s.current(), 2, "the last page, however short its part");
        let last = *s.shown().last().unwrap();
        assert_eq!(last.y + last.height as i32 + 20, 800);
        s.scroll_to(0.);
        assert_eq!(s.current(), 0);
        let [(at, long), across] = s.thumbs();
        assert_eq!((at, across), (0., (0., 1.)));
        s.scroll_to(1.);
        assert_eq!(s.thumbs()[0], (1., long));
        s.set_pages(vec![A4; 1]);
        assert_eq!(s.current(), 0, "that page is gone");
        assert!((long - 800. / (3. * 1122. + 2. * 14. + 40.)).abs() < 1e-4);
    }

    #[test]
    fn bands_cover_a_page_once_and_stay_small() {
        for (width, height) in [(793, 1122), (3968, 5615), (2000, 60000), (1, 1), (65535, 3), (7, 5_000_000)] {
            let mut next = 0;
            for band in 0..BandId::count(width, height) {
                let id = BandId { page: 0, band, width, height };
                let (top, high) = id.rows();
                assert!(high == 0 || top == next, "{width}x{height} band {band}");
                assert!(id.pixels() <= BAND_PIXELS + f64::from(width));
                next += high;
            }
            assert_eq!(next, height);
        }
    }

    #[test]
    fn only_what_is_seen_and_a_little_more_is_wanted() {
        let mut s = stack(1000);
        let pages = |s: &Stack| s.wanted().iter().map(|b| b.id.page).collect::<Vec<_>>();
        assert_eq!(pages(&s), [0, 1]);
        s.go_to(500);
        assert_eq!(pages(&s), [500, 501, 499]);
        s.scroll_by(0., 700.);
        assert_eq!(pages(&s)[0], 500 + usize::from(s.shown()[1].y < 400));
        s.scroll_by(0., -1.);
        assert_eq!(pages(&s)[2], 499, "the way the user goes first");
        // 4K at 250%: no more than the view and one band beyond each edge.
        s.set_view(3840., 2160., 2.);
        s.set_zoom(250);
        let pixels: f64 = s.wanted().iter().map(|b| b.id.pixels()).sum();
        assert!(pixels < 17e6, "{pixels}");
        assert!(s.wanted().len() > 1);
        assert!(Stack::new(vec![]).wanted().is_empty());
        assert!(Stack::new(vec![A4]).wanted().is_empty(), "no view yet");
    }

    #[test]
    fn odd_page_sizes_do_no_harm() {
        let odd = [(0., 0.), (1., 14400.), (14400., 1.), (f32::MAX, 1.), (1., f32::MAX)].map(|(width, height)| PageSize { width, height });
        let mut s = Stack::new(odd.to_vec());
        s.set_view(800., 600., 1.);
        for page in 0..odd.len() {
            s.go_to(page);
            s.set_zoom(250);
            s.wanted();
            s.shown();
        }
    }
}
