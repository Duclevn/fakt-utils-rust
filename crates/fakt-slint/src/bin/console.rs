//! `fakt-utils.com`, only for Windows. A shell does not wait for a program with a window, nor take its exit code.
//! `.com` comes before `.exe` where the ending is left out, so `fakt-utils validate invoice.xml` starts this one, which
//! runs the app beside it and waits for a command to end.

#[path = "../command.rs"]
mod command;
#[cfg(windows)]
#[path = "../path.rs"]
mod path;

use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // Setup says these, with the key of the registry that has the `Path`.
    #[cfg(windows)]
    if let [Some(what @ ("--add-to-path" | "--remove-from-path")), Some(key)] = arguments.iter().map(|a| a.to_str()).collect::<Vec<_>>()[..] {
        let own = std::env::current_exe();
        let changed = own.and_then(|own| path::change(key, own.parent().unwrap_or(&own), what == "--add-to-path"));
        return changed.map_or_else(|e| failed("Could not change the Path", &e), |_| ExitCode::SUCCESS);
    }
    let is_command = command::is_command(arguments.first().map(|a| a.as_os_str()));
    let started = std::env::current_exe().and_then(|own| {
        let app = own.with_extension("exe");
        // Under the name that Cargo gives it, it would start itself without end.
        if app == own {
            return Err(std::io::Error::other("this program has to be named fakt-utils.com"));
        }
        let mut app = Command::new(app);
        app.args(&arguments);
        if is_command {
            return app.status().map(|ended| ended.code().unwrap_or(2));
        }
        app.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| 0)
    });
    match started {
        // A fault of Windows, such as 0xC0000005, does not fit.
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(2)),
        Err(e) => failed("Could not start fakt-utils.exe", &e),
    }
}

fn failed(what: &str, e: &std::io::Error) -> ExitCode {
    eprintln!("{what}: {e}");
    ExitCode::from(2)
}
