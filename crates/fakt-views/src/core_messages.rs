//! Java 2.4.9 FacturxException.Code messages. Validator rule IDs are a separate namespace.
use crate::Language;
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
        let mut count = 0;
        for key in BUNDLE.keys().filter(|key| key.starts_with("core.")) {
            count += 1;
            let code = Code::lookup(key).unwrap();
            assert_eq!(Code::lookup(code.name()), Some(code));
            for lang in Language::ALL {
                assert!(!code.translation(lang).is_empty());
            }
        }
        assert_eq!(count, 91);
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
