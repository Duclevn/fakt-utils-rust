//! Who may use a file: a new file that takes the place of another has to keep that, for a save writes a new one.

#[cfg(not(windows))]
use std::path::Path;

/// Gives `to` the permissions of `from`.
#[cfg(unix)]
pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())
}
#[cfg(not(any(unix, windows)))]
pub fn copy(_: &Path, _: &Path) -> std::io::Result<()> {
    Ok(())
}
#[cfg(windows)]
pub use windows::{copy, replace};

#[cfg(windows)]
mod windows {
    use std::io::{Error, Result};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, GetFileSecurityW, SetFileSecurityW};
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

    /// The path as Windows takes it, also one longer than it takes by default.
    fn wide(path: &Path) -> Result<Vec<u16>> {
        let path = std::path::absolute(path)?;
        let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
        if name.contains(&0) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let starts = |with: &str| name.iter().copied().take(with.len()).eq(with.encode_utf16());
        if name.len() >= 240 && !starts(r"\\?\") && !starts(r"\\.\") {
            let (prefix, cut) = if starts(r"\\") { (r"\\?\UNC\", 2) } else { (r"\\?\", 0) };
            name = prefix.encode_utf16().chain(name[cut..].iter().copied()).collect();
        }
        name.push(0);
        Ok(name)
    }

    /// Gives `to` the access list of `from`, with what `from` inherited from its folder.
    pub fn copy(from: &Path, to: &Path) -> Result<()> {
        let (from, to) = (wide(from)?, wide(to)?);
        let mut needed = 0;
        // SAFETY: both names end with a zero, and Windows writes at most as many bytes as it is told there are. The
        // list is kept in u64s, for it has to be aligned.
        unsafe {
            GetFileSecurityW(from.as_ptr(), DACL_SECURITY_INFORMATION, std::ptr::null_mut(), 0, &mut needed);
            let failed = Error::last_os_error();
            if needed == 0 || failed.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
                return Err(failed);
            }
            let mut list = vec![0u64; (needed as usize).div_ceil(8)];
            if GetFileSecurityW(from.as_ptr(), DACL_SECURITY_INFORMATION, list.as_mut_ptr().cast(), needed, &mut needed) == 0
                || SetFileSecurityW(to.as_ptr(), DACL_SECURITY_INFORMATION, list.as_mut_ptr().cast()) == 0
            {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    }

    /// Puts `new` in the place of `old`, which has to be there, and leaves it all that is not its content: access list,
    /// attributes, other streams and the day it was made. `new` may still be there when it fails.
    pub fn replace(new: &Path, old: &Path) -> Result<()> {
        let (new, old) = (wide(new)?, wide(old)?);
        // SAFETY: both names end with a zero; the other pointers may be null.
        match unsafe { ReplaceFileW(old.as_ptr(), new.as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null()) } {
            0 => Err(Error::last_os_error()),
            _ => Ok(()),
        }
    }
}
