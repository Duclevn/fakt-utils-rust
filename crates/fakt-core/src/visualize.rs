//! Visualize from XML (`XmlVisualizationSupport`): an invoice drawn as a PDF with the app's phlox
//! template and theme.

use std::collections::HashMap;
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

/// The app's layout (`visualization-template.ptpl`).
pub const TEMPLATE: &str = include_str!("../data/visualization-template.ptpl");
/// The app's look (`visualization-theme.json`).
pub const THEME: &str = include_str!("../data/visualization-theme.json");

/// The result of substituting an invoice into the template, as the Java oracle prints it:
/// `NO-OUTPUT` for a document that is not an invoice, `READ-FAILED: …` where reading throws, and
/// otherwise the Markdown.
pub fn substituted_for_oracle(xml: &[u8]) -> crate::Result<String> {
    let doc = XmlDocument::parse(xml)?;
    Ok(match read_document(doc.doc()) {
        ReadResult::NoOutput => "NO-OUTPUT".to_string(),
        ReadResult::Failed(e) => format!("READ-FAILED: {e}"),
        ReadResult::Invoice(inv, _) => {
            let t = PhloxTemplate::new(TEMPLATE, Locale::EnGb).map_err(|e| facturx!(VISUALIZATION, "{}", e))?;
            t.render_substituted(&inv)
        }
    })
}

/// The post-parsed Markdown tree of the visualization, for the Java oracle.
pub fn ast_for_oracle(xml: &[u8]) -> crate::Result<String> {
    let doc = XmlDocument::parse(xml)?;
    Ok(match read_document(doc.doc()) {
        ReadResult::NoOutput => "NO-OUTPUT".to_string(),
        ReadResult::Failed(e) => format!("READ-FAILED: {e}"),
        ReadResult::Invoice(inv, _) => {
            let t = PhloxTemplate::new(TEMPLATE, Locale::EnGb).map_err(|e| facturx!(VISUALIZATION, "{}", e))?;
            let md = t.render_substituted(&inv);
            match helger_phlox::pdf::dump_ast(&md) {
                Ok(s) => s,
                Err(e) => format!("ERROR: {e}"),
            }
        }
    })
}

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

/// `new PdfRenderContext().applyTheme(theme)` for `visualization-theme.json`, with the values
/// that the theme resolves to.
pub fn render_context() -> RenderContext {
    let accent = hex(0x2f5d8a);
    let muted = hex(0x5d6878);
    let faint = hex(0x98a2b3);
    let wash = hex(0xf3f5f8);
    let accent_wash = hex(0xeaf1f8);
    let navy = hex(0x1d3557);
    let palette = Palette { ink: accent, muted, faint, rule: hex(0xe4e7ec), wash, accent, accent_wash };
    let family = FontFamily { regular: 0, bold: 1, italic: 2, bold_italic: 3 };
    let mm = |v: f32| v * 72f32 / 25.4f32;
    let st = BlockStyle::default;
    let mut styles: HashMap<String, BlockStyle> = HashMap::new();
    let mut put = |name: &str, s: BlockStyle| {
        styles.insert(name.to_string(), s);
    };
    // phlox's defaults (with the theme's palette), merged with the theme's block styles.
    put("kind", BlockStyle { text: Some(accent), font_size: Some(7.5), bold: true, ..st() });
    put("label", BlockStyle { text: Some(accent), font_size: Some(6.5), bold: true, ..st() });
    put("muted", BlockStyle { text: Some(muted), font_size: Some(8.0), ..st() });
    put("party-name", BlockStyle { text: Some(navy), font_size: Some(9.5), bold: true, ..st() });
    put("rule", BlockStyle { border_top: Some(accent), border_width: 2.0, ..st() });
    put("head-logo", BlockStyle { width_percent: Some(25.0), ..st() });
    put("totals-col", BlockStyle { width_percent: Some(42.0), ..st() });
    put("totals", BlockStyle { fill: Some(accent_wash), padding: 6.0, ..st() });
    put("due", BlockStyle { fill: Some(navy), text: Some(Color::WHITE), padding: 6.0, font_size: Some(10.5), bold: true, ..st() });
    put("pay", BlockStyle { fill: Some(wash), padding: 8.0, font_size: Some(8.0), border_top: Some(accent), border_width: 2.0, keep_together: true, ..st() });
    put("foot", BlockStyle { text: Some(faint), font_size: Some(6.5), ..st() });
    put("page-header", BlockStyle { text: Some(faint), font_size: Some(7.5), ..st() });
    put("page-footer", BlockStyle { text: Some(faint), font_size: Some(7.5), ..st() });
    put("head-seller", BlockStyle { width_percent: Some(56.0), ..st() });
    put("seller-name", BlockStyle { text: Some(navy), font_size: Some(14.0), bold: true, ..st() });
    put("doc-number", BlockStyle { text: Some(navy), font_size: Some(13.0), bold: true, ..st() });
    put("ids", BlockStyle { text: Some(muted), font_size: Some(7.5), ..st() });
    put("lines", BlockStyle { font_size: Some(8.5), ..st() });
    put("ac", BlockStyle { font_size: Some(8.0), ..st() });
    put("vat", BlockStyle { font_size: Some(8.0), ..st() });
    put("bottom-left", BlockStyle { width_percent: Some(58.0), ..st() });
    put("grand", BlockStyle { bold: true, border_top: Some(accent), border_width: 1.0, ..st() });
    put("terms", BlockStyle { text: Some(muted), font_size: Some(7.5), ..st() });
    put("notes", BlockStyle { text: Some(muted), font_size: Some(7.5), ..st() });
    put("spacer", BlockStyle { font_size: Some(5.0), ..st() });
    put("due-row", BlockStyle { border_bottom: Some(navy), border_width: 1.0, ..st() });
    put("pay-qr", BlockStyle { width_percent: Some(30.0), ..st() });
    put("refs", BlockStyle { font_size: Some(8.0), ..st() });
    put("tight", BlockStyle { padding: 2.0, ..st() });
    put("line-row", BlockStyle { padding: 3.0, ..st() });
    put("head", BlockStyle { fill: Some(accent_wash), padding: 7.0, ..st() });
    RenderContext {
        // A4
        page_size: Size::new(595.27563, 841.8898),
        margins: Sides { top: mm(10.0), right: mm(15.0), bottom: mm(10.0), left: mm(15.0) },
        family,
        body_font: FontSpec::new(family.regular, 8.5, hex(0x101828)),
        header_font: FontSpec::new(family.bold, 7.0, muted),
        table_header_font: FontSpec::new(family.bold, 6.5, accent),
        palette,
        block_styles: styles,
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
    let fail = |m: String| facturx!(VISUALIZATION, "Could not visualize XML into PDF: {}", m);
    crate::document::require_xml_within_limit(xml)?;
    let doc = XmlDocument::parse(xml).map_err(|e| fail(e.to_string()))?;
    match read_document(doc.doc()) {
        ReadResult::NoOutput => Err(facturx!(NO_VISUALIZATION, NO_OUTPUT)),
        ReadResult::Failed(e) => Err(fail(e.to_string())),
        ReadResult::Invoice(mut inv, _) => {
            let uae = crate::pint::is_united_arab_emirates(&crate::pint::specification(doc.doc()));
            if uae {
                crate::pint::add_uae_terms(doc.doc(), &mut inv);
            }
            let t = PhloxTemplate::with_names(TEMPLATE, locale, uae.then_some(&crate::pint::UAE_NAMES)).map_err(fail)?;
            let md = t.render_substituted(&inv);
            helger_phlox::pdf::render_pdf(&md, &render_context(), &FONTS, &doc_info(&inv, locale)).map_err(fail)
        }
    }
}
