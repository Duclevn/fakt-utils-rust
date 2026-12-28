//! Files dragged over the window on Windows. winit's own way takes whatever is dragged, and tells the other program
//! nothing about what became of it. This one refuses what does not open, and only ever copies: the file stays
//! where it is.

use crate::app::App;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result, implement};

#[implement(IDropTarget)]
struct Target {
    app: Weak<App>,
    over: RefCell<Vec<PathBuf>>,
}

/// Takes winit's place. To be called once there is a window; winit lets go of it when the window ends.
pub fn install(app: &Rc<App>, window: *mut core::ffi::c_void) {
    let target: IDropTarget = Target { app: Rc::downgrade(app), over: RefCell::default() }.into();
    // SAFETY: the window is this thread's own, and Windows holds on to the target as long as it needs it.
    unsafe {
        let _ = RevokeDragDrop(HWND(window));
        let _ = RegisterDragDrop(HWND(window), &target);
    }
}

/// The files that are dragged; none when it is something else, such as text.
fn files(data: Ref<IDataObject>) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let Some(data) = data.as_ref() else { return vec![] };
    // SAFETY: the medium holds a list of files, as was asked for, until it is released.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else { return vec![] };
        let list = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let name = |i| {
            // With room for the zero at its end.
            let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
            let length = DragQueryFileW(list, i, Some(&mut name)) as usize;
            PathBuf::from(std::ffi::OsString::from_wide(&name[..length]))
        };
        let files = (0..count).map(name).collect();
        ReleaseStgMedium(&mut medium);
        files
    }
}

/// How a file is taken, of what the other program allows: never by moving it.
fn effect(is_taken: bool, allowed: DROPEFFECT) -> DROPEFFECT {
    let ways = [DROPEFFECT_COPY, DROPEFFECT_LINK];
    ways.into_iter().find(|way| is_taken && allowed.contains(*way)).unwrap_or(DROPEFFECT_NONE)
}

impl Target {
    fn ask(&self, f: impl FnOnce(&Rc<App>) -> bool) -> bool {
        self.app.upgrade().is_some_and(|app| app.guarded(|| f(&app)))
    }

    fn over(&self, answer: *mut DROPEFFECT) {
        // SAFETY: Windows gives what is allowed there, and takes the answer from there.
        unsafe { *answer = effect(self.ask(|app| app.files_over(&self.over.borrow())), *answer) }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, answer: *mut DROPEFFECT) -> Result<()> {
        self.over.replace(files(data));
        self.over(answer);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, answer: *mut DROPEFFECT) -> Result<()> {
        self.over(answer);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.over.take();
        self.ask(|app| {
            app.files_gone();
            true
        });
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, answer: *mut DROPEFFECT) -> Result<()> {
        self.over.take();
        let files = files(data);
        // SAFETY: as above.
        unsafe {
            let way = effect(true, *answer);
            *answer = effect(way != DROPEFFECT_NONE && self.ask(|app| app.files_dropped(&files)), way);
        }
        Ok(())
    }
}

/// Drags files over the window as another program does, and drops them; or leaves again. Tells how they are taken.
#[cfg(feature = "drive")]
pub fn drag(window: *mut core::ffi::c_void, files: &[&str], is_dropped: bool) -> Result<String> {
    use windows::Win32::UI::Shell::{BHID_DataObject, Common::ITEMIDLIST, ILCreateFromPathW, SHCreateShellItemArrayFromIDLists};
    use windows::Win32::UI::WindowsAndMessaging::GetPropW;
    use windows::core::{HSTRING, Interface, w};
    let (keys, at) = (MODIFIERKEYS_FLAGS(0), POINTL::default());
    // SAFETY: the property is where Windows keeps the target of a window; the lists live until the program ends.
    unsafe {
        let target = GetPropW(HWND(window), w!("OleDropTargetInterface")).0;
        let target = IDropTarget::from_raw_borrowed(&target).expect("the window has a target").clone();
        let names: Vec<*const ITEMIDLIST> = files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(*f)).cast_const()).collect();
        let data: IDataObject = SHCreateShellItemArrayFromIDLists(&names)?.BindToHandler(None, &BHID_DataObject)?;
        let all = DROPEFFECT(7);
        let (mut enter, mut over, mut end) = (all, all, all);
        target.DragEnter(&data, keys, at, &mut enter)?;
        target.DragOver(keys, at, &mut over)?;
        if is_dropped {
            target.Drop(&data, keys, at, &mut end)?
        } else {
            target.DragLeave()?
        }
        Ok(format!("enter {} over {} end {}", enter.0, over.0, if is_dropped { end.0 } else { 0 }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::DROPEFFECT_MOVE;

    #[test]
    fn a_file_is_never_moved() {
        assert_eq!(effect(true, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK), DROPEFFECT_COPY);
        assert_eq!(effect(true, DROPEFFECT_MOVE | DROPEFFECT_LINK), DROPEFFECT_LINK);
        assert_eq!(effect(true, DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(effect(false, DROPEFFECT_COPY), DROPEFFECT_NONE);
    }
}
