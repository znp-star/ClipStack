//! A hidden top-level window used to receive clipboard and hotkey notifications without
//! bringing a visible window into the app.
//!
//! It must be a real top-level window, not a message-only (`HWND_MESSAGE`) one: the clipboard
//! listener only reports `WM_CLIPBOARDUPDATE` to top-level windows. `WS_EX_TOOLWINDOW` plus
//! never calling `ShowWindow` keeps it invisible and out of Alt+Tab.

use std::ffi::c_void;
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, RegisterClassExW, SetWindowLongPtrW, UnregisterClassW, WM_NCCREATE,
    WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

static CLASS_SEQUENCE: AtomicU32 = AtomicU32::new(0);

type Handler = Box<dyn FnMut(&mut WindowMessage) + Send>;

pub struct WindowMessage {
    pub hwnd: HWND,
    pub msg: u32,
    pub wparam: WPARAM,
    pub lparam: LPARAM,
    /// Set to true to stop the default window procedure.
    pub handled: bool,
    pub result: LRESULT,
}

impl WindowMessage {
    fn new(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Self {
        Self {
            hwnd,
            msg,
            wparam,
            lparam,
            handled: false,
            result: 0,
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let create = lparam as *const CREATESTRUCTW;
            if !create.is_null() {
                let handler = (*create).lpCreateParams as *mut Handler;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, handler as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        let handler_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Handler;
        if !handler_ptr.is_null() {
            let handler = &mut *handler_ptr;
            let mut message = WindowMessage::new(hwnd, msg, wparam, lparam);
            handler(&mut message);
            if message.handled {
                return message.result;
            }
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub struct MessageWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
    instance: HINSTANCE,
    // Keeps the closure behind `GWLP_USERDATA` alive until after the window is destroyed.
    _handler: Box<Handler>,
}

impl MessageWindow {
    /// Creates the hidden window on the calling thread. Messages are delivered on the thread
    /// that pumps this thread's message queue (e.g. `GetMessageW` or the Tauri event loop).
    pub fn new(
        class_name_prefix: &str,
        handler: impl FnMut(&mut WindowMessage) + Send + 'static,
    ) -> Result<Self, String> {
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        if instance.is_null() {
            return Err(format!(
                "GetModuleHandleW failed: {}",
                io::Error::last_os_error()
            ));
        }

        let sequence = CLASS_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let class_name: Vec<u16> = format!("{class_name_prefix}.{}.{sequence}", std::process::id())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let window_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: ptr::null_mut(),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };

        if unsafe { RegisterClassExW(&window_class) } == 0 {
            return Err(format!(
                "RegisterClassExW failed: {}",
                io::Error::last_os_error()
            ));
        }

        let mut handler: Box<Handler> = Box::new(Box::new(handler));
        let handler_ptr = (&mut *handler) as *mut Handler as *const c_void;

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                handler_ptr,
            )
        };

        if hwnd.is_null() {
            let error = io::Error::last_os_error();
            unsafe {
                UnregisterClassW(class_name.as_ptr(), instance);
            }
            return Err(format!("CreateWindowExW failed: {error}"));
        }

        Ok(Self {
            hwnd,
            class_name,
            instance,
            _handler: handler,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            UnregisterClassW(self.class_name.as_ptr(), self.instance);
        }
    }
}
