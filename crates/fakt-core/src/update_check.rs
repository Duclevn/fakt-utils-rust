//! About > Check for updates (`UpdateCheck`, desktop worker): asks GitHub which release is the newest,
//! only when the user runs the command.
//!
//! One HEAD request to a fixed address. GitHub answers it with a redirect to the newest release,
//! whose version is read from that address; the redirect is not followed. Nothing about the user,
//! the installed version or an invoice is sent, and nothing is downloaded.
//!
//! The Rust app has its own releases, in the fakt-utils-rust repository. It carries the Java app's
//! numbers with an R in front: release R2.4.7 is the tag `R2.4.7`. Versions here are the numbers
//! alone (`2.4.7`); the R is added where a version is shown.

use std::time::Duration;

pub const RELEASE_PAGE: &str = "https://github.com/Duclevn/fakt-utils-rust/releases/latest";
pub const STORE_PAGE: &str = "https://apps.microsoft.com/detail/9n5h0wng3qsj";
const RELEASE_TAG: &str = "https://github.com/Duclevn/fakt-utils-rust/releases/tag/R";
/// Where GitHub leads when there is no release yet.
const NO_RELEASE: &str = "https://github.com/Duclevn/fakt-utils-rust/releases";
const TIMEOUT: Duration = Duration::from_millis(10_000);

/// The newest released version, such as `2.3.0` for release R2.3.0, asked for now. Nothing when none is
/// published: GitHub does not say whether a page is missing or only not open to the public.
pub fn newest_release() -> Result<Option<String>, String> {
    newest_release_at(RELEASE_PAGE)
}

/// [`newest_release`] from `page` (a test server).
pub fn newest_release_at(page: &str) -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(crate::peppol_directory::tls_config())
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(TIMEOUT))
        .timeout_recv_response(Some(TIMEOUT))
        .timeout_recv_body(Some(TIMEOUT))
        .build()
        .into();
    // Java would name its own version here.
    let response = agent
        .head(page)
        .header("User-Agent", "Fakt-utils")
        .call()
        .map_err(|_| "GitHub could not be reached. Check the internet connection and try again.".to_string())?;
    let status = response.status().as_u16();
    let location = response.headers().get("Location").and_then(|v| v.to_str().ok()).map(str::to_string);
    if status == 404 || location.as_deref() == Some(NO_RELEASE) {
        return Ok(None);
    }
    release_version(status, location.as_deref())
        .map(Some)
        .ok_or_else(|| format!("GitHub did not name the newest release (HTTP status {status})."))
}

/// The version in the release address GitHub redirects to, or `None` for any other answer.
pub fn release_version(status: u16, location: Option<&str>) -> Option<String> {
    if !(300..=399).contains(&status) {
        return None;
    }
    let version = location?.strip_prefix(RELEASE_TAG)?;
    is_version(version).then(|| version.to_string())
}

/// True for a version this check can compare: three numbers of 1 to 4 digits; a development
/// build has none.
pub fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

fn numbers(version: &str) -> Vec<u32> {
    version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// True when `released` is newer than `installed`; both are versions ([`is_version`]).
pub fn is_newer(released: &str, installed: &str) -> bool {
    numbers(released) > numbers(installed)
}

/// True when this process runs from a Microsoft Store (MSIX) install, which the Store updates.
pub fn is_store_install() -> bool {
    std::env::current_exe().map(|p| is_store_path(&p.to_string_lossy())).unwrap_or(false)
}

pub fn is_store_path(executable: &str) -> bool {
    executable.replace('/', "\\").to_lowercase().contains("\\windowsapps\\")
}

/// `UpdateNotice`: what Check for updates says; `page` is the page its button opens, or `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateNotice {
    pub header: String,
    pub text: String,
    pub button: String,
    pub page: Option<&'static str>,
}

impl UpdateNotice {
    pub fn of(released: &str, installed: &str, store: bool) -> Result<UpdateNotice, String> {
        if !is_version(released) {
            return Err("Not a version".into());
        }
        // A release candidate ("2.4.9-RC1") counts as its number, and its final release is newer than it.
        let (number, candidate) = match installed.split_once('-') {
            Some((number, label)) if !label.is_empty() => (number, true),
            _ => (installed, false),
        };
        let known = is_version(number);
        if known && !(is_newer(released, number) || (candidate && released == number)) {
            return Ok(UpdateNotice {
                header: "Fakt-utils is up to date".into(),
                text: format!("You have R{installed}. The newest release is R{released}."),
                button: String::new(),
                page: None,
            });
        }
        let have = if known { format!("You have R{installed}.") } else { "This is a development build.".into() };
        Ok(if store {
            UpdateNotice {
                header: format!("Fakt-utils R{released} is available"),
                text: format!("{have} Your copy comes from the Microsoft Store, which can offer a new version some days later."),
                button: "Open the Store page".into(),
                page: Some(STORE_PAGE),
            }
        } else {
            UpdateNotice {
                header: format!("Fakt-utils R{released} is available"),
                text: format!("{have} Nothing is downloaded until you choose a file on the download page."),
                button: "Open the download page".into(),
                page: Some(RELEASE_PAGE),
            }
        })
    }
}
