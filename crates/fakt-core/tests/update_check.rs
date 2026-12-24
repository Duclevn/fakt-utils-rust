//! Ported from `UpdateCheckTest` and `UpdateNoticeTest` (Java desktop), with the Rust app's own
//! releases: the fakt-utils-rust repository and tags such as `R2.4.7`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use fakt_core::update_check::*;

const TAG: &str = "https://github.com/Duclevn/fakt-utils-rust/releases/tag/";

#[test]
fn reads_the_version_from_the_release_address_only() {
    assert_eq!(release_version(302, Some(&format!("{TAG}R2.3.0"))).as_deref(), Some("2.3.0"));
    assert_eq!(release_version(301, Some(&format!("{TAG}R10.20.30"))).as_deref(), Some("10.20.30"));
    assert_eq!(release_version(200, Some(&format!("{TAG}R2.3.0"))), None);
    assert_eq!(release_version(302, None), None);
    for other in [
        "https://github.com/Duclevn/fakt-utils-rust/releases".to_string(),
        format!("{TAG}R2.3"),
        format!("{TAG}2.3.0"),
        format!("{TAG}v2.3.0"),
        format!("{TAG}R2.3.0-rc1"),
        format!("{TAG}R2.3.0/../x"),
        format!("{TAG}R99999.0.0"),
        format!("{}R2.3.0", TAG.replace("https", "http")),
        // The Java app's releases are not the Rust app's.
        "https://github.com/Duclevn/Fakt-utils-release/releases/tag/v2.3.0".to_string(),
        "https://example.com/Duclevn/fakt-utils-rust/releases/tag/R2.3.0".to_string(),
        "https://github.com/login".to_string(),
    ] {
        assert_eq!(release_version(302, Some(&other)), None, "{other}");
    }
}

#[test]
fn compares_versions_by_number() {
    assert!(is_newer("2.10.0", "2.9.15"));
    assert!(is_newer("3.0.0", "2.99.99"));
    assert!(!is_newer("2.3.0", "2.3.0"));
    assert!(!is_newer("2.2.3", "2.3.0"));
    assert!(!is_version("development build"));
    assert!(!is_version(""));
}

#[test]
fn knows_a_store_install_by_its_folder() {
    assert!(is_store_path("C:\\Program Files\\WindowsApps\\Publisher.Peppol-utils_2.3.0.0_x64__abc\\Fakt-utils.exe"));
    assert!(!is_store_path("D:\\Profile\\AppData\\Local\\Programs\\Fakt-utils\\Fakt-utils.exe"));
    assert!(!is_store_path(""));
}

#[test]
fn sends_one_head_request_without_details_and_does_not_follow_the_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut agent = String::new();
            let mut cookie = false;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                let lower = h.to_lowercase();
                if let Some(v) = lower.strip_prefix("user-agent:") {
                    agent = h[h.len() - v.len()..].trim().to_string();
                }
                cookie |= lower.starts_with("cookie:");
            }
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
            seen.lock().unwrap().push(format!("{method} {path} {agent} {cookie}"));
            let moved = |to: &str| format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let answer = match path.as_str() {
                "/latest" => moved(&format!("{TAG}R2.4.1")),
                "/none" => moved(TAG.trim_end_matches("/tag/")),
                "/private" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                _ => "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
            };
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    assert_eq!(newest_release_at(&format!("{base}/latest")).unwrap().as_deref(), Some("2.4.1"));
    assert_eq!(*requests.lock().unwrap(), ["HEAD /latest Fakt-utils false"]);
    // Not published yet, or not for the public: nothing went wrong.
    assert_eq!(newest_release_at(&format!("{base}/none")), Ok(None));
    assert_eq!(newest_release_at(&format!("{base}/private")), Ok(None));
    let refused = newest_release_at(&format!("{base}/other")).unwrap_err();
    assert!(refused.contains("500"), "{refused}");
}

#[test]
fn offers_a_page_only_for_a_newer_release() {
    assert_eq!(UpdateNotice::of("2.3.0", "2.3.0", false).unwrap().page, None);
    assert_eq!(UpdateNotice::of("2.3.0", "2.4.0", true).unwrap().page, None);
    assert_eq!(UpdateNotice::of("2.3.1", "2.3.0", false).unwrap().page, Some(RELEASE_PAGE));
    assert_eq!(UpdateNotice::of("2.3.1", "2.3.0", true).unwrap().page, Some(STORE_PAGE));
    let development = UpdateNotice::of("2.3.1", "development build", false).unwrap();
    assert_eq!(development.page, Some(RELEASE_PAGE));
    assert!(development.text.starts_with("This is a development build."));
    assert!(RELEASE_PAGE.starts_with("https://") && STORE_PAGE.starts_with("https://"));
    let up_to_date = UpdateNotice::of("2.3.0", "2.3.0", false).unwrap();
    assert_eq!(up_to_date.header, "Fakt-utils is up to date");
    assert_eq!(up_to_date.text, "You have R2.3.0. The newest release is R2.3.0.");
    let newer = UpdateNotice::of("2.4.8", "2.4.7", false).unwrap();
    assert_eq!(newer.header, "Fakt-utils R2.4.8 is available");
    assert!(newer.text.starts_with("You have R2.4.7."));
    assert_eq!(RELEASE_PAGE, "https://github.com/Duclevn/fakt-utils-rust/releases/latest");
}

#[test]
fn a_release_candidate_is_older_than_its_final_release_only() {
    let older = UpdateNotice::of("2.4.7", "2.4.9-RC1", false).unwrap();
    assert_eq!(older.header, "Fakt-utils is up to date");
    assert_eq!(older.text, "You have R2.4.9-RC1. The newest release is R2.4.7.");
    let last = UpdateNotice::of("2.4.9", "2.4.9-RC1", false).unwrap();
    assert_eq!(last.header, "Fakt-utils R2.4.9 is available");
    assert!(last.text.starts_with("You have R2.4.9-RC1."));
}
