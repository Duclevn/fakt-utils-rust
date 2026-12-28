//! What the menus offer. A menu is filled when it opens, and anew whenever something changes while it is open.

use crate::app::App;
use crate::look;
use crate::rows::fill;
use crate::{Action, Menu, MenuEntry, lookup};
use fakt_app::Showing;
use fakt_core::peppol_directory::MAX_TEXT_LENGTH;
use fakt_core::validate::ValidationProfile;
use fakt_views::Language;
use slint::ComponentHandle;

/// The name a menu has for assistive programs.
fn title(menu: Menu) -> &'static str {
    match menu {
        Menu::None | Menu::File => "app.menu.file",
        Menu::Tools => "app.menu.tools",
        Menu::About => "about",
        Menu::Language => "language",
        Menu::Theme | Menu::Appearance => "appearance",
        Menu::Validate => "app.menu.rules",
        Menu::Convert => "app.menu.convert",
        Menu::More => "app.menu.more",
        Menu::Text => "app.menu.xml",
        Menu::Finding => "app.menu.finding",
        Menu::Results => "more.validation.actions",
    }
}

/// The entries of one menu, put down one after the other.
struct Entries(Language, Vec<MenuEntry>);

impl Entries {
    /// `reason` says why it cannot be chosen now, and is empty when it can.
    fn add(&mut self, text: impl AsRef<str>, keys: &str, action: Action, reason: String) -> &mut MenuEntry {
        let entry = MenuEntry {
            text: text.as_ref().into(),
            keys: self.0.keys(keys).into(),
            action,
            enabled: reason.is_empty(),
            reason: reason.into(),
            ..MenuEntry::default()
        };
        self.1.push(entry);
        self.1.last_mut().expect("it was put there")
    }
    fn key(&mut self, key: &str, keys: &str, action: Action, reason: String) -> &mut MenuEntry {
        self.add(self.0.text(key), keys, action, reason)
    }
    /// One that is grey without a word: it is plain why.
    fn plain(&mut self, key: &str, keys: &str, action: Action, is_possible: bool) -> &mut MenuEntry {
        let entry = self.key(key, keys, action, String::new());
        entry.enabled = is_possible;
        entry
    }
    /// One of several, of which one is chosen.
    fn mark(&mut self, text: impl AsRef<str>, action: Action, is_chosen: bool) -> &mut MenuEntry {
        let entry = self.add(text, "", action, String::new());
        (entry.marks, entry.marked) = (true, is_chosen);
        entry
    }
}

impl App {
    pub fn fill_menu(&self, menu: Menu) {
        let entries = self.entries(menu);
        fill(self.ui.get_menu_entries(), entries, |m| self.ui.set_menu_entries(m));
        let more = if menu == Menu::Tools { self.entries(Menu::Appearance) } else { vec![] };
        fill(self.ui.get_menu_more(), more, |m| self.ui.set_menu_more(m));
        self.ui.set_menu_title(self.language().text(title(menu)).into());
    }

    /// The menu that opens with Alt and this letter.
    pub fn menu_of_letter(&self, letter: &str) -> Option<Menu> {
        let letters = self.language().text("app.menu.letters");
        let i = letters.chars().position(|c| letter.to_uppercase().chars().eq([c]))?;
        [Menu::File, Menu::Tools, Menu::About, Menu::Language].get(i).copied()
    }

    fn entries(&self, menu: Menu) -> Vec<MenuEntry> {
        let lang = self.language();
        let mut all = Entries(lang, vec![]);
        struct Now {
            showing: Showing,
            has_pdf: bool,
            has_visual: bool,
            is_edited: bool,
            is_changed: bool,
            is_cdar: bool,
            has_selection: bool,
            is_selected: bool,
            is_current: bool,
            profile: ValidationProfile,
        }
        let now = self.with_document(|d| Now {
            showing: d.showing,
            has_pdf: d.pdf().is_some(),
            has_visual: matches!(d.visual(), Some(Ok(_))),
            is_edited: d.is_edited(),
            is_changed: d.is_changed(),
            is_cdar: d.facts().is_cdar(),
            has_selection: !d.view.buffer.selection().is_empty(),
            is_selected: d.selected().is_some(),
            is_current: d.check() == fakt_app::Check::Current,
            profile: d.rules().profile,
        });
        let is_open = now.is_some();
        let is = |what: fn(&Now) -> bool| now.as_ref().is_some_and(what);
        let none = String::new;
        match menu {
            Menu::None => {}
            Menu::File => {
                all.key("open.action", "Ctrl+O", Action::Open, none());
                all.key("new.test.invoice.beta", "Ctrl+N", Action::NewTestInvoice, none());
                all.plain("save.changes", "Ctrl+S", Action::Save, is(|d| d.is_changed));
                all.plain("save.as", "Ctrl+Shift+S", Action::SaveAs, is_open);
                all.plain("close.invoice", "", Action::Close, is_open).apart = true;
                all.key("exit", "", Action::Quit, none()).apart = true;
            }
            Menu::Tools => {
                all.key("app.command.palette", "Ctrl+Shift+P", Action::Palette, none());
                all.key("peppol.lookup", "Ctrl+L", Action::Lookup, none()).apart = true;
                all.key("peppol.code.lists", "", Action::CodeLists, none());
                all.plain("save.anonymized.copy", "", Action::Anonymize, self.why_not(|r| &r.anonymize).is_empty()).apart = true;
                let appearance = all.key("appearance", "", Action::Appearance, self.why_no_theme());
                (appearance.apart, appearance.opens) = (true, true);
            }
            Menu::About => {
                all.key("check.for.updates", "", Action::Updates, none());
                all.key("about.fakt.utils", "", Action::About, none());
            }
            Menu::Language => {
                for (language, action) in look::LANGUAGES {
                    all.mark(format!("{}  {}", language.code().to_uppercase(), language.name()), action, language == lang);
                }
            }
            Menu::Theme | Menu::Appearance => {
                let chosen = self.look().theme;
                for theme in look::Theme::ALL {
                    all.mark(lang.text(theme.key()), theme.action(), theme == chosen);
                }
                if menu == Menu::Appearance {
                    let snow = all.mark(lang.text("falling.snow"), Action::FallingSnow, self.look().snow);
                    (snow.apart, snow.enabled) = (true, chosen == look::Theme::Christmas);
                }
            }
            Menu::Validate => {
                let profile = now.as_ref().map(|d| d.profile);
                let auto = all.mark("Auto", Action::ValidateAuto, profile == Some(ValidationProfile::Default));
                auto.note = lang.text("the.latest.rules.for.the.detected.syntax").into();
                if is(|d| d.is_cdar) {
                    (auto.enabled, auto.reason) = (false, lang.text("a.cdar.message.has.only.france.ctc").into());
                }
                all.mark("France CTC", Action::ValidateFrance, profile == Some(ValidationProfile::FranceCtc)).note =
                    lang.text("adds.the.france.ctc.rule.set.in").into();
            }
            Menu::Convert => {
                all.key("ubl.to.cii", "", Action::ConvertToCii, self.why_not(|r| &r.ubl_to_cii));
                all.key("cii.to.ubl", "", Action::ConvertToUbl, self.why_not(|r| &r.cii_to_ubl));
                all.key("to.factur.x.zugferd.pdf", "", Action::ConvertToFacturx, self.why_not(|r| &r.to_facturx));
                all.key("to.zugferd.xrechnung.pdf", "", Action::ConvertToXrechnung, self.why_not(|r| &r.to_xrechnung));
            }
            Menu::More if is(|d| d.showing == Showing::Xml) => {
                all.plain("pretty.print.xml", "", Action::PrettyPrint, true);
                all.plain("copy.xml", "", Action::CopyXml, true);
                self.add_folding(&mut all, true);
                all.key("zoom.in.xml.editor.text", "", Action::ZoomIn, none()).apart = true;
                all.key("zoom.out.xml.editor.text", "", Action::ZoomOut, none());
                all.key("zoom.100", "", Action::ZoomReset, none());
            }
            Menu::More => {
                let pages = self.ui.global::<crate::Pages>();
                let (page, count) = (pages.get_page(), pages.get_count());
                if is(|d| d.showing == Showing::Visual) {
                    all.plain("app.save.pdf.as", "", Action::SaveVisual, is(|d| d.has_visual));
                }
                all.key("app.print.from.viewer", "Ctrl+P", Action::Print, self.why_not_print());
                all.plain("app.previous.page", "", Action::PreviousPage, page > 1).apart = true;
                all.plain("app.next.page", "", Action::NextPage, page < count);
                all.key("zoom.in.the.pdf.page", "", Action::ZoomIn, none()).apart = true;
                all.key("zoom.out.the.pdf.page", "", Action::ZoomOut, none());
                all.key("zoom.100", "", Action::ZoomReset, none());
            }
            Menu::Text => {
                all.plain("copy.action", "Ctrl+C", Action::Copy, is(|d| d.has_selection));
                all.key("paste", "Ctrl+V", Action::Paste, none());
                match self.selection_to_look_up() {
                    Some(text) => {
                        let short = if text.chars().count() > 40 { text.chars().take(39).collect::<String>() + "…" } else { text.clone() };
                        let key = if fakt_app::peppol::is_search_text(&text) { "search.peppol.directory.for.format" } else { "lookup.selection" };
                        all.add(lang.format(key, &[&short]), "", Action::LookUpSelection, none()).apart = true;
                    }
                    None => {
                        let entry = all.add(
                            lang.format("peppol.lookup.select.one.line.up.to.format", &[&MAX_TEXT_LENGTH.to_string()]),
                            "",
                            Action::LookUpSelection,
                            none(),
                        );
                        (entry.apart, entry.enabled) = (true, false);
                    }
                }
            }
            Menu::Finding | Menu::Results => {
                all.plain("copy.finding.ctrl.c", "", Action::CopyFinding, is(|d| d.is_selected));
                all.key(if is(|d| d.is_current) { "copy.report" } else { "copy.previous.report" }, "", Action::CopyReport, none());
                if menu == Menu::Results {
                    all.plain("repair.pdf.container", "", Action::Repair, is(|d| d.has_pdf && !d.is_edited)).apart = true;
                }
            }
        }
        all.1
    }

    fn add_folding(&self, all: &mut Entries, is_open: bool) {
        all.plain("collapse.element", "Ctrl+Shift+[", Action::Fold, is_open).apart = true;
        all.plain("expand.element", "Ctrl+Shift+]", Action::Unfold, is_open);
        all.plain("collapse.all.elements", "", Action::FoldAll, is_open);
        all.plain("expand.all.elements", "", Action::UnfoldAll, is_open);
    }

    /// The selected text as a Peppol lookup takes it; nothing when it cannot be used.
    pub fn selection_to_look_up(&self) -> Option<String> {
        self.with_document(|d| {
            let (text, selected) = (d.view.buffer.text(), d.view.buffer.selection());
            // Longer than any name; and a line can be the whole invoice.
            if selected.is_empty() || selected.len() > 2000 {
                return None;
            }
            let start = text[..selected.start].rfind('\n').map_or(0, |i| i + 1);
            let end = text[selected.end..].find('\n').map_or(text.len(), |i| selected.end + i);
            lookup::text_to_look_up(&text[selected.clone()], &text[start..end], selected.start - start)
        })
        .flatten()
    }
}
