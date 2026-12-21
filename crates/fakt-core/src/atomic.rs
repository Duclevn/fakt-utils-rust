//! `AtomicFileSupport` of the Java core: complete files only, never a half-written one.

use std::io::Write;
use std::path::{Path, PathBuf};

fn temporary_sibling(parent: &Path, prefix: &str, suffix: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    for attempt in 0u32..1000 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let path = parent.join(format!("{prefix}{}{nanos}{attempt}{suffix}", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not create a temporary file"))
}

/// `writeNew`: publishes a complete new file at `target`; an existing file is never replaced.
pub fn write_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = std::path::absolute(target)?;
    let parent = target.parent().unwrap_or(Path::new("."));
    let (staged, mut file) = temporary_sibling(parent, ".facturx-conversion-", ".tmp")?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if target.exists() {
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, target.display().to_string()));
        }
        // A hard link fails where the target exists, so nothing is replaced.
        match std::fs::hard_link(&staged, &target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, target.display().to_string()))
            }
            Err(_) => std::fs::rename(&staged, &target),
        }
    })();
    let _ = std::fs::remove_file(&staged);
    result
}
