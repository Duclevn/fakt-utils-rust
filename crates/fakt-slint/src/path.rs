//! Puts the app's folder into the `Path` of the user, and takes it out. Setup asks for it: NSIS cuts texts after 1024
//! characters and would lose the rest of a long `Path`.

use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};

/// Changes `Path` in this key of the current user, which is `Environment` but for a test. True if it was changed.
pub fn change(key: &str, folder: &Path, add: bool) -> Result<bool> {
    let folder = folder.to_str().ok_or(ErrorKind::InvalidInput)?;
    let key = Key::open(key)?;
    let (old, kind) = key.path()?;
    let expands = kind == REG_EXPAND_SZ;
    let is_ours = |entry: &str| is_same(&if expands { expanded(entry) } else { entry.into() }, folder);
    let Some(new) = (if add { with(&old, folder, is_ours) } else { without(&old, is_ours) }) else { return Ok(false) };
    key.set_path(&new, kind)?;
    // New shells get it from Explorer, which reads it again when told.
    let what = wide("Environment");
    // SAFETY: the text lives until the call returns.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 1000, null_mut()) };
    Ok(true)
}

/// None if it is there already.
fn with(path: &str, folder: &str, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    if path.split(';').any(is_ours) {
        return None;
    }
    let path = path.trim_end_matches(';');
    Some(if path.is_empty() { folder.into() } else { format!("{path};{folder}") })
}

/// None if it is not there.
fn without(path: &str, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    let kept: Vec<&str> = path.split(';').filter(|entry| !is_ours(entry)).collect();
    let kept = kept.join(";");
    (kept != path).then_some(kept)
}

fn is_same(entry: &str, folder: &str) -> bool {
    let plain = |text: &str| text.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
    plain(entry) == plain(folder)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn expanded(text: &str) -> String {
    let text = wide(text);
    let mut to = vec![0; 1024];
    // SAFETY: the text ends with 0, and the length given is that of the buffer.
    let length = unsafe { ExpandEnvironmentStringsW(text.as_ptr(), to.as_mut_ptr(), to.len() as u32) } as usize;
    // The length counts the 0 at the end. A longer one than the buffer is no folder of this app.
    String::from_utf16_lossy(if (1..=to.len()).contains(&length) { &to[..length - 1] } else { &[] })
}

fn told(code: u32) -> Result<()> {
    if code == ERROR_SUCCESS { Ok(()) } else { Err(Error::from_raw_os_error(code as i32)) }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened below, and closed only here.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(name: &str) -> Result<Key> {
        let mut key = null_mut();
        // SAFETY: the name ends with 0; `key` takes the result.
        told(unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(name).as_ptr(), 0, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key) })?;
        Ok(Key(key))
    }

    /// The text and the kind of value it is. One that is no text, or no Unicode, is a fault: writing it back would harm it.
    fn path(&self) -> Result<(String, REG_VALUE_TYPE)> {
        let name = wide("Path");
        let (mut kind, mut bytes) = (REG_NONE, 0);
        // SAFETY: asks for the kind and the length only.
        match unsafe { RegQueryValueExW(self.0, name.as_ptr(), null(), &mut kind, null_mut(), &mut bytes) } {
            ERROR_FILE_NOT_FOUND => return Ok((String::new(), REG_EXPAND_SZ)),
            code => told(code)?,
        }
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut text = vec![0u16; bytes.div_ceil(2) as usize];
        bytes = text.len() as u32 * 2;
        // SAFETY: `bytes` is the length of the buffer. Should the value have grown since, the call fails.
        told(unsafe { RegQueryValueExW(self.0, name.as_ptr(), null(), &mut kind, text.as_mut_ptr().cast(), &mut bytes) })?;
        text.truncate(bytes as usize / 2);
        while text.last() == Some(&0) {
            text.pop();
        }
        Ok((String::from_utf16(&text).map_err(|_| ErrorKind::InvalidData)?, kind))
    }

    fn set_path(&self, text: &str, kind: REG_VALUE_TYPE) -> Result<()> {
        let text = wide(text);
        // SAFETY: the length is that of the text with its 0.
        told(unsafe { RegSetValueExW(self.0, wide("Path").as_ptr(), 0, kind, text.as_ptr().cast(), text.len() as u32 * 2) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of its own: the user's `Path` is left alone.
    struct Trial(String);

    impl Trial {
        fn new() -> Trial {
            let name = format!("Software\\fakt-utils-test-{}", std::process::id());
            let mut key = null_mut();
            // SAFETY: as in `Key::open`.
            told(unsafe { RegCreateKeyW(HKEY_CURRENT_USER, wide(&name).as_ptr(), &mut key) }).unwrap();
            drop(Key(key));
            Trial(name)
        }
        fn set(&self, text: &str, kind: REG_VALUE_TYPE) {
            Key::open(&self.0).unwrap().set_path(text, kind).unwrap();
        }
        fn get(&self) -> (String, REG_VALUE_TYPE) {
            Key::open(&self.0).unwrap().path().unwrap()
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            // SAFETY: the name ends with 0.
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn the_folder_goes_into_the_path_and_out_of_it() {
        let trial = Trial::new();
        let folder = Path::new("C:\\Users\\Zoë\\AppData\\Local\\Fakt-utils");
        let text = folder.to_str().unwrap();
        let change = |add| change(&trial.0, folder, add).unwrap();

        // No Path yet.
        assert!(!change(false) && change(true) && !change(true));
        assert_eq!(trial.get(), (text.into(), REG_EXPAND_SZ));
        assert!(change(false));
        assert_eq!(trial.get().0, "");

        // Far longer than NSIS or cmd take. What else is there stays as it is, down to the empty entry.
        let long = format!("%USERPROFILE%\\bin;;\"C:\\a;b\";{}C:\\last\\", "C:\\some\\folder\\é;".repeat(900));
        for kind in [REG_SZ, REG_EXPAND_SZ] {
            trial.set(&long, kind);
            assert!(change(true) && !change(true));
            assert_eq!(trial.get(), (format!("{long};{text}"), kind));
            assert!(change(false) && !change(false));
            assert_eq!(trial.get(), (long.clone(), kind));
        }

        // Written by hand before, in another way.
        trial.set(&format!("C:\\one;{}\\;C:\\two", text.to_uppercase()), REG_SZ);
        assert!(!change(true) && change(false));
        assert_eq!(trial.get().0, "C:\\one;C:\\two");

        // A folder that only begins with the same name is another one.
        trial.set(&format!("{text}-old"), REG_SZ);
        assert!(!change(false));

        trial.set("C:\\one", REG_BINARY);
        assert!(super::change(&trial.0, folder, true).is_err());
    }

    #[test]
    fn a_variable_in_the_path_is_understood() {
        let local = std::env::var("LOCALAPPDATA").unwrap();
        assert!(is_same(&expanded("%LOCALAPPDATA%\\Fakt-utils\\"), &format!("{local}\\fakt-utils")));
    }
}
