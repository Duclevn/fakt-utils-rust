//! Joins the window and the session: what the user does goes to the session, what the session holds goes
//! to the window. After every change [`App::refresh`] shows the whole state, so that no part of the window
//! can be left behind; Slint draws only what differs.

use crate::paint::Painter;
use crate::{Action, Answer, AppWindow, CheckState, Dialog, FindingRow, FindingView, Theme, clipboard, keyboard};
use fakt_app::{Check, Document, DocumentId, Finding, Outcome, Session};
use fakt_editor::search::{Finder, Found};
use fakt_editor::view::Applied;
use fakt_editor::{Command, Level, Mods, keys};
use slint::winit_030::{EventResult as Hook, WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, ModelTracker, SharedString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type EventResult = slint::private_unstable_api::re_exports::EventResult;
type KeyEvent = slint::private_unstable_api::re_exports::KeyEvent;

/// A text is validated again this long after the last edit; longer when validating it takes long.
const PAUSE: Duration = Duration::from_millis(900);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);

/// What goes on once the user has answered about unsaved changes.
#[derive(Clone)]
pub enum After {
    Open(Option<PathBuf>),
    Close,
    Quit,
}

struct State {
    session: Session,
    painter: Painter,
    finder: Finder,
    /// The selected finding's card is over the text.
    card: bool,
    /// The document shown last: another one starts with a clean window.
    shown: Option<DocumentId>,
    /// The question in the window is about unsaved changes, and this waits for the answer.
    after: Option<After>,
    /// A file dialog is open.
    choosing: bool,
    /// The user asked for the validation under way, and wants to see what it finds.
    asked: bool,
    started: Instant,
    took: Duration,
    pause: slint::Timer,
}

pub struct App {
    pub ui: AppWindow,
    state: RefCell<State>,
}

/// The findings as the list shows them. A large invoice has thousands; only rows in sight are made.
struct FindingRows(Vec<Finding>);

impl Model for FindingRows {
    type Data = FindingRow;
    fn row_count(&self) -> usize {
        self.0.len()
    }
    fn row_data(&self, row: usize) -> Option<FindingRow> {
        let f = self.0.get(row)?;
        Some(FindingRow {
            error: f.level == Level::Error,
            code: (&*f.code).into(),
            message: (&*f.message).into(),
            element: if f.element.is_empty() { "—".into() } else { (&*f.element).into() },
            line: f.line.map(|n| slint::format!("Ln {n}")).unwrap_or_default(),
        })
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        // A new validation makes a new model.
        &()
    }
}

fn mods(event: &KeyEvent) -> Mods {
    Mods { control: event.modifiers.control, alt: event.modifiers.alt, shift: event.modifiers.shift }
}

impl App {
    pub fn start() -> Result<Rc<App>, slint::PlatformError> {
        let ui = AppWindow::new()?;
        if cfg!(windows) {
            ui.global::<Theme>().set_ui_font("Segoe UI".into());
        }
        ui.set_version(fakt_core_version().into());
        ui.set_font_licence(include_str!("../fonts/CascadiaMono-LICENSE.txt").into());

        // Results wait here for the window's own thread.
        let results: Arc<Mutex<Vec<Outcome>>> = Arc::default();
        let (inbox, window) = (results.clone(), ui.as_weak());
        let session = Session::new(move |outcome| {
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(outcome);
            // Fails only when the app is ending.
            let _ = window.upgrade_in_event_loop(|ui| ui.invoke_validated());
        });
        let state = State {
            session,
            painter: Painter::new(&ui),
            finder: Finder::default(),
            card: false,
            shown: None,
            after: None,
            choosing: false,
            asked: false,
            started: Instant::now(),
            took: Duration::ZERO,
            pause: slint::Timer::default(),
        };
        let app = Rc::new(App { ui, state: RefCell::new(state) });
        app.connect(results);
        app.refresh();
        Ok(app)
    }

    pub fn run(&self) -> Result<(), slint::PlatformError> {
        self.ui.run()
    }

    fn connect(self: &Rc<Self>, results: Arc<Mutex<Vec<Outcome>>>) {
        let ui = &self.ui;
        /// A callback of the window that calls the app.
        macro_rules! on {
            ($set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
                let weak = Rc::downgrade(self);
                #[allow(unused_must_use)]
                ui.$set(move |$($arg),*| {
                    if let Some($app) = weak.upgrade() { $body; }
                });
            }};
        }
        on!(on_run, |app, action| app.do_action(action));
        on!(on_validated, |app| {
            let arrived = std::mem::take(&mut *results.lock().unwrap_or_else(|e| e.into_inner()));
            arrived.into_iter().for_each(|outcome| app.validated(outcome))
        });
        on!(on_answer, |app, answer| app.answered(answer));
        on!(on_about_closed, |app| app.end_dialog());
        on!(on_choose_finding, |app, i| app.show_finding(Some(i as usize)));
        on!(on_input_edited, |app, text| app.edit(|d, font| d.view.set_input_line(&text, font)));
        on!(on_press, |app, x, y, select| app.act(|d, font| d.view.press(x, y, select, font)));
        on!(on_drag, |app, x, y| app.act(|d, font| d.view.drag(x, y, font)));
        on!(on_release, |app| app.with_document(|d| d.view.release()));
        on!(on_double_press, |app, x, y| app.act(|d, font| d.view.select_word(x, y, font)));
        on!(on_gutter_press, |app, y, fold| app.gutter(y, fold));
        on!(on_fold, |app, view| app.act(|d, _| {
            let row = d.view.buffer.view_to_row(view.max(0) as usize);
            d.view.buffer.toggle_fold(row);
        }));
        on!(on_wheel, |app, x, y| app.act(|d, _| d.view.scroll_by(-x, -y)));
        on!(on_scroll_to, |app, at| app.act(|d, _| d.view.scroll_to(at)));
        on!(on_scroll_across, |app, at| app.act(|d, _| d.view.scroll_across_to(at)));
        on!(on_resized, |app| app.refresh());
        on!(on_find_edited, |app| app.find(Finder::nearest));
        on!(on_find_step, |app, forward| app.find(|f, text| f.step(text, forward)));
        on!(on_find_replace, |app, all| app.replace(all));
        on!(on_find_left, |app| app.leave_find());

        let weak = Rc::downgrade(self);
        ui.on_key(move |event| weak.upgrade().map_or(EventResult::Reject, |app| app.key(&event)));
        let weak = Rc::downgrade(self);
        ui.on_shortcut(move |event| match (weak.upgrade(), keyboard::shortcut(&event.text, mods(&event))) {
            (Some(app), Some(action)) => {
                app.do_action(action);
                EventResult::Accept
            }
            _ => EventResult::Reject,
        });
        let weak = Rc::downgrade(self);
        ui.window().on_close_requested(move || match weak.upgrade() {
            Some(app) if !app.may_leave(After::Quit) => CloseRequestResponse::KeepWindowShown,
            _ => CloseRequestResponse::HideWindow,
        });
        let weak = Rc::downgrade(self);
        ui.window().on_winit_window_event(move |window, event| weak.upgrade().map_or(Hook::Propagate, |app| app.window_event(window, event)));
    }

    /// What Slint does not pass on, or not whole.
    fn window_event(self: &Rc<Self>, window: &slint::Window, event: &winit::event::WindowEvent) -> Hook {
        use winit::event::{ElementState, Ime, WindowEvent as W};
        #[cfg(feature = "drive")]
        crate::drive::seen(event);
        match event {
            W::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                if let Some(text) = keyboard::typed_instead(&event.logical_key, event.text.as_deref()) {
                    let text = SharedString::from(text);
                    window.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
                    window.dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
                    return Hook::PreventDefault;
                }
            }
            // Find and Replace have inputs of their own: what is composed there is not for the invoice.
            W::Ime(Ime::Preedit(text, caret)) if self.ui.get_text_focused() => self.compose(text, caret.map(|c| c.1)),
            // Not left to the input: it holds one row, and does not know which part of it is selected text.
            W::Ime(Ime::Commit(text)) if self.ui.get_text_focused() => {
                self.compose("", None);
                self.edit(|d, font| d.view.commit(text, font));
                return Hook::PreventDefault;
            }
            W::Ime(Ime::Disabled) | W::Focused(false) => self.compose("", None),
            W::DroppedFile(path) => self.open(path.clone()),
            W::ScaleFactorChanged { .. } => {
                let ui = self.ui.as_weak();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.invoke_resized();
                    }
                });
            }
            _ => {}
        }
        Hook::Propagate
    }

    // Reading and changing the state.

    pub fn with_document<R>(&self, f: impl FnOnce(&mut Document) -> R) -> Option<R> {
        self.state.borrow_mut().session.document_mut().map(f)
    }

    /// Something that leaves the text as it is, then shows the outcome. Not while an input method composes:
    /// what it commits goes where the caret was when it began.
    fn act(&self, f: impl FnOnce(&mut Document, &crate::paint::Font)) {
        {
            let state = &mut *self.state.borrow_mut();
            if let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) {
                f(d, &state.painter.font);
            }
        }
        self.refresh();
    }

    /// Something that may change the text.
    fn edit(self: &Rc<Self>, f: impl FnOnce(&mut Document, &crate::paint::Font) -> Applied) {
        let done = {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut() else { return };
            f(d, &state.painter.font)
        };
        self.edited(done);
    }

    fn edited(self: &Rc<Self>, done: Applied) {
        match done {
            Applied::Unchanged => {}
            Applied::Edited => {
                let state = &mut *self.state.borrow_mut();
                // An edit may take away what the card points at.
                state.card = false;
                self.ui.set_notice(SharedString::default());
                if state.session.text_changed() {
                    let weak = Rc::downgrade(self);
                    let pause = (state.took / 2).clamp(PAUSE, LONGEST_PAUSE);
                    state.pause.start(slint::TimerMode::SingleShot, pause, move || {
                        if let Some(app) = weak.upgrade() {
                            app.validate();
                        }
                    });
                } else {
                    state.pause.stop();
                }
            }
            Applied::TooLong => self.ui.set_notice("Not inserted: the XML would be larger than the 10 MB limit.".into()),
        }
        self.refresh();
    }

    /// Shows the state as it is now.
    fn refresh(&self) {
        let ui = &self.ui;
        let state = &mut *self.state.borrow_mut();
        state.painter.check_scale(ui);
        let id = state.session.document().map(Document::id);
        if state.shown != id {
            state.shown = id;
            state.card = false;
            state.finder = Finder::default();
            state.painter.forget();
            ui.set_finding(FindingView::default());
            ui.set_find_status(SharedString::default());
            ui.set_notice(SharedString::default());
            ui.set_findings(ModelRc::default());
            ui.set_drawer_open(false);
            ui.set_find_shown(false);
        }
        let (validating, failure) = (state.session.is_validating(), state.session.failure().map(SharedString::from));
        let Some(d) = state.session.document_mut() else {
            ui.set_document(SharedString::default());
            ui.set_input_text(SharedString::default());
            ui.set_rows(ModelRc::default());
            state.painter.detach();
            return;
        };
        ui.set_document(d.name().into());
        ui.set_path(d.path().to_string_lossy().as_ref().into());
        ui.set_changed_text(d.is_changed());
        ui.set_encoding(d.format().into());
        let (line, column) = d.view.buffer.line_column(d.view.buffer.caret());
        ui.set_position(slint::format!("Ln {line}, Col {column}"));
        ui.set_can_undo(d.view.buffer.can_undo());
        ui.set_can_redo(d.view.buffer.can_redo());

        ui.set_check(match d.check() {
            _ if failure.is_some() => CheckState::Failed,
            Check::Current => CheckState::Current,
            _ if validating => CheckState::Running,
            Check::OutOfDate => CheckState::OutOfDate,
            Check::Never => CheckState::Never,
        });
        ui.set_failure(failure.unwrap_or_default());
        if let Some(f) = d.findings() {
            ui.set_errors(f.errors as i32);
            ui.set_warnings(f.warnings as i32);
            ui.set_rules(f.rules.as_str().into());
            ui.set_rules_not_run(f.rules_not_run);
        } else {
            ui.set_rules(SharedString::default());
        }
        ui.set_selected_finding(d.selected().map_or(-1, |i| i as i32));

        state.painter.attach(ui);
        state.painter.gutter(ui, d.view.buffer.line_count());
        let metrics = state.painter.metrics(ui);
        if metrics != d.view.metrics() {
            d.view.set_metrics(metrics);
        }
        let place = d.selected().filter(|_| state.card).and_then(|i| d.place_of(i)).map(|at| d.view.place(at, &state.painter.font));
        ui.set_finding_view(place.map_or(-1, |(view, _)| view as i32));
        ui.set_finding_x(place.map_or(0., |(_, x)| x));
        ui.set_finding_shown(state.card);
        let frame = d.view.frame(&state.painter.font);
        state.painter.draw(ui, frame);
    }

    /// The caret shows at once after something the user did.
    fn awake(&self) {
        self.ui.invoke_awake();
    }

    // Keys, input methods and actions.

    fn key(self: &Rc<Self>, event: &KeyEvent) -> EventResult {
        if event.text == SharedString::from(slint::platform::Key::Escape) {
            if self.state.borrow().card {
                self.do_action(Action::CloseFinding);
            } else if self.ui.get_find_shown() {
                self.leave_find();
            } else {
                return EventResult::Reject;
            }
            return EventResult::Accept;
        }
        match keys::command(keyboard::editor_key(&event.text), mods(event)) {
            Some(command) => {
                self.command(&command);
                EventResult::Accept
            }
            None => EventResult::Reject,
        }
    }

    fn command(self: &Rc<Self>, command: &Command) {
        match command {
            Command::Copy | Command::Cut => {
                let selected = self.with_document(|d| d.view.buffer.selected().to_string()).unwrap_or_default();
                if selected.is_empty() {
                    return;
                }
                if !clipboard::copy(self.ui.window(), &selected) {
                    self.ui.set_notice("The text could not be put on the clipboard. Another program may be using it; try again.".into());
                    return;
                }
                if *command == Command::Cut {
                    self.edit(|d, font| d.view.apply(&Command::Delete { word: false }, font));
                }
            }
            Command::Paste => {
                if let Some(text) = clipboard::paste(self.ui.window()) {
                    self.edit(|d, font| d.view.paste(&text, font));
                }
            }
            _ => self.edit(|d, font| d.view.apply(command, font)),
        }
        self.awake();
    }

    fn compose(&self, text: &str, caret: Option<usize>) {
        let line = {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut() else { return };
            let before = d.view.is_composing();
            if !before && text.is_empty() {
                return;
            }
            let replaces = !before && !d.view.buffer.selection().is_empty();
            d.view.compose(text, caret);
            replaces.then(|| d.view.composing_line())
        };
        if let Some((line, at)) = line {
            // The input shows the row as it would be without the selected text.
            self.ui.set_input_text(line.into());
            self.ui.invoke_select(at as i32, at as i32);
        }
        self.refresh();
        self.awake();
    }

    pub fn do_action(self: &Rc<Self>, action: Action) {
        if self.state.borrow().choosing {
            return;
        }
        let has_document = self.state.borrow().session.document().is_some();
        let in_text = |command: Command| {
            self.command(&command);
            self.ui.invoke_focus_text();
        };
        match action {
            Action::Open => {
                if self.may_leave(After::Open(None)) {
                    self.go_on(After::Open(None));
                }
            }
            Action::Quit => {
                if self.may_leave(After::Quit) {
                    self.go_on(After::Quit);
                }
            }
            Action::About => self.ui.set_dialog(Dialog::About),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                {
                    let painter = &mut self.state.borrow_mut().painter;
                    let percent = match action {
                        Action::ZoomIn => painter.zoom() + 10,
                        Action::ZoomOut => painter.zoom() - 10,
                        _ => 100,
                    };
                    painter.set_zoom(&self.ui, percent.clamp(70, 200));
                }
                self.refresh();
            }
            _ if !has_document => {}
            Action::Save => self.save(false, None),
            Action::SaveAs => self.save(true, None),
            Action::Close => {
                if self.may_leave(After::Close) {
                    self.go_on(After::Close);
                }
            }
            Action::Undo => in_text(Command::Undo),
            Action::Redo => in_text(Command::Redo),
            Action::Cut => in_text(Command::Cut),
            Action::Copy => in_text(Command::Copy),
            Action::Paste => in_text(Command::Paste),
            Action::SelectAll => in_text(Command::SelectAll),
            Action::FoldAll => self.act(|d, font| {
                d.view.buffer.fold_all();
                d.view.show_caret(font);
            }),
            Action::UnfoldAll => self.act(|d, font| {
                d.view.buffer.unfold_all();
                d.view.show_caret(font);
            }),
            Action::Find | Action::Replace => self.open_find(action == Action::Replace),
            Action::FindNext => self.find(|f, text| f.step(text, true)),
            Action::FindPrevious => self.find(|f, text| f.step(text, false)),
            Action::Validate => {
                self.state.borrow_mut().asked = true;
                self.validate();
            }
            Action::NextFinding | Action::PreviousFinding => {
                let i = self.with_document(|d| d.step(action == Action::NextFinding)).flatten();
                if i.is_some() {
                    self.show_finding(i);
                }
            }
            Action::CloseFinding => {
                self.state.borrow_mut().card = false;
                self.refresh();
            }
            Action::CopyFinding => self.copy_finding(),
        }
    }

    fn gutter(self: &Rc<Self>, y: f32, fold: bool) {
        let finding = self.with_document(|d| {
            let r = d.view.row_of_pointer(y);
            if fold {
                if !d.view.is_composing() {
                    d.view.buffer.toggle_fold(r);
                }
                return None;
            }
            // The most serious finding of the row: they are numbered in that order.
            d.view.buffer.marks_on(r).iter().map(|m| m.id).min()
        });
        match finding.flatten() {
            Some(i) => self.show_finding(Some(i)),
            None => self.refresh(),
        }
    }

    // Find and replace.

    fn open_find(&self, replace: bool) {
        let selected = self.with_document(|d| d.view.buffer.selected().to_string()).unwrap_or_default();
        if !selected.is_empty() && selected.len() <= 200 && !selected.contains('\n') {
            self.ui.set_find_what(selected.into());
        }
        self.ui.set_replace_shown(replace);
        self.ui.set_find_shown(true);
        self.ui.invoke_focus_find();
        self.find(Finder::nearest);
    }

    fn leave_find(&self) {
        self.ui.set_find_shown(false);
        self.ui.invoke_focus_text();
    }

    fn show_found(&self, what: &str, found: Found) {
        self.ui.set_find_status(match found {
            _ if what.is_empty() => SharedString::default(),
            Found { count: 0, .. } => "No matches".into(),
            Found { current, count } => slint::format!("{current} / {count}"),
        });
    }

    fn find(&self, step: impl FnOnce(&mut Finder, &mut fakt_editor::Buffer) -> Found) {
        let what = self.ui.get_find_what();
        let found = {
            let State { session, finder, painter, card, .. } = &mut *self.state.borrow_mut();
            let Some(d) = session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            // The card would lie over what is found.
            *card = false;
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
    }

    fn replace(self: &Rc<Self>, all: bool) {
        let (what, with) = (self.ui.get_find_what(), self.ui.get_find_with());
        let (done, found) = {
            let State { session, finder, painter, .. } = &mut *self.state.borrow_mut();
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

    // Validation and findings.

    fn validate(&self) {
        {
            let state = &mut *self.state.borrow_mut();
            state.pause.stop();
            state.started = Instant::now();
            state.session.validate();
            // The findings about this very text may be there already.
            if !state.session.is_validating() && std::mem::take(&mut state.asked) {
                let any = state.session.document().and_then(Document::findings).is_some_and(|f| !f.items.is_empty());
                self.ui.set_drawer_open(any || self.ui.get_drawer_open());
            }
        }
        self.refresh();
    }

    fn validated(&self, outcome: Outcome) {
        {
            let state = &mut *self.state.borrow_mut();
            if !state.session.accept(outcome) {
                return;
            }
            state.took = state.started.elapsed();
            #[cfg(feature = "drive")]
            crate::drive::say(&format!("validated in {} ms", state.took.as_millis()));
            let document = state.session.document();
            let items = document.and_then(Document::findings).map(|f| f.items.clone()).unwrap_or_default();
            let any = !items.is_empty();
            // The card goes on with the same finding as these findings have it, or goes away with it.
            if state.card {
                let same = document.and_then(|d| d.selected().map(|i| (i, d.place_of(i).is_some())));
                match same.and_then(|(i, has_place)| Some((i, items.get(i)?, has_place))) {
                    Some((i, f, has_place)) => self.ui.set_finding(finding_view(f, i, items.len(), has_place)),
                    None => state.card = false,
                }
            }
            self.ui.set_findings(ModelRc::new(FindingRows(items)));
            if std::mem::take(&mut state.asked) && any {
                self.ui.set_drawer_open(true);
            }
        }
        self.refresh();
    }

    fn show_finding(&self, i: Option<usize>) {
        {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            let has_place = d.select(i);
            let Some((i, f)) = d.selected().and_then(|i| Some((i, d.findings()?.items.get(i)?))) else { return };
            let count = d.findings().map_or(0, |f| f.items.len());
            self.ui.set_finding(finding_view(f, i, count, has_place));
            state.card = true;
            if has_place {
                // The card is as high as its text needs at this width.
                d.view.show_caret_with_room(&state.painter.font, 24., self.ui.get_finding_height() + 20.);
            }
            self.ui.invoke_show_finding(i as i32);
        }
        self.refresh();
        self.awake();
    }

    fn copy_finding(&self) {
        let text = self
            .with_document(|d| {
                let f = d.findings()?.items.get(d.selected()?)?;
                let lead = if d.check() == Check::Current { "" } else { "Out of date: the XML changed since validation.\n" };
                Some(format!("{lead}{}", f.to_text()))
            })
            .flatten();
        if let Some(text) = text
            && !clipboard::copy(self.ui.window(), &text)
        {
            self.ui.set_notice("The finding could not be put on the clipboard. Another program may be using it; try again.".into());
        }
    }

    // Files.

    /// Whether the open document may go now. If not, the user is asked, and `after` follows the answer.
    fn may_leave(&self, after: After) -> bool {
        let state = &mut *self.state.borrow_mut();
        if state.choosing || self.ui.get_dialog() == Dialog::Question {
            return false;
        }
        let Some(d) = state.session.document().filter(|d| d.is_changed()) else { return true };
        state.after = Some(after);
        self.ask("Save the changes?", &format!("{} has changes that are not saved.", d.name()), "Save", "Don't save", "Cancel");
        false
    }

    fn ask(&self, title: &str, message: &str, yes: &str, no: &str, cancel: &str) {
        self.ui.set_question_title(title.into());
        self.ui.set_question_message(message.into());
        self.ui.set_question_yes(yes.into());
        self.ui.set_question_no(no.into());
        self.ui.set_question_cancel(cancel.into());
        self.ui.set_question_number(self.ui.get_question_number() + 1);
        self.ui.set_dialog(Dialog::Question);
    }

    fn tell(&self, title: &str, message: &str) {
        self.state.borrow_mut().after = None;
        self.ask(title, message, "OK", "", "");
    }

    fn end_dialog(&self) {
        self.ui.set_dialog(Dialog::None);
        self.focus();
    }

    fn focus(&self) {
        if self.state.borrow().session.document().is_some() {
            self.ui.invoke_focus_text();
        } else {
            self.ui.invoke_focus_start();
        }
        self.awake();
    }

    fn answered(self: &Rc<Self>, answer: Answer) {
        self.end_dialog();
        let after = self.state.borrow_mut().after.take();
        match (after, answer) {
            (Some(after), Answer::Yes) => self.save(false, Some(after)),
            (Some(after), Answer::No) => self.go_on(after),
            _ => {}
        }
    }

    fn go_on(self: &Rc<Self>, after: After) {
        match after {
            After::Open(Some(path)) => self.open_now(&path),
            After::Open(None) => self.choose_file(),
            After::Close => {
                self.state.borrow_mut().pause.stop();
                self.state.borrow_mut().session.close();
                self.refresh();
                fakt_app::memory::give_back();
                self.focus();
            }
            After::Quit => {
                let _ = slint::quit_event_loop();
            }
        }
    }

    /// Opens a file, once the user has decided about unsaved changes.
    pub fn open(self: &Rc<Self>, path: PathBuf) {
        if self.may_leave(After::Open(Some(path.clone()))) {
            self.open_now(&path);
        }
    }

    fn open_now(&self, path: &Path) {
        self.ui.set_notice(SharedString::default());
        let opened = {
            let state = &mut *self.state.borrow_mut();
            let opened = state.session.open(path);
            if opened.is_ok() {
                state.pause.stop();
                state.asked = false;
                state.took = Duration::ZERO;
            }
            opened
        };
        self.refresh();
        match opened {
            Ok(()) => self.focus(),
            Err(why) => self.tell(&format!("{} was not opened", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()), &why),
        }
    }

    fn file_dialog(&self) -> rfd::AsyncFileDialog {
        let dialog = rfd::AsyncFileDialog::new().set_parent(&self.ui.window().window_handle()).add_filter("XML invoices", &["xml", "XML"]);
        match self.state.borrow().session.document().and_then(|d| d.path().parent()) {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    fn choose_file(self: &Rc<Self>) {
        let dialog = self.file_dialog().set_title("Open invoice").add_filter("All files", &["*"]);
        self.state.borrow_mut().choosing = true;
        let now = |app: &Self| app.with_document(|d| (d.id(), d.view.buffer.revision()));
        let before = now(self);
        let app = self.clone();
        let chosen = slint::spawn_local(async move {
            let file = dialog.pick_file().await;
            app.state.borrow_mut().choosing = false;
            if let Some(file) = file {
                // Unsaved changes were asked about before. Where the system does not block the window there
                // can be new ones.
                if now(&app) == before {
                    app.open_now(file.path());
                } else {
                    app.open(file.path().to_path_buf());
                }
            }
        });
        if chosen.is_err() {
            self.state.borrow_mut().choosing = false;
        }
    }

    /// Saves to a new file, or again to the one this app wrote. `after` follows once it is saved.
    fn save(self: &Rc<Self>, choose: bool, after: Option<After>) {
        let own = self.with_document(|d| d.own_copy().map(Path::to_path_buf)).flatten();
        if let Some(path) = own.filter(|_| !choose) {
            return self.save_now(&path, after);
        }
        let Some((id, name)) = self.with_document(|d| (d.id(), d.suggested_name())) else { return };
        let dialog = self.file_dialog().set_title("Save the edited invoice as").set_file_name(name);
        self.state.borrow_mut().choosing = true;
        let app = self.clone();
        let chosen = slint::spawn_local(async move {
            let file = dialog.save_file().await;
            app.state.borrow_mut().choosing = false;
            // The name was asked for this document and no other.
            if let Some(file) = file
                && app.with_document(|d| d.id()) == Some(id)
            {
                app.save_now(file.path(), after);
            }
        });
        if chosen.is_err() {
            self.state.borrow_mut().choosing = false;
        }
    }

    pub fn save_now(self: &Rc<Self>, path: &Path, after: Option<After>) {
        let Some(saved) = self.with_document(|d| d.save_as(path)) else { return };
        self.refresh();
        match (saved, after) {
            (Ok(()), Some(after)) => self.go_on(after),
            (Ok(()), None) => {
                self.ui.set_notice(SharedString::default());
                self.focus();
            }
            (Err(why), _) => self.tell("The invoice was not saved", &why),
        }
    }
}

fn fakt_core_version() -> &'static str {
    concat!("R2.4.9 – XML editor ", env!("CARGO_PKG_VERSION"))
}

fn finding_view(f: &Finding, i: usize, count: usize, has_place: bool) -> FindingView {
    let error = f.level == Level::Error;
    let role = match f.role.to_ascii_uppercase().as_str() {
        "ERROR" => "Error",
        "WARN" | "WARNING" => "Warning",
        _ => &f.role,
    };
    let no_place = match (has_place, f.location.starts_with('/')) {
        (true, _) => "",
        (false, true) => "No place in the XML: the element is not in the text.",
        (false, false) => "No place in the XML: the validator reported no element for this finding.",
    };
    let short = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    FindingView {
        code: (&*f.code).into(),
        error,
        kind: slint::format!("{} · {}", if error { "Error" } else { "Warning" }, f.set()),
        position: slint::format!("{} / {count}", i + 1),
        message: (&*f.message).into(),
        element: (&*f.element).into(),
        guidance: (&*f.guidance).into(),
        no_place: no_place.into(),
        summary: [short(&f.artefact).as_str(), role].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        // A test that is only "false" says nothing.
        test: if f.test.trim().eq_ignore_ascii_case("false") { SharedString::default() } else { (&*f.test).into() },
        context: (&*f.context).into(),
        artefact: (&*f.artefact).into(),
        source: (&*f.source).into(),
        role: role.into(),
    }
}
