//! The Java app's own layout and theme. The app draws with its own (`invoice-layout.ptpl`); this one is what the
//! port of phlox and ph-pdf-layout is compared with Java by, word for word and pixel for pixel.

use std::collections::HashMap;

use helger_pdflayout::spec::{Color, FontFamily, FontSpec, Sides, Size};
use helger_phlox::format::Locale;
use helger_phlox::pdf::{BlockStyle, Palette, RenderContext};
use helger_phlox::reader::{ReadResult, read_document};
use helger_phlox::template::PhloxTemplate;

use super::hex;
use crate::xml::XmlDocument;

/// `visualization-template.ptpl`; its look, `visualization-theme.json`, is [`render_context`].
pub const TEMPLATE: &str = include_str!("../../data/visualization-template.ptpl");

/// `FacturxService.visualizeXmlIntoPdf` as the Java app draws it.
pub fn visualize_xml_into_pdf(xml: &[u8]) -> crate::Result<Vec<u8>> {
    super::draw(xml, Locale::EnGb, TEMPLATE, &render_context(), |_| ())
}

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
