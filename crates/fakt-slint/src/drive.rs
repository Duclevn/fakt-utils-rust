//! Drives the running app from a test program: one command a line on standard input, one answer a line on
//! standard output. Keys take the way of the window's own, and times are to the end of drawing.

use crate::app::App;
use crate::files::Question;
use crate::{Action, AppWindow, Pages};
use fakt_app::{Kind, Showing};
use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::{Key, WindowEvent};
use slint::winit_030::winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent as WinitEvent};
use slint::{ComponentHandle, Model, SharedString};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

thread_local! {
    static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
    static KEY_AT: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static TIMES: RefCell<Vec<f64>> = const { RefCell::new(vec![]) };
    /// When each frame began, and how long it took to draw.
    static FRAMES: RefCell<Vec<(Instant, f64)>> = const { RefCell::new(vec![]) };
    static TIMER: slint::Timer = slint::Timer::default();
}

pub fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", text.replace('\r', "\\r"));
    let _ = out.flush();
}

pub fn start(app: &Rc<App>) {
    APP.set(Rc::downgrade(app));
    let ui = app.ui.as_weak();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = ui.upgrade_in_event_loop(move |_| {
                if let Some(app) = APP.with_borrow(Weak::upgrade) {
                    run(&app, line.trim_end_matches('\r'));
                }
            });
        }
        // The test program is gone.
        let _ = slint::invoke_from_event_loop(|| drop(slint::quit_event_loop()));
    });
    slint::Timer::single_shot(Duration::from_millis(300), || {
        allow_motion();
        say("up");
    });
}

/// Slint too asks the system whether things may move, at the start and whenever the window gets the keyboard.
fn allow_motion() {
    if std::env::var("FAKT_UTILS_STILL").is_ok_and(|still| still == "0")
        && let Ok(slint) = slint::private_unstable_api::ensure_context()
    {
        slint.set_motion_preference(Default::default());
    }
}

/// Called for every event of the window, before the app looks at it.
pub fn seen(event: &WinitEvent) {
    match event {
        WinitEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
            say(&format!("[key {:?} text {:?}]", event.logical_key, event.text));
            KEY_AT.set(Some(Instant::now()));
        }
        WinitEvent::Focused(true) => drop(slint::invoke_from_event_loop(allow_motion)),
        WinitEvent::Ime(ime @ (Ime::Preedit(..) | Ime::Commit(_))) => say(&format!("[{ime:?}]")),
        WinitEvent::RedrawRequested => {
            // Slint draws right after this; what is queued now runs once it has.
            let began = Instant::now();
            let _ = slint::invoke_from_event_loop(move || FRAMES.with_borrow_mut(|f| f.push((began, began.elapsed().as_secs_f64() * 1000.))));
            if let Some(at) = KEY_AT.take() {
                let _ = slint::invoke_from_event_loop(move || TIMES.with_borrow_mut(|t| t.push(at.elapsed().as_secs_f64() * 1000.)));
            }
        }
        _ => {}
    }
}

fn times() -> String {
    summary(TIMES.take())
}

fn summary(mut t: Vec<f64>) -> String {
    if t.is_empty() {
        return "none".into();
    }
    t.sort_by(f64::total_cmp);
    let n = t.len();
    format!("{n} times: median {:.1} ms, p95 {:.1} ms, max {:.1} ms", t[n / 2], t[(n * 95 / 100).min(n - 1)], t[n - 1])
}

/// How long the frames since the last call took, and how far apart they were.
fn frames() -> String {
    let frames = FRAMES.take();
    let apart = frames.windows(2).map(|f| (f[1].0 - f[0].0).as_secs_f64() * 1000.).collect();
    format!("frames drawn in {}; apart {}", summary(frames.into_iter().map(|f| f.1).collect()), summary(apart))
}

fn press(ui: &AppWindow, text: SharedString) {
    KEY_AT.set(Some(Instant::now()));
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text });
}

/// Does `step` every `pause` until it says it is done, then tells how long drawing took.
fn repeat(pause: u64, mut step: impl FnMut() -> bool + 'static) {
    TIMES.with_borrow_mut(Vec::clear);
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(pause), move || {
            if step() {
                TIMER.with(slint::Timer::stop);
                slint::Timer::single_shot(Duration::from_millis(100), || say(&times()));
            }
        });
    });
}

fn state(app: &App) -> String {
    let ui = &app.ui;
    let text = app.with_document(|d| {
        let b = &d.view.buffer;
        let row = b.row_at(b.caret());
        let at = b.caret() - b.row_start(row);
        let line = b.row(row);
        let cut = |mut i: usize| {
            while !line.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let near = format!("{}|{}", &line[cut(at.saturating_sub(40))..at], &line[at..cut((at + 40).min(line.len()))]);
        format!(
            "bytes={} rows={} shown={} ghosts={} caret=[{near}] selected={:?} marks={} composing={} path={}",
            b.text().len(),
            b.row_count(),
            b.visible_rows(),
            d.view.ghosts().len(),
            b.selection(),
            b.marks().len(),
            d.view.is_composing(),
            d.path().unwrap_or("".as_ref()).display()
        )
    });
    let (tiles, pixels, done, question) = {
        let state = &*app.state.borrow();
        let question = match &state.question {
            None => "none",
            Some(Question::Told) => "told",
            Some(Question::Leave(..)) => "leave",
            Some(Question::Replace(_)) => "replace",
            Some(Question::Invalid(_)) => "invalid",
            Some(Question::Signed(_)) => "signed",
            Some(Question::Repair(_)) => "repair",
            Some(Question::Busy) => "busy",
            Some(Question::Made(_)) => "made",
            Some(Question::Page(_)) => "page",
        };
        (ui.global::<Pages>().get_tiles().row_count(), state.pages.pixels(), state.pages.is_done(), question)
    };
    let pages = ui.global::<Pages>();
    let more = {
        let state = app.state.borrow();
        let tabs: Vec<String> = ui.get_tabs().iter().map(|t| format!("{}{}", t.title, if t.changed_text { "*" } else { "" })).collect();
        let look = app.look();
        format!(
            "theme={:?} snow={} zoom={} text-zoom={} language={} rules={:?} rules-chosen={:?} versions={:?} version={} sets={:?} set={} maximized={} in-list={} own-title={} moving={} page-open={:?} lookup={} palette={} menu={:?} tabs={tabs:?} tab={} drawer={} task={} looking={} searching={} details={:?}",
            look.theme,
            look.snow,
            look.zoom,
            state.painter.zoom(),
            app.language().code(),
            ui.get_rules(),
            ui.get_rules_chosen(),
            ui.get_versions().iter().collect::<Vec<_>>(),
            ui.get_version(),
            ui.get_sets().iter().collect::<Vec<_>>(),
            ui.get_set(),
            ui.get_results_maximized(),
            (ui.get_finding_row() >= 0),
            ui.get_own_title(),
            app.glide.is_on(),
            ui.get_page(),
            ui.get_lookup_open(),
            ui.get_palette_open(),
            ui.get_menu(),
            ui.get_tab(),
            ui.get_drawer_open(),
            state.session.task().is_some(),
            state.lookups.is_looking_up(),
            state.lookups.is_searching(),
            ui.get_question_details()
        )
    };
    let text = more
        + " "
        + &format!(
            "showing={:?} profile={:?} waiting={:?} status={:?} page={} count={} page-zoom={:?} message={:?} tiles={tiles} pixels={pixels} done={done} question={question} title={:?} says={:?} {}",
            ui.get_showing(),
            ui.get_profile(),
            ui.get_waiting(),
            ui.get_status(),
            pages.get_page(),
            pages.get_count(),
            pages.get_zoom(),
            pages.get_message(),
            ui.get_question_title(),
            ui.get_question_message(),
            text.unwrap_or_default()
        );
    format!(
        "document={:?} changed={} position={:?} check={:?} errors={} warnings={} findings={} selected-finding={} card={} finding-view={} find={:?} notice={:?} dialog={:?} {}",
        ui.get_document(),
        ui.get_changed_text(),
        ui.get_position(),
        ui.get_check(),
        ui.get_errors(),
        ui.get_warnings(),
        ui.get_findings().row_count(),
        ui.get_selected_finding(),
        ui.get_finding_shown(),
        ui.get_finding_view(),
        ui.get_find_status(),
        ui.get_notice(),
        ui.get_dialog(),
        text
    )
}

/// What is in the window and has a role; not what is hidden or out of the window.
fn on_screen(ui: &AppWindow) -> Vec<ElementHandle> {
    let window = ui.window().size().to_logical(ui.window().scale_factor());
    let is_seen = move |e: &ElementHandle| {
        let (at, size) = (e.absolute_position(), e.size());
        size.width > 0. && size.height > 0. && at.x + size.width > 0. && at.y + size.height > 0. && at.x < window.width && at.y < window.height
    };
    let all = ElementQuery::from_root(ui)
        .match_descendants()
        .match_predicate(|e| e.accessible_role().is_some_and(|r| r != i_slint_backend_testing::AccessibleRole::None))
        .find_all();
    // The query gives what is inside repeated parts more than once.
    let mut told_of = std::collections::HashSet::new();
    all.into_iter().filter(is_seen).filter(|e| told_of.insert(told(e))).collect()
}

/// "Button 'Save' off at 10,20 30x40"
fn told(e: &ElementHandle) -> String {
    let mut line = format!("{:?} {:?}", e.accessible_role().expect("it was asked for"), e.accessible_label().unwrap_or_default().as_str());
    if let Some(value) = e.accessible_value().filter(|v| !v.is_empty()) {
        line += &format!(" = {:?}", value.as_str());
    }
    for (is_so, word) in [
        (e.accessible_enabled() == Some(false), "off"),
        (e.accessible_checked() == Some(true), "checked"),
        (e.accessible_item_selected() == Some(true), "selected"),
        (e.accessible_expanded() == Some(true), "open"),
    ] {
        if is_so {
            line += &format!(" {word}");
        }
    }
    let (at, size) = (e.absolute_position(), e.size());
    line + &format!(" at {:.0},{:.0} {:.0}x{:.0}", at.x, at.y, size.width, size.height)
}

fn run(app: &Rc<App>, line: &str) {
    let ui = app.ui.clone_strong();
    let started = Instant::now();
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let numbers = || rest.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<f32>>();
    match command {
        "open" => app.open(rest.into()),
        // Saves to a file without the system's dialog, as if the user had chosen it there.
        "save" | "repair-to" | "unsigned-to" => {
            let kind = match command {
                "save" => Kind::Invoice,
                "repair-to" => Kind::Repaired,
                _ => Kind::Unsigned,
            };
            if let Some(id) = app.with_document(|d| d.id()) {
                app.prepare(id, kind, Some(rest.as_ref()));
            }
        }
        "visual-to" => app.save_visual_to(rest.as_ref()),
        "show" => app.show(match rest {
            "pdf" => Showing::Pdf,
            "xml" => Showing::Xml,
            _ => Showing::Visual,
        }),
        // Files dragged over the window, and dropped: their paths with | between them.
        "files-over" => say(&format!("files-over {}", app.files_over(&rest.split('|').map(Into::into).collect::<Vec<_>>()))),
        "files-out" => app.files_gone(),
        // The same by the way Windows takes, as from Explorer: 1 is a copy, 0 is refused.
        #[cfg(windows)]
        "ole-drop" | "ole-pass" => {
            let window = crate::frame::handle(&ui).expect("there is a window");
            say(&format!("{command} {:?}", crate::droptarget::drag(window, &rest.split('|').collect::<Vec<_>>(), command == "ole-drop")));
        }
        "files-drop" => say(&format!("files-drop {}", app.files_dropped(&rest.split('|').map(Into::into).collect::<Vec<_>>()))),
        "stop" => ui.invoke_stop(),
        "pages-wheel" => {
            let n = numbers();
            ui.global::<Pages>().invoke_wheel(n[0], n[1], n.get(2).is_some_and(|z| *z > 0.));
        }
        "pages-end" => ui.global::<Pages>().invoke_to_end(rest == "last"),
        "turn" => ui.global::<Pages>().invoke_turn(rest.parse().unwrap_or(1)),
        // Goes through the pages, a wheel's notch at a time.
        "pages-scroll" => {
            let mut left = rest.parse().unwrap_or(200);
            return repeat(16, move || {
                KEY_AT.set(Some(Instant::now()));
                ui.global::<Pages>().invoke_wheel(0., -90., false);
                left -= 1;
                left == 0
            });
        }
        "action" => app.do_action(match rest {
            "validate" => Action::Validate,
            "next" => Action::NextFinding,
            "previous" => Action::PreviousFinding,
            "close-finding" => Action::CloseFinding,
            "copy-finding" => Action::CopyFinding,
            "undo" => Action::Undo,
            "redo" => Action::Redo,
            "close" => Action::Close,
            "fold-all" => Action::FoldAll,
            "unfold-all" => Action::UnfoldAll,
            "find" => Action::Find,
            "replace" => Action::Replace,
            "zoom-in" => Action::ZoomIn,
            "zoom-out" => Action::ZoomOut,
            "zoom-reset" => Action::ZoomReset,
            "about" => Action::About,
            "select-all" => Action::SelectAll,
            "open" => Action::Open,
            "save" => Action::Save,
            "quit" => Action::Quit,
            "save-as" => Action::SaveAs,
            "repair" => Action::Repair,
            "print" => Action::Print,
            "next-view" => Action::NextView,
            "previous-view" => Action::PreviousView,
            "next-page" => Action::NextPage,
            "previous-page" => Action::PreviousPage,
            "close-tab" => Action::CloseTab,
            "new-test-invoice" => Action::NewTestInvoice,
            "to-cii" => Action::ConvertToCii,
            "to-ubl" => Action::ConvertToUbl,
            "to-facturx" => Action::ConvertToFacturx,
            "to-xrechnung" => Action::ConvertToXrechnung,
            "anonymize" => Action::Anonymize,
            "lookup" => Action::Lookup,
            "look-up-selection" => Action::LookUpSelection,
            "look-up-seller" => Action::LookUpSeller,
            "look-up-buyer" => Action::LookUpBuyer,
            "code-lists" => Action::CodeLists,
            "palette" => Action::Palette,
            "updates" => Action::Updates,
            "close-page" => Action::ClosePage,
            "auto" => Action::ValidateAuto,
            "france" => Action::ValidateFrance,
            "rule-set" => Action::RuleSet,
            "fold" => Action::Fold,
            "unfold" => Action::Unfold,
            "format" => Action::PrettyPrint,
            "copy-xml" => Action::CopyXml,
            "copy-report" => Action::CopyReport,
            "maximize" => Action::MaximizeResults,
            "larger" => Action::Larger,
            "smaller" => Action::Smaller,
            "usual-size" => Action::UsualSize,
            "light" => Action::Light,
            "dark" => Action::Dark,
            "dimmed" => Action::Dimmed,
            "christmas" => Action::Christmas,
            "snow" => Action::FallingSnow,
            "en" => Action::English,
            "fr" => Action::French,
            "de" => Action::German,
            "es" => Action::Spanish,
            "nl" => Action::Dutch,
            _ => return say("?"),
        }),
        "answer" => ui.invoke_answer(match rest {
            "yes" => crate::Answer::Yes,
            "no" => crate::Answer::No,
            _ => crate::Answer::Cancel,
        }),
        // What the user would choose in the system's dialog.
        "facturx-to" | "xrechnung-to" => {
            if let Some(id) = app.with_document(|d| d.id()) {
                app.convert_to_pdf_as(id, command == "xrechnung-to", rest.as_ref());
            }
        }
        "anonymize-to" => {
            if let Some(id) = app.with_document(|d| d.id()) {
                app.anonymize_as(id, rest.ends_with(".pdf"), rest.as_ref());
            }
        }
        "create-to" => app.create_test_invoice_as(rest.as_ref()),
        // Clicks what a screen reader calls so; "2 Name" is the second one of them.
        "tap" | "right-tap" => {
            let (n, label) = match rest.split_once(' ') {
                Some((n, label)) if n.parse::<usize>().is_ok() => (n.parse().unwrap_or(1), label),
                _ => (1, rest),
            };
            let label = label.to_string();
            let found: Vec<_> = on_screen(&ui).into_iter().filter(|e| e.accessible_label().is_some_and(|l| l == label.as_str())).collect();
            let Some(e) = found.get(n - 1) else { return say(&format!("no {rest:?}")) };
            let button = if command == "tap" { slint::platform::PointerEventButton::Left } else { slint::platform::PointerEventButton::Right };
            let (at, size) = (e.absolute_position(), e.size());
            let position = slint::LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.);
            app.point_at(position.x, position.y);
            app.pressed();
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        }
        // All a screen reader would find, a line for each, in one line of output.
        "read" => {
            let filter = rest.to_lowercase();
            let lines: Vec<String> = on_screen(&ui).iter().map(told).filter(|l| l.to_lowercase().contains(&filter)).collect();
            return say(&format!("read {lines:?}"));
        }
        "fault" => app.guarded(|| panic!("a fault for a test")),
        "alt-f4" => ui.window().dispatch_event(WindowEvent::CloseRequested),
        // Letters, one every 50 ms.
        "type" => {
            let mut letters: Vec<char> = rest.chars().rev().collect();
            return repeat(50, move || match letters.pop() {
                Some(c) => {
                    press(&ui, c.into());
                    false
                }
                None => true,
            });
        }
        "times" => return say(&times()),
        "frames" => return say(&frames()),
        "key" => {
            let mut held: Vec<SharedString> = vec![];
            for part in rest.split('+') {
                let key = match part {
                    "ctrl" => Key::Control,
                    "shift" => Key::Shift,
                    "alt" => Key::Alt,
                    "up" => Key::UpArrow,
                    "down" => Key::DownArrow,
                    "left" => Key::LeftArrow,
                    "right" => Key::RightArrow,
                    "home" => Key::Home,
                    "end" => Key::End,
                    "pgup" => Key::PageUp,
                    "pgdn" => Key::PageDown,
                    "back" => Key::Backspace,
                    "del" => Key::Delete,
                    "enter" => Key::Return,
                    "tab" => Key::Tab,
                    "esc" => Key::Escape,
                    "f3" => Key::F3,
                    "f5" => Key::F5,
                    "f8" => Key::F8,
                    "f10" => Key::F10,
                    other => {
                        press(&ui, other.into());
                        continue;
                    }
                };
                if matches!(key, Key::Control | Key::Shift | Key::Alt) {
                    ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
                    held.push(key.into());
                } else {
                    press(&ui, key.into());
                }
            }
            for text in held {
                ui.window().dispatch_event(WindowEvent::KeyReleased { text });
            }
        }
        // Goes through every row, a wheel's notch at a time.
        "scroll" => {
            let mut left = 200;
            return repeat(16, move || {
                KEY_AT.set(Some(Instant::now()));
                ui.invoke_wheel(0., -90.);
                left -= 1;
                left == 0
            });
        }
        "wheel" => ui.invoke_wheel(0., rest.parse().unwrap_or(0.)),
        // Turns the wheel over a place by so many notches, down when negative; parts of one are a touchpad's.
        "turn-wheel" => {
            let n = numbers();
            app.point_at(n[0], n[1]);
            app.wheel(&MouseScrollDelta::LineDelta(0., n[2]));
        }
        "press" => {
            let n = numbers();
            ui.invoke_press(n[0], n[1], false);
            ui.invoke_release();
        }
        "drag" => {
            let n = numbers();
            ui.invoke_press(n[0], n[1], false);
            ui.invoke_drag(n[2], n[3]);
            ui.invoke_release();
        }
        // The pointer itself, in the window's own coordinates.
        "click" => {
            let n = numbers();
            let (position, button) = (slint::LogicalPosition::new(n[0], n[1]), slint::platform::PointerEventButton::Left);
            app.point_at(position.x, position.y);
            app.pressed();
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        }
        // Presses there and lets go later.
        "down" | "up" => {
            let n = numbers();
            let (position, button) = (slint::LogicalPosition::new(n[0], n[1]), slint::platform::PointerEventButton::Left);
            app.point_at(position.x, position.y);
            if command == "down" {
                app.pressed();
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
            } else {
                ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
            }
        }
        // Moves the pointer, and tells what a row of the text then says beside its number.
        "hover" => {
            let n = numbers();
            app.point_at(n[0], n[1]);
            ui.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(n[0], n[1]) });
        }
        // Whether the window shows the pointer of a program that is busy.
        #[cfg(windows)]
        "cursor" => {
            use windows::Win32::UI::WindowsAndMessaging::{GetCursor, IDC_WAIT, LoadCursorW};
            let is_wait = unsafe { LoadCursorW(None, IDC_WAIT).is_ok_and(|wait| wait == GetCursor()) };
            return say(&format!("cursor: {}", if is_wait { "wait" } else { "other" }));
        }
        "tip" => return say(&format!("tip {:?}", ui.get_gutter_tip().as_str())),
        "gutter" => {
            let n = numbers();
            ui.invoke_gutter_press(n[0], n[1] > 0.);
        }
        "goto" => {
            app.with_document(|d| {
                let row = d.view.buffer.row_of_line(rest.parse().unwrap_or(1));
                let end = d.view.buffer.row_range(row).end;
                d.view.buffer.set_caret(end, false);
            });
            press(&ui, Key::LeftArrow.into());
            press(&ui, Key::RightArrow.into());
        }
        "find" => {
            ui.set_find_what(rest.into());
            ui.invoke_find_edited();
        }
        "replace-all" => {
            ui.set_find_with(rest.into());
            ui.invoke_find_replace(true);
        }
        "choose" => ui.invoke_choose_finding(rest.parse().unwrap_or(0)),
        "version" => ui.invoke_choose_version(rest.parse().unwrap_or(0)),
        "set" => ui.invoke_choose_set(rest.parse().unwrap_or(0)),
        "focused" => {
            app.christmas.set_focused(rest == "yes");
            app.decorate();
        }
        "drawer" => ui.set_drawer_open(rest == "open"),
        // Where the text is, and a menu's entries with their keys and why they cannot be used.
        "top" => return say(&format!("top {:.1}", ui.get_first() as f32 * ui.get_line_height() + ui.get_shift())),
        "menu" => {
            let entries: Vec<String> = ui
                .get_menu_entries()
                .iter()
                .map(|e| format!("{}{}{}", e.text, if e.enabled { "" } else { " [off]" }, if e.marked { " [x]" } else { "" }))
                .collect();
            return say(&format!("menu {:?} {entries:?}", ui.get_menu()));
        }
        #[cfg(windows)]
        "dpi" => crate::frame::tell_dpi(&ui, rest.parse().unwrap_or(96)),
        "size" => {
            let n = numbers();
            ui.window().set_size(slint::LogicalSize::new(n[0], n[1]));
        }
        "focus" => ui.invoke_focus_text(),
        // Blocks the window, so that messages sent to it meanwhile wait together.
        "hold" => {
            say("holding");
            std::thread::sleep(Duration::from_millis(rest.parse().unwrap_or(0)));
        }
        "state" => return say(&state(app)),
        "clipboard" => return say(&format!("{:?}", crate::clipboard::paste(ui.window()).unwrap_or_default())),
        // `\r` and `\n` in it stand for line ends.
        "clipboard-set" => crate::clipboard::system::write(ui.window(), &rest.replace("\\r", "\r").replace("\\n", "\n")),
        "text" => return say(&app.with_document(|d| format!("{:?}", d.view.buffer.text())).unwrap_or_default()),
        "sizes" => {
            return say(&format!(
                "scale {} window {:?} text {} x {} line {}",
                ui.window().scale_factor(),
                ui.window().size(),
                ui.get_text_width(),
                ui.get_text_height(),
                ui.get_line_height()
            ));
        }
        "shot" => match ui.window().take_snapshot() {
            Ok(shot) => {
                let mut out = format!("P6 {} {} 255\n", shot.width(), shot.height()).into_bytes();
                out.extend(shot.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]));
                if let Err(e) = std::fs::write(rest, out) {
                    return say(&e.to_string());
                }
            }
            Err(e) => return say(&e.to_string()),
        },
        "quit" => drop(slint::quit_event_loop()),
        _ => return say("?"),
    }
    say(&format!("{command}: {:.1} ms", started.elapsed().as_secs_f64() * 1000.));
}
