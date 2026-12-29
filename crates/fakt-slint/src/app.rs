//! Joins the window and the session: what the user does goes to the session, what the session holds goes
//! to the window. After every change [`App::refresh`] shows the whole state, so that no part of the window
//! can be left behind; Slint draws only what differs.

use crate::files::{After, Question};
use crate::findings::Validating;
use crate::glide::{Glide, Glides};
use crate::look::{self, Look};
use crate::pages::{Drawn, PageArea};
use crate::paint::Painter;
use crate::rows::fill;
use crate::viewer::Viewer;
use crate::{
    About, Action, AppWindow, CheckState, CodeLists, Dialog, DocumentTab, FindingView, Focus, Lists, Lookup as LookupPanel, Menu, Overview, Page, Pages,
    Palette, Showing as Shown, Start, TestInvoice, Theme, clipboard, keyboard, words,
};
use crate::{Christmas, Pointer, Tips};
use crate::{christmas, codelists, findings, lookup, overview, palette, testinvoice};
use fakt_app::peppol::{Answer, Live};
use fakt_app::{Arrived, Check, Document, DocumentId, Lookups, OnDisk, Rules, Session, Settings, Showing, Ticket, settings};
use fakt_core::peppol::Party;
use fakt_core::validate::ValidationProfile;
use fakt_editor::search::Finder;
use fakt_editor::view::Applied;
use fakt_editor::{Command, Mods, keys};
use fakt_views::Language;
use fakt_views::actions::Syntax;
use slint::winit_030::{EventResult as Hook, WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type EventResult = slint::private_unstable_api::re_exports::EventResult;
type KeyEvent = slint::private_unstable_api::re_exports::KeyEvent;

/// The pages of a PDF that is out of sight are kept this long, for a user who looks from one view to the
/// other.
const KEEP_PAGES: Duration = Duration::from_millis(1500);

/// What comes from other threads.
// Few exist at a time, and each is moved a few times only.
#[allow(clippy::large_enum_variant)]
enum Message {
    Session(Arrived),
    Pages(Drawn),
    Peppol(Answer),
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
    /// Until what is looked for is counted again.
    pub recount: slint::Timer,
    pub settings: Settings,
    pub overview: overview::Shown,
    pub lookups: Lookups,
    pub panel: lookup::State,
    pub palette: palette::State,
    pub lists: codelists::Lists,
    pub typed: testinvoice::Typed,
    /// The test invoice the app just wrote, and the rules made for it: it is validated once it is open.
    pub created: Option<(OnDisk, ValidationProfile)>,
    /// The text of the document on screen was no XML when it was last looked at.
    pub was_broken: bool,
}

pub struct App {
    pub ui: AppWindow,
    pub language: Cell<Language>,
    pub look: Cell<Look>,
    pub glide: Glide,
    /// The keys held down that make the wheel do something else.
    held: Cell<winit::keyboard::ModifiersState>,
    #[cfg(not(windows))]
    pub drag: RefCell<crate::filedrop::Told>,
    pub christmas: christmas::Decoration,
    pub state: RefCell<State>,
}

/// The views there are of a document.
fn views(d: &Document) -> Vec<Showing> {
    let of = [(Showing::Pdf, d.pdf().is_some()), (Showing::Xml, true), (Showing::Visual, d.can_visualize())];
    of.into_iter().filter(|(_, is_there)| *is_there).map(|(v, _)| v).collect()
}

fn mods(event: &KeyEvent) -> Mods {
    // On a Mac Slint calls the Command key control. Command with Tab is the system's, so there it is the real one.
    let tab = cfg!(target_os = "macos") && event.modifiers.meta && keyboard::editor_key(&event.text) == fakt_editor::Key::Tab;
    Mods { control: event.modifiers.control || tab, alt: event.modifiers.alt, shift: event.modifiers.shift }
}

impl App {
    pub fn start() -> Result<Rc<App>, slint::PlatformError> {
        let ui = AppWindow::new()?;
        // The window takes better ones from the .exe file: see frame.rs.
        #[cfg(windows)]
        ui.set_logo(slint::Image::default());
        if cfg!(windows) {
            ui.global::<Theme>().set_ui_font("Segoe UI".into());
            ui.global::<Theme>().set_code_font("Consolas".into());
        }

        // What comes from other threads waits here for the window's own.
        let inbox: Arc<Mutex<Vec<Message>>> = Arc::default();
        let (messages, window) = (inbox.clone(), ui.as_weak());
        let send = Arc::new(move |message| {
            messages.lock().unwrap_or_else(|e| e.into_inner()).push(message);
            // Fails only when the app is ending.
            let _ = window.upgrade_in_event_loop(|ui| ui.invoke_arrived());
        });
        let settings = Settings::load(settings_folder().as_deref());
        let (send_pages, send_answer) = (send.clone(), send.clone());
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
            recount: slint::Timer::default(),
            settings,
            overview: overview::Shown::default(),
            lookups: Lookups::new(Live, move |answer| send_answer(Message::Peppol(answer))),
            panel: lookup::State::default(),
            palette: palette::State::default(),
            lists: codelists::Lists::default(),
            typed: testinvoice::Typed::default(),
            created: None,
            was_broken: false,
        };
        let (language, look, text_zoom) = (look::kept_language(&state.settings), Look::kept(&state.settings), look::kept_text_zoom(&state.settings));
        let app = Rc::new(App {
            ui,
            language: Cell::new(language),
            look: Cell::new(look),
            glide: Glide::default(),
            held: Cell::default(),
            #[cfg(not(windows))]
            drag: RefCell::default(),
            christmas: christmas::Decoration::default(),
            state: RefCell::new(state),
        });
        app.connect(inbox);
        app.state.borrow_mut().painter.set_zoom(&app.ui, text_zoom);
        app.state.borrow_mut().session.set_language(language);
        app.show_look();
        app.show_language();
        app.show_recent();
        // What only the system's window can be asked for.
        let (window, weak) = (app.ui.as_weak(), Rc::downgrade(&app));
        let _ = slint::spawn_local(async move {
            let Some(ui) = window.upgrade() else { return };
            if ui.window().winit_window().await.is_ok()
                && let Some(app) = weak.upgrade()
            {
                app.guarded(|| {
                    app.take_title();
                    #[cfg(windows)]
                    if let Some(window) = crate::frame::handle(&app.ui) {
                        crate::droptarget::install(&app, window);
                    }
                    app.apply_size();
                    app.fit_screen();
                });
            }
        });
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
                    if let Some($app) = weak.upgrade() { $app.guarded(|| { $body; }) }
                });
            }};
        }
        on!(on_run, |app, action| app.do_action(action));
        on!(on_arrived, |app| {
            let arrived = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
            // A fault with one must not take the others along: the session waits for them.
            arrived.into_iter().for_each(|message| app.guarded(|| app.arrived(message)))
        });
        on!(on_release_pages, |app| {
            let state = &mut *app.state.borrow_mut();
            if state.session.document().is_none_or(|d| d.showing == Showing::Xml) {
                state.pages.release();
            }
        });
        on!(on_stop, |app| app.stop_task());
        on!(on_answer, |app, answer| app.answered(answer));
        on!(on_choose_tab, |app, i| app.choose_tab(i as usize));
        on!(on_close_tab, |app, i| {
            app.choose_tab(i as usize);
            app.do_action(Action::CloseTab)
        });
        on!(on_menu_closed, |app| app.focus());
        on!(on_fill_menu, |app, menu| app.fill_menu(menu));
        on!(on_right_press, |app, x, y| {
            // On selected text it is about that; else about the place.
            app.act(|d, font| {
                if !d.view.is_in_selection(x, y, font) {
                    d.view.press(x, y, false, font);
                    d.view.release();
                }
            })
        });
        on!(on_bar_moved, |app| {
            app.bar_moved();
            app.decorate();
        });
        on!(on_minimize, |app| app.ui.window().set_minimized(true));
        on!(on_enlarge, |app| app.ui.window().set_maximized(!app.ui.window().is_maximized()));
        on!(on_leave, |app| app.ui.window().dispatch_event(slint::platform::WindowEvent::CloseRequested));
        on!(on_point_again, |app| app.point_again());
        on!(on_choose_finding, |app, i| app.if_free(|app| app.choose_finding(i)));
        on!(on_choose_version, |app, i| app.if_free(|app| app.choose_version(i)));
        on!(on_choose_set, |app, i| app.if_free(|app| app.choose_set(i)));
        on!(on_input_edited, |app, text| app.edit(|d, font| d.view.set_input_line(&text, font)));
        on!(on_press, |app, x, y, select| app.act(|d, font| d.view.press(x, y, select, font)));
        on!(on_drag, |app, x, y| app.act(|d, font| d.view.drag(x, y, font)));
        on!(on_release, |app| app.with_document(|d| d.view.release()));
        on!(on_double_press, |app, x, y| app.act(|d, font| d.view.select_word(x, y, font)));
        on!(on_gutter_press, |app, y, fold| app.gutter(y, fold));
        on!(on_gutter_hover, |app, view, y| app.gutter_tip(view, y));
        on!(on_fold, |app, view| app.act(|d, _| {
            let row = d.view.row_on_screen(view.max(0) as usize);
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

        /// The same for a part of the window.
        macro_rules! on_part {
            ($part:ident, $set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
                let weak = Rc::downgrade(self);
                ui.global::<$part>().$set(move |$($arg),*| {
                    if let Some($app) = weak.upgrade() { $app.guarded(|| { $body; }) }
                });
            }};
        }
        on_part!(Christmas, on_moved, |app| app.soon(App::decorate));
        macro_rules! on_pages {
            ($set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => { on_part!(Pages, $set, |$app $(, $arg)*| $body) };
        }
        on_pages!(on_resized, |app| app.refresh());
        on_pages!(on_wheel, |app, x, y, zoom| match (zoom, y) {
            (false, _) => app.turn_pages(|s, scale| s.scroll_by(-x * scale, -y * scale)),
            (true, y) if y != 0. => app.zoom_pages(if y > 0. { 10 } else { -10 }),
            _ => {}
        });
        on_pages!(on_drag, |app, x, y| app.turn_pages(|s, scale| s.scroll_by(-x * scale, -y * scale)));
        on_pages!(on_glide, |app, down| app.glide(Glides::Pages, down));
        on_pages!(on_scroll_to, |app, at| app.turn_pages(|s, _| s.scroll_to(at)));
        on_pages!(on_scroll_across, |app, at| app.turn_pages(|s, _| s.scroll_across_to(at)));
        on_pages!(on_turn, |app, by| app.turn_pages(|s, _| s.go_to(s.current().saturating_add_signed(by as isize))));
        on_pages!(on_to_end, |app, last| {
            app.glide.stop();
            app.turn_pages(|s, _| s.scroll_to(if last { 1. } else { 0. }))
        });

        // Assistive programs reach what lies under a question too: nothing there acts while it is asked, nor while
        // the user waits.
        macro_rules! on_free {
            ($part:ident, $set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {
                on_part!($part, $set, |$app $(, $arg)*| $app.if_free(|$app| { $body; }))
            };
        }
        on_free!(Start, on_open, |app, i| app.open_recent(i));
        on_free!(Start, on_forget, |app, i| app.forget_recent(Some(i)));
        on_free!(Start, on_forget_all, |app| app.forget_recent(None));
        on_free!(Overview, on_look_up, |app, seller| app.look_up_party(if seller { Party::Seller } else { Party::Buyer }));
        on_free!(LookupPanel, on_edited, |app, _text| app.lookup_edited());
        on_free!(LookupPanel, on_ask, |app| app.ask_peppol());
        on_free!(LookupPanel, on_choose_country, |app, i| app.choose_filters(i, app.ui.global::<LookupPanel>().get_billing()));
        on_free!(LookupPanel, on_toggle_billing, |app| {
            let panel = app.ui.global::<LookupPanel>();
            app.choose_filters(panel.get_country(), !panel.get_billing())
        });
        on_free!(LookupPanel, on_choose_tile, |app, i| app.choose_environment(i));
        on_free!(LookupPanel, on_choose_tab, |app, i| app.choose_lookup_tab(i));
        on_free!(LookupPanel, on_toggle, |app, key| app.turn_section(&key));
        on_free!(LookupPanel, on_open_match, |app, i| app.open_match(i));
        on_free!(LookupPanel, on_go_back, |app| app.back_to_search());
        on_free!(LookupPanel, on_search_nowhere, |app| app.search_nowhere());
        on_free!(LookupPanel, on_load_more, |app| app.more_matches());
        on_free!(LookupPanel, on_search_wider, |app| app.search_wider());
        on_part!(LookupPanel, on_closed, |app| app.close_lookup());
        on_part!(Palette, on_edited, |app| app.search_palette());
        on_part!(Palette, on_run, |app, i| app.run_from_palette(i));
        on_part!(Palette, on_closed, |app| {
            app.close_palette();
            app.focus()
        });
        ui.global::<Lists>().on_starting(|entries, typed, now| {
            let now = usize::try_from(now).unwrap_or(0);
            crate::rows::starting(&entries, &typed, now).map_or(-1, |i| i as i32)
        });
        on_free!(CodeLists, on_choose_list, |app, i| app.choose_code_list(i));
        on_free!(CodeLists, on_searched, |app, text| app.search_codes(&text));
        on_free!(CodeLists, on_choose_filter, |app, filter, value| app.filter_codes(filter, value));
        on_free!(CodeLists, on_clear, |app| app.clear_code_filters());
        on_free!(CodeLists, on_sort, |app, column| app.sort_codes(column));
        on_free!(CodeLists, on_select, |app, row| app.select_code(row));
        on_free!(CodeLists, on_follow, |app, detail, link| app.follow_code(detail, link));
        on_free!(CodeLists, on_open_source, |app| app.browse(fakt_views::code_lists::SOURCE_URL));
        on_free!(About, on_filter, |app, text| app.filter_libraries(&text));
        on_free!(About, on_open, |app, page| app.browse(&page));
        on_free!(TestInvoice, on_choose_country, |app, i| app.choose_country(i));
        on_free!(TestInvoice, on_choose_format, |app, i| app.choose_format(i));
        on_free!(TestInvoice, on_choose_process, |app, i| app.choose_process(i));
        on_free!(TestInvoice, on_choose_type, |app, credit_note| app.choose_credit_note(credit_note));
        on_free!(TestInvoice, on_edited, |app, field, text| app.form_edited(field, &text));
        on_free!(TestInvoice, on_line_edited, |app, line, field, text| app.line_edited(line, field, &text));
        on_free!(TestInvoice, on_line_rate, |app, line, rate| app.line_rate(line, rate));
        on_free!(TestInvoice, on_add_line, |app| app.add_line());
        on_free!(TestInvoice, on_remove_line, |app, line| app.remove_line(line));
        on_free!(TestInvoice, on_add_adjustment, |app, charge| app.add_adjustment(charge));
        on_free!(TestInvoice, on_adjustment_edited, |app, i, text| app.adjustment_edited(i, &text));
        on_free!(TestInvoice, on_adjustment_target, |app, i, target| app.adjustment_target(i, target));
        on_free!(TestInvoice, on_adjustment_rate, |app, i, rate| app.adjustment_rate(i, rate));
        on_free!(TestInvoice, on_remove_adjustment, |app, i| app.remove_adjustment(i));
        on_free!(TestInvoice, on_go_to_field, |app| app.go_to_wrong_field());
        on_free!(TestInvoice, on_create, |app| app.create_test_invoice());
        // Those that say whether the text is on the clipboard now.
        let weak = Rc::downgrade(self);
        ui.on_copy(move |text| weak.upgrade().is_some_and(|app| app.guarded(|| app.copy_code(&text))));
        let weak = Rc::downgrade(self);
        ui.global::<LookupPanel>().on_copy(move |text| weak.upgrade().is_some_and(|app| app.guarded(|| app.copy_from_lookup(&text))));
        let weak = Rc::downgrade(self);
        ui.global::<CodeLists>().on_copy(move |text| weak.upgrade().is_some_and(|app| app.guarded(|| app.copy_code(&text))));
        let weak = Rc::downgrade(self);
        ui.global::<About>().on_copy_list(move || weak.upgrade().is_some_and(|app| app.guarded(|| app.copy_libraries())));

        let weak = Rc::downgrade(self);
        ui.on_folds_at(move |y| weak.upgrade().is_some_and(|app| app.folds_at(y)));
        let weak = Rc::downgrade(self);
        ui.on_key(move |event| weak.upgrade().map_or(EventResult::Reject, |app| app.guarded(|| app.key(&event))));
        let weak = Rc::downgrade(self);
        ui.on_shortcut(move |event| {
            let Some(app) = weak.upgrade() else { return EventResult::Reject };
            let mods = mods(&event);
            if mods == (Mods { alt: true, ..Mods::default() })
                && let Some(menu) = app.menu_of_letter(&event.text)
            {
                app.guarded(|| app.open_bar_menu(menu));
                return EventResult::Accept;
            }
            let Some(action) = keyboard::shortcut(&event.text, mods) else { return EventResult::Reject };
            // The code lists have a search of their own, which takes the keyboard with the page.
            if action == Action::Find && app.ui.get_page() == Page::CodeLists && !app.is_held(&app.state.borrow()) {
                app.focus();
            } else {
                app.guarded(|| app.do_action(action));
            }
            EventResult::Accept
        });
        let weak = Rc::downgrade(self);
        ui.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                app.guarded(|| {
                    app.close_overlays();
                    app.leave(After::Quit)
                });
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
            W::ModifiersChanged(held) => self.held.set(held.state()),
            W::MouseWheel { delta, .. } if self.held.get().is_empty() && self.wheel(delta) => return Hook::PreventDefault,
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
            W::Ime(Ime::Disabled) => self.compose("", None),
            W::Focused(false) => {
                self.compose("", None);
                self.christmas.set_focused(false);
                self.soon(App::decorate);
            }
            W::CursorMoved { position, .. } => {
                let scale = window.scale_factor();
                self.point_at(position.x as f32 / scale, position.y as f32 / scale);
            }
            W::MouseInput { state: ElementState::Pressed, .. } | W::Touch(_) => self.pressed(),
            W::CursorLeft { .. } => self.ui.global::<Pointer>().set_x(-1.),
            #[cfg(not(windows))]
            W::HoveredFile(_) | W::HoveredFileCancelled | W::DroppedFile(_) => self.drag_told(event),
            // Slint takes the display's own scale now.
            W::ScaleFactorChanged { .. } => self.soon(App::apply_size),
            W::Resized(_) => self.soon(|app| {
                app.ui.set_enlarged(app.ui.window().is_maximized());
                app.decorate();
            }),
            W::Focused(true) => {
                self.christmas.set_focused(true);
                self.soon(|app| {
                    app.look_again();
                    app.decorate();
                });
            }
            W::ThemeChanged(_) => self.soon(App::look_again),
            W::Occluded(_) => self.soon(App::decorate),
            _ => {}
        }
        Hook::Propagate
    }

    /// The pointer is there now.
    pub fn point_at(&self, x: f32, y: f32) {
        let at = self.ui.global::<Pointer>();
        at.set_x(x);
        at.set_y(y);
        self.glide.pointer.set(slint::LogicalPosition::new(x, y));
    }

    /// Something came or went under a pointer that rests. Slint looks there only when the pointer moves, and would
    /// leave it in the shape it had.
    pub fn point_again(&self) {
        let ui = self.ui.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(ui) = ui.upgrade() else { return };
            let at = ui.global::<Pointer>();
            let position = slint::LogicalPosition::new(at.get_x(), at.get_y());
            // Less than nothing where the pointer is not in the window.
            if position.x >= 0. {
                ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
            }
        });
    }

    /// The user goes by the pointer, and has read the tip of what is pressed.
    pub fn pressed(&self) {
        self.finish_glide();
        self.ui.global::<Focus>().set_ring(false);
        self.ui.global::<Tips>().invoke_hush();
    }

    /// Does something once Slint has taken the event.
    pub fn soon(self: &Rc<Self>, f: impl FnOnce(&Rc<App>) + 'static) {
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(app) = weak.upgrade() {
                app.guarded(|| f(&app));
            }
        });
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

    /// Whether nothing may change the text now: the user waits for something, is asked something, or looks at
    /// a page in the text's place.
    pub fn is_text_held(&self, state: &State) -> bool {
        self.is_held(state) || self.ui.get_page() != Page::None || self.ui.get_palette_open()
    }
    /// Whether the user has to wait or to answer first.
    pub fn is_held(&self, state: &State) -> bool {
        state.choosing || state.session.task().is_some() || self.ui.get_dialog() != Dialog::None
    }
    /// Does something unless the user has to wait or to answer first.
    fn if_free(self: &Rc<Self>, f: impl FnOnce(&Rc<Self>)) {
        let is_held = self.is_held(&self.state.borrow());
        if !is_held {
            f(self);
        }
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
                self.forget_outcome();
                self.count_soon();
                self.validate_soon();
                self.analyze_soon();
            }
            Applied::TooLong => self.ui.set_notice(self.language().text("app.too.long").into()),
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
                    self.ui.set_notice(self.language().text("app.page.not.shown").into());
                }
                self.refresh();
            }
            Message::Peppol(answer) => self.peppol_answered(answer),
        }
    }

    /// Shows the state as it is now. When another view comes, the keyboard goes with it: it would do nothing
    /// in one out of sight.
    pub fn refresh(&self) {
        if self.ui.get_menu() != Menu::None {
            self.fill_menu(self.ui.get_menu());
        }
        let (before, was_in_view) = (self.ui.get_showing(), self.ui.get_text_focused() || self.ui.get_pages_focused());
        if self.show_state() {
            // What the lookup says about the invoice's own document type and process.
            self.show_lookup();
        }
        if was_in_view && self.ui.get_showing() != before {
            self.focus();
        }
    }

    /// True when the invoice says something else about itself than it did.
    fn show_state(&self) -> bool {
        let ui = &self.ui;
        let is_new = {
            let state = &mut *self.state.borrow_mut();
            let id = state.session.document().map(Document::id);
            let is_new = state.shown != id;
            if is_new {
                // The rest of the way was meant for the one before.
                self.glide.stop();
                state.shown = id;
                state.card = false;
                state.panel.active = None;
                state.was_broken = state.session.document().is_some_and(|d| d.facts().is_broken);
                state.finder = Finder::default();
                state.painter.forget();
                let session = &state.session;
                state.pages.keep(|id| session.documents().iter().any(|d| d.id() == id));
            }
            is_new
        };
        if is_new {
            self.forget_outcome();
            self.forget_validation();
            ui.set_finding(FindingView::default());
            ui.set_find_status(SharedString::default());
            ui.set_find_any(false);
            ui.set_notice(SharedString::default());
            ui.set_find_shown(false);
            self.show_findings();
        }
        let state = &mut *self.state.borrow_mut();
        state.painter.check_scale(ui);
        let waiting = self.waiting_for(&state.session);
        let is_over = waiting.is_empty() && !ui.get_waiting().is_empty();
        ui.set_waiting(waiting);
        if is_over {
            self.point_again();
        }
        ui.set_can_stop(state.session.task().is_some_and(|t| t.can_stop()));
        let validating = state.session.is_validating();
        if state.session.document().is_some_and(|d| d.showing == Showing::Visual) {
            state.session.visualize();
        }
        let Some(d) = state.session.document_mut() else {
            ui.set_document(SharedString::default());
            ui.set_input_text(SharedString::default());
            ui.set_rows(ModelRc::default());
            state.painter.detach();
            state.pages.release();
            state.overview.forget();
            ui.set_has_pdf(false);
            ui.set_has_visual(false);
            ui.set_can_visualize(false);
            ui.set_changed_text(false);
            ui.set_finding_row(-1);
            self.show_tabs(state);
            return is_new;
        };
        let mut is_other = state.overview.show(ui, self.language(), d, state.panel.active);
        if is_other && state.panel.active.is_some_and(|p| !state.overview.is_id_of(p, state.lookups.lookup().map(|l| &l.participant))) {
            // The party has another ID now than the one on screen.
            state.panel.active = None;
            is_other = state.overview.show(ui, self.language(), d, None);
        }
        // The menus go by what the overview found.
        self.show_tabs(state);
        let Some(d) = state.session.document_mut() else { return is_new };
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

        let failure = d.failure().map(|why| words::in_short(self.language(), why));
        ui.set_check(match d.check() {
            _ if failure.is_some() => CheckState::Failed,
            Check::Current => CheckState::Current,
            _ if validating => CheckState::Running,
            Check::OutOfDate => CheckState::OutOfDate,
            Check::Never => CheckState::Never,
        });
        let (short, details) = failure.unwrap_or_default();
        ui.set_failure(short.into());
        ui.set_failure_details(details.into());
        ui.set_rules_chosen(rules_name(d.rules().profile).into());
        ui.set_validate_tip(words::validate_tip(self.language(), d).into());
        ui.set_finding_row(if state.card { findings::row_of_card(self.language(), d) } else { -1 });
        ui.set_selected_finding(d.selected().map_or(-1, |i| i as i32));

        let pdf = match d.showing {
            Showing::Xml => None,
            Showing::Pdf => d.pdf().map(|p| Some(Ok(&p.bytes))),
            Showing::Visual => Some(d.visual()),
        };
        match pdf {
            None => {
                self.release_pages_soon(state);
                self.refresh_text(state);
            }
            Some(Some(Ok(bytes))) => {
                state.release.stop();
                state.pages.show(ui, self.language(), (d.id(), d.showing), bytes);
            }
            Some(None) => state.pages.say(ui, self.language().text("app.drawing").into()),
            Some(Some(Err(why))) => {
                let text = format!("{}\n\n{}", self.language().text("app.not.drawn"), why.say(self.language()));
                state.pages.say(ui, text.into());
            }
        }
        is_other || is_new
    }

    /// The tabs, and what of the menus depends on the document.
    fn show_tabs(&self, state: &State) {
        let (ui, session) = (&self.ui, &state.session);
        let tabs = session.documents().iter().map(|d| DocumentTab {
            title: d.title().into(),
            changed_text: d.is_changed(),
            made: d.made().is_some(),
            tip: d.path().map(|p| p.display().to_string()).unwrap_or_default().into(),
        });
        fill(ui.get_tabs(), tabs.collect(), |m| ui.set_tabs(m));
        let now = session.document().map(Document::id);
        ui.set_tab(session.documents().iter().position(|d| Some(d.id()) == now).map_or(-1, |i| i as i32));
        let (origin, tip) = session.document().map(|d| self.origin(d)).unwrap_or_default();
        ui.set_origin(origin);
        ui.set_origin_tip(tip);
        ui.set_why_not_visualize(self.why_not_in(state, |r| &r.visualize).into());
    }

    /// Why the PDF viewer cannot be asked to print now; empty when it can.
    pub fn why_not_print(&self) -> String {
        let state = self.state.borrow();
        let key = match state.session.document() {
            None => "open.an.invoice.first",
            Some(d) if d.showing == Showing::Pdf || d.showing == Showing::Visual && matches!(d.visual(), Some(Ok(_))) => return String::new(),
            Some(_) => "select.original.pdf.or.visualize.from.xml",
        };
        self.language().text(key).into()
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
        ui.set_position(self.language().format("app.position", &[&line.to_string(), &column.to_string()]).into());
        state.painter.attach(ui);
        state.painter.gutter(ui, d.view.buffer.line_count());
        let metrics = state.painter.metrics(ui);
        if metrics != d.view.metrics() {
            d.view.set_metrics(metrics);
        }
        // A card whose place was folded away would point at another one.
        state.card = state.card && !d.selected().and_then(|i| d.place_of(i)).is_some_and(|at| d.view.buffer.is_hidden(at));
        let place = d.selected().filter(|_| state.card).and_then(|i| {
            let (view, x) = d.view.place(d.place_of(i)?, &state.painter.font);
            Some((findings::ghost_place(d, i).unwrap_or(view), x))
        });
        ui.set_finding_shown(place.is_some());
        // The card fades out where it was.
        if let Some((view, x)) = place {
            ui.set_finding_view(view as i32);
            ui.set_finding_x(x);
        }
        let frame = d.view.frame(&state.painter.font);
        state.painter.draw(ui, self.language(), frame);
    }

    // Views of the document.

    pub fn show(&self, showing: Showing) {
        self.finish_glide();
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

    /// The next one of all the views of all that is open.
    fn next_view(self: &Rc<Self>, forward: bool) {
        let next = {
            let session = &self.state.borrow().session;
            let all: Vec<(DocumentId, Showing)> = session.documents().iter().flat_map(|d| views(d).into_iter().map(|v| (d.id(), v))).collect();
            let now = session.document().map(|d| (d.id(), d.showing));
            now.and_then(|now| all.iter().position(|v| *v == now)).map(|i| all[(i + if forward { 1 } else { all.len() - 1 }) % all.len()])
        };
        if let Some((id, view)) = next {
            self.switch(id);
            self.show(view);
            self.focus();
        }
    }

    /// Shows another one of what is open.
    pub fn switch(self: &Rc<Self>, id: DocumentId) {
        if self.state.borrow_mut().session.switch(id) {
            self.refresh();
            self.validate_soon();
            self.analyze_soon();
        }
    }
    fn choose_tab(self: &Rc<Self>, i: usize) {
        self.if_free(|app| {
            let id = app.state.borrow().session.documents().get(i).map(Document::id);
            if let Some(id) = id {
                app.uncover();
                app.switch(id);
                app.focus();
            }
        });
    }

    // Pages in the document's place.

    pub fn open_page(&self, page: Page) {
        if page != Page::CodeLists {
            self.leave_code_lists();
        }
        self.ui.set_page(page);
        self.refresh();
        self.focus();
    }
    pub fn close_page(&self) {
        if self.ui.get_page() == Page::None {
            return;
        }
        self.ui.set_page(Page::None);
        self.ui.set_status(SharedString::default());
        self.leave_code_lists();
        self.refresh();
        self.focus();
    }
    /// What lies over the window goes before a question comes.
    pub fn close_overlays(&self) {
        self.ui.set_menu(Menu::None);
        if self.ui.get_palette_open() {
            self.close_palette();
        }
    }

    /// Moves the view over the pages; `f` gets the pixels in a unit of length.
    pub fn turn_pages(&self, f: impl FnOnce(&mut fakt_pages::Stack, f32)) {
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
        if self.ui.get_page() != Page::None {
            // It takes the keyboard when this changes.
            let focus = self.ui.global::<Focus>();
            return focus.set_page(focus.get_page() + 1);
        }
        match self.with_document(|d| d.showing) {
            // What it covers cannot take the keyboard.
            _ if self.ui.get_lookup_covers() => self.ui.invoke_focus_lookup(),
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
        self.finish_glide();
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
        // The key beside the right Ctrl, and its older way: the menu of the right button, at the caret.
        let is = |key: slint::platform::Key| event.text == SharedString::from(key);
        if is(slint::platform::Key::Menu) || event.modifiers.shift && is(slint::platform::Key::F10) {
            self.ui.invoke_open_caret_menu();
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
                    self.ui.set_notice(self.language().text("app.not.copied").into());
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
        // The user can always ask to leave.
        if action == Action::Quit {
            return self.leave(After::Quit);
        }
        if self.is_held(&self.state.borrow()) {
            return;
        }
        // What can be done without an invoice.
        match action {
            Action::NewTestInvoice => return self.open_test_invoice(),
            Action::CodeLists => return self.open_code_lists(None),
            Action::About => return self.open_about(),
            Action::Palette => return self.open_palette(),
            Action::ClosePage => return self.close_page(),
            Action::Lookup => return self.turn_lookup(),
            Action::Updates => return self.check_for_updates(),
            Action::Larger | Action::Smaller | Action::UsualSize => {
                return self.resize_contents(match action {
                    Action::Larger => 10,
                    Action::Smaller => -10,
                    _ => 0,
                });
            }
            // Its menu opens beside it.
            Action::Appearance => return,
            Action::FallingSnow => return self.turn_snow(),
            _ if let Some(theme) = look::Theme::ALL.into_iter().find(|t| t.action() == action) => return self.choose_theme(theme),
            _ if let Some((language, _)) = look::LANGUAGES.into_iter().find(|l| l.1 == action) => return self.choose_language(language),
            Action::NextView | Action::PreviousView if self.ui.get_page() == Page::CodeLists => return self.next_code_list(action == Action::NextView),
            // A page has no size of its own.
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset if self.ui.get_page() != Page::None => return,
            _ => {}
        }
        // All else is about the invoice, and shows it.
        self.finish_glide();
        self.close_page();
        if action == Action::Open {
            return self.leave(After::Open(None));
        }
        let Some(showing) = self.with_document(|d| d.showing) else { return };
        if is_seen_in_document(action) {
            self.uncover();
        }
        let in_text = |command: Command| {
            self.show_xml();
            self.command(&command);
            self.ui.invoke_focus_text();
        };
        match action {
            Action::Close => self.leave(After::Close),
            Action::CloseTab => self.close_tab(),
            Action::ConvertToCii => self.convert(Syntax::Cii),
            Action::ConvertToUbl => self.convert(Syntax::Ubl),
            Action::ConvertToFacturx => self.convert_to_pdf(false),
            Action::ConvertToXrechnung => self.convert_to_pdf(true),
            Action::Anonymize => self.anonymize(),
            Action::LookUpSeller => self.look_up_party(Party::Seller),
            Action::LookUpBuyer => self.look_up_party(Party::Buyer),
            Action::LookUpSelection => {
                if let Some(text) = self.selection_to_look_up() {
                    self.ask_peppol_for(&text);
                }
            }
            Action::Save => match self.with_document(|d| (d.id(), d.is_changed())) {
                Some((id, true)) => self.save(id),
                Some(_) => self.ui.set_status(self.language().text("there.are.no.unsaved.changes").into()),
                None => {}
            },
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
                self.resize_text(by);
            }
            Action::Undo => in_text(Command::Undo),
            Action::Redo => in_text(Command::Redo),
            Action::Cut => in_text(Command::Cut),
            Action::Copy => in_text(Command::Copy),
            Action::Paste => in_text(Command::Paste),
            Action::SelectAll => in_text(Command::SelectAll),
            Action::Fold | Action::Unfold => self.act(|d, font| {
                let buffer = &mut d.view.buffer;
                let row = buffer.row_at(buffer.caret());
                if action == Action::Unfold {
                    buffer.unfold(row);
                } else {
                    buffer.fold_at_caret();
                }
                d.view.show_caret(font);
            }),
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
            Action::ValidateAuto => self.validate_by(ValidationProfile::Default),
            Action::ValidateFrance => self.validate_by(ValidationProfile::FranceCtc),
            Action::RuleSet => {
                self.ui.set_drawer_open(true);
                self.ui.invoke_ask_version();
            }
            Action::PrettyPrint => {
                self.show_xml();
                self.format();
            }
            Action::CopyXml => {
                if let Some(text) = self.with_document(|d| d.view.buffer.text().to_string()) {
                    self.copied(&text, self.language().text("xml.copied.to.the.clipboard").into());
                }
            }
            Action::CopyReport => self.copy_report(),
            Action::MaximizeResults => self.ui.set_results_maximized(!self.ui.get_results_maximized()),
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
            // Done above.
            _ => {}
        }
    }

    /// Validates by the rules chosen in a menu, and by them from now on.
    pub fn validate_by(self: &Rc<Self>, profile: ValidationProfile) {
        self.state.borrow_mut().session.set_rules(Rules { profile, ..Rules::default() });
        self.validate(true);
    }

    fn gutter_tip(&self, view: i32, y: f32) {
        let state = self.state.borrow();
        let is_text = usize::try_from(view).is_ok_and(|view| state.painter.is_text(view));
        let tip = state.session.document().filter(|_| is_text).and_then(|d| tip_of_row(self.language(), d, y));
        self.ui.set_gutter_tip(tip.unwrap_or_default().into());
    }

    /// Whether the row there has an arrow that folds or unfolds it. The window asks while the pointer moves.
    fn folds_at(&self, y: f32) -> bool {
        let Ok(mut state) = self.state.try_borrow_mut() else { return false };
        state.session.document_mut().is_some_and(|d| {
            let r = d.view.row_of_pointer(y);
            d.view.buffer.folded(r) || d.view.buffer.foldable(r)
        })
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
            // The most serious finding of the row.
            d.view.buffer.marks_on(r).iter().min_by_key(|m| (m.level != fakt_editor::Level::Error, m.id)).map(|m| m.id)
        });
        match finding.flatten() {
            Some(i) => self.show_finding(Some(i)),
            None => self.refresh(),
        }
    }
}

/// So many findings of a row are told beside its number.
const MOST_IN_TIP: usize = 4;

/// What was found on the row, the way Java tells it.
fn tip_of_row(lang: Language, d: &Document, y: f32) -> Option<String> {
    let buffer = &d.view.buffer;
    let row = d.view.row_of_pointer(y);
    let (marks, findings) = (buffer.marks_on(row), d.findings()?);
    if marks.is_empty() {
        return None;
    }
    let line = buffer.line_of_row(row).to_string();
    let mut told = vec![lang.format(if d.check() == Check::Current { "line.format" } else { "line.stale" }, &[&line])];
    let mut ids: Vec<usize> = marks.iter().map(|m| m.id).collect();
    ids.sort_unstable();
    told.extend(ids.iter().take(MOST_IN_TIP).filter_map(|i| Some(lang.format("label.value", &[&findings.issue(*i).code, &findings.items.get(*i)?.message]))));
    if ids.len() > MOST_IN_TIP {
        told.push(lang.format("and.more", &[&(ids.len() - MOST_IN_TIP).to_string()]));
    }
    Some(told.join("\n"))
}

/// What the button calls the rules.
pub fn rules_name(profile: ValidationProfile) -> &'static str {
    if profile == ValidationProfile::FranceCtc { "France CTC" } else { "Auto" }
}

/// What the user could not see the effect of behind the lookup panel, which takes the invoice's place in a
/// narrow window.
fn is_seen_in_document(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        ShowPdf
            | ShowXml
            | ShowVisual
            | NextView
            | PreviousView
            | NextPage
            | PreviousPage
            | ZoomIn
            | ZoomOut
            | ZoomReset
            | Undo
            | Redo
            | Cut
            | Copy
            | Paste
            | SelectAll
            | Fold
            | Unfold
            | FoldAll
            | UnfoldAll
            | PrettyPrint
            | Find
            | Replace
            | FindNext
            | FindPrevious
            | NextFinding
            | PreviousFinding
    )
}

/// A test program must not touch what the user's own app keeps.
fn settings_folder() -> Option<PathBuf> {
    if cfg!(feature = "drive") { std::env::var_os("FAKT_UTILS_SETTINGS").map(PathBuf::from) } else { settings::folder() }
}
