//! How the window looks: its theme, the size of its contents and its language. The user chooses them, and they
//! are kept. High contrast and reduced motion are the system's to say.

use crate::app::App;
use crate::{Action, Look as Shown, Menu, Theme as Colours};
use fakt_app::Settings;
use fakt_app::system::{self, Appearance};
use fakt_views::{Language, christmas};
use slint::platform::WindowEvent;
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, SharedString};
use std::rc::Rc;

pub const LANGUAGES: [(Language, Action); 5] = [
    (Language::En, Action::English),
    (Language::Fr, Action::French),
    (Language::De, Action::German),
    (Language::Es, Action::Spanish),
    (Language::Nl, Action::Dutch),
];

/// The smallest and the largest size of the window's contents, and of the text, in percent.
const SIZES: (u32, u32) = (80, 160);
pub const TEXT_SIZES: (u32, u32) = (75, 200);

// What the settings call these.
const THEME: &str = "theme";
const SNOW: &str = "snow";
const ZOOM: &str = "zoom";
const TEXT_ZOOM: &str = "text-zoom";
const LANGUAGE: &str = "language";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Dimmed,
    Christmas,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Light, Theme::Dark, Theme::Dimmed, Theme::Christmas];

    /// Its name in the texts and in the settings.
    pub fn key(self) -> &'static str {
        ["light", "dark", "dimmed", "christmas"][self as usize]
    }
    pub fn action(self) -> Action {
        [Action::Light, Action::Dark, Action::Dimmed, Action::Christmas][self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub theme: Theme,
    /// Snow falls in the Christmas theme.
    pub snow: bool,
    /// The size of all there is in the window, in percent.
    pub zoom: u32,
    system: Appearance,
}

impl Look {
    pub fn kept(settings: &Settings) -> Look {
        let theme = settings.value(THEME).and_then(|kept| Theme::ALL.into_iter().find(|t| t.key() == kept));
        Look { theme: theme.unwrap_or_default(), snow: settings.value(SNOW) != Some("off"), zoom: kept_size(settings, ZOOM, SIZES), system: appearance() }
    }
    pub fn christmas(&self) -> christmas::Settings {
        christmas::Settings {
            selected: self.theme == Theme::Christmas,
            high_contrast: self.system.contrast.is_some(),
            falling_snow: self.snow,
            reduced_motion: self.system.still,
        }
    }
    /// Nothing is to move.
    pub fn is_still(&self) -> bool {
        self.system.still
    }
}

fn kept_size(settings: &Settings, key: &str, (least, most): (u32, u32)) -> u32 {
    settings.value(key).and_then(|kept| kept.parse().ok()).unwrap_or(100).clamp(least, most)
}
pub fn kept_text_zoom(settings: &Settings) -> u32 {
    kept_size(settings, TEXT_ZOOM, TEXT_SIZES)
}
pub fn kept_language(settings: &Settings) -> Language {
    settings.value(LANGUAGE).and_then(Language::of).unwrap_or_default()
}

/// A test program cannot change the system's settings, so it says what they are.
fn appearance() -> Appearance {
    let told = |name: &str| std::env::var(name).ok().filter(|_| cfg!(feature = "drive"));
    let mut appearance = system::appearance();
    if let Some(colours) = told("FAKT_UTILS_CONTRAST") {
        let of = |text: &str| u32::from_str_radix(text, 16).unwrap_or_default();
        appearance.contrast = colours.split_once(',').map(|(ground, ink)| (of(ground), of(ink)));
    }
    if let Some(still) = told("FAKT_UTILS_STILL") {
        appearance.still = still == "1";
    }
    appearance
}

impl App {
    pub fn look(&self) -> Look {
        self.look.get()
    }
    fn keep(&self, key: &str, value: &str) {
        self.state.borrow_mut().settings.set_value(key, value);
    }

    /// Paints the window in its theme. High contrast goes before every theme.
    pub fn show_look(self: &Rc<Self>) {
        let look = self.look();
        let colours = self.ui.global::<Colours>();
        let of = |rgb: u32| Color::from_argb_encoded(0xff00_0000 | rgb);
        if let Some((ground, ink)) = look.system.contrast {
            colours.set_ground_of_system(of(ground));
            colours.set_ink_of_system(of(ink));
        }
        colours.set_look(match look.theme {
            _ if look.system.contrast.is_some() => Shown::Contrast,
            Theme::Light => Shown::Light,
            Theme::Dark => Shown::Dark,
            Theme::Dimmed => Shown::Dimmed,
            Theme::Christmas => Shown::Christmas,
        });
        colours.set_still(look.system.still);
        self.state.borrow_mut().painter.take_colours(&self.ui);
        #[cfg(windows)]
        crate::frame::set_border(&self.ui, look.system.contrast.is_some());
        self.decorate();
        self.refresh();
    }

    /// The user may have changed the system's settings in another window.
    pub fn look_again(self: &Rc<Self>) {
        let mut look = self.look();
        look.system = appearance();
        if look != self.look() {
            self.look.set(look);
            self.show_look();
        }
    }

    /// Why no theme can be chosen; empty when one can.
    pub fn why_no_theme(&self) -> String {
        if self.look().system.contrast.is_some() { self.language().text("high.contrast.is.on.in.windows").into() } else { String::new() }
    }

    pub fn choose_theme(self: &Rc<Self>, theme: Theme) {
        if self.look().system.contrast.is_some() {
            return;
        }
        self.look.set(Look { theme, ..self.look() });
        self.keep(THEME, theme.key());
        self.show_look();
        let lang = self.language();
        self.ui.set_status(lang.format("app.theme.is", &[lang.text(theme.key())]).into());
    }

    pub fn turn_snow(self: &Rc<Self>) {
        let look = self.look();
        self.look.set(Look { snow: !look.snow, ..look });
        self.keep(SNOW, if look.snow { "off" } else { "on" });
        self.show_look();
    }

    // The size of the contents.

    /// Larger or smaller by `by` percent; as usual without it.
    pub fn resize_contents(self: &Rc<Self>, by: i32) {
        let look = self.look();
        let zoom = if by == 0 { 100 } else { look.zoom.saturating_add_signed(by) }.clamp(SIZES.0, SIZES.1);
        self.look.set(Look { zoom, ..look });
        self.keep(ZOOM, &zoom.to_string());
        self.apply_size();
        self.ui.set_status(self.language().format("interface.zoom.format", &[&zoom.to_string()]).into());
    }

    /// Tells Slint that the display is that much finer or coarser than it is. The system tells it the display's
    /// own scale again whenever that changes, so this follows then.
    pub fn apply_size(self: &Rc<Self>) {
        let window = self.ui.window();
        let Some(scale) = window.with_winit_window(|w| w.scale_factor() as f32) else { return };
        // A test shows the app as on another display.
        #[cfg(feature = "drive")]
        let scale = std::env::var("SLINT_SCALE_FACTOR").ok().and_then(|s| s.parse().ok()).unwrap_or(scale);
        let scale_factor = scale * self.look().zoom as f32 / 100.;
        if window.scale_factor() != scale_factor {
            let size = window.size();
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
            window.dispatch_event(WindowEvent::Resized { size: size.to_logical(scale_factor) });
        }
        self.keep_room(scale_factor);
        self.bar_moved();
        self.refresh();
    }

    /// The usual size is too large for a small laptop: the window starts no larger than the screen has room for.
    pub fn fit_screen(&self) {
        #[cfg(windows)]
        crate::frame::fit_screen(&self.ui);
        #[cfg(not(windows))]
        self.ui.window().with_winit_window(|window| {
            use slint::winit_030::winit::dpi::PhysicalSize;
            let Some(screen) = window.current_monitor().map(|m| m.size()).filter(|s| s.width > 0 && s.height > 0) else { return };
            // How much of it the system's own bars and the title take, it does not tell.
            let (width, height) = (screen.width, screen.height * 9 / 10);
            let now = window.inner_size();
            if now.width > width || now.height > height {
                let _ = window.request_inner_size(PhysicalSize::new(now.width.min(width), now.height.min(height)));
            }
        });
    }

    /// The least size holds for the contents, so it is another one of the window now. Slint tells the system only
    /// about the first.
    fn keep_room(&self, scale_factor: f32) {
        let least = [712., 420.].map(|length: f32| (length * scale_factor).ceil() as u32);
        #[cfg(windows)]
        crate::frame::set_least(&self.ui, least);
        #[cfg(not(windows))]
        self.ui.window().with_winit_window(|window| {
            use slint::winit_030::winit::dpi::PhysicalSize;
            let screen = window.current_monitor().map_or(PhysicalSize::new(u32::MAX, u32::MAX), |m| m.size());
            let least = PhysicalSize::new(least[0].min(screen.width), least[1].min(screen.height));
            window.set_min_inner_size(Some(least));
            let now = window.inner_size();
            if now.width < least.width || now.height < least.height {
                let _ = window.request_inner_size(PhysicalSize::new(now.width.max(least.width), now.height.max(least.height)));
            }
        });
    }

    /// The size of the text in the editor, in percent.
    pub fn resize_text(self: &Rc<Self>, by: i32) {
        let percent = {
            let painter = &mut self.state.borrow_mut().painter;
            let percent = if by == 0 { 100 } else { painter.zoom().saturating_add_signed(by) }.clamp(TEXT_SIZES.0, TEXT_SIZES.1);
            painter.set_zoom(&self.ui, percent);
            percent
        };
        self.keep(TEXT_ZOOM, &percent.to_string());
        self.refresh();
    }

    // The language.

    pub fn language(&self) -> Language {
        self.language.get()
    }

    pub fn choose_language(self: &Rc<Self>, language: Language) {
        if language == self.language() {
            return;
        }
        self.keep(LANGUAGE, language.code());
        self.language.set(language);
        self.state.borrow_mut().session.set_language(language);
        self.show_language();
        self.ui.set_notice(SharedString::default());
        self.ui.set_status(language.text("app.language.is").into());
    }

    /// Says everything in the window anew.
    pub fn show_language(self: &Rc<Self>) {
        let language = self.language();
        // The texts of the `.slint` files. English is what they are written in, but for the names of a Mac's keys.
        let _ = slint::select_bundled_translation(if language == Language::En && !cfg!(target_os = "macos") { "" } else { language.code() });
        self.ui.set_language(language.code().to_uppercase().into());
        self.state.borrow_mut().overview.forget();
        self.show_findings();
        self.count_again();
        self.translate_lookup();
        self.translate_code_lists();
        self.translate_test_invoice();
        self.translate_about();
        self.refresh();
    }

    // The window's own frame.

    /// The bar is the window's title where the app draws that itself.
    #[cfg(windows)]
    pub fn take_title(self: &Rc<Self>) {
        self.ui.set_own_title(crate::frame::install(&self.ui));
        crate::frame::set_border(&self.ui, self.look().system.contrast.is_some());
        self.bar_moved();
    }
    #[cfg(not(windows))]
    pub fn take_title(self: &Rc<Self>) {}

    pub fn bar_moved(&self) {
        #[cfg(windows)]
        crate::frame::bar_is(&self.ui);
    }

    /// Opens a menu of the bar, as its title does.
    pub fn open_bar_menu(&self, menu: Menu) {
        self.ui.invoke_open_menu(menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_comes_back_and_nonsense_does_not() {
        let mut settings = Settings::default();
        let look = Look::kept(&settings);
        assert_eq!((look.theme, look.snow, look.zoom, kept_text_zoom(&settings), kept_language(&settings)), (Theme::Light, true, 100, 100, Language::En));
        for (key, value) in [(THEME, "christmas"), (SNOW, "off"), (ZOOM, "120"), (TEXT_ZOOM, "75"), (LANGUAGE, "nl")] {
            settings.set_value(key, value);
        }
        let look = Look::kept(&settings);
        assert_eq!((look.theme, look.snow, look.zoom, kept_text_zoom(&settings), kept_language(&settings)), (Theme::Christmas, false, 120, 75, Language::Nl));
        for (key, value) in [(THEME, "pink"), (ZOOM, "9999"), (TEXT_ZOOM, "-3"), (LANGUAGE, "xx")] {
            settings.set_value(key, value);
        }
        let look = Look::kept(&settings);
        assert_eq!((look.theme, look.zoom, kept_text_zoom(&settings), kept_language(&settings)), (Theme::Light, SIZES.1, 100, Language::En));
    }

    /// Java shows a hand over what acts like a button and the arrow over lists and fields. Slint shows the arrow
    /// where nobody thought of it, so every place that takes a click has to say which one it wants.
    #[test]
    fn every_place_to_click_says_what_the_pointer_looks_like() {
        for file in std::fs::read_dir("ui").unwrap() {
            let path = file.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            for (at, _) in source.match_indices("TouchArea {") {
                // What belongs to the area itself, without what lies inside its inner braces.
                let (mut depth, mut own) = (0, String::new());
                for c in source[at..].chars() {
                    depth += (c == '{') as i32 - (c == '}') as i32;
                    if depth == 1 && c != '{' && c != '}' {
                        own.push(c);
                    }
                    if depth == 0 && c == '}' {
                        break;
                    }
                }
                let clicks = own.contains(" clicked =>");
                assert!(!clicks || own.contains("mouse-cursor:"), "{}:{}", path.display(), source[..at].lines().count());
            }
        }
    }

    /// Every text of the `.slint` files, as the table of texts has it: "one | many" for a plural, "context =>
    /// text" for one with a context.
    fn texts() -> std::collections::BTreeSet<String> {
        let mut texts = std::collections::BTreeSet::new();
        for file in std::fs::read_dir("ui").unwrap() {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for part in source.split("@tr(").skip(1) {
                let (mut text, mut rest) = (String::new(), part);
                loop {
                    let quoted = rest.trim_start().strip_prefix('"').expect("a text comes first");
                    let end = (0..quoted.len()).find(|i| quoted.as_bytes()[*i] == b'"' && (*i == 0 || quoted.as_bytes()[i - 1] != b'\\')).unwrap();
                    text.push_str(&quoted[..end]);
                    rest = quoted[end + 1..].trim_start();
                    let Some(joint) = ["|", "=>"].into_iter().find(|j| rest.starts_with(j)) else { break };
                    text.push_str(&format!(" {joint} "));
                    rest = &rest[joint.len()..];
                }
                texts.insert(text);
            }
        }
        texts
    }

    #[test]
    fn every_text_of_the_window_is_translated() {
        let table = std::fs::read_to_string("lang/window.tsv").unwrap();
        let rows: Vec<Vec<&str>> = table.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows[0], LANGUAGES.map(|l| l.0.code()));
        let has: std::collections::BTreeSet<String> = rows[1..].iter().map(|r| r[0].to_string()).collect();
        let wanted = texts();
        assert_eq!(wanted.difference(&has).collect::<Vec<_>>(), Vec::<&String>::new(), "without a row");
        assert_eq!(has.difference(&wanted).collect::<Vec<_>>(), Vec::<&String>::new(), "no longer used");
        for row in &rows[1..] {
            let holes = |text: &str| (text.matches('{').count(), text.matches(" | ").count());
            let english = row[0].split_once(" => ").map_or(row[0], |r| r.1);
            assert!(row.len() == rows[0].len() && row[1..].iter().all(|t| !t.is_empty() && holes(t) == holes(english)), "{row:?}");
        }
    }
}
