//! What the app keeps from one run to the next: a small text file with a line for each value. A file that
//! cannot be read or written costs the user no work, so nobody is told.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const FILE: &str = "settings.txt";
/// It never gets near this; whatever is larger is no file of this app.
const MOST: u64 = 1 << 20;
/// As many as the Java app keeps.
pub const RECENT: usize = 3;

/// One of these is read when the app starts. A change goes into the file as it is by then: another window of the app
/// may have written to it.
#[derive(Debug, Default)]
pub struct Settings {
    /// None when it is kept nowhere.
    file: Option<PathBuf>,
    /// The folder of the last invoice, for the next file dialog.
    folder: Option<PathBuf>,
    /// The last one first.
    recent: Vec<PathBuf>,
    /// What the window chose for itself, as `key=value`, and lines of another version of the app, which stay
    /// as they are.
    other: Vec<String>,
}

/// The user's folder for the settings of this app.
pub fn folder() -> Option<PathBuf> {
    let from = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) {
        from("APPDATA").map(|p| p.join("Fakt-utils"))
    } else if cfg!(target_os = "macos") {
        from("HOME").map(|p| p.join("Library/Application Support/Fakt-utils"))
    } else {
        from("XDG_CONFIG_HOME").or_else(|| from("HOME").map(|p| p.join(".config"))).map(|p| p.join("fakt-utils"))
    }
}

impl Settings {
    pub fn load(folder: Option<&Path>) -> Settings {
        let file = folder.map(|f| f.join(FILE));
        let text = file.as_ref().and_then(|f| read(f).ok()).unwrap_or_default();
        Settings::of(file, &text)
    }
    fn of(file: Option<PathBuf>, text: &str) -> Settings {
        let mut settings = Settings { file, ..Settings::default() };
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match line.split_once('=') {
                Some(("folder", path)) => settings.folder = Some(path.into()),
                Some(("recent", path)) if settings.recent.len() < RECENT => settings.recent.push(path.into()),
                Some(("recent", _)) => {}
                _ => settings.other.push(line.into()),
            }
        }
        settings
    }

    /// Where the next file dialog starts. It may be gone; to look can take long on a network drive, and the
    /// dialog does that on a thread of its own.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }

    /// What the window kept under a name of its own.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.other.iter().find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    }
    /// Keeps something of the window's.
    pub fn set_value(&mut self, key: &str, value: &str) {
        debug_assert!(!matches!(key, "folder" | "recent") && !key.contains(['=', '\n']) && !value.contains('\n'));
        if self.value(key) == Some(value) {
            return;
        }
        self.change(|s| {
            let line = format!("{key}={value}");
            match s.other.iter_mut().find(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with('='))) {
                Some(old) => *old = line,
                None => s.other.push(line),
            }
        });
    }

    /// The user opened this file, or saved it.
    pub fn remember(&mut self, file: &Path) {
        self.change(|s| {
            s.recent.retain(|r| !is_same(r, file));
            s.recent.insert(0, file.to_path_buf());
            s.recent.truncate(RECENT);
        });
    }
    /// The user opened something from this folder.
    pub fn set_folder(&mut self, folder: &Path) {
        if self.folder.as_deref() != Some(folder) {
            self.change(|s| s.folder = Some(folder.to_path_buf()));
        }
    }
    pub fn forget(&mut self, file: &Path) {
        self.change(|s| s.recent.retain(|r| !is_same(r, file)));
    }
    pub fn forget_all(&mut self) {
        self.change(|s| s.recent.clear());
    }

    /// Changes this one value here and in the file, where the others stay as they are. This window keeps its own
    /// folder and look, but the recent files are those of all windows.
    fn change(&mut self, change: impl Fn(&mut Settings)) {
        change(self);
        let Some(file) = &self.file else { return };
        match read(file) {
            Ok(text) => {
                let mut kept = Settings::of(Some(file.clone()), &text);
                change(&mut kept);
                kept.save(file);
                self.recent = kept.recent;
            }
            Err(_) => self.save(file),
        }
    }

    fn save(&self, file: &Path) {
        let mut lines: Vec<String> = vec![];
        // A name that is no Unicode, or has a line end in it, cannot be kept in a text file.
        let mut add = |key: &str, path: &Path| lines.extend(path.to_str().filter(|p| !p.contains(['\n', '\r'])).map(|p| format!("{key}={p}")));
        self.folder.iter().for_each(|f| add("folder", f));
        self.recent.iter().for_each(|f| add("recent", f));
        lines.extend(self.other.iter().cloned());
        let _ = write(file, &(lines.join("\n") + "\n"));
    }
}

/// Windows tells no difference between capital and small letters.
fn is_same(a: &Path, b: &Path) -> bool {
    a == b || cfg!(windows) && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// All of it or nothing: the app can end at any moment.
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder)?;
    // A name nobody can foresee, for two windows of the app can write at once; and for this user only.
    let mut new = tempfile::Builder::new().prefix(".settings-").tempfile_in(folder)?;
    new.write_all(text.as_bytes())?;
    new.persist(file).map(drop).map_err(|e| e.error)
}

fn read(file: &Path) -> std::io::Result<String> {
    let mut text = String::new();
    std::fs::File::open(file)?.take(MOST).read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_run_finds_what_this_one_kept() {
        let folder = std::env::temp_dir().join(format!("fakt-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut settings = Settings::load(Some(&folder));
        assert!(settings.recent().is_empty() && settings.folder().is_none());
        for name in ["a.xml", "b.xml", "é=ß.pdf", "a.xml", "d.xml"] {
            settings.remember(Path::new(name));
        }
        settings.set_folder(&folder);
        let recent = |s: &Settings| s.recent().iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        assert_eq!(recent(&settings), ["d.xml", "a.xml", "é=ß.pdf"]);
        let file = folder.join(FILE);
        std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + "theme=dark\n").unwrap();
        let mut settings = Settings::load(Some(&folder));
        assert_eq!((recent(&settings), settings.folder()), (vec!["d.xml".into(), "a.xml".into(), "é=ß.pdf".into()], Some(&*folder)));
        settings.forget(Path::new("a.xml"));
        assert_eq!((settings.value("theme"), settings.value("them"), settings.value("recent")), (Some("dark"), None, None));
        settings.set_value("zoom", "120");
        settings.set_value("theme", "dimmed");
        settings.set_value("theme", "dark");
        assert_eq!(Settings::load(Some(&folder)).value("zoom"), Some("120"));
        assert_eq!(recent(&Settings::load(Some(&folder))), ["d.xml", "é=ß.pdf"]);
        // Two windows of the app.
        let (mut one, mut other) = (Settings::load(Some(&folder)), Settings::load(Some(&folder)));
        one.remember(Path::new("one.xml"));
        one.set_value("zoom", "90");
        other.remember(Path::new("other.xml"));
        other.set_value("theme", "dark blue");
        assert_eq!((recent(&other), other.value("zoom")), (vec!["other.xml".into(), "one.xml".into(), "d.xml".into()], Some("120")));
        let both = Settings::load(Some(&folder));
        assert_eq!((recent(&both), both.value("zoom"), both.value("theme")), (recent(&other), Some("90"), Some("dark blue")));
        other.set_value("theme", "dark");
        settings.forget_all();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.matches("theme=").count() == 1 && text.contains("theme=dark") && !text.contains("recent"), "{text}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing is left beside it");
        std::fs::remove_dir_all(&folder).unwrap();
        // There is no place to keep anything.
        Settings::load(None).remember(Path::new("a.xml"));
    }
}
