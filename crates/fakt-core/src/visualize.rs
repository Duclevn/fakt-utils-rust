//! Visualize from XML (`XmlVisualizationSupport`): an invoice drawn as a PDF with the app's own phlox
//! layout, in the languages of the app.

use std::sync::LazyLock;

use helger_pdflayout::font::LoadedFont;
use helger_pdflayout::pdf::DocInfo;
use helger_pdflayout::spec::{Color, FontFamily, FontSpec, Sides, Size};
pub use helger_phlox::format::Locale;
use helger_phlox::model::Obj;
use helger_phlox::pdf::{BlockStyle, Palette, RenderContext};
use helger_phlox::reader::{ReadResult, read_document};
use helger_phlox::template::PhloxTemplate;

use crate::xml::XmlDocument;

mod ebinterface;
mod labels;
mod national;
pub(crate) use labels::Labels;

/// The app's layout, a file of the Java app. It has no words of its own ([`Labels`]); its look is [`render_context`].
pub const TEMPLATE: &str = include_str!("../data/visualization-template.ptpl");

/// Source Sans Pro, the fonts of the theme (shipped with Mustang; SIL Open Font License).
static FONTS: LazyLock<Vec<LoadedFont>> = LazyLock::new(|| {
    [
        &include_bytes!("../data/fonts/SourceSansPro-Regular.ttf")[..],
        &include_bytes!("../data/fonts/SourceSansPro-Bold.ttf")[..],
        &include_bytes!("../data/fonts/SourceSansPro-It.ttf")[..],
        &include_bytes!("../data/fonts/SourceSansPro-BoldIt.ttf")[..],
    ]
    .into_iter()
    .map(|d| LoadedFont::parse(d, '?').expect("bundled font"))
    .collect()
});

const fn hex(v: u32) -> Color {
    Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The look of the layout's blocks: the app's blue, and its amber for two rules only. These are the values that Java
/// reads from `visualization-theme.json`.
pub fn render_context() -> RenderContext {
    let blue = hex(0x2f5d8a);
    let deep = hex(0x1b3a5b);
    let amber = hex(0xf6c44d);
    let quiet = hex(0x475569);
    let faint = hex(0x64748b);
    let wash = hex(0xedf2f7);
    let family = FontFamily { regular: 0, bold: 1, italic: 2, bold_italic: 3 };
    let mm = |v: f32| v * 72f32 / 25.4f32;
    let st = BlockStyle::default;
    let text = |color, size| BlockStyle { text: Some(color), font_size: Some(size), ..st() };
    let bold = |color, size| BlockStyle { bold: true, ..text(color, size) };
    // A column of the grid: of 100 %, two gaps are 5.5 %, and the last column has none.
    let column = |percent| BlockStyle { width_percent: Some(percent), ..st() };
    let (one, last, two) = (34.25, 31.5, 68.5);
    let styles = [
        ("columns", BlockStyle { font_size: Some(8.5), ..st() }),
        ("head-seller", BlockStyle { padding: 3.0, ..column(two) }),
        ("head-meta", BlockStyle { fill: Some(wash), padding: 7.0, ..column(last) }),
        ("party", BlockStyle { padding: 3.0, font_size: Some(8.0), ..column(one) }),
        ("party-last", BlockStyle { padding: 3.0, ..column(last) }),
        ("bottom-left", column(two)),
        ("totals-col", column(last)),
        ("inset", BlockStyle { padding: 3.0, ..st() }),
        ("seller-name", bold(deep, 20.0)),
        ("doc-number", bold(deep, 16.0)),
        ("amount", bold(deep, 20.0)),
        ("due-date", bold(blue, 10.0)),
        ("party-name", bold(deep, 10.0)),
        ("kind", bold(blue, 6.5)),
        ("label", bold(blue, 6.5)),
        ("ac-head", BlockStyle { padding: 3.0, ..bold(blue, 6.5) }),
        ("muted", text(quiet, 8.0)),
        ("ids", text(quiet, 7.0)),
        ("terms", text(quiet, 8.0)),
        ("notes", text(quiet, 8.0)),
        ("foot", text(faint, 6.5)),
        ("page-header", text(faint, 7.5)),
        ("page-footer", text(faint, 6.5)),
        ("footer-row", BlockStyle { padding: 3.0, border_bottom: Some(Color::WHITE), border_width: 0.5, ..st() }),
        ("rule", BlockStyle { border_top: Some(amber), border_width: 2.5, ..st() }),
        ("facts", BlockStyle { font_size: Some(8.0), ..st() }),
        ("refs", BlockStyle { font_size: Some(8.0), ..st() }),
        ("lines", BlockStyle { font_size: Some(8.5), ..st() }),
        ("vat", BlockStyle { font_size: Some(8.0), ..st() }),
        ("line-row", BlockStyle { padding: 3.0, ..st() }),
        ("tight", BlockStyle { padding: 3.0, ..st() }),
        ("grand", BlockStyle { padding: 3.0, bold: true, border_top: Some(amber), border_width: 1.5, ..st() }),
        ("due", BlockStyle { fill: Some(blue), padding: 7.0, ..bold(Color::WHITE, 9.0) }),
        ("due-row", BlockStyle { padding: 3.0, border_bottom: Some(blue), border_width: 0.5, ..st() }),
        ("pay", BlockStyle { fill: Some(wash), padding: 10.0, font_size: Some(8.0), ..st() }),
        ("pay-qr", column(30.0)),
        ("notes-box", BlockStyle { padding: 3.0, keep_together: true, ..st() }),
        ("spacer", BlockStyle { font_size: Some(3.0), ..st() }),
        ("gap", BlockStyle { font_size: Some(2.0), ..st() }),
    ];
    RenderContext {
        // A4
        page_size: Size::new(595.27563, 841.8898),
        margins: Sides { top: mm(10.0), right: mm(15.0), bottom: mm(10.0), left: mm(15.0) },
        family,
        body_font: FontSpec::new(family.regular, 8.5, hex(0x101828)),
        header_font: FontSpec::new(family.bold, 7.0, quiet),
        table_header_font: FontSpec::new(family.bold, 6.5, blue),
        palette: Palette { ink: blue, muted: quiet, faint, rule: hex(0xdfe5ec), wash, accent: blue, accent_wash: wash },
        block_styles: styles.into_iter().map(|(name, style)| (name.to_string(), style)).collect(),
        show_page_header: true,
        show_page_header_on_first_page: false,
        show_page_footer: true,
        show_page_footer_on_first_page: true,
    }
}

/// `PhloxDocumentProperties` and `PageLayoutPDF`'s producer.
fn doc_info(inv: &Obj, locale: Locale) -> DocInfo {
    let kind = helger_phlox::format::label(
        if inv.str("kind") == Some("CREDIT_NOTE") { "section.header.title.creditnote" } else { "section.header.title.invoice" },
        locale,
    );
    let title = match inv.str("number") {
        Some(n) => format!("{kind}: {n}"),
        None => kind.clone(),
    };
    let edition = inv.str("edition").map(|e| format!(":{}", &e[2..])).unwrap_or_default();
    DocInfo {
        title: Some(title),
        author: inv.obj("seller").and_then(|s| s.str("name")).map(String::from),
        subject: Some(format!("EN 16931{edition} {kind}")),
        keywords: Some(format!("EN 16931, {kind}, phlox")),
        creator: Some("Generated by phlox 0.7.0 - https://github.com/phax/phlox".into()),
        producer: Some("ph-pdf-layout 8.4.5 - https://github.com/phax/ph-pdf-layout".into()),
        language: Some(locale.tag().into()),
    }
}

const NO_OUTPUT: &str =
    "Could not visualize XML into PDF: the visualizer produced no output for this XML. It may not be a CII or UBL invoice that it supports.";

/// `FacturxService.visualizeXmlIntoPdf`: draws a CII or UBL invoice as a PDF, in English.
pub fn visualize_xml_into_pdf(xml: &[u8]) -> crate::Result<Vec<u8>> {
    visualize_in(xml, Locale::EnGb)
}

/// The same in another language. What the invoice itself says stays as it is.
pub fn visualize_in(xml: &[u8], locale: Locale) -> crate::Result<Vec<u8>> {
    draw(xml, locale, true)
}

/// The same pages for an invoice that is sent to somebody: they do not name the program.
pub fn invoice_pages_in(xml: &[u8], locale: Locale) -> crate::Result<Vec<u8>> {
    draw(xml, locale, false)
}

/// The name of a business term such as `BT-1`.
pub fn term_name(id: &str, locale: Locale) -> Option<String> {
    Some(helger_phlox::format::label(id, locale)).filter(|name| name != id)
}

/// A trading name (BT-28, BT-45) that is the party's name (BT-27, BT-44) says nothing.
fn leave_out_repeated_names(inv: &mut Obj) {
    for party in ["seller", "buyer"] {
        if inv.obj(party).is_some_and(|p| p.str("tradingName").is_some() && p.str("tradingName") == p.str("name")) {
            inv.obj_mut(party).clear("tradingName");
        }
    }
}

/// Reads an invoice and substitutes it into the template.
fn substitute(xml: &[u8], locale: Locale, names_program: bool) -> crate::Result<(Obj, String)> {
    let fail = |m: String| facturx!(VISUALIZATION, "Could not visualize XML into PDF: {}", m);
    crate::document::require_xml_within_limit(xml)?;
    let doc = XmlDocument::parse(xml).map_err(|e| fail(e.to_string()))?;
    // A version without a rule set here is not understood well enough to draw it.
    let eb_interface = crate::ebinterface::identity(doc.doc()).filter(|i| !i.ves_id.is_empty());
    let (mut inv, labels) = if let Some(identity) = eb_interface {
        let (inv, renamed) = ebinterface::read(doc.doc(), &identity.profile_name, locale);
        (inv, Labels::new(locale, names_program, false).rename(renamed))
    } else {
        let mut inv = match read_document(doc.doc()) {
            ReadResult::NoOutput => return Err(facturx!(NO_VISUALIZATION, NO_OUTPUT)),
            ReadResult::Failed(e) => return Err(fail(e.to_string())),
            ReadResult::Invoice(inv, _) => inv,
        };
        let uae = crate::pint::is_united_arab_emirates(&crate::pint::specification(doc.doc()));
        let labels = Labels::new(locale, names_program, uae);
        if uae {
            crate::pint::add_uae_terms(doc.doc(), &mut inv, &labels);
        }
        (inv, labels)
    };
    leave_out_repeated_names(&mut inv);
    let markdown = PhloxTemplate::with_names(TEMPLATE, locale, Some(&labels)).map_err(fail)?.render_substituted(&inv);
    Ok((inv, markdown))
}

fn draw(xml: &[u8], locale: Locale, names_program: bool) -> crate::Result<Vec<u8>> {
    let (inv, markdown) = substitute(xml, locale, names_program)?;
    helger_phlox::pdf::render_pdf(&markdown, &render_context(), &FONTS, &doc_info(&inv, locale))
        .map_err(|m| facturx!(VISUALIZATION, "Could not visualize XML into PDF: {}", m))
}

/// The Markdown of an invoice, as the Java oracle prints it.
pub fn markdown_for_oracle(xml: &[u8], locale: Locale) -> crate::Result<String> {
    Ok(substitute(xml, locale, true)?.1)
}

/// The tree of that Markdown, as the Java oracle prints it.
pub fn ast_for_oracle(xml: &[u8], locale: Locale) -> crate::Result<String> {
    let markdown = markdown_for_oracle(xml, locale)?;
    helger_phlox::pdf::dump_ast(&markdown).map_err(|e| facturx!(VISUALIZATION, "{}", e))
}
