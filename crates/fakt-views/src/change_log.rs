//! `ChangeLog`: what changed for users in each version, for About > Change log. The bundled text is
//! English, newest version first: a line with the version, then one "title :: description" line per change.

const TEXT: &str = include_str!("../changelog.txt");
const SEPARATOR: &str = " :: ";

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub changes: Vec<Change>,
}

/// The versions in the order of the bundled text.
pub fn load() -> Vec<Release> {
    parse(TEXT)
}

/// `ChangeLog.parse`: blank lines are skipped; a line without the separator starts a version.
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    let mut version: Option<String> = None;
    let mut changes = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(at) = line.find(SEPARATOR) {
            changes.push(Change {
                title: line[..at].to_string(),
                description: line[at + SEPARATOR.len()..].to_string(),
            });
            continue;
        }
        if let Some(v) = version.take() {
            releases.push(Release {
                version: v,
                changes: std::mem::take(&mut changes),
            });
        }
        version = Some(line.to_string());
    }
    if let Some(v) = version {
        releases.push(Release {
            version: v,
            changes,
        });
    }
    releases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions_and_their_changes() {
        let r = parse(
            "2.4.8\nPrint :: Press Ctrl+P.\n\nLanguage :: Choose one.\n2.4.7\nDownloads :: The JAR.\n",
        );
        assert_eq!(2, r.len());
        assert_eq!("2.4.8", r[0].version);
        assert_eq!(
            vec![
                Change {
                    title: "Print".into(),
                    description: "Press Ctrl+P.".into()
                },
                Change {
                    title: "Language".into(),
                    description: "Choose one.".into()
                }
            ],
            r[0].changes
        );
        assert_eq!("2.4.7", r[1].version);
        assert_eq!(1, r[1].changes.len());
        assert!(parse("").is_empty());
        assert!(parse("2.4.9\n")[0].changes.is_empty());
    }

    #[test]
    fn bundles_the_current_version_first() {
        let r = load();
        assert_eq!(fakt_core::VERSION.split('-').next().unwrap(), r[0].version);
        assert_eq!(r[0].changes[0].title, "Invoices of the United Arab Emirates");
        assert!(r.iter().all(|v| !v.changes.is_empty()));
    }
}
