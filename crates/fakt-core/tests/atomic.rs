//! Ported from `AtomicFileSupportTest` of the Java core.

mod common;
use common::{entries, temp_dir};
use fakt_core::atomic::{publish_new, replace, replace_with, write_new_with};

#[test]
fn failed_staging_leaves_no_output_or_temporary_file() {
    let dir = temp_dir("atomic-staging");
    let target = dir.join("invoice.xml");
    let r = write_new_with(&target, |staged| {
        std::fs::write(staged, "partial")?;
        Err(std::io::Error::other("Simulated write failure"))
    });
    assert!(r.is_err());
    assert!(!target.exists());
    assert_eq!(0, entries(&dir));
}

#[test]
fn a_new_name_is_only_given_while_nothing_has_it() {
    let dir = temp_dir("atomic-new");
    let (target, staged) = (dir.join("invoice.xml"), dir.join("staged.xml"));
    std::fs::write(&staged, "ours").unwrap();
    std::fs::write(&target, "another writer").unwrap();
    assert_eq!(std::io::ErrorKind::AlreadyExists, publish_new(&staged, &target).unwrap_err().kind());
    assert_eq!("another writer", std::fs::read_to_string(&target).unwrap());
    std::fs::remove_file(&target).unwrap();
    publish_new(&staged, &target).unwrap();
    assert_eq!("ours", std::fs::read_to_string(&target).unwrap());
}

#[test]
fn does_not_replace_destination_created_during_staging() {
    let dir = temp_dir("atomic-race");
    let target = dir.join("invoice.xml");
    let r = write_new_with(&target, |staged| {
        std::fs::write(staged, "converted")?;
        std::fs::write(&target, "another writer")
    });
    assert_eq!(std::io::ErrorKind::AlreadyExists, r.unwrap_err().kind());
    assert_eq!("another writer", std::fs::read_to_string(&target).unwrap());
    assert_eq!(1, entries(&dir));
}

#[test]
fn failed_backup_copy_never_overwrites_the_original_with_the_incomplete_backup() {
    let dir = temp_dir("atomic-backup");
    let (target, staged) = (dir.join("invoice.xml"), dir.join("staged.xml"));
    std::fs::write(&target, "original").unwrap();
    std::fs::write(&staged, "updated").unwrap();
    let r = replace_with(&staged, &target, |_, backup| {
        std::fs::write(backup, "orig")?;
        Err(std::io::Error::other("Simulated backup failure"))
    });
    assert!(r.is_err());
    assert_eq!("original", std::fs::read_to_string(&target).unwrap());
    assert_eq!("updated", std::fs::read_to_string(&staged).unwrap());
    assert_eq!(2, entries(&dir));
}

#[test]
fn failed_replacement_restores_the_complete_backup() {
    let dir = temp_dir("atomic-restore");
    let target = dir.join("invoice.xml");
    std::fs::write(&target, "original").unwrap();
    assert!(replace(&dir.join("missing.xml"), &target).is_err());
    assert_eq!("original", std::fs::read_to_string(&target).unwrap());
    assert_eq!(1, entries(&dir));
}

#[test]
fn publishes_exact_bytes() {
    let dir = temp_dir("atomic-bytes");
    let target = dir.join("invoice.xml");
    let expected = [0u8, 1, 2, 255];
    write_new_with(&target, |staged| std::fs::write(staged, expected)).unwrap();
    assert_eq!(expected.to_vec(), std::fs::read(&target).unwrap());
}

/// A viewer that has the PDF open is the usual reason for a move that fails.
#[cfg(windows)]
#[test]
fn a_file_another_program_holds_stays_as_it_is_and_nothing_is_left_behind() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ_AND_WRITE: u32 = 3;
    let dir = std::env::temp_dir().join(format!("fakt-atomic-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (staged, target) = (dir.join("staged.pdf"), dir.join("invoice.pdf"));
    std::fs::write(&staged, "new").unwrap();
    std::fs::write(&target, "original").unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ_AND_WRITE).open(&target).unwrap();
    let result = replace_with(&staged, &target, |from, to| {
        std::fs::copy(from, to)?;
        // The other program writes after the backup was made.
        std::fs::write(from, "theirs")
    });
    assert!(result.is_err());
    drop(held);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "theirs");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no backup is left");
    std::fs::remove_dir_all(&dir).unwrap();
}
