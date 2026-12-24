//! A session that is open while other rules come into force. The day is of the whole process, so this file has one test.

#[allow(dead_code)]
#[path = "../../fakt-core/tests/common/mod.rs"]
mod common;

use fakt_app::{Arrived, Check, Kind, News, Session};
use fakt_core::registry::REFERENCE_DATE_ENV;
use std::sync::mpsc::channel;
use std::time::Duration;

#[test]
fn findings_do_not_outlive_the_rules_they_were_made_by() {
    let on = |day: &str| unsafe { std::env::set_var(REFERENCE_DATE_ENV, day) };
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rules-day.xml");
    std::fs::write(&file, common::valid_invoice_xml("DAY-1")).unwrap();
    let (send, results) = channel::<Arrived>();
    let mut session = Session::new(move |a| drop(send.send(a)));
    let next = || results.recv_timeout(Duration::from_secs(120)).expect("no result");
    let used = |s: &Session| s.document().unwrap().findings().unwrap().report.issues().iter().find(|i| i.code == "VESID").unwrap().message.clone();

    on("2027-01-02");
    assert!(session.open(&file));
    let News::Opened(document) = session.accept(next()) else { panic!("it was not opened") };
    session.show(*document);
    session.validate();
    assert!(matches!(session.accept(next()), News::Validated(_)));
    assert_eq!(used(&session), "fr.factur-x:en16931:1.0.9-2");
    // A new day alone changes nothing.
    on("2027-01-03");
    assert_eq!(session.document().unwrap().check(), Check::Current);
    let copy = file.with_file_name("rules-day-copy.xml");
    let _ = std::fs::remove_file(&copy);
    let id = session.document().unwrap().id();
    assert!(session.prepare_save(id, Kind::Invoice, Some(&copy)));
    let asked = session.accept(next());

    on("2027-01-04");
    assert_eq!(session.document().unwrap().check(), Check::OutOfDate);
    assert!(session.is_validation_due());
    // What was asked by the old rules is not saved by them.
    let News::Invalid(save, ..) = asked else { panic!("nothing stands against the save") };
    let News::MaySave(save) = save.despite_findings() else { panic!("something else is asked") };
    assert!(!session.save(save));
    assert!(!copy.exists());
    session.validate();
    assert!(matches!(session.accept(next()), News::Validated(_)));
    assert_eq!(used(&session), "fr.factur-x:en16931:1.10");
    assert_eq!(session.document().unwrap().check(), Check::Current);

    // Findings that arrive after the change are made again.
    on("2027-01-03");
    assert!(session.open(&file));
    let News::Opened(document) = session.accept(next()) else { panic!("it was not opened") };
    session.show(*document);
    session.validate();
    let late = next();
    on("2027-01-04");
    session.accept(late);
    assert!(session.is_validating());
    assert!(matches!(session.accept(next()), News::Validated(_)));
    assert_eq!(used(&session), "fr.factur-x:en16931:1.10");
    let _ = std::fs::remove_file(&file);
}
