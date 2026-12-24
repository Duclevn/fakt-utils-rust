//! Slint's keys as the editor's, the app's own shortcuts, and a repair for dead keys.

use crate::Action;
use fakt_editor::{Key, Mods};
use slint::platform::Key as SlintKey;
use slint::winit_030::winit::keyboard::{Key as WinitKey, NamedKey};

fn is(text: &str, key: SlintKey) -> bool {
    let mut buffer = [0; 4];
    text == char::from(key).encode_utf8(&mut buffer)
}

/// The key of an event that went to the text.
pub fn editor_key(text: &str) -> Key<'_> {
    const NAMED: [(SlintKey, Key<'static>); 14] = [
        (SlintKey::LeftArrow, Key::Left),
        (SlintKey::RightArrow, Key::Right),
        (SlintKey::UpArrow, Key::Up),
        (SlintKey::DownArrow, Key::Down),
        (SlintKey::Home, Key::Home),
        (SlintKey::End, Key::End),
        (SlintKey::PageUp, Key::PageUp),
        (SlintKey::PageDown, Key::PageDown),
        (SlintKey::Backspace, Key::Backspace),
        (SlintKey::Delete, Key::Delete),
        (SlintKey::Insert, Key::Insert),
        (SlintKey::Return, Key::Enter),
        (SlintKey::Tab, Key::Tab),
        // Shift+Tab has a name of its own; the editor leaves it alone all the same.
        (SlintKey::Backtab, Key::Text("")),
    ];
    NAMED.iter().find(|(name, _)| is(text, *name)).map_or(Key::Text(text), |(_, key)| *key)
}

/// The app's shortcuts, wherever the focus is.
pub fn shortcut(text: &str, mods: Mods) -> Option<Action> {
    let Mods { control, alt, shift } = mods;
    if !control && !alt {
        return [
            (SlintKey::F5, Action::Validate, Action::Validate),
            (SlintKey::F8, Action::NextFinding, Action::PreviousFinding),
            (SlintKey::F3, Action::FindNext, Action::FindPrevious),
        ]
        .into_iter()
        .find(|(key, ..)| is(text, *key))
        .map(|(_, plain, shifted)| if shift { shifted } else { plain });
    }
    // Ctrl with Alt is AltGr on Windows: that types a character.
    if !control || alt {
        return None;
    }
    if is(text, SlintKey::Tab) || is(text, SlintKey::Backtab) {
        return Some(if shift { Action::PreviousView } else { Action::NextView });
    }
    if is(text, SlintKey::Return) {
        return Some(Action::Validate);
    }
    Some(match text.to_lowercase().as_str() {
        "o" => Action::Open,
        "s" if shift => Action::SaveAs,
        "s" => Action::Save,
        "p" if shift => Action::Palette,
        "p" => Action::Print,
        "n" => Action::NewTestInvoice,
        "l" => Action::Lookup,
        "w" => Action::CloseTab,
        "q" => Action::Quit,
        "f" => Action::Find,
        "h" => Action::Replace,
        // Where `+` needs Shift, `=` is on the same key.
        "+" | "=" => Action::Larger,
        "-" | "_" => Action::Smaller,
        "0" => Action::UsualSize,
        // The system says what the key types with Shift; which that is differs.
        "[" | "{" if shift => Action::Fold,
        "]" | "}" if shift => Action::Unfold,
        _ => return None,
    })
}

/// What a pressed key really typed, when Slint would insert something else.
///
/// Slint takes a key's name or its character. After a dead key those can miss part of what was typed: the
/// accent before Space (`^` on a French keyboard, `'` on US International) would become a blank, and of an
/// accent with a letter it does not go with (`'s`) only the letter would be left.
pub fn typed_instead<'a>(key: &WinitKey, text: Option<&'a str>) -> Option<&'a str> {
    let text = text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control))?;
    let slint_takes = match key {
        WinitKey::Character(c) => c.as_str(),
        WinitKey::Named(NamedKey::Space) => " ",
        // Enter, Tab and the like; and keys that only start a character.
        WinitKey::Named(_) | WinitKey::Dead(_) => return None,
        WinitKey::Unidentified(_) => return None,
    };
    (slint_takes != text).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { control: false, alt: false, shift: false };
    const CTRL: Mods = Mods { control: true, alt: false, shift: false };

    #[test]
    fn dead_keys_type_what_the_keyboard_says() {
        let character = |c: &str| WinitKey::Character(c.into());
        let space = WinitKey::Named(NamedKey::Space);
        for accent in ["^", "'", "\"", "´", "`", "~", "¨"] {
            assert_eq!(typed_instead(&space, Some(accent)), Some(accent));
        }
        assert_eq!(typed_instead(&character("s"), Some("'s")), Some("'s"));
        assert_eq!(typed_instead(&character("^"), Some("^^")), Some("^^"));
        // Everything Slint gets right is left to it.
        assert_eq!(typed_instead(&space, Some(" ")), None);
        for c in ["a", "ê", "ñ", "@", "€", "ß"] {
            assert_eq!(typed_instead(&character(c), Some(c)), None);
        }
        assert_eq!(typed_instead(&WinitKey::Dead(Some('^')), None), None);
        assert_eq!(typed_instead(&character("a"), Some("\u{1}")), None, "Ctrl+A");
        assert_eq!(typed_instead(&character("a"), None), None);
        assert_eq!(typed_instead(&WinitKey::Named(NamedKey::Enter), Some("\r")), None);
        assert_eq!(typed_instead(&WinitKey::Named(NamedKey::ArrowLeft), Some("4")), None);
    }

    #[test]
    fn altgr_is_no_shortcut() {
        let altgr = Mods { control: true, alt: true, shift: false };
        for c in ["o", "s", "w", "q", "f", "h", "+", "-", "0", "ó", "ś"] {
            assert_eq!(shortcut(c, altgr), None);
            assert_eq!(shortcut(c, NONE), None);
        }
        assert_eq!(shortcut("S", Mods { shift: true, ..CTRL }), Some(Action::SaveAs));
        assert_eq!(shortcut("o", CTRL), Some(Action::Open));
        assert_eq!(shortcut("P", Mods { shift: true, ..CTRL }), Some(Action::Palette));
        assert_eq!(["{", "]"].map(|c| shortcut(c, Mods { shift: true, ..CTRL })), [Action::Fold, Action::Unfold].map(Some));
        assert_eq!(["+", "-", "0", "["].map(|c| shortcut(c, CTRL)), [Some(Action::Larger), Some(Action::Smaller), Some(Action::UsualSize), None]);
        assert_eq!(["p", "n", "l", "w"].map(|c| shortcut(c, CTRL)), [Action::Print, Action::NewTestInvoice, Action::Lookup, Action::CloseTab].map(Some));
        let f8: String = char::from(SlintKey::F8).into();
        assert_eq!(shortcut(&f8, NONE), Some(Action::NextFinding));
        assert_eq!(shortcut(&f8, Mods { shift: true, ..NONE }), Some(Action::PreviousFinding));
    }

    #[test]
    fn named_keys_are_not_text() {
        let text: String = char::from(SlintKey::UpArrow).into();
        assert_eq!(editor_key(&text), Key::Up);
        assert_eq!(editor_key("ü"), Key::Text("ü"));
        let enter: String = char::from(SlintKey::Return).into();
        assert_eq!(editor_key(&enter), Key::Enter);
    }
}
