//! Minimal P0 probe for the global hotkey path.
//!
//! Production code will move this into `clipstack-core` together with conflict detection and
//! rebinding. The probe already uses the real Win32 mechanism (a hidden top-level window with
//! `RegisterHotKey` and its own message pump) so the hotkey-to-panel latency measured here is
//! representative, including the thread hop into Tauri's event loop.

use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;
use std::time::Instant;

use tauri::{AppHandle, Emitter};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassExW,
    TranslateMessage, WM_HOTKEY, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Ctrl+Shift+F9 during P0 so the probe can coexist with the running WPF ClipStack, which
/// owns Ctrl+Shift+V.
const PROBE_VK: u32 = 0x78; // F9
const HOTKEY_ID: i32 = 0x0C51;

static APP: OnceLock<AppHandle> = OnceLock::new();

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if msg == WM_HOTKEY && wparam as i32 == HOTKEY_ID {
        let received = Instant::now();
        if let Some(app) = APP.get().cloned() {
            let app_for_show = app.clone();
            let _ = app.run_on_main_thread(move || {
                crate::show_and_focus(&app_for_show);
                let elapsed = received.elapsed();
                eprintln!(
                    "P0 hotkey -> panel shown: {:.1} ms",
                    elapsed.as_secs_f64() * 1000.0
                );
                let _ = app_for_show.emit(
                    "probe://hotkey",
                    serde_json::json!({ "latency_ms": elapsed.as_secs_f64() * 1000.0 }),
                );
            });
        }
        return 0;
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Starts the probe thread. Failure is logged but never blocks startup: the P0 page can still
/// be shown by running the app again or from the browser dev shell.
pub fn start(app: AppHandle) {
    let _ = APP.set(app);

    let spawned = std::thread::Builder::new()
        .name("ClipStack.HotkeyProbe".into())
        .spawn(|| {
            let class_name = wide("ClipStack.P0Hotkey");
            let title = wide("ClipStack.P0Hotkey");
            let instance = unsafe { GetModuleHandleW(ptr::null()) };
            if instance.is_null() {
                eprintln!("P0 hotkey probe: GetModuleHandleW failed");
                return;
            }

            let wc = WNDCLASSEXW {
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
            if unsafe { RegisterClassExW(&wc) } == 0 {
                eprintln!("P0 hotkey probe: RegisterClassExW failed");
                return;
            }

            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    instance,
                    ptr::null(),
                )
            };
            if hwnd.is_null() {
                eprintln!("P0 hotkey probe: CreateWindowExW failed");
                return;
            }

            let registered = unsafe {
                RegisterHotKey(
                    hwnd,
                    HOTKEY_ID,
                    MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                    PROBE_VK,
                )
            };
            if registered == 0 {
                eprintln!("P0 hotkey probe: Ctrl+Shift+F9 is already taken");
                return;
            }
            eprintln!("P0 hotkey probe listening on Ctrl+Shift+F9");

            let mut msg: MSG = unsafe { std::mem::zeroed() };
            loop {
                let result = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
                if result <= 0 {
                    break;
                }
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });

    if let Err(error) = spawned {
        eprintln!("P0 hotkey probe thread failed to start: {error}");
    }
}
