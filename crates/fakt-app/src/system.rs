//! How the user has the system show things, as far as the window has to go by it.

/// Read again when the window gets the focus: the user changes it in another one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Appearance {
    /// Windows' high contrast: the ground and the ink of all there is, as 0xRRGGBB.
    pub contrast: Option<(u32, u32)>,
    /// Nothing is to move.
    pub still: bool,
}

#[cfg(windows)]
pub fn appearance() -> Appearance {
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, size: u32, value: *mut std::ffi::c_void, flags: u32) -> i32;
        fn GetSysColor(index: i32) -> u32;
    }
    const GET_HIGH_CONTRAST: u32 = 0x42;
    const GET_ANIMATION: u32 = 0x1042;
    const WINDOW: i32 = 5;
    const WINDOW_TEXT: i32 = 8;
    let mut contrast = HighContrast { size: size_of::<HighContrast>() as u32, flags: 0, scheme: std::ptr::null_mut() };
    let mut animates: i32 = 1;
    // Windows has the parts of a colour the other way round.
    let colour = |bgr: u32| (bgr & 0xff) << 16 | bgr & 0xff00 | bgr >> 16 & 0xff;
    // SAFETY: each call gets a value of the kind and size the system fills in.
    unsafe {
        let is_known = SystemParametersInfoW(GET_HIGH_CONTRAST, contrast.size, (&raw mut contrast).cast(), 0) != 0;
        SystemParametersInfoW(GET_ANIMATION, 0, (&raw mut animates).cast(), 0);
        let is_on = is_known && contrast.flags & 1 != 0;
        Appearance { contrast: is_on.then(|| (colour(GetSysColor(WINDOW)), colour(GetSysColor(WINDOW_TEXT)))), still: animates == 0 }
    }
}

/// GNOME and the desktops that share its settings say whether things move. High contrast there is a theme for
/// GTK, whose colours nobody else is told.
#[cfg(target_os = "linux")]
pub fn appearance() -> Appearance {
    let told =
        std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "enable-animations"]).stderr(std::process::Stdio::null()).output();
    Appearance { contrast: None, still: told.is_ok_and(|t| t.stdout.starts_with(b"false")) }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn appearance() -> Appearance {
    Appearance::default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_system_can_be_asked() {
        let told = super::appearance();
        assert_eq!(told, super::appearance());
        assert!(told.contrast.is_none_or(|(ground, ink)| ground != ink && ground <= 0xffffff && ink <= 0xffffff));
    }
}
