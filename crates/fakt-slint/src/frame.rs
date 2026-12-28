//! The window without a title of its own on Windows: the app's bar takes its place, and Windows treats the bar
//! as it treats a title. Its empty parts move the window, a double click enlarges it, the right button opens
//! the window's menu, and the pointer over the middle button offers the snap layouts. The window keeps its
//! borders and its shadow. Elsewhere the system draws the title.

use crate::AppWindow;
use slint::ComponentHandle;
use slint::winit_030::{
    WinitWindowAccessor,
    winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the bar looks like now, in pixels from the window's upper left corner.
#[derive(Clone, Copy, Default, PartialEq)]
struct Bar {
    height: i32,
    /// The empty parts, which move the window.
    empty: [(i32, i32); 2],
    /// The button that enlarges the window.
    enlarge: (i32, i32),
}

thread_local! {
    static BAR: Cell<Bar> = const { Cell::new(Bar { height: 0, empty: [(0, 0); 2], enlarge: (0, 0) }) };
    /// Whether the pointer is over the enlarging button, and whether it is pressed.
    static ENLARGE: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// The least the window's inside may have, in pixels.
    static LEAST: Cell<[u32; 2]> = const { Cell::new([0; 2]) };
    static UI: RefCell<slint::Weak<AppWindow>> = RefCell::default();
}

const NO_BORDER: u32 = 0xffff_fffe;
const USUAL_BORDER: u32 = 0xffff_ffff;

pub fn handle(ui: &AppWindow) -> Option<HWND> {
    ui.window().with_winit_window(|window| match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    })?
}

/// Takes the window's title away. To be called once there is a window.
pub fn install(ui: &AppWindow) -> bool {
    let Some(window) = handle(ui) else { return false };
    UI.set(ui.as_weak());
    set_icons(window);
    // SAFETY: the window is this thread's own, and lives until it says WM_NCDESTROY.
    unsafe {
        if SetWindowSubclass(window, Some(on_message), 1, 0) == 0 {
            return false;
        }
        SetWindowPos(window, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    true
}

/// Gives the window the pictures of the .exe file's icon that have as many pixels as Windows shows: one for its
/// title and lists, one for the taskbar. Slint gives it a single large one, and Windows makes that smaller badly.
fn set_icons(window: HWND) {
    /// The width at 100% on the taskbar of Windows 11.
    const ON_TASKBAR: u32 = 24;
    // SAFETY: 1 is the icon's number in the file, see build.rs. The icon before is one of these: the window gets
    // none from Slint, see app.rs.
    unsafe {
        let dpi = GetDpiForWindow(window);
        let small = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
        for (which, width) in [(ICON_SMALL, small), (ICON_BIG, (ON_TASKBAR * dpi / 96) as i32)] {
            let icon = LoadImageW(GetModuleHandleW(std::ptr::null()), std::ptr::without_provenance(1), IMAGE_ICON, width, width, LR_DEFAULTCOLOR);
            if !icon.is_null() {
                let before = SendMessageW(window, WM_SETICON, which as WPARAM, icon as LPARAM);
                DestroyIcon(before as HICON);
            }
        }
    }
}

/// Tells the window that it is on another display, as Windows does.
#[cfg(feature = "drive")]
pub fn tell_dpi(ui: &AppWindow, dpi: u32) {
    let Some(window) = handle(ui) else { return };
    // SAFETY: the rectangle outlives the message.
    unsafe {
        let mut now = RECT::default();
        GetWindowRect(window, &mut now);
        let scaled = |length: i32| (f64::from(length) * f64::from(dpi) / (96. * f64::from(ui.window().scale_factor()))).round() as i32;
        let to = RECT { right: now.left + scaled(now.right - now.left), bottom: now.top + scaled(now.bottom - now.top), ..now };
        SendMessageW(window, WM_DPICHANGED, (dpi | dpi << 16) as WPARAM, &raw const to as LPARAM);
    }
}

/// The window's inside is at least so large from now on, where the screen has the room.
pub fn set_least(ui: &AppWindow, least: [u32; 2]) {
    if LEAST.replace(least) == least {
        return;
    }
    let Some(window) = handle(ui) else { return };
    // SAFETY: the rectangle is there while it is asked for.
    unsafe {
        let mut now = RECT::default();
        if IsZoomed(window) != 0 || IsIconic(window) != 0 || GetWindowRect(window, &mut now) == 0 {
            return;
        }
        let (width, height) = (now.right - now.left, now.bottom - now.top);
        let least = least_outside(window, least, POINT { x: GetSystemMetrics(SM_CXMAXIMIZED), y: GetSystemMetrics(SM_CYMAXIMIZED) });
        if width < least.x || height < least.y {
            SetWindowPos(window, std::ptr::null_mut(), 0, 0, width.max(least.x), height.max(least.y), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Moves the window into the part of its screen that the taskbar leaves free, and makes it smaller if it has to.
pub fn fit_screen(ui: &AppWindow) {
    let Some(window) = handle(ui) else { return };
    // SAFETY: both are there while they are filled in.
    unsafe {
        let mut now = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
        if IsZoomed(window) != 0
            || GetWindowRect(window, &mut now) == 0
            || GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen) == 0
        {
            return;
        }
        let room = screen.rcWork;
        // To the sides and below there is a border nobody sees.
        let side = border(window);
        let (width, height) = ((now.right - now.left).min(room.right - room.left + 2 * side), (now.bottom - now.top).min(room.bottom - room.top + side));
        let (left, top) = (now.left.min(room.right + side - width).max(room.left - side), now.top.min(room.bottom + side - height).max(room.top));
        if (left, top, width, height) != (now.left, now.top, now.right - now.left, now.bottom - now.top) {
            SetWindowPos(window, std::ptr::null_mut(), left, top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// The least size with the borders to the left, to the right and below; there is none above. A window as large as
/// the screen is always allowed.
unsafe fn least_outside(window: HWND, inside: [u32; 2], screen: POINT) -> POINT {
    // SAFETY: as the caller's.
    let side = unsafe { border(window) };
    POINT { x: (inside[0] as i32 + 2 * side).min(screen.x), y: (inside[1] as i32 + side).min(screen.y) }
}

/// The thin line Windows 11 draws around a window; with high contrast it stays.
pub fn set_border(ui: &AppWindow, is_shown: bool) {
    let Some(window) = handle(ui) else { return };
    let colour = if is_shown { USUAL_BORDER } else { NO_BORDER };
    // SAFETY: the value is as large as is said. Windows 10 does not know it, and refuses.
    unsafe {
        DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR as u32, (&raw const colour).cast(), size_of::<u32>() as u32);
    }
}

/// Tells where the parts of the bar are, in the window's units.
pub fn bar_is(ui: &AppWindow) {
    let scale = ui.window().scale_factor();
    let px = |length: f32| (length * scale).round() as i32;
    BAR.set(Bar {
        height: px(ui.get_bar_height()),
        empty: [(px(ui.get_bar_empty_1_from()), px(ui.get_bar_empty_1_to())), (px(ui.get_bar_empty_2_from()), px(ui.get_bar_empty_2_to()))],
        enlarge: (px(ui.get_bar_enlarge_from()), px(ui.get_bar_enlarge_to())),
    });
}

/// How far a window's border reaches inside it, for the pointer.
unsafe fn border(window: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Shows the pointer over the enlarging button, of which only Windows knows.
fn point_at_enlarge(is_over: bool, is_pressed: bool) {
    if ENLARGE.replace((is_over, is_pressed)) == (is_over, is_pressed) {
        return;
    }
    let ui = UI.with_borrow(|ui| ui.clone());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            ui.set_enlarge_hovered(is_over);
            ui.set_enlarge_pressed(is_pressed);
        }
    });
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: Windows calls this with what belongs to each message.
    unsafe {
        match message {
            WM_NCCALCSIZE if w != 0 => {
                // The first of NCCALCSIZE_PARAMS. Windows writes to it too, so there is no Rust reference to it.
                let room = l as *mut RECT;
                let top = (*room).top;
                let answer = DefSubclassProc(window, message, w, l);
                if answer != 0 {
                    return answer;
                }
                // The title's room is the window's; enlarged, the border lies outside the screen.
                (*room).top = top + if IsZoomed(window) != 0 { border(window) } else { 0 };
                0
            }
            WM_GETMINMAXINFO => {
                let answer = DefSubclassProc(window, message, w, l);
                let sizes = l as *mut MINMAXINFO;
                if LEAST.get() != [0; 2] {
                    (*sizes).ptMinTrackSize = least_outside(window, LEAST.get(), (*sizes).ptMaxSize);
                }
                answer
            }
            WM_NCHITTEST => {
                let answer = DefSubclassProc(window, message, w, l);
                if answer != HTCLIENT as LRESULT {
                    return answer;
                }
                let mut at = POINT { x: (l & 0xffff) as i16 as i32, y: (l >> 16 & 0xffff) as i16 as i32 };
                ScreenToClient(window, &mut at);
                let bar = BAR.get();
                let is_in = |(from, to): (i32, i32)| at.x >= from && at.x < to;
                (match () {
                    // The upper border lies in the bar now.
                    _ if at.y < border(window) / 2 && IsZoomed(window) == 0 => {
                        let mut room = RECT::default();
                        let _ = GetClientRect(window, &mut room);
                        match border(window) {
                            corner if at.x < corner => HTTOPLEFT,
                            corner if at.x >= room.right - corner => HTTOPRIGHT,
                            _ => HTTOP,
                        }
                    }
                    _ if at.y >= bar.height => HTCLIENT,
                    _ if is_in(bar.enlarge) => HTMAXBUTTON,
                    _ if bar.empty.into_iter().any(is_in) => HTCAPTION,
                    _ => HTCLIENT,
                }) as LRESULT
            }
            WM_NCMOUSEMOVE => {
                let is_over = w == HTMAXBUTTON as WPARAM;
                point_at_enlarge(is_over, is_over && ENLARGE.get().1);
                if is_over {
                    let mut track =
                        TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: window, dwHoverTime: 0 };
                    TrackMouseEvent(&mut track);
                }
                DefSubclassProc(window, message, w, l)
            }
            WM_NCMOUSELEAVE => {
                point_at_enlarge(false, false);
                DefSubclassProc(window, message, w, l)
            }
            // Windows would draw a button of its own.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w == HTMAXBUTTON as WPARAM => {
                point_at_enlarge(true, true);
                0
            }
            WM_NCLBUTTONUP if w == HTMAXBUTTON as WPARAM => {
                let is_pressed = ENLARGE.get().1;
                point_at_enlarge(false, false);
                if is_pressed {
                    ShowWindow(window, if IsZoomed(window) != 0 { SW_RESTORE } else { SW_MAXIMIZE });
                }
                0
            }
            // On a finer or coarser display winit adds a title to the window's height. Windows' own rectangle
            // is right.
            WM_DPICHANGED if IsZoomed(window) == 0 => {
                let to = *(l as *const RECT);
                let answer = DefSubclassProc(window, message, w, l);
                SetWindowPos(window, std::ptr::null_mut(), to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE);
                set_icons(window);
                answer
            }
            WM_DPICHANGED => {
                let answer = DefSubclassProc(window, message, w, l);
                set_icons(window);
                answer
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(on_message), 1);
                DefSubclassProc(window, message, w, l)
            }
            _ => DefSubclassProc(window, message, w, l),
        }
    }
}
