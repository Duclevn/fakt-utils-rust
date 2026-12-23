//! The Java message keys used by these views. Data arguments are inserted once,
//! so invoice text containing a placeholder is never interpreted as a template.
use std::{collections::HashMap, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    En,
    Fr,
    De,
    Es,
    Nl,
}

type Translations = [String; 5];
/// The texts of the views, and those only the window uses.
const FILES: [&str; 2] = [
    include_str!("../messages.tsv"),
    include_str!("../messages-app.tsv"),
];
static MESSAGES: LazyLock<HashMap<&str, Translations>> = LazyLock::new(|| {
    FILES
        .iter()
        .flat_map(|file| file.lines().skip(1))
        .map(|line| {
            let mut columns = line.split('\t');
            let key = columns.next().unwrap();
            (
                key,
                std::array::from_fn(|_| {
                    columns
                        .next()
                        .expect("missing message column")
                        .replace("\\s", " ")
                        .replace("\\n", "\n")
                }),
            )
        })
        .collect()
});

impl Language {
    pub const ALL: [Self; 5] = [Self::En, Self::Fr, Self::De, Self::Es, Self::Nl];

    pub fn code(self) -> &'static str {
        ["en", "fr", "de", "es", "nl"][self as usize]
    }

    /// The text of a key, when there is one.
    pub fn find(self, key: &str) -> Option<&'static str> {
        MESSAGES.get(key).map(|texts| texts[self as usize].as_str())
    }

    pub fn text(self, key: &str) -> &'static str {
        self.find(key).unwrap_or_else(|| {
            debug_assert!(false, "no text for {key}");
            "?"
        })
    }

    pub fn format(self, key: &str, args: &[&str]) -> String {
        let mut result = String::new();
        let mut rest = self.text(key);
        while let Some((prefix, tail)) = rest.split_once('{') {
            result.push_str(prefix);
            let (slot, suffix) = tail.split_once('}').unwrap();
            result.push_str(args[slot.parse::<usize>().unwrap()]);
            rest = suffix;
        }
        result.push_str(rest);
        result
    }

    pub fn count(self, key: &str, count: usize) -> String {
        let form = match count {
            0 => "zero",
            1 => "one",
            _ => "many",
        };
        self.format(&format!("{key}.{form}"), &[&self.integer(count)])
    }

    pub fn integer(self, count: usize) -> String {
        let separator = match self {
            Self::En => ',',
            Self::Fr => '\u{202f}',
            _ => '.',
        };
        let digits = count.to_string();
        let mut out = String::new();
        for (i, digit) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(separator);
            }
            out.push(digit);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_translation_has_the_english_arguments() {
        let mut rows = vec![];
        for file in FILES {
            let mut lines = file.lines();
            assert_eq!(
                lines.next().unwrap(),
                format!("key\t{}", Language::ALL.map(Language::code).join("\t"))
            );
            rows.extend(lines);
        }
        assert!(rows.iter().all(|row| row.split('\t').count() == 6));
        assert_eq!(rows.len(), MESSAGES.len());
        let slots = |text: &str| {
            let mut ids: Vec<_> = text
                .split('{')
                .skip(1)
                .map(|rest| rest.split_once('}').unwrap().0.parse::<usize>().unwrap())
                .collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        for (key, values) in MESSAGES.iter() {
            for value in values {
                assert!(!value.is_empty(), "{key}");
                assert_eq!(slots(value), slots(&values[0]), "{key}: {value}");
            }
        }
    }

    #[test]
    fn arguments_are_data_even_when_they_look_like_placeholders() {
        assert_eq!(Language::En.format("label.value", &["{1}", "X"]), "{1}: X");
    }
}
