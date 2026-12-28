//! Ported from `UpdateCheckTest` and `UpdateNoticeTest` (Java desktop), with the Rust app's own
//! releases: tags such as `R2.4.7` in the fakt-utils-rust repository.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use fakt_core::update_check::*;

/// What GitHub tells `git` of these tags, among others.
fn told(tags: &[&str]) -> String {
    let hash = "d310e65ba977e7f18c661b307ba96bad9d04410c";
    let mut text = format!("001e# service=git-upload-pack\n00000159{hash} HEAD\0multi_ack agent=git/github\n003d{hash} refs/heads/main\n");
    for tag in tags {
        text += &format!("003e{hash} refs/tags/{tag}\n");
    }
    text + "0000"
}

#[test]
fn reads_the_newest_version_from_the_tags() {
    let newest = |tags: &[&str], installed: &str| newest_of(&told(tags), installed);
    assert_eq!(newest(&["R2.3.0", "R10.20.30", "R9.0.0"], "2.3.0").as_deref(), Some("10.20.30"));
    assert_eq!(newest(&["R2.4.9-Alpha1", "R2.4.9-Alpha1^{}"], "2.4.9-Alpha1").as_deref(), Some("2.4.9-Alpha1"));
    // Nobody with a final version is offered one that is still being tested.
    let tags = ["R2.4.9", "R2.4.10-Alpha2", "R2.4.10-Alpha10", "R2.4.8"];
    assert_eq!(newest(&tags, "2.4.8").as_deref(), Some("2.4.9"));
    assert_eq!(newest(&tags, "2.4.9-Beta1").as_deref(), Some("2.4.10-Alpha10"));
    assert_eq!(newest(&tags, "development build").as_deref(), Some("2.4.10-Alpha10"));
    // The Java app's releases are not the Rust app's.
    for other in ["v2.4.9", "2.3.0", "R2.3", "R2.3.0.1", "R2.3.0-rc1", "R2.3.0-Alpha", "R2.3.0/../x", "R99999.0.0", "R2.+3.0"] {
        assert_eq!(newest(&[other], "development build"), None, "{other}");
    }
    assert_eq!(newest(&[], "2.4.9"), None);
}

#[test]
fn compares_versions_by_number() {
    assert!(is_newer("2.10.0", "2.9.15"));
    assert!(is_newer("3.0.0", "2.99.99"));
    assert!(!is_newer("2.3.0", "2.3.0"));
    assert!(!is_newer("2.2.3", "2.3.0"));
    for (older, newer) in
        [("2.4.9-Alpha2", "2.4.9-Alpha10"), ("2.4.9-Alpha10", "2.4.9-Beta1"), ("2.4.9-Beta2", "2.4.9-RC1"), ("2.4.9-RC2", "2.4.9"), ("2.4.8", "2.4.9-Alpha1")]
    {
        assert!(is_newer(newer, older) && !is_newer(older, newer), "{older} {newer}");
    }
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
fn sends_one_request_without_details_and_follows_no_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(3) {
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
            let answer = match path.as_str() {
                "/tags" => {
                    let body = told(&["v2.4.9", "R2.4.1"]);
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                }
                "/moved" => "HTTP/1.1 302 Found\r\nLocation: /tags\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                _ => "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
            };
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    assert_eq!(newest_release_at(&format!("{base}/tags"), "2.4.0").unwrap().as_deref(), Some("2.4.1"));
    assert_eq!(*requests.lock().unwrap(), ["GET /tags Fakt-utils false"]);
    for (page, status) in [("moved", "302"), ("other", "500")] {
        let refused = newest_release_at(&format!("{base}/{page}"), "2.4.0").unwrap_err();
        assert!(refused.contains(status), "{refused}");
    }
}

#[test]
fn offers_a_page_only_for_a_newer_release() {
    assert_eq!(UpdateNotice::of("2.3.0", "2.3.0", false).unwrap().page, None);
    assert_eq!(UpdateNotice::of("2.3.0", "2.4.0", true).unwrap().page, None);
    assert_eq!(UpdateNotice::of("2.3.1", "2.3.0", false).unwrap().page.unwrap(), "https://github.com/Duclevn/fakt-utils-rust/releases/tag/R2.3.1");
    assert_eq!(UpdateNotice::of("2.3.1", "2.3.0", true).unwrap().page.as_deref(), Some(STORE_PAGE));
    let development = UpdateNotice::of("2.3.1", "development build", false).unwrap();
    assert_eq!(development.page.as_deref(), Some("https://github.com/Duclevn/fakt-utils-rust/releases/tag/R2.3.1"));
    assert!(development.text.starts_with("This is a development build."));
    assert!(RELEASE_PAGE.starts_with("https://") && STORE_PAGE.starts_with("https://"));
    let up_to_date = UpdateNotice::of("2.3.0", "2.3.0", false).unwrap();
    assert_eq!(up_to_date.header, "Fakt-utils is up to date");
    assert_eq!(up_to_date.text, "You have R2.3.0. The newest release is R2.3.0.");
    let newer = UpdateNotice::of("2.4.8", "2.4.7", false).unwrap();
    assert_eq!(newer.header, "Fakt-utils R2.4.8 is available");
    assert!(newer.text.starts_with("You have R2.4.7."));
}

#[test]
fn a_release_candidate_is_older_than_its_final_release_only() {
    let older = UpdateNotice::of("2.4.7", "2.4.9-RC1", false).unwrap();
    assert_eq!(older.header, "Fakt-utils is up to date");
    assert_eq!(older.text, "You have R2.4.9-RC1. The newest release is R2.4.7.");
    let last = UpdateNotice::of("2.4.9", "2.4.9-RC1", false).unwrap();
    assert_eq!(last.header, "Fakt-utils R2.4.9 is available");
    assert!(last.text.starts_with("You have R2.4.9-RC1."));
    let next = UpdateNotice::of("2.4.9-Alpha3", "2.4.9-Alpha2", false).unwrap();
    assert_eq!(next.header, "Fakt-utils R2.4.9-Alpha3 is available");
}
