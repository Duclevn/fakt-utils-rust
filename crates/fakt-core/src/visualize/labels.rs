//! What Visualize from XML says in one language (`VisualizationLabels`): the texts of the layout and the names of codes
//! that phlox has in English only, from `visualization-labels*.properties`, before phlox's own names.

use std::collections::HashMap;
use std::sync::LazyLock;

use helger_phlox::format::{Locale, Names};

pub(super) type Texts = HashMap<&'static str, String>;

/// The note in the footer that names the program.
const MADE_WITH: &str = "app.made.with";
/// The layout's "code list" for a plain number, which phlox writes with a decimal point in every language.
const NUMBER: &str = "number";

fn texts(locale: Locale) -> &'static Texts {
    static TEXTS: LazyLock<[Texts; 5]> = LazyLock::new(|| {
        read_all([
            include_str!("../../data/visualization-labels.properties"),
            include_str!("../../data/visualization-labels_fr.properties"),
            include_str!("../../data/visualization-labels_de.properties"),
            include_str!("../../data/visualization-labels_es.properties"),
            include_str!("../../data/visualization-labels_nl.properties"),
        ])
    });
    &TEXTS[locale as usize]
}

/// The files of the languages, in the order of [`Locale`].
pub(super) fn read_all(files: [&'static str; 5]) -> [Texts; 5] {
    files.map(read)
}

/// `Properties.load`, as far as these files use it: `key=value` lines, comments and `\uXXXX`.
fn read(file: &'static str) -> Texts {
    let rows = file.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#'));
    rows.map(|line| {
        let (key, value) = line.split_once('=').expect("key=value");
        let mut parts = value.split('\\');
        let mut text = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let (code, rest) = part.strip_prefix('u').and_then(|p| p.split_at_checked(4)).expect("only \\uXXXX is used");
            text.extend(u32::from_str_radix(code, 16).ok().and_then(char::from_u32));
            text.push_str(rest);
        }
        (key, text)
    })
    .collect()
}

pub(crate) type Renamed = HashMap<&'static str, String>;

pub(crate) struct Labels {
    locale: Locale,
    names_program: bool,
    united_arab_emirates: bool,
    /// What the layout calls something else for this invoice.
    renamed: Renamed,
}

impl Labels {
    pub fn new(locale: Locale, names_program: bool, united_arab_emirates: bool) -> Labels {
        Labels { locale, names_program, united_arab_emirates, renamed: Renamed::new() }
    }

    pub fn rename(mut self, labels: Renamed) -> Labels {
        self.renamed = labels;
        self
    }

    /// A text of the app's own.
    pub fn text(&self, key: &str) -> Option<&'static str> {
        texts(self.locale).get(key).map(String::as_str)
    }
}

impl Names for Labels {
    fn label(&self, key: &str) -> Option<String> {
        if key == MADE_WITH && !self.names_program {
            return Some(String::new());
        }
        self.renamed.get(key).cloned().or_else(|| self.text(key).map(str::to_string))
    }

    fn code(&self, list: &str, code: &str) -> Option<String> {
        if list == NUMBER {
            // The digits stay as the invoice has them; a German reader would take 1.000 for a thousand.
            return Some(if self.locale == Locale::EnGb { code.to_string() } else { code.replace('.', ",") });
        }
        let uae = if self.united_arab_emirates { self.text(&format!("ae.{list}.{code}")) } else { None };
        uae.or_else(|| self.text(&format!("code.{list}.{code}"))).map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGUAGES: [Locale; 5] = [Locale::EnGb, Locale::Fr, Locale::De, Locale::Es, Locale::Nl];

    #[test]
    fn every_language_has_every_text_of_the_layout() {
        let sorted = |l: Locale| {
            let mut keys: Vec<_> = texts(l).keys().copied().collect();
            keys.sort_unstable();
            keys
        };
        let english = sorted(Locale::EnGb);
        for locale in LANGUAGES {
            assert_eq!(sorted(locale), english, "{locale:?}");
            assert!(texts(locale).values().all(|t| !t.trim().is_empty() && !t.contains('\\')), "{locale:?}");
        }
        let mut used: Vec<_> = super::super::TEMPLATE.split("{{label:app.").skip(1).map(|t| t.split_once("}}").unwrap().0).collect();
        used.sort_unstable();
        used.dedup();
        let used: Vec<_> = used.into_iter().filter(|k| !k.starts_with('.')).map(|k| format!("app.{k}")).collect();
        assert_eq!(english.into_iter().filter(|k| k.starts_with("app.")).collect::<Vec<_>>(), used);
    }

    /// The codes named here are those that phlox knows in English only.
    #[test]
    fn the_english_names_of_codes_are_those_of_phlox() {
        for (key, name) in texts(Locale::EnGb) {
            if let Some((list, code)) = key.strip_prefix("code.").and_then(|k| k.split_once('.')) {
                assert_eq!(*name, helger_phlox::format::code_label(list, code, Locale::EnGb), "{key}");
            }
        }
    }

    #[test]
    fn the_layout_names_the_program_in_its_footer_only() {
        let layout = super::super::TEMPLATE;
        assert!(layout.find("{{label:app.made.with}}") > layout.find("{{footer}}"));
        assert!(!layout.to_lowercase().contains("with fakt-utils"));
    }
}
