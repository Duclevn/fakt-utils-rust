//! The Peppol lookup panel. Nothing leaves the computer but on Enter, on a button that says so, or on
//! another filter for the search on screen.

use crate::app::App;
use crate::rows::fill;
use crate::{DirectoryRow, LineKind, Lookup as Panel, LookupLine, LookupShown, NetworkTile, Page, Tone, clipboard};
use fakt_app::Document;
use fakt_app::peppol::{Answer, Arrival, Found, Lookup, Refusal, Search, Tab, is_search_text};
use fakt_core::peppol::{
    BusinessEntity, Compatibility, Environment, InvoiceSupport, LookupResult, Party, ProcessEndpointSupport, SmpCertificate, Status, compatibility,
};
use fakt_core::peppol_directory::{DirectoryMatch, DirectoryQuery, DirectoryStatus, MAX_RESULTS, looks_like_participant_id};
use fakt_views::code_lists::{countries_by_name, country_label, country_name};
use fakt_views::peppol_view::{self, DocumentView, EndpointView, Lifecycle, LookupView, iso_date_text, iso_date_time_text, period_text, time_text};
use fakt_views::{Language, core_sentences};
use slint::{ComponentHandle, SharedString};
use std::collections::HashSet;
use std::rc::Rc;

/// What the panel holds beside the answers.
#[derive(Default)]
pub struct State {
    /// Code and name; the first one is for all.
    countries: Vec<(String, String)>,
    /// Sections the user opened, or closed when they come open.
    turned: HashSet<String>,
    problem: String,
    /// The app put a name in the field, which nobody sent yet.
    is_prefilled: bool,
    /// A filter was changed while this search ran.
    search_again: Option<String>,
    /// The seller or the buyer is on screen.
    pub active: Option<Party>,
    /// The panel's own message in the status bar, and the one from before it.
    said: SharedString,
    before: SharedString,
}

impl State {
    /// `message` is not true any more, so it does not come back when the panel closes.
    pub fn forget(&mut self, message: &str) {
        if self.before == message {
            self.before = SharedString::default();
        }
    }
}

const ACCESS_POINT: &str = "access-point";
const CERTIFICATE: &str = "certificate";

impl App {
    // What the user does.

    /// Ctrl+L: opens the panel, or closes it when the keyboard is in it.
    pub fn turn_lookup(self: &Rc<Self>) {
        if self.ui.get_lookup_open() && self.ui.get_page() == Page::None && self.ui.get_lookup_focused() {
            self.close_lookup();
        } else {
            self.open_lookup();
            self.ui.invoke_focus_lookup();
        }
    }

    pub fn open_lookup(self: &Rc<Self>) {
        self.close_page();
        {
            let has_countries = !self.state.borrow().panel.countries.is_empty();
            if !has_countries {
                self.list_countries();
            }
        }
        let is_new = !self.ui.get_lookup_open();
        self.ui.set_lookup_open(true);
        self.show_lookup();
        if is_new {
            let covers = self.ui.get_lookup_covers();
            let open = if covers { "peppol.lookup.is.open.in.place.of.format" } else { "peppol.lookup.is.open.beside.the.invoice.format" };
            let close = self.language().format("esc.or.format", &[&self.language().keys("Ctrl+L")]);
            self.say(self.language().format(open, &[&close]));
        }
    }

    fn list_countries(&self) {
        let (lang, global) = (self.language(), self.ui.global::<Panel>());
        let panel = &mut self.state.borrow_mut().panel;
        panel.countries = countries_by_name(lang);
        panel.countries.insert(0, (String::new(), lang.text("all.countries").into()));
        let names = panel.countries.iter().map(|(code, _)| if code.is_empty() { lang.text("all.countries").into() } else { country_label(lang, code).into() });
        fill(global.get_countries(), names.collect(), |m| global.set_countries(m));
    }

    /// Says all of the panel in the language chosen now.
    pub fn translate_lookup(&self) {
        let (now, global) = (self.ui.global::<Panel>().get_country(), self.ui.global::<Panel>());
        let chosen = {
            let panel = &mut self.state.borrow_mut().panel;
            // It was said in the language before.
            panel.problem.clear();
            (panel.said, panel.before) = Default::default();
            panel.countries.get(now.max(0) as usize).map(|c| c.0.clone())
        };
        if let Some(chosen) = chosen {
            // They are in the order of their names.
            self.list_countries();
            let at = self.state.borrow().panel.countries.iter().position(|(code, _)| *code == chosen);
            global.set_country(at.unwrap_or(0) as i32);
        }
        self.show_lookup();
    }

    fn is_lookup_seen(&self) -> bool {
        self.ui.get_lookup_open() && self.ui.get_page() == Page::None
    }

    /// A message of the panel. With the panel closed, or behind a page, the status bar has moved on.
    fn say(&self, text: String) {
        if !self.is_lookup_seen() {
            return;
        }
        let panel = &mut self.state.borrow_mut().panel;
        let now = self.ui.get_status();
        if now != panel.said {
            panel.before = now;
        }
        panel.said = text.into();
        self.ui.set_status(panel.said.clone());
    }

    /// Takes the panel away, with its message and a name in its field that nobody sent.
    pub fn shut_lookup(&self) {
        self.ui.set_lookup_open(false);
        let panel = &mut self.state.borrow_mut().panel;
        panel.active = None;
        panel.search_again = None;
        if std::mem::take(&mut panel.is_prefilled) {
            self.ui.global::<Panel>().set_text(SharedString::default());
        }
        let (said, before) = (std::mem::take(&mut panel.said), std::mem::take(&mut panel.before));
        if !said.is_empty() && self.ui.get_status() == said {
            self.ui.set_status(before);
        }
    }

    /// Takes the panel away where it covers the invoice. The keyboard may have been in it.
    pub fn uncover(&self) {
        if self.ui.get_lookup_open() && self.ui.get_lookup_covers() {
            self.close_lookup();
        }
    }

    pub fn close_lookup(&self) {
        self.shut_lookup();
        self.refresh();
        self.focus();
    }

    /// The text in one of the two fields changed.
    pub fn lookup_edited(&self) {
        {
            let panel = &mut self.state.borrow_mut().panel;
            panel.problem.clear();
            panel.is_prefilled = false;
        }
        self.show_lookup();
    }

    /// Enter in a field, or the button: looks up or searches what the field holds.
    pub fn ask_peppol(self: &Rc<Self>) {
        let text = self.ui.global::<Panel>().get_text();
        self.open_lookup();
        self.ask_for(&text, false);
        // Marked, so that the next one can be typed over it.
        self.ui.invoke_focus_lookup();
    }

    /// Puts `text` in the field and asks for it.
    pub fn ask_peppol_for(self: &Rc<Self>, text: &str) {
        self.open_lookup();
        self.ui.global::<Panel>().set_text(text.into());
        self.ask_for(text, false);
        self.ui.invoke_focus_lookup();
    }

    fn ask_for(self: &Rc<Self>, text: &str, from_search: bool) {
        self.ask_about(text, from_search, None);
    }
    /// `party`: whose ID it is, for both can have the same.
    fn ask_about(self: &Rc<Self>, text: &str, from_search: bool, party: Option<Party>) {
        let lang = self.language();
        let status = {
            let state = &mut *self.state.borrow_mut();
            state.panel.is_prefilled = false;
            if text.trim().is_empty() {
                None
            } else if is_search_text(text) && !from_search {
                let (country, billing) = self.filters(&state.panel);
                match state.lookups.search(text, &country, billing) {
                    Ok(()) => {
                        state.panel.active = None;
                        state.panel.problem.clear();
                        state.panel.search_again = None;
                        let query = state.lookups.last_search().map(|s| quoted(&s.query)).unwrap_or_default();
                        Some(lang.format("searching.the.peppol.directory.for.format", &[&query]))
                    }
                    Err(Refusal::Busy) => Some(lang.text("a.peppol.directory.search.is.already.running").into()),
                    Err(Refusal::Text(why)) => {
                        state.panel.problem = why.short(lang);
                        Some(state.panel.problem.clone())
                    }
                }
            } else {
                match state.lookups.look_up(text, from_search) {
                    Ok(()) => {
                        state.panel.problem.clear();
                        state.panel.turned.clear();
                        state.panel.active = party.or_else(|| state.overview.party_of(text));
                        Some(lang.format("looking.up.format", &[text.trim()]))
                    }
                    Err(Refusal::Busy) => Some(lang.text("a.lookup.is.already.running").into()),
                    Err(Refusal::Text(why)) => {
                        state.panel.problem = why.short(lang);
                        Some(state.panel.problem.clone())
                    }
                }
            }
        };
        if let Some(status) = status {
            self.say(status);
        }
        self.show_lookup();
        self.refresh();
    }

    /// The button of the seller or the buyer: looks up its ID. Without one its name goes in the field, and
    /// the user decides whether to send it.
    pub fn look_up_party(self: &Rc<Self>, party: Party) {
        use fakt_views::overview::LookupTarget;
        let (id, name) = {
            let state = self.state.borrow();
            let Some(view) = state.overview.party(party) else { return };
            (if let LookupTarget::Available(id) = &view.lookup { Some(id.clone()) } else { None }, view.search_name.clone())
        };
        if let Some(id) = id {
            self.open_lookup();
            self.ui.global::<Panel>().set_text((&*id).into());
            self.ask_about(&id, false, Some(party));
            self.ui.invoke_focus_lookup();
        } else if !name.is_empty() {
            self.open_lookup();
            self.ui.global::<Panel>().set_text(name.into());
            {
                let panel = &mut self.state.borrow_mut().panel;
                panel.problem.clear();
                panel.is_prefilled = true;
                panel.search_again = None;
            }
            self.say(self.language().text("press.enter.or.search.to.search.the").into());
            self.show_lookup();
            self.ui.invoke_focus_lookup();
        }
    }

    fn filters(&self, panel: &State) -> (String, bool) {
        let global = self.ui.global::<Panel>();
        (panel.countries.get(global.get_country().max(0) as usize).map(|c| c.0.clone()).unwrap_or_default(), global.get_billing())
    }

    /// Another filter: the search on screen runs again with it, as long as the field still holds its text.
    pub fn choose_filters(self: &Rc<Self>, country: i32, billing: bool) {
        let global = self.ui.global::<Panel>();
        global.set_country(country);
        global.set_billing(billing);
        let again = {
            let state = &mut *self.state.borrow_mut();
            let shown = state.lookups.search_shown().filter(|_| !state.panel.is_prefilled).map(|s| s.query.text().to_string());
            let same = shown.filter(|s| is_same_search(s, &global.get_text()));
            state.panel.search_again = same.clone().filter(|_| state.lookups.is_searching());
            same.filter(|_| state.panel.search_again.is_none())
        };
        if let Some(text) = again {
            self.ask_for(&text, false);
        }
    }

    pub fn search_nowhere(self: &Rc<Self>) {
        let value = self.state.borrow().lookups.lookup().map(|l| l.participant.value.trim().to_string());
        if let Some(value) = value {
            self.ui.global::<Panel>().set_text((&*value).into());
            // The value alone could be read as an ID of its own.
            let (country, billing) = self.filters(&self.state.borrow().panel);
            self.search_directory(&value, &country, billing);
        }
    }

    /// One filter fewer for the search on screen: the country first.
    pub fn search_wider(self: &Rc<Self>) {
        let query = self.state.borrow().lookups.search_shown().map(|s| s.query.clone());
        if let Some(query) = query {
            let billing = !query.country_code().is_empty() && query.billing_invoices_only();
            let global = self.ui.global::<Panel>();
            global.set_text(query.text().into());
            global.set_country(0);
            global.set_billing(billing);
            self.search_directory(query.text(), "", billing);
        }
    }

    fn search_directory(self: &Rc<Self>, text: &str, country: &str, billing: bool) {
        let lang = self.language();
        let status = {
            let state = &mut *self.state.borrow_mut();
            match state.lookups.search(text, country, billing) {
                Ok(()) => {
                    state.panel.active = None;
                    state.panel.problem.clear();
                    lang.format("searching.the.peppol.directory.for.format", &[&format!("“{text}”")])
                }
                Err(Refusal::Busy) => lang.text("a.peppol.directory.search.is.already.running").into(),
                Err(Refusal::Text(why)) => {
                    state.panel.problem = why.short(lang);
                    state.panel.problem.clone()
                }
            }
        };
        self.say(status);
        self.show_lookup();
        self.refresh();
    }

    pub fn open_match(self: &Rc<Self>, i: i32) {
        let id = {
            let state = self.state.borrow();
            state.lookups.search_shown().and_then(|s| Some(s.found(s.environment)?.matches.get(i as usize)?.participant_id.clone()))
        };
        if let Some(id) = id {
            if !self.state.borrow().lookups.is_looking_up() {
                self.ui.global::<Panel>().set_text((&*id).into());
            }
            self.ask_for(&id, true);
        }
    }

    pub fn back_to_search(&self) {
        let text = {
            let state = &mut *self.state.borrow_mut();
            state.lookups.back();
            state.panel.active = None;
            state.panel.problem.clear();
            state.lookups.search_shown().map(|s| s.query.text().to_string())
        };
        if let Some(text) = text {
            self.ui.global::<Panel>().set_text(text.into());
        }
        self.show_lookup();
        self.refresh();
    }

    pub fn choose_environment(&self, i: i32) {
        self.state.borrow_mut().lookups.choose(Environment::ALL[(i.max(0) as usize).min(1)]);
        self.show_lookup();
    }

    pub fn choose_lookup_tab(&self, i: i32) {
        if let Some(lookup) = self.state.borrow_mut().lookups.lookup_mut() {
            lookup.tab = [Tab::Overview, Tab::Smp, Tab::Card, Tab::Documents][(i.max(0) as usize).min(3)];
        }
        self.show_lookup();
    }

    pub fn turn_section(&self, key: &str) {
        {
            let turned = &mut self.state.borrow_mut().panel.turned;
            if !turned.remove(key) {
                turned.insert(key.into());
            }
        }
        self.show_lookup();
    }

    pub fn more_matches(&self) {
        self.state.borrow_mut().lookups.more();
        self.show_lookup();
    }

    pub fn copy_from_lookup(&self, value: &str) -> bool {
        let is_copied = clipboard::copy(self.ui.window(), value);
        if is_copied {
            self.ui.global::<Panel>().set_copied(value.into());
        } else {
            self.ui.set_status(self.language().text("app.not.copied").into());
        }
        is_copied
    }

    // What came back.

    pub fn peppol_answered(self: &Rc<Self>, answer: Answer) {
        let lang = self.language();
        let (status, again) = {
            let state = &mut *self.state.borrow_mut();
            let arrival = state.lookups.accept(answer);
            let status = match arrival {
                Arrival::Quiet => None,
                Arrival::LookedUp => state.lookups.lookup().map(|l| looked_up(lang, l)),
                Arrival::Searched => state.lookups.search_shown().map(|s| searched(lang, s)),
                Arrival::More(environment) => state.lookups.search_shown().and_then(|s| s.found(environment)).map(|f| match problem_of_more(lang, f) {
                    Some(problem) => problem,
                    None => lang
                        .format("search.showing", &[&count(lang, f.matches.len()), &lang.count("count.results", f.last.total_count), name(lang, environment)]),
                }),
            };
            let again = state.panel.search_again.take_if(|_| !state.lookups.is_searching());
            (status, again)
        };
        if let Some(status) = status {
            self.say(status);
        }
        self.show_lookup();
        // The filter that was changed meanwhile.
        if let Some(text) = again
            && self.is_lookup_seen()
            && is_same_search(&text, &self.ui.global::<Panel>().get_text())
        {
            self.ask_for(&text, false);
        }
    }

    // Showing it.

    /// Shows the panel as it is now. Nothing while it is closed: opening it comes here.
    pub fn show_lookup(&self) {
        if !self.ui.get_lookup_open() {
            return;
        }
        let state = &*self.state.borrow();
        let (lang, global, lookups) = (self.language(), self.ui.global::<Panel>(), &state.lookups);
        let is_search = is_search_text(&global.get_text());
        global.set_is_search(is_search);
        global.set_can_ask(if is_search { !lookups.is_searching() } else { !lookups.is_looking_up() });
        global.set_problem((&*state.panel.problem).into());

        let mut to = Shown::default();
        if let Some(search) = lookups.search_shown() {
            to = search_shown(lang, search);
        } else if let Some(lookup) = lookups.lookup() {
            to = lookup_shown(lang, lookup, state.session.document(), &state.panel.turned);
            if lookup.is_from_search
                && let Some(search) = lookups.last_search()
            {
                to.back = lang.format("directory.results.for.format", &[&quoted(&search.query)]);
            }
        } else {
            to.empty =
                lang.text(if state.panel.problem.is_empty() { "type.a.company.name.a.vat.number" } else { "nothing.was.looked.up.correct.the.text" }).into();
        }
        to.put(&global);
    }
}

/// All the panel shows under its field.
#[derive(Default)]
struct Shown {
    is: LookupShown,
    empty: String,
    back: String,
    heading: String,
    heading_more: String,
    tiles: Vec<NetworkTile>,
    tile: usize,
    counts: Vec<SharedString>,
    tab: usize,
    lines: Vec<LookupLine>,
    nowhere: String,
    nowhere_link: String,
    state: String,
    state_tone: Tone,
    state_hint: String,
    widen: String,
    matches: Vec<DirectoryRow>,
    showing: String,
    more: String,
    is_loading: bool,
    more_problem: String,
    limit: String,
}

impl Shown {
    fn put(self, g: &Panel) {
        fill(g.get_tiles(), self.tiles, |m| g.set_tiles(m));
        fill(g.get_counts(), self.counts, |m| g.set_counts(m));
        fill(g.get_lines(), self.lines, |m| g.set_lines(m));
        fill(g.get_matches(), self.matches, |m| g.set_matches(m));
        g.set_shown(self.is);
        g.set_empty(self.empty.into());
        g.set_back(self.back.into());
        g.set_heading(self.heading.into());
        g.set_heading_more(self.heading_more.into());
        g.set_tile(self.tile as i32);
        g.set_tab(self.tab as i32);
        g.set_nowhere(self.nowhere.into());
        g.set_nowhere_link(self.nowhere_link.into());
        g.set_state(self.state.into());
        g.set_state_tone(self.state_tone);
        g.set_state_hint(self.state_hint.into());
        g.set_widen(self.widen.into());
        g.set_showing(self.showing.into());
        g.set_more(self.more.into());
        g.set_is_loading(self.is_loading);
        g.set_more_problem(self.more_problem.into());
        g.set_limit(self.limit.into());
    }
}

/// Whether the field still holds the text of a search.
fn is_same_search(searched: &str, field: &str) -> bool {
    is_search_text(field) && DirectoryQuery::text_only(field).is_ok_and(|q| q.text() == searched)
}
fn name(lang: Language, environment: Environment) -> &'static str {
    lang.text(if environment == Environment::Production { "production" } else { "test" })
}
fn quoted(query: &DirectoryQuery) -> String {
    format!("“{}”", query.text())
}
fn count(lang: Language, n: usize) -> String {
    lang.integer(n)
}
fn or_none(lang: Language, value: &str) -> String {
    if value.trim().is_empty() { lang.text("not.available").into() } else { value.into() }
}

// A lookup.

fn registration(lang: Language, status: Status) -> &'static str {
    lang.text(match status {
        Status::Registered => "registered",
        Status::NotRegistered => "not.registered",
        Status::LookupFailed => "lookup.failed",
    })
}

fn support(lang: Language, c: &Compatibility) -> (&'static str, Tone, &'static str, Tone) {
    let (document, document_tone) = match c.document_type_status {
        InvoiceSupport::Supported => ("published.by.smp", Tone::Good),
        InvoiceSupport::NotSupported => ("not.published.by.smp", Tone::Warning),
        InvoiceSupport::Checking => ("checking.smp.publication", Tone::Busy),
        InvoiceSupport::Unknown => ("publication.unknown", Tone::Info),
    };
    let (endpoint, endpoint_tone) = match c.process_endpoint_status {
        ProcessEndpointSupport::Supported => ("active.as4.v2.endpoint.metadata.available", Tone::Good),
        ProcessEndpointSupport::AvailableRequiresSelection => ("active.as4.v2.endpoint.metadata.available.choose", Tone::Info),
        ProcessEndpointSupport::NotSupported => ("no.matching.active.endpoint", Tone::Warning),
        ProcessEndpointSupport::Checking => ("checking.process.and.endpoints", Tone::Busy),
        ProcessEndpointSupport::Unknown => ("process.and.endpoint.unresolved", Tone::Info),
    };
    (lang.text(document), document_tone, lang.text(endpoint), endpoint_tone)
}

/// "Peppol lookup of … finished: Production registered, Test not registered."
fn looked_up(lang: Language, lookup: &Lookup) -> String {
    let parts: Vec<String> = Environment::ALL
        .into_iter()
        .filter_map(|e| Some(format!("{} {}", name(lang, e), registration(lang, lookup.answer(e)?.status).to_lowercase())))
        .collect();
    format!("{} {}.", lang.format("search.finished", &[&lookup.participant.display_value()]), parts.join(", "))
}

fn fits(result: &LookupResult, d: Option<&Document>, with_process: bool) -> Compatibility {
    let (document_type, process) = d.map_or(("", ""), |d| (&*d.facts().document_type, &*d.facts().process));
    compatibility(document_type, if with_process { process } else { "" }, &[Some(result.clone())], false)
}

fn lookup_shown(lang: Language, lookup: &Lookup, d: Option<&Document>, turned: &HashSet<String>) -> Shown {
    let tiles = Environment::ALL.into_iter().map(|environment| {
        let answer = lookup.answer(environment);
        let (state, tone) = match answer.map(|a| a.status) {
            None => (lang.text("checking"), Tone::Busy),
            Some(status) => (
                registration(lang, status),
                match status {
                    Status::Registered => Tone::Good,
                    Status::NotRegistered => Tone::None,
                    Status::LookupFailed => Tone::Bad,
                },
            ),
        };
        let label = match answer {
            None => format!("{}, {state}", name(lang, environment)),
            Some(answer) => {
                let (document, _, endpoint, _) = support(lang, &fits(answer, d, true));
                lang.format("lookup.summary", &[name(lang, environment), state, document, endpoint])
            }
        };
        NetworkTile { name: name(lang, environment).into(), state: state.into(), tone, label: label.into() }
    });
    let answer = lookup.answer(lookup.environment);
    let view = answer.map(|a| peppol_view::lookup_view(lang, a.clone(), Some(fits(a, d, true))));
    let counts = match &view {
        Some(v) => [String::new(), String::new(), v.result.discovery_details.business_entities.len().to_string(), v.documents.len().to_string()],
        None => [String::new(), String::new(), "0".into(), "0".into()],
    };
    let mut to = Shown {
        is: LookupShown::Participant,
        heading: lookup.participant.display_value(),
        heading_more: match lookup.checked_at() {
            Some(at) => lang.format("status.checked", &[&time_text(at)]),
            None => lang.text("checking.production.and.test").into(),
        },
        tiles: tiles.collect(),
        tile: lookup.environment as usize,
        counts: counts.into_iter().map(SharedString::from).collect(),
        tab: lookup.tab as usize,
        lines: match &view {
            None => vec![fact(lang.text("status"), lang.text("checking"))],
            Some(v) => match lookup.tab {
                Tab::Overview => overview_lines(lang, v),
                Tab::Smp => smp_lines(lang, v, turned),
                Tab::Card => card_lines(lang, &v.result.discovery_details.business_entities),
                Tab::Documents => document_lines(lang, &v.documents, turned),
            },
        },
        ..Shown::default()
    };
    if lookup.is_registered_nowhere() {
        to.nowhere = lang.text("registered.in.neither.network.under.this.identifier").into();
        to.nowhere_link = lang.format("directory.query", &[lookup.participant.value.trim()]);
    }
    to
}

fn fact(label: &str, value: impl AsRef<str>) -> LookupLine {
    let value = value.as_ref();
    LookupLine { kind: LineKind::Fact, label: label.into(), value: value.into(), one_word: !value.contains(' '), ..LookupLine::default() }
}
fn title(text: impl AsRef<str>) -> LookupLine {
    LookupLine { kind: LineKind::Title, label: text.as_ref().into(), ..LookupLine::default() }
}
fn divider() -> LookupLine {
    LookupLine { kind: LineKind::Divider, ..LookupLine::default() }
}
fn with_copy(line: LookupLine, what: &str, value: &str) -> LookupLine {
    LookupLine { copy: if value.trim().is_empty() { SharedString::default() } else { value.into() }, what: what.into(), ..line }
}

fn overview_lines(lang: Language, v: &LookupView) -> Vec<LookupLine> {
    let r = &v.result;
    let mut state = registration(lang, r.status).to_string();
    if r.status == Status::LookupFailed && !r.message.trim().is_empty() {
        state = format!("{state} — {}", core_sentences::text(lang, &r.message));
    }
    let mut lines = vec![fact(lang.text("registration"), state)];
    if let Some(c) = &v.compatibility {
        let (document, document_tone, endpoint, endpoint_tone) = support(lang, c);
        lines.push(LookupLine { tone: document_tone, ..fact(lang.text("document.type.support"), document) });
        lines.push(LookupLine {
            tone: endpoint_tone,
            more: v.process_reason.clone().unwrap_or_default().into(),
            ..fact(lang.text("process.endpoint"), endpoint)
        });
        for (key, value) in [("matched.registration", &c.matched_smp_registration), ("requested.process", &c.requested_process)] {
            if !value.trim().is_empty() {
                lines.push(fact(lang.text(key), value));
            }
        }
    }
    lines.push(fact(lang.text("checked"), &v.checked_at));
    if !r.message.trim().is_empty() {
        lines.push(fact(lang.text("result"), core_sentences::text(lang, &r.message)));
    }
    let found = if r.discovery_details.available() { "sml.smp.metadata.returned" } else { "no.sml.smp.metadata.was.returned" };
    lines.push(fact(lang.text("discovery"), lang.text(found)));
    lines
}

fn smp_lines(lang: Language, v: &LookupView, turned: &HashSet<String>) -> Vec<LookupLine> {
    let details = &v.result.discovery_details;
    if !details.available() {
        return vec![fact(lang.text("discovery"), lang.text("no.sml.smp.metadata.was.returned"))];
    }
    let smp = fact("SMP", or_none(lang, &details.smp_url));
    let mut lines = vec![
        title(lang.text("discovery")),
        fact("SML DNS", or_none(lang, &details.sml_dns_zone)),
        with_copy(smp, lang.text("smp.url"), &details.smp_url),
        divider(),
    ];

    let point = v.access_point.as_ref();
    let is_open = !turned.contains(ACCESS_POINT);
    let until = point.and_then(|p| p.endpoint.certificate_valid_until).map(|u| lang.format("valid.until.format", &[&iso_date_text(u)])).unwrap_or_default();
    let status = point.map_or("", |p| p.status.label(lang));
    let url = or_none(lang, point.map_or("", |p| &p.endpoint.endpoint_url));
    let said = [lang.format("access.point.prefix", &[&url]), status.into(), until.clone()];
    lines.push(LookupLine {
        kind: LineKind::Section,
        label: lang.text("access.point").into(),
        badge: status.into(),
        badge_tone: point.map_or(Tone::None, |p| tone(p.status)),
        count: until.into(),
        key: ACCESS_POINT.into(),
        open: is_open,
        what: said.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ").into(),
        ..LookupLine::default()
    });
    if is_open {
        lines.extend(access_point_lines(lang, point));
    }
    let is_open = turned.contains(CERTIFICATE);
    let said = [lang.format("signing.certificate.details.format", &[&or_none(lang, &details.smp_url)]), v.signing_certificate_hint.clone()];
    lines.push(LookupLine {
        kind: LineKind::Section,
        label: lang.text("smp.signing.certificate").into(),
        count: (&*v.signing_certificate_hint).into(),
        key: CERTIFICATE.into(),
        open: is_open,
        what: said.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ").into(),
        ..LookupLine::default()
    });
    if is_open {
        lines.extend(certificate_lines(lang, &details.smp_signing_certificates));
    }
    lines
}

fn access_point_lines(lang: Language, point: Option<&EndpointView>) -> Vec<LookupLine> {
    let Some(p) = point else { return vec![fact(lang.text("details"), lang.text("not.available"))] };
    let e = &p.endpoint;
    let url = fact("URL", &e.endpoint_url);
    [
        with_copy(url, lang.text("endpoint.url"), &e.endpoint_url),
        fact(lang.text("transport.profile"), &e.transport_profile),
        fact(lang.text("certificate"), &e.certificate_subject),
        fact(lang.text("issuer"), &e.certificate_issuer),
        fact(lang.text("valid"), &p.certificate_period),
        fact(lang.text("technical.contact"), &e.technical_contact_url),
        fact(lang.text("technical.information"), &e.technical_information_url),
        fact(lang.text("service.description"), &e.service_description),
        fact(lang.text("service.period"), &p.service_period),
    ]
    .into_iter()
    .filter(|l| !l.value.trim().is_empty())
    .collect()
}

fn certificate_lines(lang: Language, certificates: &[SmpCertificate]) -> Vec<LookupLine> {
    if certificates.is_empty() {
        return vec![fact(lang.text("certificate.details"), lang.text("smp.signing.certificate.details.unavailable"))];
    }
    let mut lines = vec![];
    for (i, c) in certificates.iter().enumerate() {
        if i > 0 {
            lines.push(divider());
        }
        if certificates.len() > 1 {
            lines.push(title(lang.format("certificate.prefix", &[&(i + 1).to_string()])));
        }
        lines.push(fact(lang.text("subject"), or_none(lang, &c.subject)));
        lines.push(fact(lang.text("issuer"), or_none(lang, &c.issuer)));
        lines.push(fact(lang.text("serial.number"), serial(&or_none(lang, &c.serial_number))));
        let period = period_text(lang, c.valid_from, c.valid_until, &iso_date_time_text);
        if !period.is_empty() {
            lines.push(fact(lang.text("valid"), period));
        }
        lines.push(fact(lang.text("public.key"), peppol_view::public_key(lang, c)));
        lines.push(fact(lang.text("signature.algorithm"), or_none(lang, &c.signature_algorithm)));
    }
    lines
}

/// "255 / 0xff", as certificate tools show either of them.
fn serial(decimal: &str) -> String {
    if decimal.is_empty() || !decimal.bytes().all(|b| b.is_ascii_digit()) {
        return decimal.into();
    }
    let mut digits: Vec<u8> = decimal.bytes().map(|b| b - b'0').collect();
    let mut hex = String::new();
    while !digits.is_empty() {
        let mut rest = 0;
        for d in &mut digits {
            let n = rest * 10 + u32::from(*d);
            *d = (n / 16) as u8;
            rest = n % 16;
        }
        hex.insert(0, char::from_digit(rest, 16).unwrap_or('0'));
        let zeros = digits.iter().take_while(|d| **d == 0).count();
        digits.drain(..zeros);
    }
    format!("{decimal} / 0x{hex}")
}

fn card_lines(lang: Language, entities: &[BusinessEntity]) -> Vec<LookupLine> {
    if entities.is_empty() {
        return vec![fact(lang.text("business.card.heading"), lang.text("no.business.card.information.was.returned"))];
    }
    let mut lines = vec![];
    for (i, entity) in entities.iter().enumerate() {
        if i > 0 {
            lines.push(divider());
        }
        for n in &entity.names {
            let label = match language_name(lang, &n.language) {
                Some(language) => lang.format("name.language", &[&language]),
                None => lang.text("name").into(),
            };
            lines.push(LookupLine { strong: true, ..fact(&label, &n.value) });
        }
        if !entity.country_code.trim().is_empty() {
            lines.push(fact(lang.text("country"), peppol_view::entity_country(lang, entity)));
        }
        if let Some(date) = peppol_view::registration_date(lang, entity) {
            lines.push(fact(lang.text("registration.date"), date));
        }
    }
    lines
}

/// The languages a Business Card is likely to name. Any other is shown by its code.
fn language_name(lang: Language, code: &str) -> Option<String> {
    let code = code.trim().to_lowercase();
    let code = code.split(['-', '_']).next().filter(|c| !c.is_empty())?;
    const KNOWN: &str = "bg cs da de el en es et fi fr ga hr hu is it ja lt lv mt nb nl nn no pl pt ro sk sl sv tr uk zh";
    Some(if KNOWN.split(' ').any(|k| k == code) { lang.text(&format!("language.{code}")).into() } else { code.to_uppercase() })
}

fn tone(status: Lifecycle) -> Tone {
    match status {
        Lifecycle::Active => Tone::Good,
        Lifecycle::Future => Tone::Warning,
        Lifecycle::Expired | Lifecycle::Inactive => Tone::Bad,
        Lifecycle::Unknown => Tone::Info,
        Lifecycle::None => Tone::None,
    }
}

fn document_lines(lang: Language, documents: &[DocumentView], turned: &HashSet<String>) -> Vec<LookupLine> {
    if documents.is_empty() {
        return vec![fact("", lang.text("no.document.type.details.returned"))];
    }
    let mut lines = vec![];
    for d in documents {
        let key = format!("document {}", d.document_type);
        let is_open = turned.contains(&key);
        lines.push(LookupLine {
            kind: LineKind::Document,
            label: (&*d.main_name).into(),
            remainder: (&*d.remainder).into(),
            badge: if d.this_invoice { lang.text("this.invoice").into() } else { SharedString::default() },
            badge_tone: Tone::Info,
            // One process is the usual case, and says nothing.
            count: if d.processes.len() > 1 { (&*d.process_count_text).into() } else { SharedString::default() },
            tone: tone(d.status),
            key: (&*key).into(),
            open: is_open,
            what: (&*d.accessible_text).into(),
            tip: format!("{}\n{}", d.name, d.document_type).into(),
            ..LookupLine::default()
        });
        if !is_open {
            continue;
        }
        let identifier = LookupLine { more: (&*d.scheme).into(), ..fact(lang.text("identifier"), or_none(lang, &d.value)) };
        lines.push(with_copy(identifier, lang.text("document.identifier.copy"), &d.document_type));
        if let Some(note) = d.metadata_note {
            lines.push(fact("", note));
        }
        for process in &d.processes {
            lines.push(divider());
            let (scheme, value) = peppol_view::split_identifier(&process.process);
            let badge = |status: Lifecycle| (SharedString::from(status.label(lang)), tone(status));
            let one = process.endpoints.len() == 1;
            let (words, colour) = if one { badge(process.endpoints[0].status) } else { Default::default() };
            lines.push(LookupLine { more: scheme.into(), badge: words, badge_tone: colour, ..fact(lang.text("process"), or_none(lang, &value)) });
            for p in &process.endpoints {
                let e = &p.endpoint;
                let from = e.service_active_from.map(|t| lang.format("active.from.format", &[&iso_date_time_text(t)]));
                let until = e.service_expires_at.map(|t| lang.format("date.expires", &[&iso_date_time_text(t)]));
                let more: Vec<String> = [Some(e.transport_profile.clone()).filter(|t| !t.trim().is_empty()), from, until].into_iter().flatten().collect();
                let (words, colour) = if one { Default::default() } else { badge(p.status) };
                let line = LookupLine {
                    more: more.join("\n").into(),
                    badge: words,
                    badge_tone: colour,
                    ..fact(lang.text("endpoint"), or_none(lang, &e.endpoint_url))
                };
                lines.push(with_copy(line, lang.text("endpoint.url"), &e.endpoint_url));
            }
        }
        lines.push(divider());
    }
    lines
}

// A search.

fn wait(lang: Language, seconds: i64) -> String {
    let up = |n: i64, by: i64| ((n + by - 1) / by) as usize;
    match seconds {
        ..=0 => lang.text("in.a.moment").into(),
        1..120 => lang.count("count.seconds", seconds as usize),
        _ if up(seconds, 60) < 120 => lang.count("count.minutes", up(seconds, 60)),
        _ => lang.count("count.hours", up(up(seconds, 60) as i64, 60)),
    }
}

fn searched(lang: Language, search: &Search) -> String {
    let parts: Vec<String> = Environment::ALL
        .into_iter()
        .filter_map(|e| {
            let last = &search.found(e)?.last;
            Some(match last.status {
                DirectoryStatus::Found => lang.format("environment.results", &[&lang.count("count.results", last.total_count), name(lang, e)]),
                DirectoryStatus::RateLimited => lang.format("asked.to.wait.in", &[name(lang, e)]),
                DirectoryStatus::Failed => lang.format("failed.in", &[name(lang, e)]),
            })
        })
        .collect();
    lang.format("peppol.directory.search.for.format", &[&quoted(&search.query), &parts.join(", ")])
}

fn problem_of_more(lang: Language, found: &Found) -> Option<String> {
    let problem = found.problem.as_ref()?;
    Some(match problem.status {
        DirectoryStatus::RateLimited => lang.format("the.peppol.directory.asks.to.wait.before.format", &[&wait(lang, problem.retry_after_seconds)]),
        _ => lang.format("more.results.could.not.be.loaded.format", &[&problem.message]),
    })
}

fn search_shown(lang: Language, search: &Search) -> Shown {
    let query = &search.query;
    let mut filters = vec![];
    if !query.country_code().is_empty() {
        filters.push(country_label(lang, query.country_code()));
    }
    if query.billing_invoices_only() {
        filters.push(lang.text("receives.billing.invoices").into());
    }
    filters.push(match search.searched_at() {
        Some(at) => lang.format("status.searched", &[&time_text(at)]),
        None => lang.text("status.checking").into(),
    });
    let tiles = Environment::ALL.into_iter().map(|e| {
        let state = match search.found(e).map(|f| &f.last) {
            None => lang.text("searching").to_string(),
            Some(last) => match last.status {
                DirectoryStatus::Found => lang.count("count.results", last.total_count),
                DirectoryStatus::RateLimited => lang.text("asked.to.wait").into(),
                DirectoryStatus::Failed => lang.text("search.failed").into(),
            },
        };
        NetworkTile {
            name: name(lang, e).into(),
            label: lang.format("environment.tile", &[name(lang, e), &state]).into(),
            state: state.into(),
            tone: if search.found(e).is_none() { Tone::Busy } else { Tone::None },
        }
    });
    let mut to = Shown {
        is: LookupShown::Search,
        heading: lang.format("directory.results.for.format", &[&quoted(query)]),
        heading_more: filters.join(" · "),
        tiles: tiles.collect(),
        tile: search.environment as usize,
        ..Shown::default()
    };
    let environment = name(lang, search.environment);
    let Some(found) = search.found(search.environment) else {
        to.state = lang.format("environment.searching", &[environment]);
        return to;
    };
    let last = &found.last;
    match last.status {
        DirectoryStatus::Failed => {
            to.state = lang.format("environment.failed", &[environment]);
            to.state_hint = last.message.clone();
            to.state_tone = Tone::Bad;
        }
        DirectoryStatus::RateLimited => {
            to.state = lang.format("environment.retry", &[environment, &wait(lang, last.retry_after_seconds)]);
            to.state_tone = Tone::Warning;
        }
        DirectoryStatus::Found if found.matches.is_empty() => {
            let country = query.country_code();
            let place = if country.is_empty() { String::new() } else { lang.format("country.filter", &[country_name(lang, country).unwrap_or(country)]) };
            let invoices = if query.billing_invoices_only() { lang.text("and.receives.billing.invoices") } else { "." };
            to.state = lang.format("environment.none", &[environment, &quoted(query), &place, invoices]);
            to.state_hint = lang.text("not.every.peppol.participant.publishes.its.details").into();
            if !country.is_empty() {
                to.widen = lang.text("search.all.countries").into();
            } else if query.billing_invoices_only() {
                to.widen = lang.text("search.without.the.invoice.filter").into();
            }
        }
        DirectoryStatus::Found => {
            to.matches = found.matches.iter().map(|m| match_row(lang, m)).collect();
            to.showing = lang.format("showing.format", &[&count(lang, found.matches.len()), &lang.count("count.results", last.total_count)]);
            let next = found.next_page();
            to.is_loading = found.is_loading;
            to.more = match next {
                _ if found.is_loading => lang.text("loading.status").into(),
                0 => String::new(),
                n => lang.format("show.format", &[&n.to_string()]),
            };
            to.more_problem = problem_of_more(lang, found).unwrap_or_default();
            if found.is_cut() {
                to.limit = lang.format("the.peppol.directory.serves.the.first.format", &[&count(lang, MAX_RESULTS)]);
            }
        }
    }
    to
}

fn match_row(lang: Language, m: &DirectoryMatch) -> DirectoryRow {
    let has_name = !m.display_name().trim().is_empty();
    let name = if has_name { m.display_name() } else { lang.text("no.name.published") };
    let types = lang.count("count.types", m.document_type_count);
    let country = m.country_code();
    let can_open = !m.participant_id.contains("::") && looks_like_participant_id(&m.participant_id);
    let billing = lang.text(if m.lists_billing_invoice { "lists.billing.invoice" } else { "no.billing.invoice.listed" });
    let said = [name, &m.participant_id, country_name(lang, country).unwrap_or(country), billing, &types];
    DirectoryRow {
        country: if country.is_empty() { "–".into() } else { country.into() },
        name: name.into(),
        has_name,
        id: (&*m.participant_id).into(),
        billing: lang.text(if m.lists_billing_invoice { "billing.invoice" } else { "billing.missing" }).into(),
        lists_billing: m.lists_billing_invoice,
        types: (&*types).into(),
        can_open,
        tip: if can_open {
            lang.format("look.up.format", &[&m.participant_id]).into()
        } else {
            lang.text("the.lookup.supports.iso.6523.participant.identifiers").into()
        },
        label: said.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ").into(),
    }
}

/// What a lookup of the selected text would ask for: the text itself when it is a participant ID; with the
/// scheme its line names, when that is one; else a search of the Directory. Nothing when it cannot be used.
/// `at` is where the selection starts in the line.
pub fn text_to_look_up(selected: &str, line: &str, at: usize) -> Option<String> {
    if selected.contains(['\n', '\r']) {
        return None;
    }
    let text = selected.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || looks_like_participant_id(&text) {
        return Some(text).filter(|t| !t.is_empty());
    }
    let scheme = scheme_of(line, at, at + selected.len()).filter(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()));
    if let Some(scheme) = scheme.filter(|_| !text.contains(' ')) {
        return Some(format!("{scheme}:{text}"));
    }
    (text.encode_utf16().count() <= fakt_core::peppol_directory::MAX_TEXT_LENGTH).then_some(text)
}

/// The last `schemeID` before `from` in a line, else the first one after `to`.
fn scheme_of(line: &str, from: usize, to: usize) -> Option<&str> {
    const NAME: &str = "schemeID";
    let mut before = None;
    let mut at = 0;
    while let Some(found) = line[at..].find(NAME) {
        let start = at + found;
        at = start + NAME.len();
        let Some(value) = line[at..].trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
        let Some((scheme, rest)) = value[1..].split_once(quote) else { continue };
        let end = line.len() - rest.len();
        at = end;
        if end <= from {
            before = Some(scheme.trim());
        } else if start >= to && before.is_none() {
            return Some(scheme.trim());
        }
    }
    before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_goes_with_the_scheme_of_its_line() {
        let line = r#"<cbc:EndpointID schemeID="0208">0105477107</cbc:EndpointID>"#;
        let at = line.find("0105477107").unwrap();
        assert_eq!(text_to_look_up("0105477107", line, at).as_deref(), Some("0208:0105477107"));
        // Attributes in other quotes, and one that is no Peppol scheme.
        assert_eq!(text_to_look_up("DE1", "<a schemeID = '9930'>DE1</a>", 21).as_deref(), Some("9930:DE1"));
        assert_eq!(text_to_look_up("DE1", r#"<a schemeID="VA">DE1</a>"#, 17).as_deref(), Some("DE1"));
        // After the selection only when there is none before it.
        assert_eq!(text_to_look_up("X1", r#"X1 <b schemeID="0088">"#, 0).as_deref(), Some("0088:X1"));
        assert_eq!(text_to_look_up("9930:DE150625857", "", 0).as_deref(), Some("9930:DE150625857"));
        assert_eq!(text_to_look_up(" Acme \t GmbH ", r#"<n schemeID="0088"> Acme"#, 19).as_deref(), Some("Acme GmbH"));
        for nothing in ["", "  ", "a\nb"] {
            assert_eq!(text_to_look_up(nothing, "", 0), None);
        }
        assert_eq!(text_to_look_up(&"a".repeat(201), "", 0), None);
    }

    #[test]
    fn what_a_new_document_makes_untrue_does_not_come_back() {
        let mut panel = State { before: "Auto validation finished: passed".into(), ..State::default() };
        panel.forget("Saved");
        assert_eq!(panel.before, "Auto validation finished: passed");
        panel.forget("Auto validation finished: passed");
        assert_eq!(panel.before, "");
    }

    #[test]
    fn serial_numbers_are_told_in_both_ways() {
        assert_eq!(serial("255"), "255 / 0xff");
        assert_eq!(serial("0"), "0 / 0x0");
        assert_eq!(serial("340282366920938463463374607431768211456"), "340282366920938463463374607431768211456 / 0x100000000000000000000000000000000");
        assert_eq!(serial("Not available"), "Not available");
    }

    #[test]
    fn a_changed_filter_repeats_only_the_search_the_field_still_holds() {
        assert!(is_same_search("Acme", " Acme "));
        assert!(!is_same_search("Acme", "Acme B"));
        assert!(!is_same_search("Acme", "0208:0105477107"));
    }

    #[test]
    fn waits_are_told_in_the_unit_that_suits() {
        let told = [0, 1, 119, 120, 7000, 7200].map(|s| wait(Language::En, s));
        assert_eq!(told, ["in a moment", "in 1 second", "in 119 seconds", "in 2 minutes", "in 117 minutes", "in 2 hours"]);
    }
}
