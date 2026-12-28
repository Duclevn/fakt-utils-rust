//! The page about the app: what it is, what changed in each version, and what it is made of.

use crate::app::App;
use crate::rows::fill;
use crate::{About, AboutFact, LibraryRow, Page, ReleaseView, clipboard};
use fakt_views::change_log;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The crates in the program: name, version and licence. A test below makes this list and keeps it true.
const CRATES: &str = include_str!("../libraries.tsv");
/// What else ships inside the program, and comes from others.
const OTHERS: [[&str; 3]; 4] = [
    ["Cascadia Mono", "", "OFL-1.1"],
    ["Source Sans Pro", "", "OFL-1.1"],
    ["PDFium fonts, in hayro-font", "", "BSD-3-Clause"],
    ["Adobe character maps, in hayro-cmap", "", "BSD-3-Clause"],
];

fn libraries() -> impl Iterator<Item = [&'static str; 3]> {
    let crates = CRATES.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        Some([parts.next()?, parts.next()?, parts.next()?])
    });
    crates.chain(OTHERS)
}
fn version_of(library: &str) -> &'static str {
    libraries().find(|l| l[0] == library).map_or("", |l| l[1])
}

impl App {
    pub fn open_about(self: &std::rc::Rc<Self>) {
        let global = self.ui.global::<About>();
        if global.get_version().is_empty() {
            self.fill_about();
        }
        global.set_filter_text(SharedString::default());
        self.filter_libraries("");
        self.open_page(Page::About);
        self.ui.set_status(self.language().text("about.is.open.esc.closes.it").into());
    }

    fn fill_about(&self) {
        let (lang, global) = (self.language(), self.ui.global::<About>());
        global.set_version(fakt_core::DISPLAY_VERSION.into());
        let system = match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            other => other,
        };
        global.set_runtime(slint::format!("{system} {}, Rust {}, Slint {}", std::env::consts::ARCH, env!("FAKT_RUST"), version_of("slint")));
        let releases = change_log::load().into_iter().map(|r| {
            let changes = r.changes.into_iter().map(|c| AboutFact { name: c.title.into(), text: c.description.into() }).collect::<Vec<_>>();
            ReleaseView { version: r.version.into(), changes: ModelRc::new(VecModel::from(changes)) }
        });
        global.set_releases(ModelRc::new(VecModel::from(releases.collect::<Vec<_>>())));
        global.set_note(lang.format("the.libraries.bundled.in.format", &["Fakt-utils", fakt_core::DISPLAY_VERSION]).into());
        global.set_font_licence(include_str!("../fonts/CascadiaMono-LICENSE.txt").into());
    }

    pub fn translate_about(&self) {
        let global = self.ui.global::<About>();
        if !global.get_version().is_empty() {
            self.fill_about();
            self.filter_libraries(&global.get_filter_text());
        }
    }

    pub fn filter_libraries(&self, text: &str) {
        let (lang, text) = (self.language(), text.trim().to_lowercase());
        let global = self.ui.global::<About>();
        let found: Vec<LibraryRow> = libraries()
            .filter(|l| l.iter().any(|part| part.to_lowercase().contains(&text)))
            .map(|[name, version, licence]| LibraryRow {
                name: name.into(),
                version: version.into(),
                licence: licence.into(),
                label: [name, version, licence].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ").into(),
            })
            .collect();
        let all = libraries().count();
        global.set_count(
            if text.is_empty() { lang.count("count.libraries", all) } else { lang.format("libraries.filtered", &[&found.len().to_string(), &all.to_string()]) }
                .into(),
        );
        fill(global.get_libraries(), found, |m| global.set_libraries(m));
    }

    pub fn copy_libraries(&self) -> bool {
        let lines: Vec<String> = libraries().map(|l| l.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\t")).collect();
        let is_copied = clipboard::copy(self.ui.window(), &lines.join("\n"));
        if !is_copied {
            self.ui.set_status(self.language().text("app.not.copied").into());
        }
        is_copied
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::process::Command;

    /// The crates of the program on each system, as Cargo tells them. After a change of the dependencies
    /// `FAKT_WRITE_LIBRARIES=1 cargo test -p fakt-slint` writes the list anew.
    #[test]
    fn the_libraries_are_those_in_the_program() {
        let mut crates = BTreeSet::new();
        for target in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
            let tree = [
                "tree",
                "-p",
                "fakt-slint",
                "--target",
                target,
                "--edges",
                "normal,no-proc-macro",
                "--prefix",
                "none",
                "--format",
                "{p}\t{l}",
                "--offline",
                "--locked",
            ];
            let told = Command::new(env!("CARGO")).args(tree).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
            assert!(told.status.success(), "{}", String::from_utf8_lossy(&told.stderr));
            for line in String::from_utf8(told.stdout).unwrap().lines() {
                let (package, licence) = line.trim_end_matches(" (*)").split_once('\t').unwrap();
                let mut words = package.split(' ');
                let (name, version) = (words.next().unwrap(), words.next().unwrap().trim_start_matches('v'));
                // The app's own have the folder they are in after their version, as has what is changed in vendor/.
                if words.next().is_none_or(|_| package.contains("vendor")) {
                    crates.insert(format!("{name}\t{version}\t{licence}"));
                }
            }
        }
        let list = crates.into_iter().collect::<Vec<_>>().join("\n") + "\n";
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/libraries.tsv");
        if std::env::var_os("FAKT_WRITE_LIBRARIES").is_some() {
            std::fs::write(file, &list).unwrap();
        }
        assert_eq!(std::fs::read_to_string(file).unwrap().replace('\r', ""), list, "the dependencies changed: see above");
    }

    #[test]
    fn every_library_has_its_licence() {
        assert!(super::libraries().count() > 50);
        assert!(super::libraries().all(|[name, _, licence]| !name.is_empty() && !licence.is_empty()));
        assert!(!super::version_of("slint").is_empty());
    }
}
