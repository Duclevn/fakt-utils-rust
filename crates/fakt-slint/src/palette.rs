//! The command palette: every command by its name; `#` finds a code of the Peppol lists, `@` asks Peppol.

use crate::app::App;
use crate::codelists::list_title;
use crate::look::{LANGUAGES, Theme};
use crate::rows::fill;
use crate::{Action, Page, Palette, PaletteRow};
use fakt_app::Showing;
use fakt_core::peppol::Party;
use fakt_core::validate::ValidationProfile;
use fakt_views::code_lists::{CodeList, Entry, ListId, State as CodeState};
use fakt_views::overview::LookupTarget;
use fakt_views::versions::Versions;
use slint::ComponentHandle;
use std::rc::Rc;

const CODES: usize = 50;
const RECENT: usize = 5;
/// A longer code says less than its name.
const SHORT_CODE: usize = 24;

/// What a row does.
#[derive(Clone, PartialEq, Debug)]
pub enum Run {
    Do(Action),
    Validate(ValidationProfile),
    Code(ListId, String),
    Ask(String),
}

struct Command {
    title: String,
    /// Other words to find it by; not translated, as in the Java app.
    words: &'static str,
    keys: &'static str,
    /// Why it cannot run now.
    reason: String,
    run: Run,
}

#[derive(Default)]
pub struct State {
    /// What was run from here, the last first.
    recent: Vec<Run>,
    rows: Vec<Run>,
}

/// The words of a text, in small letters.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// How well a command goes with what was typed; 0 when it does not.
fn score(title: &str, keywords: &str, query: &str) -> usize {
    if query.is_empty() {
        return 1;
    }
    let (of_title, of_keywords, title) = (words(title), words(keywords), title.to_lowercase());
    let mut total = 0;
    for word in words(query) {
        let starts = |of: &[String]| of.iter().any(|w| w.starts_with(&word));
        total += match () {
            _ if of_title.first().is_some_and(|w| w.starts_with(&word)) => 100,
            _ if starts(&of_title) => 60,
            _ if starts(&of_keywords) => 30,
            _ if word.chars().count() > 1 && title.contains(&word) => 20,
            _ => return 0,
        };
    }
    total
}

/// Whether the title has these letters in this order: "vldt" for Validate.
fn is_in_order(title: &str, query: &str) -> bool {
    let title = title.to_lowercase();
    let mut rest = title.chars();
    let letters: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    letters.len() > 1 && letters.iter().all(|letter| rest.any(|c| c == *letter))
}

/// The commands that go with `query`, the best first.
fn find(commands: Vec<Command>, query: &str, recent: &[Run]) -> Vec<Command> {
    let scores: Vec<usize> = commands.iter().map(|c| score(&c.title, c.words, query)).collect();
    let mut found: Vec<(usize, Command)> = if scores.iter().any(|s| *s > 0) {
        scores.into_iter().zip(commands).filter(|(s, _)| *s > 0).collect()
    } else {
        commands.into_iter().filter(|c| is_in_order(&c.title, query)).map(|c| (1, c)).collect()
    };
    let used = |run: &Run| recent.iter().position(|r| r == run).unwrap_or(RECENT).min(RECENT);
    found.sort_by_key(|(score, c)| (std::cmp::Reverse(*score), !c.reason.is_empty(), used(&c.run)));
    found.into_iter().map(|(_, c)| c).collect()
}

fn find_codes<'a>(lists: &'a [CodeList], query: &str) -> Vec<(&'a CodeList, &'a Entry)> {
    let query = query.to_lowercase();
    let rank = |e: &Entry| match e.code.to_lowercase() {
        code if code == query => 0,
        code if code.starts_with(&query) => 1,
        _ if e.name.to_lowercase().contains(&query) => 2,
        _ => 3,
    };
    let mut found: Vec<_> = lists.iter().flat_map(|l| l.entries.iter().map(move |e| (l, e))).filter(|(_, e)| e.matches(&query)).collect();
    found.sort_by_key(|(_, e)| rank(e));
    found.truncate(CODES);
    found
}

impl App {
    /// All there is, in the menus' order.
    fn commands(&self) -> Vec<Command> {
        let lang = self.language();
        let text = |key: &str| lang.text(key).to_string();
        // Why an invoice's command cannot run: there is none, or for `reason`.
        let has_invoice = self.with_document(|_| ()).is_some();
        let because = |is_so: bool, key: &str| match () {
            _ if !has_invoice => text("open.an.invoice.first"),
            _ if is_so => text(key),
            _ => String::new(),
        };
        let invoice = || because(false, "");
        let (has_changes, is_made, is_cdar, has_pdf, showing, rules) = self
            .with_document(|d| (d.is_changed(), d.made().is_some(), d.facts().is_cdar(), d.pdf().is_some(), d.showing, d.rules().profile))
            .unwrap_or((false, false, false, false, Showing::Xml, ValidationProfile::Default));
        let look_up = |party| {
            let state = self.state.borrow();
            match state.overview.party(party) {
                Some(p) if has_invoice => match &p.lookup {
                    LookupTarget::Unavailable { reason, .. } if p.search_name.is_empty() => reason.to_string(),
                    _ => String::new(),
                },
                _ => text("open.an.invoice.first"),
            }
        };
        let party = |key: &str| lang.format("lookup.party.command", &[lang.text(key)]);
        let mut all = vec![];
        let mut add = |title: String, words: &'static str, keys: &'static str, reason: String, run: Run| all.push(Command { title, words, keys, reason, run });
        let go = |action| Run::Do(action);
        add(text("open.invoice"), "file factur-x pdf xml", "Ctrl+O", String::new(), go(Action::Open));
        add(
            text("new.test.invoice.beta"),
            "file create generate sample credit note xrechnung zugferd factur-x peppol",
            "Ctrl+N",
            String::new(),
            go(Action::NewTestInvoice),
        );
        add(text("save.changes"), "file write", "Ctrl+S", because(!has_changes, "there.are.no.unsaved.changes"), go(Action::Save));
        add(text("save.as"), "file write copy", "Ctrl+Shift+S", invoice(), go(Action::SaveAs));
        add(text("print"), "pdf", "Ctrl+P", self.why_not_print(), go(Action::Print));
        add(text("close.invoice"), "file", "", invoice(), go(Action::Close));
        add(
            text("close.result.tab"),
            "converted output",
            "Ctrl+W",
            if is_made { String::new() } else { text("no.result.tab.is.selected") },
            go(Action::CloseTab),
        );
        for profile in [ValidationProfile::Default, ValidationProfile::FranceCtc] {
            let name = crate::app::rules_name(profile);
            // F5 goes by the rules chosen last, so it stands beside those. A new invoice starts with the default ones.
            let keys = if rules == profile { "F5" } else { "" };
            let reason = because(is_cdar && profile == ValidationProfile::Default, "a.cdar.message.has.only.france.ctc");
            add(lang.format("validate.format", &[name]), "check rules errors en16931 peppol bis", keys, reason, Run::Validate(profile));
        }
        let has_versions =
            self.with_document(|d| d.findings().is_some_and(|f| Versions::from_report(lang, &f.report).is_some_and(|v| v.show_picker()))) == Some(true);
        add(
            text("rule.set"),
            "version older newer validate",
            "",
            because(!has_versions, "validate.an.invoice.with.several.rule.versions"),
            go(Action::RuleSet),
        );
        add(text("copy.report"), "validation findings clipboard", "", because(!self.has_report(), "app.validate.first"), go(Action::CopyReport));
        add(text("convert.ubl.to.cii"), "", "", self.why_not(|r| &r.ubl_to_cii), go(Action::ConvertToCii));
        add(text("convert.cii.to.ubl"), "", "", self.why_not(|r| &r.cii_to_ubl), go(Action::ConvertToUbl));
        add(text("convert.to.factur.x.zugferd.pdf"), "cii ubl hybrid france germany", "", self.why_not(|r| &r.to_facturx), go(Action::ConvertToFacturx));
        add(
            text("convert.to.zugferd.xrechnung.pdf"),
            "cii ubl hybrid germany public leitweg",
            "",
            self.why_not(|r| &r.to_xrechnung),
            go(Action::ConvertToXrechnung),
        );
        add(text("show.the.original.pdf"), "view tab page", "", because(!has_pdf, "only.a.factur.x.file.has.one"), go(Action::ShowPdf));
        add(text("show.the.xml"), "view tab editor source", "", invoice(), go(Action::ShowXml));
        add(text("visualize.from.xml"), "view tab render preview pdf", "", because(is_cdar, "not.available.for.a.cdar.message"), go(Action::ShowVisual));
        add(text("next.tab"), "switch", "Ctrl+Tab", invoice(), go(Action::NextView));
        add(text("find.in.xml"), "search", "Ctrl+F", invoice(), go(Action::Find));
        add(text("replace.in.xml"), "search", "Ctrl+H", invoice(), go(Action::Replace));
        add(text("collapse.element"), "xml fold close", "Ctrl+Shift+[", invoice(), go(Action::Fold));
        add(text("expand.element"), "xml unfold open", "Ctrl+Shift+]", invoice(), go(Action::Unfold));
        add(text("collapse.all.elements"), "xml fold close", "", invoice(), go(Action::FoldAll));
        add(text("expand.all.elements"), "xml unfold open", "", invoice(), go(Action::UnfoldAll));
        add(text("pretty.print.xml"), "format indent", "", invoice(), go(Action::PrettyPrint));
        add(text("copy.xml"), "clipboard", "", invoice(), go(Action::CopyXml));
        add(text("peppol.lookup"), "open panel search participant directory smp", "Ctrl+L", String::new(), go(Action::Lookup));
        let nothing_selected = showing != Showing::Xml || self.selection_to_look_up().is_none();
        add(
            text("peppol.lookup.selected.xml.text"),
            "search participant directory smp selection schemeid",
            "",
            because(nothing_selected, "select.an.identifier.or.a.name.in"),
            go(Action::LookUpSelection),
        );
        add(party("seller"), "participant smp endpoint", "", look_up(Party::Seller), go(Action::LookUpSeller));
        add(party("buyer"), "participant smp endpoint", "", look_up(Party::Buyer), go(Action::LookUpBuyer));
        add(text("peppol.code.lists"), "document types schemes processes", "", String::new(), go(Action::CodeLists));
        add(text("save.anonymized.copy"), "redact privacy share", "", self.why_not(|r| &r.anonymize), go(Action::Anonymize));
        for theme in Theme::ALL {
            let reason = match self.why_no_theme() {
                why if why.is_empty() && theme == self.look().theme => text("in.use"),
                why => why,
            };
            add(lang.format("theme.format", &[lang.text(theme.key())]), "appearance colour color", "", reason, go(theme.action()));
        }
        add(
            text("falling.snow"),
            "christmas winter",
            "",
            if self.look().theme == Theme::Christmas { self.why_no_theme() } else { text("app.only.christmas") },
            go(Action::FallingSnow),
        );
        add(text("zoom.in"), "larger interface size", "Ctrl+=", String::new(), go(Action::Larger));
        add(text("zoom.out"), "smaller interface size", "Ctrl+-", String::new(), go(Action::Smaller));
        add(text("reset.zoom"), "normal interface size 100", "Ctrl+0", String::new(), go(Action::UsualSize));
        for (language, action) in LANGUAGES {
            let reason = if language == lang { text("in.use") } else { String::new() };
            add(lang.format("language.command", &[language.name()]), language.code(), "", reason, go(action));
        }
        add(text("check.for.updates"), "new version release download store", "", String::new(), go(Action::Updates));
        add(text("about.fakt.utils"), "version license libraries change log release notes what is new", "", String::new(), go(Action::About));
        add(text("exit"), "quit close", "Ctrl+Q", String::new(), go(Action::Quit));
        all
    }

    pub fn open_palette(&self) {
        let global = self.ui.global::<Palette>();
        global.set_text(Default::default());
        self.search_palette();
        self.ui.set_palette_open(true);
    }

    /// Finds what the text in the palette's field asks for.
    pub fn search_palette(&self) {
        let lang = self.language();
        let global = self.ui.global::<Palette>();
        let typed = global.get_text();
        let typed = typed.trim();
        let row = |title: &str, detail: &str, keys: &str, reason: &str| {
            let unavailable = if reason.is_empty() { String::new() } else { lang.format("unavailable.reason", &[reason]) };
            let label = [title, detail, keys, &unavailable].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
            PaletteRow { title: title.into(), detail: detail.into(), keys: keys.into(), reason: reason.into(), label: label.into() }
        };
        let mut message = String::new();
        let (runs, rows): (Vec<Run>, Vec<PaletteRow>) = if let Some(query) = typed.strip_prefix('#').map(str::trim) {
            if query.is_empty() {
                message = lang.text("type.a.code.or.a.name.from").into();
                Default::default()
            } else {
                let lists = self.state.borrow_mut().lists.get(lang);
                message = lists.as_ref().err().cloned().unwrap_or_else(|| lang.text("no.code.matches.in.the.peppol.code").into());
                let lists = lists.unwrap_or_default();
                let of = |(list, e): &(&CodeList, &Entry)| {
                    let title = match (e.name.trim(), e.code.chars().count() <= SHORT_CODE) {
                        (name, _) if name.is_empty() || name == e.code => e.code.clone(),
                        (name, true) => format!("{} · {name}", e.code),
                        (name, false) => name.into(),
                    };
                    let state = if e.state == CodeState::Active { String::new() } else { format!(" · {}", e.state.label(lang)) };
                    (Run::Code(list.id, e.code.clone()), row(&title, &format!("{}{state}", list_title(lang, list.id)), "", ""))
                };
                find_codes(&lists, query).iter().map(of).unzip()
            }
        } else if let Some(query) = typed.strip_prefix('@').map(str::trim) {
            if query.is_empty() {
                message = lang.text("type.a.participant.id.a.company.name").into();
                Default::default()
            } else {
                let key = if fakt_app::peppol::is_search_text(query) { "search.the.peppol.directory.for.format" } else { "lookup.in.peppol" };
                (vec![Run::Ask(query.into())], vec![row(&lang.format(key, &[query]), lang.text("sent.when.you.press.enter"), "", "")])
            }
        } else {
            message = lang.text("no.command.matches.start.with.for.a").into();
            let commands = self.commands();
            let state = self.state.borrow();
            let found = find(commands, typed.strip_prefix('>').unwrap_or(typed).trim(), &state.palette.recent);
            found.into_iter().map(|c| (c.run, row(&c.title, "", &lang.keys(c.keys), &c.reason))).unzip()
        };
        global.set_at(0);
        global.set_message(message.into());
        fill(global.get_rows(), rows, |m| global.set_rows(m));
        self.state.borrow_mut().palette.rows = runs;
    }

    pub fn close_palette(&self) {
        self.ui.set_palette_open(false);
        let state = &mut *self.state.borrow_mut();
        state.palette.rows.clear();
        if self.ui.get_page() != Page::CodeLists {
            state.lists.give_back();
        }
    }

    /// Runs what a row says; nothing when it cannot run now.
    pub fn run_from_palette(self: &Rc<Self>, i: i32) {
        use slint::Model;
        let i = i.max(0) as usize;
        if !self.ui.global::<Palette>().get_rows().row_data(i).is_some_and(|r| r.reason.is_empty()) {
            return;
        }
        let Some(run) = self.state.borrow().palette.rows.get(i).cloned() else { return };
        self.close_palette();
        self.focus();
        if matches!(run, Run::Do(_) | Run::Validate(_)) {
            let recent = &mut self.state.borrow_mut().palette.recent;
            recent.retain(|r| *r != run);
            recent.insert(0, run.clone());
            recent.truncate(RECENT);
        }
        match run {
            Run::Do(action) => self.do_action(action),
            Run::Validate(profile) => {
                self.close_page();
                self.validate_by(profile);
            }
            Run::Code(list, code) => self.open_code_lists(Some((list, &code))),
            Run::Ask(text) => self.ask_peppol_for(&text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_views::Language;

    fn commands() -> Vec<Command> {
        let of = [
            ("Save changes", "file write", "", Action::Save),
            ("Save as", "file write copy", "", Action::SaveAs),
            ("Validate - Auto", "check rules", "no invoice", Action::Validate),
            ("Zoom in", "larger", "", Action::ZoomIn),
            ("Zoom out", "smaller", "", Action::ZoomOut),
        ];
        of.into_iter()
            .map(|(title, words, reason, action)| Command { title: title.into(), words, keys: "", reason: reason.into(), run: Run::Do(action) })
            .collect()
    }
    fn titles(query: &str, recent: &[Run]) -> Vec<String> {
        find(commands(), query, recent).into_iter().map(|c| c.title).collect()
    }

    #[test]
    fn commands_are_found_by_title_keyword_and_letters() {
        assert_eq!(titles("sa", &[]), ["Save changes", "Save as"]);
        assert_eq!(titles("as", &[]), ["Save as"]);
        assert_eq!(titles("write copy", &[]), ["Save as"]);
        assert_eq!(titles("vldt", &[]), ["Validate - Auto"]);
        assert_eq!(titles("oom o", &[]), ["Zoom out"]);
        assert!(titles("x", &[]).is_empty() && titles("save zoom", &[]).is_empty());
    }

    #[test]
    fn what_was_run_last_comes_first_and_what_cannot_run_last() {
        let recent = [Run::Do(Action::ZoomOut), Run::Do(Action::Validate)];
        assert_eq!(titles("", &recent), ["Zoom out", "Save changes", "Save as", "Zoom in", "Validate - Auto"]);
        assert_eq!(titles("zoom", &recent), ["Zoom out", "Zoom in"]);
    }

    #[test]
    fn the_very_code_comes_first() {
        let lists = fakt_views::code_lists::load(Language::En).unwrap();
        let found = find_codes(&lists, "0208");
        assert_eq!(found[0].1.code, "0208");
        assert!(found.len() > 1 && found.len() <= CODES);
        assert!(find_codes(&lists, "zzqqxx").is_empty());
    }
}
