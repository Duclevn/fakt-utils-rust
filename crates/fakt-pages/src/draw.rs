//! Draws pages with hayro, on one thread, in the order asked.

use crate::{BandId, PageSize, PdfId};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Red, green and blue of each pixel, row by row.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub enum Event {
    /// The PDF can be drawn, and these are its pages; or it cannot.
    Opened { pdf: PdfId, pages: Option<Vec<PageSize>> },
    /// A band; `None` when it could not be drawn.
    Drawn { pdf: PdfId, band: BandId, picture: Option<Picture> },
}

/// Finds an installed font by its PostScript name: its file, and its number in a collection.
pub type SystemFont = fn(&str) -> Option<(Vec<u8>, u32)>;

enum Job {
    Open(PdfId, Arc<Vec<u8>>),
    Draw(PdfId, BandId),
    Close,
}

pub struct Drawer {
    jobs: Sender<Job>,
}

impl Drawer {
    /// `deliver` is called on the drawing thread.
    pub fn new(system_font: SystemFont, deliver: impl Fn(Event) + Send + 'static) -> Drawer {
        let (jobs, inbox) = channel();
        std::thread::Builder::new()
            .name("pages".into())
            // Forms within forms go down the stack.
            .stack_size(16 << 20)
            .spawn(move || work(&inbox, system_font, deliver))
            .expect("the drawing thread could not start");
        Drawer { jobs }
    }

    fn send(&self, job: Job) {
        // The thread ends only with the app.
        let _ = self.jobs.send(job);
    }
    /// Takes the place of the PDF open now.
    pub fn open(&self, pdf: PdfId, bytes: Arc<Vec<u8>>) {
        self.send(Job::Open(pdf, bytes));
    }
    pub fn draw(&self, pdf: PdfId, band: BandId) {
        self.send(Job::Draw(pdf, band));
    }
    /// Lets go of the PDF and all that was kept of it.
    pub fn close(&self) {
        self.send(Job::Close);
    }
}

fn settings(system_font: SystemFont) -> InterpreterSettings {
    let built_in = InterpreterSettings::default().font_resolver;
    InterpreterSettings {
        // The 14 standard fonts are built in. Any other font a PDF leaves out may be on this computer.
        font_resolver: Arc::new(move |query| {
            let installed = match query {
                FontQuery::Fallback(f) if f.character_collection.is_none() => f.post_script_name.as_deref().and_then(system_font),
                _ => None,
            };
            installed.map(|(bytes, index)| (Arc::new(bytes) as _, index)).or_else(|| built_in(query))
        }),
        ..Default::default()
    }
}

/// A damaged file may meet a fault in the PDF library. That page is not drawn; the app goes on.
fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

fn work(inbox: &Receiver<Job>, system_font: SystemFont, deliver: impl Fn(Event)) {
    let settings = settings(system_font);
    let mut next = inbox.recv().ok();
    while let Some(job) = next.take() {
        let Job::Open(id, bytes) = job else {
            if let Job::Draw(pdf, band) = job {
                deliver(Event::Drawn { pdf, band, picture: None });
            }
            next = inbox.recv().ok();
            continue;
        };
        let opened = guarded(|| Pdf::new(bytes).ok()).flatten().filter(|pdf| !pdf.pages().is_empty());
        let sizes = opened
            .as_ref()
            .and_then(|pdf| guarded(|| pdf.pages().iter().map(|p| p.render_dimensions()).map(|(width, height)| PageSize { width, height }).collect()));
        deliver(Event::Opened { pdf: id, pages: sizes });
        // What drawing keeps for later belongs to this PDF, and goes with it.
        let cache = RenderCache::new();
        next = loop {
            match inbox.recv() {
                Ok(Job::Draw(pdf, band)) => {
                    let picture = opened.as_ref().filter(|_| pdf == id).and_then(|pdf| guarded(|| draw(pdf, &cache, &settings, band)).flatten());
                    deliver(Event::Drawn { pdf, band, picture });
                }
                // What was kept goes before the thread waits for more.
                Ok(open_or_close) => break Some(open_or_close),
                Err(_) => break None,
            }
        };
    }
}

fn draw<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, settings: &InterpreterSettings, band: BandId) -> Option<Picture> {
    let page = pdf.pages().get(band.page)?;
    let (width, height) = page.render_dimensions();
    let (top, rows) = band.rows();
    let (wide, high) = (u16::try_from(band.width).ok()?, u16::try_from(rows).ok()?);
    let scale = Affine::scale_non_uniform(f64::from(band.width) / f64::from(width), f64::from(band.height) / f64::from(height));
    let place = Affine::translate((0., -f64::from(top))) * scale * page.initial_transform(true).to_kurbo();
    let mut context = RenderContext::new(wide, high);
    // Unhinted, as the Java app draws: letters keep their places at every zoom.
    render_into(page, cache, settings, &RenderSettings { hinting: false, ..Default::default() }, &mut context, place);
    context.flush();
    let mut pixels = Pixmap::new(wide, high);
    context.render_with(&mut pixels, &mut Resources::default(), RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() });
    let rgb = pixels.data().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    Some(Picture { width: band.width, height: rows, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A PDF of one page with this content and page entries.
    fn pdf(entries: &str, content: &str) -> Arc<Vec<u8>> {
        let mut out = String::from("%PDF-1.7\n");
        let mut at = vec![];
        for body in [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]{entries}/Resources<<>>/Contents 4 0 R>>"),
            format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        ] {
            at.push(out.len());
            out += &format!("{} 0 obj\n{body}\nendobj\n", at.len());
        }
        let xref = out.len();
        out += "xref\n0 5\n0000000000 65535 f \n";
        for a in at {
            out += &format!("{a:010} 00000 n \n");
        }
        out += &format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n");
        Arc::new(out.into_bytes())
    }

    fn drawer() -> (Drawer, Receiver<Event>) {
        let (send, receive) = channel();
        (Drawer::new(|_| None, move |e| drop(send.send(e))), receive)
    }
    fn next(r: &Receiver<Event>) -> Event {
        r.recv_timeout(Duration::from_secs(30)).expect("no answer")
    }
    fn colour(p: &Picture, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * p.width + x) * 3) as usize;
        p.rgb[i..i + 3].try_into().unwrap()
    }

    #[test]
    fn draws_bands_that_fit_together() {
        let (d, r) = drawer();
        // Red below, on white; the page is turned a quarter, so red is on the left.
        d.open(PdfId(1), pdf("/Rotate 90", "1 0 0 rg 0 0 200 50 re f"));
        let Event::Opened { pages: Some(pages), .. } = next(&r) else { panic!() };
        assert_eq!(pages, [PageSize { width: 100., height: 200. }]);
        let (width, height) = (1000, 4000);
        for band in 0..2 {
            let id = BandId { page: 0, band, width, height };
            d.draw(PdfId(1), id);
            let Event::Drawn { picture: Some(p), .. } = next(&r) else { panic!() };
            assert_eq!((p.width, p.height), (1000, 2000));
            assert_eq!((colour(&p, 10, 1999), colour(&p, 990, 0)), ([255, 0, 0], [255, 255, 255]));
        }
    }

    #[test]
    fn a_closed_pdf_is_let_go() {
        let (d, r) = drawer();
        let bytes = pdf("", "1 0 0 rg 0 0 200 50 re f");
        let left = Arc::downgrade(&bytes);
        d.open(PdfId(1), bytes);
        d.draw(PdfId(1), BandId { page: 0, band: 0, width: 20, height: 10 });
        next(&r);
        next(&r);
        assert!(left.strong_count() > 0);
        d.close();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while left.strong_count() > 0 {
            assert!(std::time::Instant::now() < end, "it is still held");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn answers_every_request_also_about_what_is_gone() {
        let (d, r) = drawer();
        let band = BandId { page: 0, band: 0, width: 20, height: 10 };
        d.draw(PdfId(1), band);
        assert!(matches!(next(&r), Event::Drawn { picture: None, .. }));
        d.open(PdfId(1), Arc::new(b"no PDF".to_vec()));
        assert!(matches!(next(&r), Event::Opened { pdf: PdfId(1), pages: None }));
        d.draw(PdfId(1), band);
        assert!(matches!(next(&r), Event::Drawn { picture: None, .. }));
        d.open(PdfId(2), pdf("", ""));
        d.draw(PdfId(1), band);
        d.draw(PdfId(2), BandId { page: 7, ..band });
        d.draw(PdfId(2), band);
        d.close();
        d.draw(PdfId(2), band);
        assert!(matches!(next(&r), Event::Opened { pdf: PdfId(2), pages: Some(_) }));
        let drawn: Vec<bool> = (0..4).map(|_| matches!(next(&r), Event::Drawn { picture: Some(_), .. })).collect();
        assert_eq!(drawn, [false, false, true, false]);
    }
}
