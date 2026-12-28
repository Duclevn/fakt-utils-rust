//! What a key does. A user interface translates its own key names to [`Key`]; which modifiers mean a
//! shortcut and which only helped to type a character is decided here, once, for every keyboard.

/// A key as the user interface names it, or the text it typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key<'a> {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Insert,
    Enter,
    Tab,
    /// What the keyboard layout made of the keys: a letter, `@` with AltGr, `ê` after a dead key.
    Text(&'a str),
}

/// `control` is the key of the platform's shortcuts: Command on a Mac.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Mods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp,
    PageDown,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Move {
        motion: Motion,
        select: bool,
    },
    /// Text typed on the keyboard.
    Type(String),
    Backspace {
        word: bool,
    },
    Delete {
        word: bool,
    },
    /// A new line, indented like the one it leaves.
    Enter,
    Indent,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Fold,
    Unfold,
}

/// The command of a key in the text, or nothing when the key is not the text's own.
pub fn command(key: Key, mods: Mods) -> Option<Command> {
    let Mods { control, alt, shift } = mods;
    // On a Mac, Option goes by words; elsewhere Ctrl does.
    let word = if cfg!(target_os = "macos") { alt } else { control };
    let go = |motion| Some(Command::Move { motion, select: shift });
    match key {
        Key::Left => go(if word { Motion::WordLeft } else { Motion::Left }),
        Key::Right => go(if word { Motion::WordRight } else { Motion::Right }),
        Key::Up => go(Motion::Up),
        Key::Down => go(Motion::Down),
        Key::PageUp => go(Motion::PageUp),
        Key::PageDown => go(Motion::PageDown),
        Key::Home => go(if control { Motion::TextStart } else { Motion::LineStart }),
        Key::End => go(if control { Motion::TextEnd } else { Motion::LineEnd }),
        Key::Backspace => Some(Command::Backspace { word }),
        Key::Delete if shift => Some(Command::Cut),
        Key::Delete => Some(Command::Delete { word }),
        Key::Insert if control => Some(Command::Copy),
        Key::Insert => shift.then_some(Command::Paste),
        Key::Enter => Some(Command::Enter),
        // Shift+Tab leaves the text, so that the keyboard can get out of it.
        Key::Tab => (!control && !shift).then_some(Command::Indent),
        Key::Text(text) => typed(text, control, alt, shift),
    }
}

fn typed(text: &str, control: bool, alt: bool, shift: bool) -> Option<Command> {
    if control && !alt {
        // Several layouts give `{` for Shift+`[`, and capital letters for Shift.
        return match text.to_lowercase().as_str() {
            "a" => Some(Command::SelectAll),
            "c" => Some(Command::Copy),
            "x" => Some(Command::Cut),
            "v" => Some(Command::Paste),
            "z" if shift => Some(Command::Redo),
            "z" => Some(Command::Undo),
            "y" => Some(Command::Redo),
            "[" | "{" if shift => Some(Command::Fold),
            "]" | "}" if shift => Some(Command::Unfold),
            _ => None,
        };
    }
    // Alt alone belongs to the menus, except on a Mac, where Option types characters. Ctrl with Alt is AltGr
    // on Windows: whatever it typed is text.
    if alt && !control && !cfg!(target_os = "macos") {
        return None;
    }
    // Control characters and the private characters toolkits use as names of keys are not text.
    let text_only = !text.is_empty() && !text.chars().any(|c| c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c));
    text_only.then(|| Command::Type(text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { control: false, alt: false, shift: false };
    const CTRL: Mods = Mods { control: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const ALTGR: Mods = Mods { control: true, alt: true, shift: false };

    fn types(text: &str, mods: Mods) -> bool {
        command(Key::Text(text), mods) == Some(Command::Type(text.to_string()))
    }

    #[test]
    fn characters_of_european_keyboards_are_text() {
        // Dead keys give the letter whole, or the sign and the letter when they do not go together.
        for text in ["ê", "ñ", "Ü", "^", "´", "^x", "'s", "ß", "€", "\u{1e9e}"] {
            assert!(types(text, NONE), "{text}");
            assert!(types(text, Mods { shift: true, ..NONE }), "{text}");
        }
        // AltGr comes as Ctrl+Alt on Windows, or with no modifier at all. None of these is a shortcut.
        for text in ["@", "€", "{", "}", "[", "]", "\\", "|", "~", "#", "ą", "ż", "ć", "v", "x", "z", "a"] {
            assert!(types(text, ALTGR), "AltGr {text}");
            assert!(types(text, NONE), "{text}");
        }
    }

    #[test]
    fn shortcuts_type_nothing() {
        assert_eq!(command(Key::Text("c"), CTRL), Some(Command::Copy));
        assert_eq!(command(Key::Text("Z"), Mods { shift: true, ..CTRL }), Some(Command::Redo));
        assert_eq!(command(Key::Text("{"), Mods { shift: true, ..CTRL }), Some(Command::Fold));
        assert_eq!(command(Key::Text("q"), CTRL), None);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(command(Key::Text("f"), ALT), None);
        assert_eq!(command(Key::Text("\u{1b}"), NONE), None);
        assert_eq!(command(Key::Text("\u{f70b}"), NONE), None, "a key's name is not text");
        assert_eq!(command(Key::Tab, Mods { shift: true, ..NONE }), None);
    }
}
