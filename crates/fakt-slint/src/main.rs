//! Fakt-utils: opens an invoice as PDF or XML, shows, edits and validates it, and saves it.
//!
//! This crate only draws and passes on what the user does. The editor is `fakt-editor`, the documents,
//! files and validation are `fakt-app`, and the pages of a PDF `fakt-pages`. With a command such as `validate` it
//! opens no window and is the command line, `fakt-cli`.

// No console window beside the app; a test program needs one's output.
#![cfg_attr(all(windows, not(feature = "drive")), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;

mod about;
mod app;
mod christmas;
mod clipboard;
mod codelists;
mod command;
mod convert;
#[cfg(feature = "drive")]
mod drive;
#[cfg(windows)]
mod droptarget;
mod faults;
mod filedrop;
mod files;
mod find;
mod findings;
#[cfg(windows)]
mod frame;
mod glide;
mod keyboard;
mod look;
mod lookup;
mod menus;
mod overview;
mod pages;
mod paint;
mod palette;
mod rows;
mod smoothing;
mod start;
mod testinvoice;
mod viewer;
mod words;

slint::include_modules!();

/// The first invoice file the command line names. One that is not there is only opened, and so reported, when
/// no other is.
fn invoice_of(arguments: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let mut named = arguments.filter(|a| a.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf") || e.eq_ignore_ascii_case("xml"))).peekable();
    let first = named.peek().cloned();
    named.find(|a| a.is_file()).or(first)
}

/// The text of a command goes to the console the app was started from, if any: Windows gives a program with a window none.
/// What the caller sent to a file or another program stays there, although joining a console replaces all three handles.
fn join_console() {
    #[cfg(windows)]
    // SAFETY: only passes on this process's own standard handles. Without a console the call fails, and nothing changes.
    unsafe {
        use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
        use windows_sys::Win32::System::Console::*;
        let given = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| (which, GetStdHandle(which)));
        let given = given.map(|(which, handle)| (which, handle, GetFileType(handle) != FILE_TYPE_UNKNOWN));
        AttachConsole(ATTACH_PARENT_PROCESS);
        for (which, handle, _) in given.into_iter().filter(|g| g.2) {
            SetStdHandle(which, handle);
        }
    }
}

fn main() -> Result<ExitCode, slint::PlatformError> {
    if command::is_command(std::env::args_os().nth(1).as_deref()) {
        join_console();
        return Ok(fakt_cli::run_command_line());
    }
    faults::watch();
    fakt_app::memory::prepare();
    // The software renderer keeps memory low and does not depend on a graphics driver. SLINT_BACKEND
    // still chooses another one, for tests.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    }
    smoothing::follow_system();
    // The name of the packaged .desktop file: that is how a Linux desktop finds the app's icon and name.
    #[cfg(target_os = "linux")]
    let _ = slint::set_xdg_app_id("fakt-utils-editor");
    let app = app::App::start()?;
    #[cfg(feature = "drive")]
    drive::start(&app);
    if let Some(file) = invoice_of(std::env::args_os().skip(1).map(PathBuf::from)) {
        app.open(file);
    }
    app.run().map(|()| ExitCode::SUCCESS)
}
