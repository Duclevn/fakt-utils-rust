//! Why something did not work. It is worked out away from the window, and said there in the user's language.

use fakt_core::FaktError;
use fakt_views::Language;
use fakt_views::core_messages::{self, Code};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// A text of the app's own, and what goes into it.
    Said(&'static str, Vec<String>),
    /// What the core, a library or the system says, in English or the system's language; with a code there is
    /// a text about it in the other languages too.
    Told(Option<Code>, String),
}

impl Why {
    pub fn said(key: &'static str, with: &[&str]) -> Why {
        Why::Said(key, with.iter().map(|w| w.to_string()).collect())
    }
    pub fn told(why: impl ToString) -> Why {
        Why::Told(None, why.to_string())
    }
    /// The whole of it; behind a translated text comes the original one.
    pub fn say(&self, lang: Language) -> String {
        match self {
            Why::Said(key, with) => lang.format(key, &with.iter().map(String::as_str).collect::<Vec<_>>()),
            Why::Told(code, text) => core_messages::detailed(lang, *code, text),
        }
    }
    /// Without the original behind a translated text.
    pub fn short(&self, lang: Language) -> String {
        match self {
            Why::Told(code, text) => core_messages::summary(lang, *code, text).into(),
            said => said.say(lang),
        }
    }
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.say(Language::En))
    }
}
impl From<FaktError> for Why {
    fn from(e: FaktError) -> Self {
        Why::Told(e.code().and_then(|c| Code::lookup(c.name())), e.to_string())
    }
}
impl From<std::io::Error> for Why {
    fn from(e: std::io::Error) -> Self {
        Why::told(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_said_in_the_users_language() {
        let why = Why::from(fakt_core::dom::pretty_print_xml(b"<a").unwrap_err());
        let original = why.to_string();
        assert!(original.starts_with("Could not format XML"), "{original}");
        let french = why.say(Language::Fr);
        assert!(french.ends_with(&format!("({original})")) && french.starts_with(&why.short(Language::Fr)), "{french}");
        assert!(!why.short(Language::Fr).contains("Could not"));
        let said = Why::said("app.name.taken", &["{1}.xml"]);
        assert!(Language::ALL.iter().all(|lang| said.say(*lang).starts_with("{1}.xml")));
    }
}
