//! About > Check for updates (`UpdateCheck`, desktop worker): asks GitHub which release is the newest,
//! only when the user runs the command.
//!
//! One GET request to a fixed address, the one `git` lists a repository's tags with. Nothing about the user,
//! the installed version or an invoice is sent, and nothing else is downloaded.
//!
//! The Rust app's releases are beside the Java app's in the Fakt-utils-release repository. It carries the Java
//! app's numbers with an R in front: release R2.4.7 is the tag `R2.4.7`, and a test version is `R2.4.9-Alpha1`,
//! `-Beta1` or `-RC1`. Versions here are without the R, which is added where a version is shown.

use std::time::Duration;

pub const TAGS: &str = "https://github.com/Duclevn/Fakt-utils-release.git/info/refs?service=git-upload-pack";
pub const RELEASE_PAGE: &str = "https://github.com/Duclevn/Fakt-utils-release/releases/tag/R";
pub const STORE_PAGE: &str = "https://apps.microsoft.com/detail/9n5h0wng3qsj";
const TIMEOUT: Duration = Duration::from_millis(10_000);

/// The newest version there is for who has `installed`, such as `2.3.0` for release R2.3.0, asked for now.
/// Nothing when none is published. Test versions count only for who has one, or a development build.
pub fn newest_release(installed: &str) -> Result<Option<String>, String> {
    newest_release_at(TAGS, installed)
}

/// [`newest_release`] from `address` (a test server).
pub fn newest_release_at(address: &str, installed: &str) -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(crate::peppol_directory::tls_config())
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(TIMEOUT))
        .timeout_recv_response(Some(TIMEOUT))
        .timeout_recv_body(Some(TIMEOUT))
        .build()
        .into();
    let unreachable = "GitHub could not be reached. Check the internet connection and try again.";
    // Java would name its own version here.
    let mut response = agent.get(address).header("User-Agent", "Fakt-utils").call().map_err(|_| unreachable.to_string())?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("GitHub did not name the newest release (HTTP status {status})."));
    }
    let tags = response.body_mut().with_config().limit(4 * 1024 * 1024).read_to_vec().map_err(|_| unreachable.to_string())?;
    Ok(newest_of(&String::from_utf8_lossy(&tags), installed))
}

/// The newest version among the tags that `git` was told of, a line each: `<length and hash> refs/tags/<tag>`.
pub fn newest_of(tags: &str, installed: &str) -> Option<String> {
    let is_final = matches!(order(installed), Some((_, FINAL, _)));
    tags.lines()
        .filter_map(|line| {
            let version = line.split_once(" refs/tags/R")?.1;
            // A second line of the same tag, for what it stands on.
            let version = version.strip_suffix("^{}").unwrap_or(version);
            Some((order(version)?, version))
        })
        .filter(|((_, stage, _), _)| *stage == FINAL || !is_final)
        .max()
        .map(|(_, version)| version.to_string())
}

/// What comes after every test version of the same number.
const FINAL: usize = 3;

/// Where a version stands among the others: its three numbers of 1 to 4 digits, its stage, and which of that
/// stage it is. A development build has none.
fn order(version: &str) -> Option<([u32; 3], usize, u32)> {
    let number = |text: &str| ((1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten();
    let (numbers, stage) = match version.split_once('-') {
        Some((numbers, stage)) => (numbers, Some(stage)),
        None => (version, None),
    };
    let mut parts = numbers.split('.').map(number);
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    if parts.next().is_some() {
        return None;
    }
    let Some(stage) = stage else { return Some((numbers, FINAL, 0)) };
    ["Alpha", "Beta", "RC"].iter().enumerate().find_map(|(at, name)| Some((numbers, at, number(stage.strip_prefix(name)?)?)))
}

/// True for a version this check can compare.
pub fn is_version(text: &str) -> bool {
    order(text).is_some()
}

/// True when `released` is newer than `installed`; both are versions ([`is_version`]).
pub fn is_newer(released: &str, installed: &str) -> bool {
    order(released) > order(installed)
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
    pub page: Option<String>,
}

impl UpdateNotice {
    pub fn of(released: &str, installed: &str, store: bool) -> Result<UpdateNotice, String> {
        if !is_version(released) {
            return Err("Not a version".into());
        }
        let known = is_version(installed);
        if known && !is_newer(released, installed) {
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
                page: Some(STORE_PAGE.into()),
            }
        } else {
            UpdateNotice {
                header: format!("Fakt-utils R{released} is available"),
                text: format!("{have} Nothing is downloaded until you choose a file on the download page."),
                button: "Open the download page".into(),
                page: Some(format!("{RELEASE_PAGE}{released}")),
            }
        })
    }
}
