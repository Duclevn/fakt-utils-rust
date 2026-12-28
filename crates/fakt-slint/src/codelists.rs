//! The page with the Peppol code lists. The lists are read when it opens and given back when it closes; what
//! the user looked for stays.

use crate::app::App;
use crate::rows::fill;
use crate::{CodeColumn, CodeDetail, CodeLists as Global, CodeRow, Page, clipboard};
use fakt_views::Language;
use fakt_views::code_lists::{self, CodeList, Detail, Entry, ListId, RELEASE_DATE, SOURCE_URL, State, VERSION};
use slint::{ComponentHandle, Model, ModelRc, ModelTracker, SharedString, VecModel};
use std::rc::Rc;

/// What the user looks for in one list.
#[derive(Default)]
struct Tab {
    search: String,
    /// The state, then the facets; 0 is all.
    chosen: Vec<usize>,
    /// The column, and whether it goes down.
    sorted: Option<(usize, bool)>,
    /// The entries on screen, by their place in the list.
    rows: Rc<Vec<usize>>,
    /// The code of the selected one.
    selected: String,
}

#[derive(Default)]
pub struct Lists {
    lists: Option<Rc<Vec<CodeList>>>,
    failure: String,
    tabs: Vec<Tab>,
    at: usize,
    reveals: i32,
}

/// The rows of a table; only those in sight are made.
struct Rows {
    language: Language,
    lists: Rc<Vec<CodeList>>,
    at: usize,
    rows: Rc<Vec<usize>>,
}

impl Model for Rows {
    type Data = CodeRow;
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn row_data(&self, row: usize) -> Option<CodeRow> {
        let list = &self.lists[self.at];
        let e = &list.entries[*self.rows.get(row)?];
        // The window puts the badge where this mark is.
        let cell = |key: &str| if key == "state" { if e.state == State::Active { "" } else { "\u{1}" } } else { e.cells.get(key).map_or("", String::as_str) };
        let cells: Vec<SharedString> = list.columns.iter().map(|c| cell(c.key).into()).collect();
        let state = e.state.label(self.language);
        Some(CodeRow {
            cells: ModelRc::new(VecModel::from(cells)),
            code: (&*e.code).into(),
            state: state.into(),
            state_tone: e.state as i32,
            label: format!("{}, {}, {state}", e.code, e.name).into(),
        })
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        // Another search makes another model.
        &()
    }
}

fn passes(list: &CodeList, e: &Entry, tab: &Tab) -> bool {
    let is_chosen = |(i, chosen): (usize, &usize)| match (i, chosen.checked_sub(1)) {
        (_, None) => true,
        (0, Some(n)) => e.state as usize == n,
        (i, Some(n)) => {
            let facet = &list.facets[i - 1];
            e.cells.get(facet.key).is_some_and(|cell| *cell == facet.values[n].0)
        }
    };
    tab.chosen.iter().enumerate().all(is_chosen) && e.matches(&tab.search)
}

impl Tab {
    /// Finds its rows anew. The selected one stays when it is still there; else the first one is selected.
    fn find(&mut self, list: &CodeList) {
        let mut rows: Vec<usize> = (0..list.entries.len()).filter(|i| passes(list, &list.entries[*i], self)).collect();
        if let Some((column, down)) = self.sorted {
            let key = list.columns[column].key;
            let value = |i: &usize| {
                let e = &list.entries[*i];
                (if key == "state" { e.state as usize } else { 0 }, e.cells.get(key).cloned().unwrap_or_default())
            };
            rows.sort_by_cached_key(value);
            if down {
                rows.reverse();
            }
        }
        if !rows.iter().any(|i| list.entries[*i].code == self.selected) {
            self.selected = rows.first().map(|i| list.entries[*i].code.clone()).unwrap_or_default();
        }
        self.rows = Rc::new(rows);
    }
    fn place(&self, list: &CodeList) -> Option<usize> {
        self.rows.iter().position(|i| list.entries[*i].code == self.selected)
    }
    fn is_filtered(&self) -> bool {
        !self.search.trim().is_empty() || self.chosen.iter().any(|c| *c > 0)
    }
}

impl Lists {
    fn load(&mut self, language: Language) {
        if self.lists.is_some() {
            return;
        }
        match code_lists::load(language) {
            Ok(lists) => {
                self.failure.clear();
                if self.tabs.is_empty() {
                    self.tabs = lists.iter().map(|l| Tab { chosen: vec![0; l.facets.len() + 1], ..Tab::default() }).collect();
                }
                self.tabs.iter_mut().zip(&lists).for_each(|(tab, list)| tab.find(list));
                self.lists = Some(Rc::new(lists));
            }
            Err(why) => self.failure = language.format("the.code.lists.could.not.be.read.format", &[&why]),
        }
    }
    /// The lists, also for the command palette.
    pub fn get(&mut self, language: Language) -> Result<Rc<Vec<CodeList>>, String> {
        self.load(language);
        self.lists.clone().ok_or_else(|| self.failure.clone())
    }
    pub fn give_back(&mut self) {
        self.lists = None;
    }
    fn now(&mut self) -> Option<(&CodeList, &mut Tab)> {
        Some((self.lists.as_deref()?.get(self.at)?, self.tabs.get_mut(self.at)?))
    }
}

impl App {
    /// Opens the page; with a list and a code it shows that entry.
    pub fn open_code_lists(self: &Rc<Self>, show: Option<(ListId, &str)>) {
        {
            let lists = &mut self.state.borrow_mut().lists;
            lists.load(self.language());
            if let Some((id, code)) = show {
                lists.show(id, code);
            }
        }
        self.show_code_lists(true);
        self.open_page(Page::CodeLists);
        self.ui.set_status(self.language().text("peppol.code.lists.are.open.esc.closes").into());
        if show.is_some() {
            self.reveal_code();
        }
    }

    /// Shows the page's state. `all`: another list than before.
    fn show_code_lists(&self, all: bool) {
        let lang = self.language();
        let global = self.ui.global::<Global>();
        let state = &mut *self.state.borrow_mut();
        let lists = &mut state.lists;
        global.set_failure((&*lists.failure).into());
        let Some(loaded) = lists.lists.clone() else { return };
        let at = lists.at;
        let Some((list, tab)) = lists.now() else { return };
        if all {
            global.set_release(lang.format("bundled.with.the.app.format", &[VERSION, RELEASE_DATE]).into());
            global.set_source(SOURCE_URL.into());
            fill(global.get_titles(), loaded.iter().map(|l| slint::format!("{} ({})", l.title, l.entries.len())).collect(), |m| global.set_titles(m));
            global.set_list(at as i32);
            global.set_name_of_list(list.title.into());
            global.set_description(list.description.into());
            global.set_search((&*tab.search).into());
            let whole: f32 = list.columns.iter().map(|c| c.width as f32).sum();
            let columns = list.columns.iter().map(|c| CodeColumn { header: c.header.into(), width: c.width as f32 / whole, mono: c.monospace }).collect();
            fill(global.get_columns(), columns, |m| global.set_columns(m));
            let states = [State::Active, State::Deprecated, State::Removed].map(|s| s.label(lang));
            let mut names: Vec<SharedString> = vec![lang.text("state").into()];
            let mut filters = vec![strings([lang.text("all.states")].into_iter().chain(states))];
            for facet in &list.facets {
                names.push(facet.label.into());
                filters.push(strings([facet.all].into_iter().chain(facet.values.iter().map(|v| &*v.1))));
            }
            fill(global.get_filter_names(), names, |m| global.set_filter_names(m));
            fill(global.get_filters(), filters, |m| global.set_filters(m));
        }
        fill(global.get_chosen(), tab.chosen.iter().map(|c| *c as i32).collect(), |m| global.set_chosen(m));
        global.set_is_filtered(tab.is_filtered());
        global.set_sorted_by(tab.sorted.map_or(0, |(column, down)| if down { -(column as i32) - 1 } else { column as i32 + 1 }));
        let (shown, whole) = (tab.rows.len().to_string(), list.entries.len().to_string());
        global.set_count(if tab.is_filtered() { lang.format("rows.filtered", &[&shown, &whole]) } else { lang.format("rows", &[&whole]) }.into());
        global.set_rows(ModelRc::new(Rows { language: lang, lists: loaded.clone(), at, rows: tab.rows.clone() }));
        show_entry(lang, &global, list, tab);
    }

    /// Shows the page in the language chosen now.
    pub fn translate_code_lists(&self) {
        {
            let lists = &mut self.state.borrow_mut().lists;
            lists.give_back();
            lists.failure.clear();
        }
        if self.ui.get_page() == Page::CodeLists {
            self.state.borrow_mut().lists.load(self.language());
            self.show_code_lists(true);
        }
    }

    /// Gives the lists back. The window's rows hold them too.
    pub fn leave_code_lists(&self) {
        self.state.borrow_mut().lists.give_back();
        self.ui.global::<Global>().set_rows(ModelRc::default());
    }

    fn change_code_list(&self, change: impl FnOnce(&CodeList, &mut Tab)) {
        if let Some((list, tab)) = self.state.borrow_mut().lists.now() {
            change(list, tab);
            tab.find(list);
        }
        self.show_code_lists(false);
    }

    pub fn choose_code_list(&self, i: i32) {
        self.state.borrow_mut().lists.at = i.max(0) as usize;
        self.show_code_lists(true);
        self.focus();
    }
    /// Ctrl+Tab on the page.
    pub fn next_code_list(&self, forward: bool) {
        let next = {
            let lists = &self.state.borrow().lists;
            let count = lists.tabs.len().max(1);
            (lists.at + if forward { 1 } else { count - 1 }) % count
        };
        self.choose_code_list(next as i32);
    }
    pub fn search_codes(&self, text: &str) {
        self.change_code_list(|_, tab| tab.search = text.into());
    }
    pub fn filter_codes(&self, filter: i32, value: i32) {
        self.change_code_list(|_, tab| {
            if let Some(chosen) = tab.chosen.get_mut(filter as usize) {
                *chosen = value.max(0) as usize;
            }
        });
    }
    pub fn clear_code_filters(&self) {
        self.change_code_list(|_, tab| {
            tab.search.clear();
            tab.chosen.iter_mut().for_each(|c| *c = 0);
        });
        self.ui.global::<Global>().set_search(SharedString::default());
    }
    /// A header: up, then down, then the list's own order.
    pub fn sort_codes(&self, column: i32) {
        let column = column as usize;
        self.change_code_list(|_, tab| {
            tab.sorted = match tab.sorted {
                Some((c, false)) if c == column => Some((column, true)),
                Some((c, true)) if c == column => None,
                _ => Some((column, false)),
            }
        });
    }
    pub fn select_code(&self, row: i32) {
        if let Some((list, tab)) = self.state.borrow_mut().lists.now()
            && let Some(i) = tab.rows.get(row.max(0) as usize)
        {
            tab.selected = list.entries[*i].code.clone();
            show_entry(self.language(), &self.ui.global::<Global>(), list, tab);
        }
    }
    /// A link in the details: goes to the entry it names, in its list.
    pub fn follow_code(&self, detail: i32, link: i32) {
        let to = {
            let mut state = self.state.borrow_mut();
            state.lists.now().and_then(|(list, tab)| {
                let e = list.entries.iter().find(|e| e.code == tab.selected)?;
                let link = shown_details(e).nth(detail as usize)?.links.get(link as usize)?;
                Some((link.list, link.query.clone()))
            })
        };
        if let Some((id, code)) = to {
            self.state.borrow_mut().lists.show(id, &code);
            self.show_code_lists(true);
            self.reveal_code();
        }
    }
    fn reveal_code(&self) {
        let lists = &mut self.state.borrow_mut().lists;
        lists.reveals += 1;
        self.ui.global::<Global>().set_reveal(lists.reveals);
    }
    pub fn copy_code(&self, value: &str) -> bool {
        let is_copied = clipboard::copy(self.ui.window(), value);
        self.ui.set_status(if is_copied { self.language().format("copied.value", &[value]).into() } else { self.language().text("app.not.copied").into() });
        is_copied
    }
}

impl Lists {
    /// Goes to the entry with this code; or, when there is none, to what a search for it finds.
    fn show(&mut self, id: ListId, code: &str) {
        let Some(lists) = self.lists.clone() else { return };
        let Some(at) = lists.iter().position(|l| l.id == id) else { return };
        self.at = at;
        let tab = &mut self.tabs[at];
        tab.chosen.iter_mut().for_each(|c| *c = 0);
        tab.search = if lists[at].entries.iter().any(|e| e.code == code) { String::new() } else { code.into() };
        tab.selected = code.into();
        tab.find(&lists[at]);
    }
}

fn strings<'a>(of: impl IntoIterator<Item = &'a str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(of.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// The code itself stands above them already.
fn shown_details(e: &Entry) -> impl Iterator<Item = &Detail> {
    e.details.iter().filter(|d| !(d.monospace && d.links.is_empty() && d.value == e.code))
}

fn show_entry(lang: Language, global: &Global, list: &CodeList, tab: &Tab) {
    let row = tab.place(list);
    global.set_selected(row.map_or(-1, |r| r as i32));
    let Some(e) = row.map(|r| &list.entries[tab.rows[r]]) else {
        global.set_code(SharedString::default());
        return;
    };
    global.set_name(if e.name.trim().is_empty() { (&*e.code).into() } else { (&*e.name).into() });
    global.set_state(e.state.label(lang).into());
    global.set_state_tone(e.state as i32);
    global.set_meaning(e.state.meaning(lang).into());
    let title = |id: ListId| list_title(lang, id);
    let details = shown_details(e).map(|d| CodeDetail {
        label: (&*d.label).into(),
        value: (&*d.value).into(),
        mono: d.monospace,
        copy: d.monospace && d.links.is_empty(),
        links: strings(d.links.iter().map(|l| &*l.text)),
        tip: d.links.first().map(|l| lang.format("show.list", &[title(l.list)])).unwrap_or_default().into(),
    });
    global.set_details(ModelRc::new(VecModel::from(details.collect::<Vec<_>>())));
    global.set_code((&*e.code).into());
}

pub fn list_title(lang: Language, id: ListId) -> &'static str {
    lang.text(match id {
        ListId::DocumentTypes => "catalog.document.types",
        ListId::ParticipantSchemes => "catalog.participant.identifier.schemes",
        ListId::Processes => "catalog.processes",
        ListId::TransportProfiles => "catalog.transport.profiles",
        ListId::SpisUseCases => "catalog.spis.use.cases",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Lists {
        let mut lists = Lists::default();
        lists.load(Language::En);
        lists
    }
    fn of(lists: &Lists, id: ListId) -> usize {
        lists.lists.as_ref().unwrap().iter().position(|l| l.id == id).unwrap()
    }

    #[test]
    fn a_link_shows_the_entry_it_names_whatever_was_filtered() {
        let mut lists = opened();
        let schemes = of(&lists, ListId::ParticipantSchemes);
        lists.at = schemes;
        lists.tabs[schemes].search = "nothing has this".into();
        lists.tabs[schemes].chosen[0] = 3;
        lists.show(ListId::ParticipantSchemes, "0208");
        let (list, tab) = lists.now().unwrap();
        assert_eq!((tab.selected.as_str(), tab.rows.len()), ("0208", list.entries.len()));
        assert!(!tab.is_filtered() && tab.place(list).is_some());
        // What is not in the list is searched for.
        lists.show(ListId::ParticipantSchemes, "siret");
        let (list, tab) = lists.now().unwrap();
        assert_eq!(tab.search, "siret");
        assert!(!tab.rows.is_empty() && tab.rows.len() < list.entries.len() && !tab.selected.is_empty());
    }

    #[test]
    fn the_selected_row_stays_while_it_is_there() {
        let mut lists = opened();
        lists.at = of(&lists, ListId::ParticipantSchemes);
        let (list, tab) = lists.now().unwrap();
        tab.selected = "0208".into();
        tab.search = "belgium".into();
        tab.find(list);
        assert_eq!(tab.selected, "0208");
        tab.search = "siret".into();
        tab.find(list);
        assert_eq!(tab.selected, list.entries[tab.rows[0]].code);
        tab.chosen[0] = 1;
        tab.search.clear();
        tab.sorted = Some((0, true));
        tab.find(list);
        assert!(tab.rows.iter().all(|i| list.entries[*i].state == State::Active));
        let first = |i: usize| list.entries[tab.rows[i]].cells[list.columns[0].key].clone();
        assert!(first(0) > first(1));
        // The page forgets the lists when it closes, but not what was looked for.
        lists.give_back();
        lists.load(Language::En);
        let (_, tab) = lists.now().unwrap();
        assert!(tab.chosen[0] == 1 && !tab.rows.is_empty());
    }
}
