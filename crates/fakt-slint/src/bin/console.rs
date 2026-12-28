//! `fakt-utils-editor.com`, only for Windows. A shell does not wait for a program with a window, nor take its exit
//! code. `.com` comes before `.exe` where the ending is left out, so `fakt-utils-editor validate invoice.xml` starts
//! this one, which runs the app beside it and waits for a command to end.

#[path = "../command.rs"]
mod command;

use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let is_command = command::is_command(arguments.first().map(|a| a.as_os_str()));
    let started = std::env::current_exe().and_then(|own| {
        let mut app = Command::new(own.with_extension("exe"));
        app.args(&arguments);
        if is_command {
            return app.status().map(|ended| ended.code().unwrap_or(2));
        }
        app.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| 0)
    });
    match started {
        // A fault of Windows, such as 0xC0000005, does not fit.
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(2)),
        Err(e) => {
            eprintln!("Could not start fakt-utils-editor.exe: {e}");
            ExitCode::from(2)
        }
    }
}
