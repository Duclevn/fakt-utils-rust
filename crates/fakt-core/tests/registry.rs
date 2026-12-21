//! Ported from `VesRegistriesTest`, `XmlSupportTest` and `XmlVisualizationTemplateTest` of the
//! Java core. The Java tests of the generated rule-set catalog have no Rust counterpart: the Rust
//! build compiles the registry in, with no catalog file.

use fakt_core::registry::{latest_ves, versions_of, REFERENCE_DATE_ENV};

static DAY: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn on_day<T>(day: Option<&str>, check: impl FnOnce() -> T) -> T {
    let _guard = DAY.lock().unwrap_or_else(|e| e.into_inner());
    let before = std::env::var(REFERENCE_DATE_ENV).ok();
    // SAFETY: the tests of this file that read the reference day hold DAY.
    match day {
        Some(d) => unsafe { std::env::set_var(REFERENCE_DATE_ENV, d) },
        None => unsafe { std::env::remove_var(REFERENCE_DATE_ENV) },
    }
    let r = check();
    match before {
        Some(b) => unsafe { std::env::set_var(REFERENCE_DATE_ENV, b) },
        None => unsafe { std::env::remove_var(REFERENCE_DATE_ENV) },
    }
    r
}

#[test]
fn zugferd26_is_the_default_only_from_its_start_date() {
    for group in ["de.zugferd", "fr.factur-x"] {
        let newest = versions_of(group, "en16931")[0];
        assert_eq!(Some((2027, 1, 4)), newest.valid_from, "{group}");
        assert_ne!(Some(newest.id()), on_day(Some("2027-01-03"), || latest_ves(group, "en16931").map(|v| v.id())), "{group}");
        assert_eq!(Some(newest.id()), on_day(Some("2027-01-04"), || latest_ves(group, "en16931").map(|v| v.id())), "{group}");
    }
}

#[test]
fn reference_date_follows_the_environment() {
    assert_eq!((2027, 1, 4), on_day(Some("2027-01-04"), fakt_core::registry::reference_date));
    let today = on_day(None, fakt_core::registry::reference_date);
    assert_eq!(today, on_day(Some("not a date"), fakt_core::registry::reference_date));
}

#[test]
fn pretty_print_parses_and_serializes_the_document_once() {
    let formatted = fakt_core::dom::pretty_print_xml(b"<root><child>value</child></root>").unwrap();
    assert!(formatted.contains("<root>"));
    assert!(formatted.contains("<child>value</child>"));
    assert!(formatted.contains('\n'));
}

#[test]
fn the_theme_selects_the_template() {
    let theme = include_str!("../data/visualization-theme.json");
    assert!(theme.contains("\"template\": \"classpath:com/facturxutils/core/internal/visualization-template.ptpl\""), "{theme}");
}
