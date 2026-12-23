//! The files the user had open last, on the start screen.

use crate::app::App;
use crate::rows::fill;
use crate::{RecentFile, Start};
use slint::ComponentHandle;
use std::path::Path;
use std::rc::Rc;

impl App {
    pub fn show_recent(&self) {
        let state = self.state.borrow();
        let rows = state.settings.recent().iter().map(|file| RecentFile {
            name: file.file_name().unwrap_or_default().to_string_lossy().as_ref().into(),
            folder: file.parent().unwrap_or(Path::new("")).to_string_lossy().as_ref().into(),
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
        self.ui.set_status(self.language.format("cannot.find.format", &[&crate::words::name_of(file)]).into());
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
