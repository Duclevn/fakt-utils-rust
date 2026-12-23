//! Hands a PDF to the system's PDF viewer, which prints it.
//!
//! The viewer gets a copy: what is on screen need not be a file, and a viewer that holds the invoice's own
//! file open would keep it from being saved.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const PREFIX: &str = "fakt-utils-print-";
/// Copies of an app that ended without cleaning up are deleted once they are this old.
const OLD: Duration = Duration::from_secs(24 * 3600);
const STARTING: Duration = Duration::from_secs(30);

/// The copies of this run. They go away with it, unless a viewer still holds them.
pub struct Viewer {
    folder: Option<PathBuf>,
    copies: u32,
    last: Option<Instant>,
}

impl Viewer {
    pub fn new() -> Viewer {
        clean(&std::env::temp_dir());
        Viewer { folder: None, copies: 0, last: None }
    }

    /// Opens `pdf` under a name that tells the user what it is.
    pub fn open(&mut self, pdf: &[u8], name: &str) -> std::io::Result<()> {
        open::that_detached(self.copy(pdf, name)?)
    }

    fn copy(&mut self, pdf: &[u8], name: &str) -> std::io::Result<PathBuf> {
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => {
                let folder = std::env::temp_dir().join(format!("{PREFIX}{}-{:x}", std::process::id(), random()));
                private_folder(&folder)?;
                self.folder.insert(folder).clone()
            }
        };
        // Each in its own folder: a viewer may still show the one before, under the same name.
        self.copies += 1;
        self.last = Some(Instant::now());
        let folder = folder.join(self.copies.to_string());
        std::fs::create_dir(&folder)?;
        let file = folder.join(name);
        std::fs::write(&file, pdf)?;
        Ok(file)
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        // A viewer that only just started may not have read its file yet. The next run cleans up after it.
        let is_wanted = self.last.is_some_and(|at| at.elapsed() < STARTING);
        if let Some(folder) = self.folder.as_ref().filter(|_| !is_wanted) {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::hash::RandomState::new().build_hasher().finish()
}

/// An invoice is nobody else's business. A folder that is there already is not taken.
fn private_folder(path: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Whether it is the name of a folder this app made: its process and a number.
fn is_ours(name: &str) -> bool {
    let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_hexdigit());
    name.strip_prefix(PREFIX).and_then(|n| n.split_once('-')).is_some_and(|(process, random)| is_number(process) && is_number(random))
}

fn clean(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else { return };
    for entry in entries.flatten().filter(|e| is_ours(&e.file_name().to_string_lossy())) {
        let is_old = entry.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok());
        if is_old.is_some_and(|age| age > OLD) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_their_name_and_go_away_with_the_app() {
        let mut viewer = Viewer { folder: None, copies: 0, last: None };
        let first = viewer.copy(b"one", "Rechnung & é.pdf").unwrap();
        let second = viewer.copy(b"two", "Rechnung & é.pdf").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(first.file_name(), second.file_name());
        let folder = viewer.folder.clone().unwrap();
        clean(&std::env::temp_dir());
        assert!(folder.exists(), "it is not old");
        viewer.last = Instant::now().checked_sub(STARTING);
        drop(viewer);
        assert!(!folder.exists());
        assert!(is_ours(&folder.file_name().unwrap().to_string_lossy()) && !is_ours("fakt-utils-print-mine"));
    }
}
