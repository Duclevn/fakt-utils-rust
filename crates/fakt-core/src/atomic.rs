//! `AtomicFileSupport` of the Java core: complete files only, never a half-written one.

use crate::access;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A new empty file beside `file`, which it is to replace, to become or to be a copy of. Nobody may read it who may not
/// read `file`.
pub fn temporary_beside(file: &Path, prefix: &str, suffix: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let file = std::path::absolute(file)?;
    let parent = file.parent().unwrap_or(Path::new("."));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if let Ok(file) = std::fs::metadata(&file) {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(file.permissions().mode() & 0o777 | 0o600);
    }
    for attempt in 0u32..1000 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let path = parent.join(format!("{prefix}{}{nanos}{attempt}{suffix}", std::process::id()));
        match options.open(&path) {
            Ok(f) => {
                // Not every drive knows access lists, and a file on one that does not has none to keep.
                #[cfg(windows)]
                if file.exists() {
                    let _ = access::copy(&file, &path);
                }
                return Ok((path, f));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not create a temporary file"))
}

/// Gives `temp` the name `target`, which nothing has yet. What came there meanwhile stays, and the error is
/// `AlreadyExists`. `temp` may still be there afterwards.
pub fn publish_new(temp: &Path, target: &Path) -> std::io::Result<()> {
    // The system's own move that replaces nothing, or a hard link, which fails where the target exists.
    let Err(failed) = tempfile::TempPath::try_from_path(temp)?.persist_noclobber(target) else { return Ok(()) };
    let _ = failed.path.keep();
    let is_there = |e: &std::io::Error| e.kind() == std::io::ErrorKind::AlreadyExists;
    if is_there(&failed.error) {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, target.display().to_string()));
    }
    // Some drives of other makers on Linux (a phone, a share in the file manager) can do neither.
    if cfg!(unix) && temp.exists() { claim(temp, target) } else { Err(failed.error) }
}

/// [`publish_new`] where the system has no such move: an empty file takes the name first, which fails where the
/// target exists too, and that one is replaced.
fn claim(temp: &Path, target: &Path) -> std::io::Result<()> {
    drop(std::fs::OpenOptions::new().write(true).create_new(true).open(target)?);
    let is_empty = || std::fs::metadata(target).is_ok_and(|m| m.len() == 0);
    // Another program may have written to it since.
    let moved = if is_empty() { std::fs::rename(temp, target) } else { Err(std::io::ErrorKind::AlreadyExists.into()) };
    if moved.is_err() && is_empty() {
        let _ = std::fs::remove_file(target);
    }
    moved
}

/// `writeNew`: publishes a complete new file at `target`; an existing file is never replaced.
pub fn write_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = std::path::absolute(target)?;
    let (staged, mut file) = temporary_beside(&target, ".facturx-conversion-", ".tmp")?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        publish_new(&staged, &target)
    })();
    let _ = std::fs::remove_file(&staged);
    result
}

/// `writeNew` with a writer: `write` fills a staged sibling file, which is then published at
/// `target` without replacing an existing file. Nothing is left behind when either step fails.
pub fn write_new_with(target: &Path, write: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let target = std::path::absolute(target)?;
    let (staged, file) = temporary_beside(&target, ".facturx-conversion-", ".tmp")?;
    drop(file);
    let result = write(&staged).and_then(|()| publish_new(&staged, &target));
    let _ = std::fs::remove_file(&staged);
    result
}

/// `writeFully`: writes all of `bytes`, also to a writer that takes a few bytes at a time.
pub fn write_fully(out: &mut impl Write, mut bytes: &[u8]) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = out.write(bytes)?;
        if n == 0 {
            return Err(std::io::Error::other("Could not write all XML bytes to the staged file."));
        }
        bytes = &bytes[n..];
    }
    Ok(())
}

/// `replace`: moves `temp` onto `target`. The original is backed up first and put back when it is gone
/// after a move that failed.
pub fn replace(temp: &Path, target: &Path) -> std::io::Result<()> {
    replace_with(temp, target, |from, to| std::fs::copy(from, to).map(|_| ()))
}

/// [`replace`] with the copy that makes the backup.
pub fn replace_with(temp: &Path, target: &Path, backup_copier: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let target = std::path::absolute(target)?;
    // All of the new file is on the disk before the original goes: the power may fail right after.
    std::fs::File::options().write(true).open(temp)?.sync_all()?;
    let mut backup: Option<PathBuf> = None;
    // Set only once the whole original is in the backup: a backup that failed mid-copy is
    // incomplete and must never be written over the original.
    let mut backup_complete = false;
    let result = (|| -> std::io::Result<()> {
        if target.exists() {
            let (b, f) = temporary_beside(&target, ".facturx-replace-backup-", ".bak")?;
            drop(f);
            backup = Some(b.clone());
            backup_copier(&target, &b)?;
            backup_complete = true;
            // The file keeps who may read it.
            let kept = access::copy(&target, temp);
            // Windows has one move that keeps this and more. It cannot follow a link, and some drives do not know it.
            #[cfg(windows)]
            if !std::fs::symlink_metadata(&target)?.is_symlink() && access::replace(temp, &target).is_ok() {
                return Ok(());
            }
            if cfg!(unix) {
                kept?;
            }
        }
        std::fs::rename(temp, &target)
    })();
    let result = match result {
        Ok(()) => Ok(()),
        Err(failure) => {
            // A move that failed leaves the file as it was. One that is still there is the original, or what
            // another program just wrote: neither may be written over.
            if backup_complete
                && matches!(target.try_exists(), Ok(false))
                && let Some(b) = &backup
            {
                if let Err(restore) = std::fs::copy(b, &target) {
                    // The complete backup is kept: the message points the user at it.
                    return Err(std::io::Error::other(format!(
                        "Could not replace {}. The original invoice is still available at {} ({failure}; {restore})",
                        target.display(),
                        b.display()
                    )));
                }
            }
            Err(failure)
        }
    };
    if let Some(b) = backup {
        let _ = std::fs::remove_file(b);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an access list, a second stream and an attribute stand for: all that belongs to the file and not to its text.
    #[cfg(windows)]
    #[test]
    fn a_replaced_file_keeps_who_may_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("invoice ü.xml");
        std::fs::write(&target, "old").unwrap();
        let icacls = |file: &Path, arguments: &[&str]| {
            let done = std::process::Command::new("icacls").arg(file).args(arguments).output().unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8_lossy(&done.stdout).split_once(".xml").unwrap().1.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let everybody_in_the_folder = icacls(&target, &[]);
        // The owner alone, and nothing from the folder.
        icacls(&target, &["/inheritance:r", "/grant:r", "*S-1-3-4:F"]);
        std::fs::write(format!("{}:note", target.display()), "stream").unwrap();
        let mine = icacls(&target, &[]);
        assert_ne!(mine, everybody_in_the_folder);

        let (staged, mut file) = temporary_beside(&target, ".new-", ".xml").unwrap();
        assert_eq!(icacls(&staged, &[]), mine, "nobody else reads the new one while it is written");
        file.write_all(b"new").unwrap();
        drop(file);
        replace(&staged, &target).unwrap();
        assert_eq!((std::fs::read(&target).unwrap(), icacls(&target, &[])), (b"new".to_vec(), mine.clone()));
        assert_eq!(std::fs::read(format!("{}:note", target.display())).unwrap(), b"stream");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        // A file made elsewhere gets them as well, also by the plain move.
        std::fs::write(&staged, "newer").unwrap();
        access::copy(&target, &staged).unwrap();
        std::fs::rename(&staged, &target).unwrap();
        assert_eq!(icacls(&target, &[]), mine);
    }

    #[test]
    fn a_claimed_name_gets_the_file_only_while_it_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let (temp, target) = (dir.path().join("temp"), dir.path().join("target"));
        std::fs::write(&temp, "ours").unwrap();
        std::fs::write(&target, "theirs").unwrap();
        assert_eq!(claim(&temp, &target).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&target).unwrap(), b"theirs");
        std::fs::remove_file(&target).unwrap();
        assert!(claim(&dir.path().join("none"), &target).is_err());
        assert!(!target.exists(), "no empty file is left");
        claim(&temp, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"ours");
    }
}
