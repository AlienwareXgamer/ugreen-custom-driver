#![allow(dead_code)]

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Converts 8-bit RGB channels to Win32 `COLORREF` (`0x00BBGGRR`).
pub const fn colorref_rgb(r: u8, g: u8, b: u8) -> u32 {
    ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

/// `#0D0F14` chrome caption color in Win32 `COLORREF` (`0x00BBGGRR`).
pub const CAPTION_COLOR_OBSIDIAN: u32 = colorref_rgb(0x0D, 0x0F, 0x14);
/// `#1E222B` hairline border color in Win32 `COLORREF` (`0x00BBGGRR`).
pub const BORDER_COLOR_OBSIDIAN: u32 = colorref_rgb(0x1E, 0x22, 0x2B);

/// Applies Windows 11 DWM immersive dark mode, rounded corners, Obsidian caption & border
/// colors, and optional Mica Alt (`DWMSBT_TABBEDWINDOW`) via `raw-window-handle`.
#[cfg(windows)]
pub fn apply_win11_chrome<W: HasWindowHandle>(window: &W, mica_alt: bool) -> bool {
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut c_void);
    if hwnd.0.is_null() {
        return false;
    }

    // SAFETY: `hwnd` is borrowed directly from the live top-level Win32 window handle and every
    // attribute payload matches the documented `DwmSetWindowAttribute` 4-byte integer size.
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            std::mem::size_of::<i32>() as u32,
        );

        let corner: i32 = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            std::mem::size_of::<i32>() as u32,
        );

        let caption: u32 = CAPTION_COLOR_OBSIDIAN;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let border: u32 = BORDER_COLOR_OBSIDIAN;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let backdrop: i32 = if mica_alt {
            DWMSBT_TABBEDWINDOW.0
        } else {
            DWMSBT_NONE.0
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const backdrop).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }

    true
}

#[cfg(not(windows))]
pub fn apply_win11_chrome<W: HasWindowHandle>(_window: &W, _mica_alt: bool) -> bool {
    let _ = (
        RawWindowHandle::Web,
        CAPTION_COLOR_OBSIDIAN,
        BORDER_COLOR_OBSIDIAN,
    );
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_colorref_uses_bbggrr_byte_order() {
        assert_eq!(CAPTION_COLOR_OBSIDIAN, 0x0014_0F0D);
        assert_eq!(BORDER_COLOR_OBSIDIAN, 0x002B_221E);
    }
}
