//! Java 2.4.9 FacturxException.Code messages. Validator rule IDs are a separate namespace.
use crate::Language;
use fakt_core::FaktError;
use std::{collections::HashMap, sync::LazyLock};

type Row = [&'static str; 5];

static BUNDLE: LazyLock<HashMap<&str, Row>> = LazyLock::new(|| {
    include_str!("../validation-messages.tsv")
        .lines()
        .skip(1)
        .map(|line| {
            let mut fields = line.split('\t');
            let key = fields.next().unwrap();
            (
                key,
                std::array::from_fn(|_| fields.next().expect("missing language")),
            )
        })
        .collect()
});

pub(crate) fn text(lang: Language, key: &str) -> &'static str {
    BUNDLE[key][lang as usize]
}

// Only numbered string arguments occur in this subset of the Java bundle.
// Insert once so braces in validator output and file names survive copying.
pub(crate) fn format(lang: Language, key: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = text(lang, key);
    while let Some((literal, tail)) = rest.split_once('{') {
        let (index, suffix) = tail.split_once('}').unwrap();
        out.push_str(literal);
        out.push_str(args[index.parse::<usize>().unwrap()]);
        rest = suffix;
    }
    out.push_str(rest);
    out
}

/// A known, translatable Java core error code. Unknown codes retain the original diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Code(&'static str);

impl Code {
    fn of(error: &FaktError) -> Option<Self> {
        Self::lookup(error.code()?.name())
    }

    /// Accepts either the exception code or the bundle key.
    pub fn lookup(name: &str) -> Option<Self> {
        let key = format!("core.{}", name.strip_prefix("core.").unwrap_or(name));
        BUNDLE
            .get_key_value(key.as_str())
            .map(|(&key, _)| Self(key))
    }

    pub fn name(self) -> &'static str {
        &self.0["core.".len()..]
    }

    /// The bundle entry, including the generic English wording.
    pub fn translation(self, lang: Language) -> &'static str {
        text(lang, self.0)
    }
}

/// Java Messages.error keeps the original, often more specific diagnostic in English.
pub fn error(lang: Language, failure: &FaktError) -> String {
    summary(lang, Code::of(failure), &failure.to_string()).into()
}

/// Localized summary with the original diagnostic once, as in Messages.detailedError.
pub fn detailed_error(lang: Language, failure: &FaktError) -> String {
    detailed(lang, Code::of(failure), &failure.to_string())
}

pub fn summary(lang: Language, code: Option<Code>, original: &str) -> &str {
    match (lang, code) {
        (Language::En, _) | (_, None) => original,
        (_, Some(code)) => code.translation(lang),
    }
}

pub fn detailed(lang: Language, code: Option<Code>, original: &str) -> String {
    let message = summary(lang, code, original);
    if original.trim().is_empty() || original == message {
        message.into()
    } else {
        format(lang, "error.detail", &[message, original])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_catalog() {
        let rows = include_str!("../validation-messages.tsv").lines().skip(1);
        assert_eq!(rows.clone().count(), BUNDLE.len());
        assert!(rows.clone().all(|r| r.split('\t').count() == 6));
        let codes = fakt_core::MessageCode::ALL;
        assert_eq!(codes.len(), 92);
        assert_eq!(
            BUNDLE.keys().filter(|k| k.starts_with("core.")).count(),
            codes.len()
        );
        for &id in codes {
            let code = Code::lookup(id.name()).unwrap_or_else(|| panic!("missing {id:?}"));
            assert_eq!(code.name(), id.name());
            for lang in Language::ALL {
                assert!(!code.translation(lang).trim().is_empty(), "{id:?} {lang:?}");
            }
        }
    }

    #[test]
    fn core_error_keeps_parameters_and_english_detail() {
        let failure = fakt_core::facturx_pdf::facturx_specification("custom{0}").unwrap_err();
        assert_eq!(
            failure.code(),
            Some(fakt_core::MessageCode::FACTURX_PROFILE)
        );
        assert_eq!(failure.params(), ["custom{0}"]);
        let raw = "A Factur-X PDF needs an invoice that follows EN 16931. This one names custom{0} (BT-24).";
        assert_eq!(failure.to_string(), raw);
        assert_eq!(error(Language::En, &failure), raw);
        assert_eq!(detailed_error(Language::En, &failure), raw);
        let translated = text(Language::Fr, "core.FACTURX_PROFILE");
        assert_eq!(error(Language::Fr, &failure), translated);
        assert_eq!(
            detailed_error(Language::Fr, &failure),
            format!("{translated} ({raw})")
        );
        let uncoded = FaktError::Facturx(raw.into());
        assert_eq!(error(Language::Fr, &uncoded), raw);
        assert_eq!(detailed_error(Language::Fr, &uncoded), raw);
    }

    #[test]
    fn wrapped_xml_errors_use_the_java_outer_code() {
        let input = b"<broken>";
        let malformed = fakt_core::analyze::analyze_xml(input).unwrap_err();
        assert_eq!(
            malformed.code(),
            Some(fakt_core::MessageCode::MALFORMED_XML)
        );
        let formatted = fakt_core::dom::pretty_print_xml(input).unwrap_err();
        assert_eq!(formatted.code(), Some(fakt_core::MessageCode::FORMAT_XML));
        assert_eq!(formatted.params(), [malformed.to_string()]);
        assert_eq!(
            formatted.to_string(),
            format!("Could not format XML: {malformed}")
        );
        assert_eq!(
            error(Language::De, &formatted),
            text(Language::De, "core.FORMAT_XML")
        );
    }

    #[test]
    fn english_and_unknown_codes_keep_the_detail() {
        let code = Code::lookup("XML_LIMIT");
        let raw = "too large: {0}.xml";
        assert_eq!(summary(Language::En, code, raw), raw);
        assert_eq!(
            detailed(Language::De, Code::lookup("UNSPECIFIED"), raw),
            raw
        );
        assert_eq!(Code::lookup("BR-27"), None);
        assert_eq!(
            detailed(Language::Fr, Code::lookup("SAVE_CII"), raw),
            "Enregistrement du XML impossible. (too large: {0}.xml)"
        );
        assert_eq!(
            summary(Language::Nl, Code::lookup("PDF_LIMIT"), raw),
            "Pdf overschrijdt de maximale grootte."
        );
    }
}
