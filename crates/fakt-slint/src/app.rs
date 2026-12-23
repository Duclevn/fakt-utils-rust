//! Joins the window and the session: what the user does goes to the session, what the session holds goes
//! to the window. After every change [`App::refresh`] shows the whole state, so that no part of the window
//! can be left behind; Slint draws only what differs.

use crate::files::{After, Question};
use crate::findings::Validating;
use crate::pages::{Drawn, PageArea};
use crate::paint::Painter;
use crate::viewer::Viewer;
use crate::{Action, AppWindow, CheckState, Dialog, FindingView, Pages, Showing as Shown, Theme, clipboard, keyboard, words};
use fakt_app::{Arrived, Check, Document, DocumentId, Session, Showing, Ticket};
use fakt_editor::search::Finder;
use fakt_editor::view::Applied;
use fakt_editor::{Command, Mods, keys};
use slint::winit_030::{EventResult as Hook, WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type EventResult = slint::private_unstable_api::re_exports::EventResult;
type KeyEvent = slint::private_unstable_api::re_exports::KeyEvent;

/// The pages of a PDF that is out of sight are kept this long, for a user who looks from one view to the
/// other.
const KEEP_PAGES: Duration = Duration::from_millis(1500);

/// What comes from other threads.
enum Message {
    Session(Arrived),
    Pages(Drawn),
}

pub struct State {
    pub session: Session,
    pub painter: Painter,
    pub pages: PageArea,
    pub finder: Finder,
    pub validating: Validating,
    /// The selected finding's card is over the text.
    pub card: bool,
    /// The document shown last: another one starts with a clean window.
    shown: Option<DocumentId>,
    /// What the dialog in the window asks.
    pub question: Option<Question>,
    /// What goes on once the save under way has come to its end.
    pub after: Option<After>,
    /// The unsaved texts the user gave up for what comes next.
    pub may_go: Vec<Ticket>,
    /// A file dialog is open.
    pub choosing: bool,
    pub viewer: Option<Viewer>,
    release: slint::Timer,
}

pub struct App {
    pub ui: AppWindow,
    pub state: RefCell<State>,
}

/// The views there are of a document.
fn views(d: &Document) -> Vec<Showing> {
    let of = [(Showing::Pdf, d.pdf().is_some()), (Showing::Xml, true), (Showing::Visual, d.can_visualize())];
    of.into_iter().filter(|(_, is_there)| *is_there).map(|(v, _)| v).collect()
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

        // What comes from other threads waits here for the window's own.
        let inbox: Arc<Mutex<Vec<Message>>> = Arc::default();
        let (messages, window) = (inbox.clone(), ui.as_weak());
        let send = Arc::new(move |message| {
            messages.lock().unwrap_or_else(|e| e.into_inner()).push(message);
            // Fails only when the app is ending.
            let _ = window.upgrade_in_event_loop(|ui| ui.invoke_arrived());
        });
        let send_pages = send.clone();
        let state = State {
            session: Session::new(move |arrived| send(Message::Session(arrived))),
            painter: Painter::new(&ui),
            pages: PageArea::new(&ui, move |drawn| send_pages(Message::Pages(drawn))),
            finder: Finder::default(),
            validating: Validating::default(),
            card: false,
            shown: None,
            question: None,
            after: None,
            may_go: vec![],
            choosing: false,
            viewer: None,
            release: slint::Timer::default(),
        };
        let app = Rc::new(App { ui, state: RefCell::new(state) });
        app.connect(inbox);
        app.refresh();
        Ok(app)
    }

    pub fn run(&self) -> Result<(), slint::PlatformError> {
        self.ui.run()
    }

    fn connect(self: &Rc<Self>, inbox: Arc<Mutex<Vec<Message>>>) {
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
        on!(on_arrived, |app| {
            let arrived = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
            arrived.into_iter().for_each(|message| app.arrived(message))
        });
        on!(on_release_pages, |app| {
            let state = &mut *app.state.borrow_mut();
            if state.session.document().is_none_or(|d| d.showing == Showing::Xml) {
                state.pages.release();
            }
        });
        on!(on_stop, |app| app.stop_task());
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

        /// The same for the pages of a PDF.
        macro_rules! on_pages {
            ($set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
                let weak = Rc::downgrade(self);
                ui.global::<Pages>().$set(move |$($arg),*| {
                    if let Some($app) = weak.upgrade() { $body; }
                });
            }};
        }
        on_pages!(on_resized, |app| app.refresh());
        on_pages!(on_wheel, |app, x, y, zoom| match (zoom, y) {
            (false, _) => app.turn_pages(|s, scale| s.scroll_by(-x * scale, -y * scale)),
            (true, y) if y != 0. => app.zoom_pages(if y > 0. { 10 } else { -10 }),
            _ => {}
        });
        on_pages!(on_drag, |app, x, y| app.turn_pages(|s, scale| s.scroll_by(-x * scale, -y * scale)));
        on_pages!(on_scroll_to, |app, at| app.turn_pages(|s, _| s.scroll_to(at)));
        on_pages!(on_scroll_across, |app, at| app.turn_pages(|s, _| s.scroll_across_to(at)));
        on_pages!(on_turn, |app, by| app.turn_pages(|s, _| s.go_to(s.current().saturating_add_signed(by as isize))));
        on_pages!(on_to_end, |app, last| app.turn_pages(|s, _| s.scroll_to(if last { 1. } else { 0. })));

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
        ui.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                app.leave(After::Quit);
            }
            // Quitting ends the app, not its window.
            CloseRequestResponse::KeepWindowShown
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
            W::DroppedFile(path) => self.do_open(path),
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
    pub fn act(&self, f: impl FnOnce(&mut Document, &crate::paint::Font)) {
        {
            let state = &mut *self.state.borrow_mut();
            if let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) {
                f(d, &state.painter.font);
            }
        }
        self.refresh();
    }

    /// Whether nothing may change the text now: the user waits for a file, or is asked something.
    pub fn is_text_held(&self, state: &State) -> bool {
        state.session.task().is_some() || self.ui.get_dialog() != Dialog::None
    }

    /// Something that may change the text.
    pub fn edit(self: &Rc<Self>, f: impl FnOnce(&mut Document, &crate::paint::Font) -> Applied) {
        let done = {
            let state = &mut *self.state.borrow_mut();
            if self.is_text_held(state) {
                return;
            }
            let Some(d) = state.session.document_mut() else { return };
            f(d, &state.painter.font)
        };
        self.edited(done);
    }

    pub fn edited(self: &Rc<Self>, done: Applied) {
        match done {
            Applied::Unchanged => {}
            Applied::Edited => {
                {
                    let state = &mut *self.state.borrow_mut();
                    // An edit may take away what the card points at.
                    state.card = false;
                    state.session.text_changed();
                }
                self.ui.set_notice(SharedString::default());
                self.validate_soon();
                self.analyze_soon();
            }
            Applied::TooLong => self.ui.set_notice(words::TOO_LONG.into()),
        }
        self.refresh();
    }

    fn arrived(self: &Rc<Self>, message: Message) {
        match message {
            Message::Session(arrived) => {
                let news = self.state.borrow_mut().session.accept(arrived);
                self.news(news);
            }
            Message::Pages(drawn) => {
                let has_failed = {
                    let pages = &mut self.state.borrow_mut().pages;
                    pages.arrived(drawn);
                    std::mem::take(&mut pages.has_failed)
                };
                if has_failed {
                    self.ui.set_notice(words::PAGE_NOT_SHOWN.into());
                }
                self.refresh();
            }
        }
    }

    /// Shows the state as it is now. When another view comes, the keyboard goes with it: it would do nothing
    /// in one out of sight.
    pub fn refresh(&self) {
        let (before, was_in_view) = (self.ui.get_showing(), self.ui.get_text_focused() || self.ui.get_pages_focused());
        self.show_state();
        if was_in_view && self.ui.get_showing() != before {
            self.focus();
        }
    }

    fn show_state(&self) {
        let ui = &self.ui;
        let is_new = {
            let state = &mut *self.state.borrow_mut();
            let id = state.session.document().map(Document::id);
            let is_new = state.shown != id;
            if is_new {
                state.shown = id;
                state.card = false;
                state.finder = Finder::default();
                state.painter.forget();
                let session = &state.session;
                state.pages.keep(|id| session.documents().iter().any(|d| d.id() == id));
            }
            is_new
        };
        if is_new {
            self.forget_validation();
            ui.set_finding(FindingView::default());
            ui.set_find_status(SharedString::default());
            ui.set_notice(SharedString::default());
            ui.set_drawer_open(false);
            ui.set_find_shown(false);
            self.show_findings();
        }
        let state = &mut *self.state.borrow_mut();
        state.painter.check_scale(ui);
        ui.set_waiting(Self::waiting_for(&state.session));
        ui.set_can_stop(state.session.task().is_some_and(|t| t.can_stop()));
        let validating = state.session.is_validating();
        if state.session.document().is_some_and(|d| d.showing == Showing::Visual) {
            state.session.visualize();
        }
        let Some(d) = state.session.document_mut() else {
            ui.set_document(SharedString::default());
            ui.set_status(SharedString::default());
            ui.set_input_text(SharedString::default());
            ui.set_rows(ModelRc::default());
            state.painter.detach();
            state.pages.release();
            return;
        };
        ui.set_document(d.name().into());
        ui.set_profile(d.profile().into());
        ui.set_has_pdf(d.pdf().is_some());
        ui.set_has_visual(matches!(d.visual(), Some(Ok(_))));
        ui.set_can_visualize(d.can_visualize());
        ui.set_changed_text(d.is_changed());
        ui.set_showing(match d.showing {
            Showing::Pdf => Shown::Pdf,
            Showing::Xml => Shown::Xml,
            Showing::Visual => Shown::Visual,
        });

        let failure = d.failure().map(SharedString::from);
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
            ui.set_errors(0);
            ui.set_warnings(0);
            ui.set_rules(SharedString::default());
        }
        ui.set_selected_finding(d.selected().map_or(-1, |i| i as i32));

        let pdf = match d.showing {
            Showing::Xml => None,
            Showing::Pdf => d.pdf().map(|p| Ok(&p.bytes)),
            Showing::Visual => Some(d.visual().unwrap_or(Err(""))),
        };
        match pdf {
            None => {
                self.release_pages_soon(state);
                self.refresh_text(state);
            }
            Some(Ok(bytes)) => {
                state.release.stop();
                state.pages.show(ui, (d.id(), d.showing), bytes);
            }
            Some(Err("")) => state.pages.say(ui, words::DRAWING.into()),
            Some(Err(why)) => state.pages.say(ui, words::not_drawn(why)),
        }
    }

    /// The pages of a PDF take memory, and nobody sees them now.
    fn release_pages_soon(&self, state: &State) {
        if !state.pages.is_holding() || state.release.running() {
            return;
        }
        let ui = self.ui.as_weak();
        state.release.start(slint::TimerMode::SingleShot, KEEP_PAGES, move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_release_pages();
            }
        });
    }

    fn refresh_text(&self, state: &mut State) {
        let ui = &self.ui;
        let Some(d) = state.session.document_mut() else { return };
        ui.set_encoding(d.format().into());
        let (line, column) = d.view.buffer.line_column(d.view.buffer.caret());
        ui.set_position(slint::format!("Ln {line}, Col {column}"));
        ui.set_can_undo(d.view.buffer.can_undo());
        ui.set_can_redo(d.view.buffer.can_redo());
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

    // Views of the document.

    pub fn show(&self, showing: Showing) {
        self.with_document(|d| {
            if views(d).contains(&showing) {
                d.showing = showing;
            }
        });
        self.refresh();
    }

    pub fn show_xml(&self) {
        if self.with_document(|d| d.showing) != Some(Showing::Xml) {
            self.show(Showing::Xml);
        }
    }

    fn next_view(&self, forward: bool) {
        let next = self.with_document(|d| {
            let views = views(d);
            let i = views.iter().position(|v| *v == d.showing).unwrap_or(0);
            views[(i + if forward { 1 } else { views.len() - 1 }) % views.len()]
        });
        if let Some(next) = next {
            self.show(next);
            self.focus();
        }
    }

    /// Moves the view over the pages; `f` gets the pixels in a unit of length.
    fn turn_pages(&self, f: impl FnOnce(&mut fakt_pages::Stack, f32)) {
        if let Some(stack) = self.state.borrow_mut().pages.stack() {
            f(stack, self.ui.window().scale_factor());
        }
        self.refresh();
    }

    fn zoom_pages(&self, by: i32) {
        self.turn_pages(|s, _| s.set_zoom(if by == 0 { 100 } else { s.zoom().saturating_add_signed(by) }));
    }

    /// Puts the keyboard where the user works now.
    pub fn focus(&self) {
        match self.with_document(|d| d.showing) {
            None => self.ui.invoke_focus_start(),
            Some(Showing::Xml) => self.ui.invoke_focus_text(),
            Some(_) => self.ui.invoke_focus_pages(),
        }
        self.awake();
    }

    /// The caret shows at once after something the user did.
    pub fn awake(&self) {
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
                    self.ui.set_notice(words::NOT_COPIED.into());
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

    fn do_open(self: &Rc<Self>, path: &std::path::Path) {
        if self.ui.get_dialog() == Dialog::None {
            self.open(path.to_path_buf());
        }
    }

    pub fn do_action(self: &Rc<Self>, action: Action) {
        {
            let state = &*self.state.borrow();
            if state.choosing || state.session.task().is_some() || self.ui.get_dialog() != Dialog::None {
                return;
            }
        }
        let Some(showing) = self.with_document(|d| d.showing) else {
            return match action {
                Action::Open => self.leave(After::Open(None)),
                Action::Quit => self.leave(After::Quit),
                Action::About => self.ui.set_dialog(Dialog::About),
                _ => {}
            };
        };
        let in_text = |command: Command| {
            self.show_xml();
            self.command(&command);
            self.ui.invoke_focus_text();
        };
        match action {
            Action::Open => self.leave(After::Open(None)),
            Action::Close => self.leave(After::Close),
            Action::Quit => self.leave(After::Quit),
            Action::About => self.ui.set_dialog(Dialog::About),
            Action::Save => {
                if let Some(id) = self.with_document(|d| d.id()) {
                    self.save(id);
                }
            }
            Action::SaveAs => self.save_as(),
            Action::Repair => self.repair(),
            Action::SaveVisual => self.save_visual(),
            Action::Print => self.print(),
            Action::ShowPdf | Action::ShowXml | Action::ShowVisual => {
                self.show(match action {
                    Action::ShowPdf => Showing::Pdf,
                    Action::ShowXml => Showing::Xml,
                    _ => Showing::Visual,
                });
                self.focus();
            }
            Action::NextView | Action::PreviousView => self.next_view(action == Action::NextView),
            Action::NextPage | Action::PreviousPage => self.ui.global::<Pages>().invoke_turn(if action == Action::NextPage { 1 } else { -1 }),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let by = match action {
                    Action::ZoomIn => 10,
                    Action::ZoomOut => -10,
                    _ => 0,
                };
                if showing != Showing::Xml {
                    return self.zoom_pages(by);
                }
                {
                    let painter = &mut self.state.borrow_mut().painter;
                    let percent = if by == 0 { 100 } else { painter.zoom().saturating_add_signed(by) };
                    painter.set_zoom(&self.ui, percent.clamp(70, 200));
                }
                self.refresh();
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
            Action::Validate => self.validate(true),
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
}

fn fakt_core_version() -> &'static str {
    concat!("R", env!("CARGO_PKG_VERSION"))
}
