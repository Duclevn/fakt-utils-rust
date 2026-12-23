//! Drives the running app from a test program: one command a line on standard input, one answer a line on
//! standard output. Keys take the way of the window's own, and times are to the end of drawing.

use crate::app::App;
use crate::files::Question;
use crate::{Action, AppWindow, Dialog, Pages};
use fakt_app::{Kind, Showing};
use slint::platform::{Key, WindowEvent};
use slint::winit_030::winit::event::{ElementState, Ime, WindowEvent as WinitEvent};
use slint::{ComponentHandle, Model, SharedString};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

thread_local! {
    static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
    static KEY_AT: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static TIMES: RefCell<Vec<f64>> = const { RefCell::new(vec![]) };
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
                    run(&app, line.trim_end());
                }
            });
        }
        // The test program is gone.
        let _ = slint::invoke_from_event_loop(|| drop(slint::quit_event_loop()));
    });
    slint::Timer::single_shot(Duration::from_millis(300), || say("up"));
}

/// Called for every event of the window, before the app looks at it.
pub fn seen(event: &WinitEvent) {
    match event {
        WinitEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
            say(&format!("[key {:?} text {:?}]", event.logical_key, event.text));
            KEY_AT.set(Some(Instant::now()));
        }
        WinitEvent::Ime(ime @ (Ime::Preedit(..) | Ime::Commit(_))) => say(&format!("[{ime:?}]")),
        WinitEvent::RedrawRequested => {
            // Slint draws right after this; what is queued now runs once it has.
            if let Some(at) = KEY_AT.take() {
                let _ = slint::invoke_from_event_loop(move || TIMES.with_borrow_mut(|t| t.push(at.elapsed().as_secs_f64() * 1000.)));
            }
        }
        _ => {}
    }
}

fn times() -> String {
    TIMES.with_borrow_mut(|t| {
        if t.is_empty() {
            return "none".into();
        }
        t.sort_by(f64::total_cmp);
        let n = t.len();
        let text = format!("{n} times: median {:.1} ms, p95 {:.1} ms, max {:.1} ms", t[n / 2], t[(n * 95 / 100).min(n - 1)], t[n - 1]);
        t.clear();
        text
    })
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
            "bytes={} rows={} shown={} caret=[{near}] selected={:?} marks={} composing={} path={}",
            b.text().len(),
            b.row_count(),
            b.visible_rows(),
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
        };
        (ui.global::<Pages>().get_tiles().row_count(), state.pages.pixels(), state.pages.is_done(), question)
    };
    let pages = ui.global::<Pages>();
    let text = format!(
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
            _ => return say("?"),
        }),
        "answer" => ui.invoke_answer(match rest {
            "yes" => crate::Answer::Yes,
            "no" => crate::Answer::No,
            _ => crate::Answer::Cancel,
        }),
        "about-closed" => ui.set_dialog(Dialog::None),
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
            ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        }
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
        "drawer" => ui.set_drawer_open(rest == "open"),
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
        "text" => return say(&app.with_document(|d| format!("{:?}", d.view.buffer.text())).unwrap_or_default()),
        "sizes" => {
            return say(&format!("scale {} window {:?} text {} x {} line {}", ui.window().scale_factor(), ui.window().size(), ui.get_text_width(), ui.get_text_height(), ui.get_line_height()));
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
