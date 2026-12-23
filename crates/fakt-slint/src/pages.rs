//! Puts the pages of a PDF on screen: asks for the parts in sight one after another, and shows for a part
//! that is not drawn yet what there is of it from another size.

use crate::{AppWindow, Pages, Sheet, Tile, words};
use fakt_app::{DocumentId, Showing};
use fakt_pages::{BandId, Drawer, Event, PageSize, PdfId, Stack};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Which PDF of which document.
pub type Key = (DocumentId, Showing);

/// What the drawing thread sends to the window's own.
pub enum Drawn {
    Opened { pdf: PdfId, pages: Option<Vec<PageSize>> },
    Band { pdf: PdfId, band: BandId, picture: Option<SharedPixelBuffer<Rgb8Pixel>> },
}

struct Open {
    id: PdfId,
    key: Key,
    bytes: Arc<Vec<u8>>,
    /// Its pages were counted, and lie in the key's stack. Without, it cannot be drawn.
    is_ready: bool,
    is_broken: bool,
    pictures: Vec<(BandId, Image)>,
    drawing: Option<BandId>,
    failed: HashSet<BandId>,
}

pub struct PageArea {
    drawer: Option<Drawer>,
    deliver: Arc<dyn Fn(Drawn) + Send + Sync>,
    last: u64,
    open: Option<Open>,
    /// Where the user was in each PDF, and how large it was.
    stacks: HashMap<Key, Stack>,
    sheets: Rc<VecModel<Sheet>>,
    tiles: Rc<VecModel<Tile>>,
    /// A page could not be drawn, and the user was not told yet.
    pub has_failed: bool,
}

fn installed_font(name: &str) -> Option<(Vec<u8>, u32)> {
    let font = fakt_core::sysfonts::find(name)?;
    Some((std::fs::read(font.path).ok()?, font.index))
}

impl PageArea {
    /// `deliver` is called on the drawing thread.
    pub fn new(ui: &AppWindow, deliver: impl Fn(Drawn) + Send + Sync + 'static) -> PageArea {
        let (sheets, tiles) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        ui.global::<Pages>().set_sheets(ModelRc::from(sheets.clone()));
        ui.global::<Pages>().set_tiles(ModelRc::from(tiles.clone()));
        PageArea { drawer: None, deliver: Arc::new(deliver), last: 0, open: None, stacks: HashMap::new(), sheets, tiles, has_failed: false }
    }

    fn drawer(&mut self) -> &Drawer {
        let deliver = self.deliver.clone();
        self.drawer.get_or_insert_with(|| {
            Drawer::new(installed_font, move |event| {
                deliver(match event {
                    Event::Opened { pdf, pages } => Drawn::Opened { pdf, pages },
                    Event::Drawn { pdf, band, picture } => {
                        Drawn::Band { pdf, band, picture: picture.map(|p| SharedPixelBuffer::clone_from_slice(&p.rgb, p.width, p.height)) }
                    }
                })
            })
        })
    }

    /// The view of what is on screen now.
    pub fn stack(&mut self) -> Option<&mut Stack> {
        let open = self.open.as_ref().filter(|o| o.is_ready)?;
        self.stacks.get_mut(&open.key)
    }

    /// Forgets the views of documents that are gone.
    pub fn keep(&mut self, is_open: impl Fn(DocumentId) -> bool) {
        self.stacks.retain(|(id, _), _| is_open(*id));
        if self.open.as_ref().is_some_and(|o| !is_open(o.key.0)) {
            self.release();
        }
    }

    /// Lets go of the PDF; its place and size are kept.
    pub fn release(&mut self) {
        if self.open.take().is_some() {
            self.drawer().close();
        }
        self.sheets.clear();
        self.tiles.clear();
    }
    pub fn is_holding(&self) -> bool {
        self.open.is_some()
    }

    /// Shows a PDF.
    pub fn show(&mut self, ui: &AppWindow, key: Key, bytes: &Arc<Vec<u8>>) {
        if self.open.as_ref().is_none_or(|o| o.key != key || !Arc::ptr_eq(&o.bytes, bytes)) {
            self.last += 1;
            let id = PdfId(self.last);
            // Pictures of the PDF before go at once: they may show another amount.
            self.open = Some(Open { id, key, bytes: bytes.clone(), is_ready: false, is_broken: false, pictures: vec![], drawing: None, failed: HashSet::new() });
            self.drawer().open(id, bytes.clone());
        }
        self.lay_out(ui);
    }

    /// Says why there are no pages.
    pub fn say(&mut self, ui: &AppWindow, message: slint::SharedString) {
        self.sheets.clear();
        self.tiles.clear();
        let pages = ui.global::<Pages>();
        pages.set_message(message);
        pages.set_page(0);
        pages.set_count(0);
        pages.set_down_size(1.);
        pages.set_across_size(1.);
    }

    /// Takes what was drawn. The window is to be shown anew.
    pub fn arrived(&mut self, drawn: Drawn) {
        let Some(open) = &mut self.open else { return };
        match drawn {
            Drawn::Opened { pdf, pages } if pdf == open.id => match pages {
                Some(pages) => {
                    open.is_ready = true;
                    match self.stacks.get_mut(&open.key) {
                        Some(stack) => stack.set_pages(pages),
                        None => drop(self.stacks.insert(open.key, Stack::new(pages))),
                    }
                }
                None => open.is_broken = true,
            },
            Drawn::Band { pdf, band, picture } if pdf == open.id => {
                if open.drawing == Some(band) {
                    open.drawing = None;
                }
                match picture {
                    Some(picture) => open.pictures.push((band, Image::from_rgb8(picture))),
                    None => {
                        self.has_failed |= open.failed.is_empty();
                        open.failed.insert(band);
                    }
                }
            }
            _ => {}
        }
    }

    fn lay_out(&mut self, ui: &AppWindow) {
        let Some(open) = &mut self.open else { return };
        let (id, key) = (open.id, open.key);
        if open.is_broken {
            return self.say(ui, words::PDF_NOT_SHOWN.into());
        }
        let Some(stack) = self.stacks.get_mut(&key).filter(|_| open.is_ready) else {
            return self.say(ui, words::OPENING_PDF.into());
        };
        let pages = ui.global::<Pages>();
        let scale = ui.window().scale_factor();
        stack.set_view(pages.get_width() * scale, pages.get_height() * scale, scale);
        let wanted = stack.wanted();
        let is_fresh = |band: BandId| wanted.iter().any(|w| w.id == band);
        let has = |pictures: &[(BandId, Image)], band: BandId| pictures.iter().any(|(b, _)| *b == band);
        let shown = stack.shown();
        // Pictures of another size stay only while their page is not whole at this one, and of one size only.
        let mut lacking: Vec<usize> = wanted.iter().filter(|w| !has(&open.pictures, w.id) && !open.failed.contains(&w.id)).map(|w| w.id.page).collect();
        lacking.dedup();
        let all = std::mem::take(&mut open.pictures);
        let other: Vec<(usize, u32)> = lacking.iter().filter_map(|page| Some((*page, fullest(all.iter().map(|p| p.0).filter(|b| b.page == *page && shown.iter().all(|s| (s.page, s.width) != (b.page, b.width))))?))).collect();
        open.pictures = all.into_iter().filter(|(b, _)| is_fresh(*b) || other.contains(&(b.page, b.width))).collect();

        let sheets = shown.iter().map(|s| Sheet { page: s.page as i32 + 1, x: s.x as f32 / scale, y: s.y as f32 / scale, width: s.width as f32 / scale, height: s.height as f32 / scale });
        set(&self.sheets, sheets.collect());
        // Those of another size lie under the fresh ones.
        let (fresh, stale): (Vec<_>, Vec<_>) = open.pictures.iter().partition(|p| is_fresh(p.0));
        let tiles = stale.into_iter().chain(fresh).filter_map(|(band, picture)| {
            let sheet = shown.iter().find(|s| s.page == band.page)?;
            let (top, rows) = band.rows();
            // Whole pixels at both ends, so that the bands of one size meet.
            let at = |row: u32| (f64::from(row) * f64::from(sheet.height) / f64::from(band.height)).round() as i32;
            let (y, end) = (sheet.y + at(top), sheet.y + at(top + rows));
            Some(Tile { picture: picture.clone(), x: sheet.x as f32 / scale, y: y as f32 / scale, width: sheet.width as f32 / scale, height: (end - y) as f32 / scale })
        });
        set(&self.tiles, tiles.collect());

        let [(down_at, down_size), (across_at, across_size)] = stack.thumbs();
        pages.set_down_at(down_at);
        pages.set_down_size(down_size);
        pages.set_across_at(across_at);
        pages.set_across_size(across_size);
        pages.set_message(slint::SharedString::default());
        pages.set_page(stack.current() as i32 + 1);
        pages.set_count(stack.count() as i32);
        pages.set_zoom(slint::format!("{}%", stack.zoom()));

        if open.drawing.is_none()
            && let Some(next) = wanted.iter().find(|w| !has(&open.pictures, w.id) && !open.failed.contains(&w.id))
        {
            open.drawing = Some(next.id);
            let next = next.id;
            self.drawer().draw(id, next);
        }
    }

    /// Whether all that is in sight was drawn.
    #[cfg(feature = "drive")]
    pub fn is_done(&self) -> bool {
        self.open.as_ref().is_none_or(|o| o.is_broken || (o.is_ready && o.drawing.is_none()))
    }
    #[cfg(feature = "drive")]
    pub fn pixels(&self) -> usize {
        self.open.iter().flat_map(|o| &o.pictures).map(|(_, i)| (i.size().width * i.size().height) as usize).sum()
    }
}

/// The width at which most of a page is there; of two alike the newer one.
fn fullest(bands: impl Iterator<Item = BandId>) -> Option<u32> {
    let mut sizes: Vec<(u32, f64)> = vec![];
    for band in bands {
        let part = f64::from(band.rows().1) / f64::from(band.height);
        match sizes.iter_mut().find(|s| s.0 == band.width) {
            Some(size) => size.1 += part,
            None => sizes.push((band.width, part)),
        }
    }
    sizes.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0)
}

/// Sets only the rows that differ: Slint draws exactly those.
fn set<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, row) in rows.into_iter().enumerate() {
        match model.row_data(i) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(i, row),
            None => model.push(row),
        }
    }
}
