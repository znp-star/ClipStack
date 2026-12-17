mod backdrop;
mod hotkey_probe;
mod webview_power;

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};

static IS_DARK: AtomicBool = AtomicBool::new(false);
static MICA_AVAILABLE: AtomicBool = AtomicBool::new(false);
static WEBVIEW_SUSPENDED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Appearance {
    dark: bool,
    mica: bool,
    accent: String,
}

fn current_appearance() -> Appearance {
    Appearance {
        dark: IS_DARK.load(Ordering::Relaxed),
        mica: MICA_AVAILABLE.load(Ordering::Relaxed),
        accent: format!("#{:06X}", backdrop::accent_color() & 0x00FF_FFFF),
    }
}

fn raw_hwnd(window: &tauri::WebviewWindow) -> Result<isize, String> {
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    Ok(hwnd.0 as isize)
}

/// Applies the theme to the native window frame and remembers the result so the frontend can
/// pick the translucent (Mica) or opaque (fallback) surface.
#[tauri::command]
fn apply_theme(app: AppHandle, dark: bool) -> Result<Appearance, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "main window is not available".to_string())?;
    let hwnd = raw_hwnd(&window)?;

    let mica = backdrop::try_apply_mica(hwnd, dark);
    IS_DARK.store(dark, Ordering::Relaxed);
    MICA_AVAILABLE.store(mica, Ordering::Relaxed);

    Ok(current_appearance())
}

#[tauri::command]
fn appearance() -> Appearance {
    current_appearance()
}

#[tauri::command]
fn show_panel(app: AppHandle) -> Result<(), String> {
    show_and_focus(&app);
    Ok(())
}

#[tauri::command]
fn hide_panel(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "main window is not available".to_string())?;
    window.hide().map_err(|error| error.to_string())
}

pub fn show_and_focus(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if WEBVIEW_SUSPENDED.swap(false, Ordering::AcqRel) {
        webview_power::show_and_resume(app);
    }

    let _ = window.show();
    if let Ok(hwnd) = raw_hwnd(&window) {
        force_foreground(hwnd);
    }
    let _ = window.set_focus();
    let _ = app.emit("panel://shown", ());
}

/// Brings the panel to the foreground, including the thread-input fallback used by the WPF
/// build for cases where Windows refuses a plain `SetForegroundWindow`.
fn force_foreground(hwnd_raw: isize) {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    let hwnd = hwnd_raw as *mut c_void;
    unsafe {
        if GetForegroundWindow() == hwnd {
            return;
        }

        ShowWindow(hwnd, SW_RESTORE);
        if SetForegroundWindow(hwnd) != 0 {
            return;
        }

        let foreground = GetForegroundWindow();
        let foreground_thread = if foreground.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, std::ptr::null_mut())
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

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            apply_theme,
            appearance,
            show_panel,
            hide_panel
        ])
        .setup(|app| {
            let paths = clipstack_core::paths::AppPaths::discover();
            eprintln!("P0 data root: {}", paths.root().display());

            let window = app
                .get_webview_window("main")
                .expect("main window is declared in tauri.conf.json");
            if let Ok(hwnd) = raw_hwnd(&window) {
                backdrop::apply_rounded_corners(hwnd);
                let mica = backdrop::try_apply_mica(hwnd, false);
                MICA_AVAILABLE.store(mica, Ordering::Relaxed);
                eprintln!("P0 backdrop: mica={mica}");
            }

            hotkey_probe::start(app.handle().clone());

            // The P0 prototype opens the panel once at startup; production keeps it hidden
            // until the hotkey, tray or a second launch asks for it.
            show_and_focus(app.handle());

            if std::env::var("CLIPSTACK_P0_MEMORY_LOW").as_deref() == Ok("1") {
                webview_power::set_memory_target(app.handle(), true);
            }

            // P0 automation: `CLIPSTACK_P0_AUTOHIDE_MS=3000` hides the panel after a short
            // delay so the hidden-state memory can be measured without UI automation.
            // `CLIPSTACK_P0_OPTIMIZE_HIDDEN=1` additionally asks WebView2 to lower its memory
            // target and suspend while hidden; the hotkey path resumes it again.
            if let Some(delay) = std::env::var("CLIPSTACK_P0_AUTOHIDE_MS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
            {
                let optimize = std::env::var("CLIPSTACK_P0_OPTIMIZE_HIDDEN").as_deref() == Ok("1");
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    let for_hide = handle.clone();
                    let _ = handle.run_on_main_thread(move || {
                        if let Some(window) = for_hide.get_webview_window("main") {
                            let _ = window.hide();
                            eprintln!("P0 auto-hide after {delay} ms");
                        }
                        if optimize {
                            WEBVIEW_SUSPENDED.store(true, Ordering::Release);
                            webview_power::hide_and_suspend(&for_hide);
                        }
                    });
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ClipStack");
}
