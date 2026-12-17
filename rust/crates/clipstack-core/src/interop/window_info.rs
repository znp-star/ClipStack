//! Foreground window helpers: process name, title, shell-surface detection and activation.

use std::ffi::c_void;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

pub type WindowHandle = isize;
pub const NO_WINDOW: WindowHandle = 0;

fn as_hwnd(handle: WindowHandle) -> *mut c_void {
    handle as *mut c_void
}

pub fn get_foreground() -> WindowHandle {
    unsafe { GetForegroundWindow() as WindowHandle }
}

pub fn is_window(handle: WindowHandle) -> bool {
    handle != NO_WINDOW && unsafe { IsWindow(as_hwnd(handle)) != 0 }
}

/// Brings a window to the foreground; false when Windows refuses the request.
pub fn activate(handle: WindowHandle) -> bool {
    handle != NO_WINDOW && unsafe { SetForegroundWindow(as_hwnd(handle)) != 0 }
}

/// Process id that owns a window, or 0 when the handle is gone.
pub fn get_process_id(handle: WindowHandle) -> u32 {
    if !is_window(handle) {
        return 0;
    }
    let mut process_id = 0u32;
    unsafe {
        GetWindowThreadProcessId(as_hwnd(handle), &mut process_id);
    }
    process_id
}

/// Process name (without extension) and window title of a window handle.
pub fn describe(handle: WindowHandle) -> (Option<String>, Option<String>) {
    if !is_window(handle) {
        return (None, None);
    }
    (get_process_name(handle), get_title(handle))
}

pub fn get_process_name(handle: WindowHandle) -> Option<String> {
    if !is_window(handle) {
        return None;
    }

    let mut process_id = 0u32;
    unsafe {
        GetWindowThreadProcessId(as_hwnd(handle), &mut process_id);
    }
    if process_id == 0 {
        return None;
    }

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if process.is_null() {
        return None;
    }

    let mut buffer = vec![0u16; 1024];
    let mut size = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
    unsafe {
        CloseHandle(process);
    }
    if ok == 0 || size == 0 {
        return None;
    }

    let full_path = String::from_utf16_lossy(&buffer[..size as usize]);
    Path::new(&full_path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
}

pub fn get_title(handle: WindowHandle) -> Option<String> {
    if !is_window(handle) {
        return None;
    }

    let length = unsafe { GetWindowTextLengthW(as_hwnd(handle)) };
    if length <= 0 {
        return None;
    }

    let mut buffer = vec![0u16; length as usize + 1];
    let copied =
        unsafe { GetWindowTextW(as_hwnd(handle), buffer.as_mut_ptr(), buffer.len() as i32) };
    if copied > 0 {
        Some(String::from_utf16_lossy(&buffer[..copied as usize]))
    } else {
        None
    }
}

pub fn get_class_name(handle: WindowHandle) -> Option<String> {
    if !is_window(handle) {
        return None;
    }

    let mut buffer = vec![0u16; 256];
    let copied =
        unsafe { GetClassNameW(as_hwnd(handle), buffer.as_mut_ptr(), buffer.len() as i32) };
    if copied > 0 {
        Some(String::from_utf16_lossy(&buffer[..copied as usize]))
    } else {
        None
    }
}

/// True for the taskbar, its notification area and the desktop. Those windows are what the
/// foreground turns into when the panel is opened from the tray: they cannot receive a paste,
/// so the caller should keep the previous real target instead.
pub fn is_shell_surface(handle: WindowHandle) -> bool {
    matches!(
        get_class_name(handle).as_deref(),
        Some(
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "TrayNotifyWnd"
                | "NotifyIconOverflowWindow"
                | "Progman"
                | "WorkerW"
        )
    )
}

/// False when the process cannot be opened at all, which on Windows normally means it runs at
/// a higher integrity level (UIPI will also block our input).
pub fn can_query_process(handle: WindowHandle) -> bool {
    let process_id = get_process_id(handle);
    if process_id == 0 {
        return false;
    }

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if process.is_null() {
        return false;
    }
    unsafe {
        CloseHandle(process);
    }
    true
}

/// Brings a window to the foreground, including the thread-input fallback used by the WPF
/// build for cases where Windows refuses a plain `SetForegroundWindow`.
pub fn force_foreground(handle: WindowHandle) {
    if handle == NO_WINDOW {
        return;
    }
    let hwnd = as_hwnd(handle);

    unsafe {
        if GetForegroundWindow() == hwnd {
            return;
        }

        ShowWindow(hwnd, SW_RESTORE);
        if SetForegroundWindow(hwnd) != 0 {
            return;
        }

        // Fallback: temporarily share the input queue with the current foreground thread.
        let foreground = GetForegroundWindow();
        let foreground_thread = if foreground.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, ptr::null_mut())
        };
        let current_thread = GetCurrentThreadId();
        if foreground_thread == 0 || foreground_thread == current_thread {
            return;
        }

        if AttachThreadInput(current_thread, foreground_thread, 1) == 0 {
            return;
        }

        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        AttachThreadInput(current_thread, foreground_thread, 0);
    }
}
