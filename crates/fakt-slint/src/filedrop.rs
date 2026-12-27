//! Opening an invoice file that is dropped anywhere in the window. While files are dragged over it, a light veil
//! says what dropping them does: the name of the file that would open, or that only one PDF or XML file can.

use crate::app::App;
use crate::words;
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What winit tells one file at a time.
#[cfg(not(windows))]
#[derive(Default)]
pub struct Told {
    over: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
}

/// The only file, when its name says PDF or XML, and which of them. Opening it reports a file that is neither.
fn invoice(files: &[PathBuf]) -> Option<(&Path, &'static str)> {
    let [file] = files else { return None };
    let name = file.file_name()?.to_str().map_or_else(|| file.to_string_lossy().to_lowercase(), str::to_lowercase);
    let kind = [(".pdf", "PDF"), (".xml", "XML")].into_iter().find(|(end, _)| name.ends_with(end))?.1;
    Some((file, kind))
}

/// The name with its middle left out when it is long: how it ends tells as much as how it begins.
fn in_short(name: &str) -> String {
    const MOST: usize = 44;
    let count = name.chars().count();
    if count <= MOST {
        return name.into();
    }
    let half = MOST / 2;
    name.chars().take(half).chain(['…']).chain(name.chars().skip(count - half)).collect()
}

impl App {
    /// Not while the user waits for something or has to answer first.
    fn can_open_dropped(&self) -> bool {
        self.state.try_borrow().is_ok_and(|state| !self.is_held(&state))
    }

    /// Shows what dropping these files does. Whether it opens one.
    pub fn files_over(&self, files: &[PathBuf]) -> bool {
        if files.is_empty() || !self.can_open_dropped() {
            self.files_gone();
            return false;
        }
        let invoice = invoice(files);
        let lang = self.language();
        let (message, kind) = match invoice {
            Some((file, kind)) => (lang.format("drop.to.open", &[&in_short(&words::name_of(file))]), kind),
            None => (lang.text("drop.one.invoice").into(), ""),
        };
        self.ui.set_drop_message(message.into());
        self.ui.set_drop_kind(kind.into());
        self.ui.set_drop_shown(true);
        invoice.is_some()
    }

    /// They left the window, or the drag was given up.
    pub fn files_gone(&self) {
        self.ui.set_drop_shown(false);
    }

    /// Opens the dropped file once the drag has ended: until then the file manager waits for the answer. Whether
    /// there is one to open.
    pub fn files_dropped(self: &Rc<Self>, files: &[PathBuf]) -> bool {
        self.files_gone();
        let Some((file, _)) = invoice(files).filter(|_| self.can_open_dropped()) else { return false };
        let file = file.to_path_buf();
        self.soon(move |app| app.open_dropped(file));
        true
    }

    /// As File > Open with this file: an open page and the palette close, and unsaved changes are asked about first.
    fn open_dropped(self: &Rc<Self>, file: PathBuf) {
        if !self.can_open_dropped() {
            return;
        }
        // The file manager still has the keyboard, and a question about unsaved changes belongs in front.
        use slint::winit_030::WinitWindowAccessor;
        self.ui.window().with_winit_window(|window| window.focus_window());
        self.close_overlays();
        self.finish_glide();
        self.close_page();
        self.open(file);
    }

    /// Windows' own way tells of all files at once, and is asked what a drop would do: see droptarget.rs.
    #[cfg(not(windows))]
    pub fn drag_told(self: &Rc<Self>, event: &slint::winit_030::winit::event::WindowEvent) {
        use slint::winit_030::winit::event::WindowEvent as W;
        match event {
            W::HoveredFile(file) => {
                let mut told = self.drag.borrow_mut();
                told.over.push(file.clone());
                self.files_over(&told.over);
            }
            W::HoveredFileCancelled => {
                self.drag.borrow_mut().over.clear();
                self.files_gone();
            }
            W::DroppedFile(file) => {
                let mut told = self.drag.borrow_mut();
                told.over.clear();
                told.dropped.push(file.clone());
                if told.dropped.len() == 1 {
                    // The others come right after it.
                    self.soon(|app| {
                        let files = std::mem::take(&mut app.drag.borrow_mut().dropped);
                        app.files_dropped(&files);
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_exactly_one_pdf_or_xml() {
        let of = |names: &[&str]| {
            let files: Vec<PathBuf> = names.iter().map(|n| Path::new("folder").join(n)).collect();
            invoice(&files).map(|(file, kind)| (words::name_of(file), kind))
        };
        assert_eq!(of(&["Invoice {1}.PDF"]), Some(("Invoice {1}.PDF".into(), "PDF")));
        assert_eq!(of(&["invoice.xml"]), Some(("invoice.xml".into(), "XML")));
        assert_eq!(of(&["Rechnung Müller.Xml"]), Some(("Rechnung Müller.Xml".into(), "XML")));
        for none in [&["invoice.docx"][..], &["a.pdf", "b.xml"], &[], &["pdf"], &["invoice.xml.bak"]] {
            assert_eq!(of(none), None);
        }
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(in_short("invoice.xml"), "invoice.xml");
        let short = in_short(&format!("{}ü-2026.pdf", "a".repeat(200)));
        assert_eq!(short.chars().count(), 45);
        assert!(short.starts_with("aaa") && short.ends_with("ü-2026.pdf"));
    }
}
