//! Visualize from XML (`XmlVisualizationSupport`): an invoice drawn as a PDF with the app's phlox
//! template and theme.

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
            let t = PhloxTemplate::new(TEMPLATE).map_err(crate::FaktError::Facturx)?;
            t.render_substituted(&inv)
        }
    })
}
