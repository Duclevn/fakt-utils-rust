//! Find and replace in the XML.

use crate::app::{App, State};
use fakt_editor::search::{Finder, Found};
use fakt_editor::view::Applied;
use slint::SharedString;
use std::rc::Rc;
use std::time::Duration;

/// What is looked for is counted again this long after the last edit.
const PAUSE: Duration = Duration::from_millis(200);

impl App {
    pub fn open_find(self: &Rc<Self>, replace: bool) {
        self.show_xml();
        let selected = self.with_document(|d| d.view.buffer.selected().to_string()).unwrap_or_default();
        if !selected.is_empty() && selected.len() <= 200 && !selected.contains('\n') {
            self.ui.set_find_what(selected.into());
        }
        self.ui.set_replace_shown(replace);
        self.ui.set_find_shown(true);
        self.ui.invoke_focus_find();
        self.find(Finder::nearest);
    }

    pub fn leave_find(&self) {
        self.ui.set_find_shown(false);
        self.focus();
    }

    /// After an edit there can be more or fewer of what is looked for. The caret stays.
    pub fn count_soon(self: &Rc<Self>) {
        if !self.ui.get_find_shown() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.state.borrow().recount.start(slint::TimerMode::SingleShot, PAUSE, move || {
            if let Some(app) = weak.upgrade().filter(|app| app.ui.get_find_shown()) {
                app.count_again();
            }
        });
    }

    /// Says how many there are now, and in the language there is now.
    pub fn count_again(&self) {
        let found = {
            let State { session, finder, .. } = &mut *self.state.borrow_mut();
            session.document().filter(|_| finder.is_active()).map(|d| finder.found(&d.view.buffer))
        };
        if let Some(found) = found {
            self.show_found(&self.ui.get_find_what(), found);
        }
    }

    fn show_found(&self, what: &str, found: Found) {
        self.ui.set_find_any(found.count > 0);
        self.ui.set_find_status(match found {
            _ if what.is_empty() => SharedString::default(),
            Found { count: 0, .. } => self.language().text("no.matches").into(),
            // As in Java the first one counts while none is selected.
            Found { current, count } => slint::format!("{} / {count}", current.max(1)),
        });
    }

    pub fn find(self: &Rc<Self>, step: impl FnOnce(&mut Finder, &mut fakt_editor::Buffer) -> Found) {
        let what = self.ui.get_find_what();
        self.finish_glide();
        let before = self.text_top();
        let found = {
            let state = &mut *self.state.borrow_mut();
            // The card would lie over what is found.
            state.card = false;
            let State { finder, painter, .. } = state;
            let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            finder.set(&what);
            let found = if finder.is_active() { step(finder, &mut d.view.buffer) } else { Found::default() };
            if found.count > 0 {
                // Below the find bar, which covers the first rows.
                d.view.show_caret_with_room(&painter.font, 100., 60.);
            }
            found
        };
        self.show_found(&what, found);
        self.refresh();
        self.glide_from(before);
    }

    pub fn replace(self: &Rc<Self>, all: bool) {
        let (what, with) = (self.ui.get_find_what(), self.ui.get_find_with());
        let (done, found) = {
            let state = &mut *self.state.borrow_mut();
            if self.is_text_held(state) {
                return;
            }
            let State { session, finder, painter, .. } = state;
            let Some(d) = session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            finder.set(&what);
            if !finder.is_active() {
                return;
            }
            let before = d.view.buffer.revision();
            let fits = if all { finder.replace_all(&mut d.view.buffer, &with).is_some() } else { finder.replace(&mut d.view.buffer, &with) };
            let done = match fits {
                false => Applied::TooLong,
                true if d.view.buffer.revision() == before => Applied::Unchanged,
                true => Applied::Edited,
            };
            d.view.show_caret_with_room(&painter.font, 100., 60.);
            (done, finder.found(&d.view.buffer))
        };
        self.show_found(&what, found);
        self.edited(done);
    }
}
