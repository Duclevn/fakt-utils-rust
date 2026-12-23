//! The fakt-utils editor: opens an XML invoice, edits and validates it, and saves it as a new file.
//!
//! This crate only draws and passes on what the user does. The editor is `fakt-editor`, the documents,
//! files and validation are `fakt-app`.

// No console window beside the app; a test program needs one's output.
#![cfg_attr(all(windows, not(feature = "drive")), windows_subsystem = "windows")]

mod app;
mod clipboard;
#[cfg(feature = "drive")]
mod drive;
mod keyboard;
mod paint;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    fakt_app::memory::prepare();
    // The software renderer keeps memory low and does not depend on a graphics driver. SLINT_BACKEND
    // still chooses another one, for tests.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    }
    let app = app::App::start()?;
    #[cfg(feature = "drive")]
    drive::start(&app);
    if let Some(file) = std::env::args_os().nth(1) {
        app.open(file.into());
    }
    app.run()
}
