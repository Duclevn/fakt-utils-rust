//! The system's clipboard, through Slint: on Wayland only the window's own connection can use it, and on
//! Linux the program that copied has to stay to hand the text over, as Slint does.

#[cfg(not(feature = "drive"))]
mod system {
    use slint::platform::Clipboard;
    use slint::private_unstable_api::re_exports::WindowInner;

    pub fn read(window: &slint::Window) -> Option<String> {
        WindowInner::from_pub(window).context().platform().clipboard_text(Clipboard::DefaultClipboard)
    }

    pub fn write(window: &slint::Window, text: &str) {
        WindowInner::from_pub(window).context().platform().set_clipboard_text(text, Clipboard::DefaultClipboard);
    }
}

/// A build that a test program drives has a clipboard of its own: the user's is never read or changed.
#[cfg(feature = "drive")]
pub mod system {
    use std::cell::RefCell;

    thread_local! {
        static TEXT: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub fn read(_: &slint::Window) -> Option<String> {
        TEXT.with_borrow(Clone::clone)
    }

    pub fn write(_: &slint::Window, text: &str) {
        TEXT.set(Some(text.to_string()));
    }
}

pub fn paste(window: &slint::Window) -> Option<String> {
    system::read(window)
}

/// Puts `text` on the clipboard. False when it did not get there: Slint does not report a failure, so the
/// text is read back. Cut must not take away what was not copied.
pub fn copy(window: &slint::Window, text: &str) -> bool {
    system::write(window, text);
    // Windows keeps line ends as \r\n, whatever was copied.
    let same = |a: &str, b: &str| a.bytes().filter(|c| *c != b'\r').eq(b.bytes().filter(|c| *c != b'\r'));
    let is_there = || paste(window).is_some_and(|there| same(&there, text));
    // Wayland's compositor announces the new text a moment later; until then the old one is read.
    is_there()
        || cfg!(target_os = "linux")
            && (0..20).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                is_there()
            })
}
