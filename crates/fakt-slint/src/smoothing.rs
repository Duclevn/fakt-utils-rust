//! Text as the user has set it in Windows: ClearType, gray, or no smoothing at all, which stays gray here.

#[cfg(windows)]
pub fn follow_system() {
    use i_slint_renderer_software::{TextSmoothing, set_text_smoothing};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FE_FONTSMOOTHINGCLEARTYPE, FE_FONTSMOOTHINGORIENTATIONBGR, SPI_GETFONTSMOOTHING, SPI_GETFONTSMOOTHINGORIENTATION, SPI_GETFONTSMOOTHINGTYPE,
        SystemParametersInfoW,
    };
    let read = |what| {
        let mut value = 0u32;
        // SAFETY: each of these writes one 32-bit number.
        (unsafe { SystemParametersInfoW(what, 0, (&raw mut value).cast(), 0) } != 0).then_some(value)
    };
    let is_clear_type = read(SPI_GETFONTSMOOTHING).is_some_and(|on| on != 0) && read(SPI_GETFONTSMOOTHINGTYPE) == Some(FE_FONTSMOOTHINGCLEARTYPE);
    set_text_smoothing(match read(SPI_GETFONTSMOOTHINGORIENTATION) {
        _ if !is_clear_type => TextSmoothing::Gray,
        Some(FE_FONTSMOOTHINGORIENTATIONBGR) => TextSmoothing::Bgr,
        _ => TextSmoothing::Rgb,
    });
}

/// Elsewhere text stays as Slint draws it.
#[cfg(not(windows))]
pub fn follow_system() {}
