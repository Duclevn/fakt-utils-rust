//! The system's clipboard, through Slint: on Wayland only the window's own connection can use it, and on
//! Linux the program that copied has to stay to hand the text over, as Slint does.

use slint::platform::Clipboard;
use slint::private_unstable_api::re_exports::WindowInner;

pub fn paste(window: &slint::Window) -> Option<String> {
    WindowInner::from_pub(window).context().platform().clipboard_text(Clipboard::DefaultClipboard)
}

/// Puts `text` on the clipboard. False when it did not get there: Slint does not report a failure, so the
/// text is read back. Cut must not take away what was not copied.
pub fn copy(window: &slint::Window, text: &str) -> bool {
    WindowInner::from_pub(window).context().platform().set_clipboard_text(text, Clipboard::DefaultClipboard);
    // Windows keeps line ends as \r\n, whatever was copied.
    let same = |a: &str, b: &str| a.bytes().filter(|c| *c != b'\r').eq(b.bytes().filter(|c| *c != b'\r'));
    let is_there = || paste(window).is_some_and(|there| same(&there, text));
    // Wayland's compositor announces the new text a moment later; until then the old one is read.
    is_there() || cfg!(target_os = "linux") && (0..20).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        is_there()
    })
}
