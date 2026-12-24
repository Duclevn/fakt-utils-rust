//! Files that are written only while they are as the user saw them.

use crate::{atomic, pdf_save};
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A file, and what it held when this app read or wrote it last.
#[derive(Debug, Clone)]
pub struct OnDisk {
    pub path: PathBuf,
    size: u64,
    digest: u64,
}

impl OnDisk {
    pub fn new(path: PathBuf, bytes: &[u8]) -> OnDisk {
        let (size, digest) = digest(bytes).expect("bytes can be read");
        OnDisk { path, size, digest }
    }
    /// What the file holds now; nothing when there is none.
    fn look(path: &Path) -> std::io::Result<Option<OnDisk>> {
        match std::fs::File::open(path) {
            Ok(file) => digest(file).map(|(size, digest)| Some(OnDisk { path: path.to_path_buf(), size, digest })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Told by what is in it, not by its date: programs that sync or restore files can keep that.
    pub fn is_same(&self, other: &OnDisk) -> bool {
        (self.size, self.digest) == (other.size, other.digest)
    }
}

fn digest(mut from: impl Read) -> std::io::Result<(u64, u64)> {
    let (mut hasher, mut part, mut size) = (std::hash::DefaultHasher::new(), vec![0; 1 << 16], 0);
    loop {
        match from.read(&mut part) {
            Ok(0) => return Ok((size, hasher.finish())),
            Ok(n) => {
                hasher.write(&part[..n]);
                size += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A file to write to, as it was when the user was asked about it. It is written only while it is still so.
#[derive(Debug)]
pub struct Target {
    path: PathBuf,
    /// Where the bytes go: a link stays, and what it leads to is written.
    file: PathBuf,
    /// The folder it is in, whatever links lead there; nothing where the system cannot tell.
    folder: Option<PathBuf>,
    /// That folder itself: another one can be mounted at the same place.
    is_in: Option<Arc<same_file::Handle>>,
    found: Option<OnDisk>,
}

impl Target {
    pub fn look(path: &Path) -> std::io::Result<Target> {
        let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
        let mut file = if is_link { path.canonicalize()? } else { path.to_path_buf() };
        let folder = file.parent().and_then(|f| f.canonicalize().ok());
        // Named by the folder itself: a link to it may lead elsewhere later.
        if let (Some(folder), Some(name)) = (&folder, file.file_name()) {
            file = as_people_write_it(folder).join(name);
        }
        let is_in = folder.as_ref().and_then(|f| same_file::Handle::from_path(f).ok()).map(Arc::new);
        Ok(Target { path: path.to_path_buf(), file, folder, is_in, found: OnDisk::look(path)? })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Where the bytes go: a link stays, and what it leads to is written.
    pub fn file(&self) -> &Path {
        &self.file
    }
    pub fn is_new(&self) -> bool {
        self.found.is_none()
    }
    /// Whether it was `other` that the path stood for when it was looked at.
    pub fn leads_to(&self, other: &Path) -> bool {
        match (&self.folder, self.file.file_name()) {
            (Some(folder), Some(name)) => same_file(&folder.join(name), other),
            _ => false,
        }
    }
    /// Whether it holds what the app read or wrote last.
    pub fn is_still(&self, file: &OnDisk) -> bool {
        self.found.as_ref().is_some_and(|f| f.is_same(file))
    }
    /// Whether it is as it was: the same file, with the same in it.
    pub fn is_same(&self) -> std::io::Result<bool> {
        let now = Target::look(&self.path)?;
        Ok(now.file == self.file
            && now.folder == self.folder
            && now.is_in == self.is_in
            && match (&self.found, &now.found) {
                (None, None) => true,
                (Some(then), Some(now)) => then.is_same(now),
                _ => false,
            })
    }
    /// Gives `staged` its name, right after the last look at what is there; false when another program was
    /// faster. The staged file may still be there afterwards.
    pub fn put(&self, staged: &Path) -> std::io::Result<bool> {
        if self.is_new() {
            return match atomic::publish_new(staged, &self.file) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
                done => done.map(|()| true),
            };
        }
        let mut is_touched = false;
        let replaced = atomic::replace_with(staged, &self.file, |file, backup| {
            std::fs::copy(file, backup)?;
            // The copy can take its time on a network drive. The new file goes in right after this.
            is_touched = !self.is_same()?;
            if is_touched { Err(std::io::Error::other("another program wrote to the file")) } else { Ok(()) }
        });
        if is_touched { Ok(false) } else { replaced.map(|()| true) }
    }
}

/// Windows gives where a link leads as `\\?\C:\…`, which is not to be shown to anybody.
fn as_people_write_it(path: &Path) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) && plain.as_bytes().get(1) == Some(&b':') && plain.len() < 200 => plain.into(),
        _ => path.to_path_buf(),
    }
}

/// A temporary file beside the one it is to become. It goes away unless it is published.
#[derive(Debug)]
pub struct Staged(PathBuf);

impl Staged {
    pub fn beside(target: &Path, bytes: &[u8]) -> std::io::Result<Staged> {
        let staged = Staged(pdf_save::create_save_temp_pdf(target).map_err(|e| std::io::Error::other(e.to_string()))?);
        let mut file = std::fs::File::options().write(true).open(&staged.0)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        Ok(staged)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Whether two paths name one file, however they are written, also when its folder is mounted twice.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let is_same_path = match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    is_same_path || same_file::is_same_file(a, b).unwrap_or(false)
}
