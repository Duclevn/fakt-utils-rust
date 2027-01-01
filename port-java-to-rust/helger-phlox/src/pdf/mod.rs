//! phlox-pdf: lays the substituted template out as PDF pages.
//!
//! The Markdown is parsed into a CommonMark tree ([`ast`]), phlox's sentinels become groups,
//! classes and spans ([`postparse`]), and the emitter ([`emitter`]) turns the tree into
//! ph-pdf-layout elements, which [`helger_pdflayout`] places on pages and writes as a PDF.

pub mod ast;
pub mod postparse;
pub mod qr;

/// The tree of the substituted Markdown after phlox's post-parsing, as a readable dump.
pub fn dump_ast(markdown: &str) -> Result<String, String> {
    let mut tree = ast::parse(markdown);
    let post = postparse::process(&mut tree)?;
    let mut out = String::new();
    tree.dump(0, 0, &|n| post.block_classes(n).join(" "), &mut out);
    Ok(out)
}

pub mod emitter;

use helger_pdflayout::element::Fonts;
use helger_pdflayout::font::LoadedFont;
use helger_pdflayout::pdf::{DocInfo, PdfCanvas, write_pdf};

pub use emitter::{BlockStyle, Palette, RenderContext};

/// Lays the substituted Markdown of each document out, one after the other, and writes the PDF (`PdfInvoiceWriter._build` and
/// `PageLayoutPDF.renderTo`).
pub fn render_pdf(documents: &[&str], ctx: &RenderContext, fonts: &[LoadedFont], info: &DocInfo) -> Result<Vec<u8>, String> {
    let f = Fonts { fonts, regular: ctx.family.regular };
    let (mut pages, mut images) = (Vec::new(), Vec::new());
    for markdown in documents {
        let mut tree = ast::parse(markdown);
        let post = postparse::process(&mut tree)?;
        let mut emitter = emitter::Emitter::new(ctx, &tree, &post);
        // A page names an image by its place among those of all documents.
        emitter.images = images;
        let (mut ps, all) = emitter.emit()?;
        images = all;
        let prepared = ps.prepare(&f);
        ps.render(&prepared, &f, |_| PdfCanvas::new(fonts), |c| pages.push(c.finish()));
    }
    Ok(write_pdf(pages, ctx.page_size.w, ctx.page_size.h, fonts, &images, info))
}
