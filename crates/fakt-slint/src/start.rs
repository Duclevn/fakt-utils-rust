//! The files the user had open last, on the start screen.

use crate::app::App;
use crate::rows::fill;
use crate::{RecentFile, Start};
use slint::ComponentHandle;
use std::path::{Component, MAIN_SEPARATOR, Path};
use std::rc::Rc;

/// The last two folders tell more than the drive; the whole path is in the row's hint.
fn short_folder(folder: &Path) -> String {
    let names: Vec<_> = folder.components().filter(|c| matches!(c, Component::Normal(_))).collect();
    let [.., parent, last] = names[..] else { return folder.to_string_lossy().into() };
    if names.len() == 2 {
        return folder.to_string_lossy().into();
    }
    format!("…{MAIN_SEPARATOR}{}", Path::new(&parent).join(last).display())
}

impl App {
    pub fn show_recent(&self) {
        let state = self.state.borrow();
        let rows = state.settings.recent().iter().map(|file| RecentFile {
            name: file.file_name().unwrap_or_default().to_string_lossy().as_ref().into(),
            folder: short_folder(file.parent().unwrap_or(Path::new(""))).into(),
            path: file.to_string_lossy().as_ref().into(),
        });
        let (global, rows) = (self.ui.global::<Start>(), rows.collect());
        fill(global.get_recent(), rows, |m| global.set_recent(m));
    }

    /// The user opened this file, or the app wrote it.
    pub fn remember(&self, file: &Path) {
        {
            let settings = &mut self.state.borrow_mut().settings;
            settings.remember(file);
            if let Some(folder) = file.parent().filter(|f| f.is_absolute()) {
                settings.set_folder(folder);
            }
        }
        self.show_recent();
    }

    pub fn open_recent(self: &Rc<Self>, i: i32) {
        let Some(file) = self.state.borrow().settings.recent().get(i as usize).cloned() else { return };
        self.open(file);
    }
    /// A recent file is not there any more.
    pub fn forget_gone(&self, file: &Path) {
        self.state.borrow_mut().settings.forget(file);
        self.show_recent();
        self.ui.set_status(self.language().format("cannot.find.format", &[&crate::words::name_of(file)]).into());
    }

    pub fn forget_recent(&self, i: Option<i32>) {
        {
            let settings = &mut self.state.borrow_mut().settings;
            match i {
                None => settings.forget_all(),
                Some(i) => {
                    if let Some(file) = settings.recent().get(i as usize).cloned() {
                        settings.forget(&file);
                    }
                }
            }
        }
        self.show_recent();
        // The button that was pressed may be gone.
        self.focus();
    }
}

#[cfg(test)]
mod tests {
    use super::short_folder;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_folder_is_named_by_its_end() {
        let root = Path::new(if cfg!(windows) { "C:\\" } else { "/" });
        for few in [PathBuf::from(root), root.join("a"), root.join("a").join("b")] {
            assert_eq!(short_folder(&few), few.to_string_lossy());
        }
        let end = Path::new("b").join("c");
        assert_eq!(short_folder(&root.join("a").join(&end)), format!("…{}{}", std::path::MAIN_SEPARATOR, end.display()));
    }
}
