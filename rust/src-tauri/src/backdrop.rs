//! DWM backdrop and window chrome helpers used by the panel.
//!
//! Ported from the WPF `DwmInterop`: rounded corners, dark title frame, Mica system backdrop
//! and the system accent colour. Raw Win32 calls go through `windows-sys` so the types never
//! collide with whatever `windows` version Tauri happens to use internally.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute};

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
const DWMSBT_MAINWINDOW: i32 = 2;
const DWMWCP_ROUND: i32 = 2;

#[repr(C)]
struct Margins {
    cx_left_width: i32,
    cx_right_width: i32,
    cy_top_height: i32,
    cy_bottom_height: i32,
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const Margins) -> i32;
}

fn set_int_attribute(hwnd: HWND, attribute: u32, value: i32) -> i32 {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            &value as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        )
    }
}

/// Windows 11 rounded corners. A no-op on older builds.
pub fn apply_rounded_corners(hwnd_raw: isize) {
    let _ = set_int_attribute(
        hwnd_raw as HWND,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    );
}

/// Tells DWM whether the window frame is dark.
pub fn apply_dark_frame(hwnd_raw: isize, dark: bool) {
    let _ = set_int_attribute(
        hwnd_raw as HWND,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        i32::from(dark),
    );
}

/// Extends the DWM frame over the whole client area so Mica can show through a transparent
/// WebView2 surface.
fn extend_frame(hwnd_raw: isize) {
    let margins = Margins {
        cx_left_width: -1,
        cx_right_width: -1,
        cy_top_height: -1,
        cy_bottom_height: -1,
    };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd_raw as HWND, &margins);
    }
}

/// Applies the Mica backdrop. Returns false when the system refuses it (older Windows), in
/// which case the caller paints an opaque surface instead.
pub fn try_apply_mica(hwnd_raw: isize, dark: bool) -> bool {
    apply_dark_frame(hwnd_raw, dark);
    extend_frame(hwnd_raw);

    let result = set_int_attribute(
        hwnd_raw as HWND,
        DWMWA_SYSTEMBACKDROP_TYPE,
        DWMSBT_MAINWINDOW,
    );
    result >= 0
}

/// The user's accent colour from DWM as `0xAARRGGBB`, falling back to the Windows blue.
pub fn accent_color() -> u32 {
    let mut colorization: u32 = 0;
    let mut opaque_blend = 0i32;
    let result = unsafe { DwmGetColorizationColor(&mut colorization, &mut opaque_blend) };
    if result >= 0 && colorization != 0 {
        colorization
    } else {
        0xFF00_67C0
    }
}
