//! Panel visibility, focus restoration and DWM theme application.

use std::sync::atomic::Ordering;

use clipstack_core::interop::{FocusRestore, NO_WINDOW, WindowHandle, dwm, window_info};
use tauri::{AppHandle, Emitter, Manager, Theme, WebviewWindow, Window, WindowEvent};

use crate::dto::Appearance;
use crate::state::{AppState, PasteTarget};

pub fn raw_hwnd(window: &WebviewWindow) -> Result<isize, String> {
    window
        .hwnd()
        .map(|hwnd| hwnd.0 as isize)
        .map_err(|error| error.to_string())
}

pub fn appearance(state: &AppState) -> Appearance {
    Appearance {
        dark: state.dark.load(Ordering::Relaxed),
        mica: state.mica.load(Ordering::Relaxed),
        accent: format!("#{:06X}", dwm::accent_color() & 0x00FF_FFFF),
    }
}

pub fn initial_dark(setting: &str, window: &WebviewWindow) -> bool {
    match setting {
        "dark" => true,
        "light" => false,
        _ => matches!(window.theme(), Ok(Theme::Dark)),
    }
}

pub fn apply_theme(
    window: &WebviewWindow,
    state: &AppState,
    dark: bool,
) -> Result<Appearance, String> {
    let hwnd = raw_hwnd(window)?;
    dwm::apply_rounded_corners(hwnd);
    let mica = dwm::try_apply_mica(hwnd, dark);
    state.dark.store(dark, Ordering::Relaxed);
    state.mica.store(mica, Ordering::Relaxed);
    Ok(appearance(state))
}

/// Remembers the window a paste should go to. Opening the panel from the tray leaves the
/// taskbar (or desktop) in the foreground, which cannot take a paste, so the last real
/// application window is reused instead.
pub fn resolve_paste_target(state: &AppState) -> WindowHandle {
    let foreground = window_info::get_foreground();
    if window_info::is_shell_surface(foreground) {
        let last = state
            .last_target
            .lock()
            .map(|value| *value)
            .unwrap_or(NO_WINDOW);
        return if last != NO_WINDOW { last } else { foreground };
    }

    if let Ok(mut last) = state.last_target.lock() {
        *last = foreground;
    }
    foreground
}

pub fn save_target(state: &AppState, target: WindowHandle) {
    if let Ok(mut slot) = state.target.lock() {
        *slot = PasteTarget {
            hwnd: target,
            focus: FocusRestore::capture(target),
        };
    }
}

pub fn show_panel(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<AppState>();
    let target = resolve_paste_target(&state);
    save_target(&state, target);
    show_window(&window, app);
}

fn show_window(window: &WebviewWindow, app: &AppHandle) {
    let _ = window.show();
    if let Ok(hwnd) = raw_hwnd(window) {
        window_info::force_foreground(hwnd);
    }
    let _ = window.set_focus();
    let _ = app.emit("panel://shown", ());
}

/// Re-shows the panel after a paste could not be delivered, keeping the remembered target.
pub fn show_panel_after_failure(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        show_window(&window, app);
    }
}

pub fn hide_panel(app: &AppHandle, return_focus: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.hide();

    if return_focus {
        let state = app.state::<AppState>();
        if let Ok(target) = state.target.lock()
            && target.hwnd != NO_WINDOW
        {
            match target.focus.as_ref() {
                Some(focus) => focus.restore(target.hwnd),
                None => {
                    window_info::activate(target.hwnd);
                }
            }
        }
    }
}

pub fn toggle_panel(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        hide_panel(app, false);
    } else {
        show_panel(app);
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    match event {
        WindowEvent::Focused(false) => {
            // A freshly shown window can report focus loss before activation settles; re-check
            // on the next turn instead of hiding immediately (same as the WPF dispatcher check).
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(40));
                let inner = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let Some(window) = inner.get_webview_window("main") else {
                        return;
                    };
                    let state = inner.state::<AppState>();
                    if state.suppress_deactivate.load(Ordering::Acquire) {
                        return;
                    }
                    if window.is_visible().unwrap_or(false) && !window.is_focused().unwrap_or(false)
                    {
                        let _ = window.hide();
                    }
                });
            });
        }
        WindowEvent::ThemeChanged(theme) => {
            let state = app.state::<AppState>();
            let preference = state
                .settings
                .lock()
                .map(|settings| settings.current().theme.clone())
                .unwrap_or_else(|_| "system".to_string());
            if preference == "system"
                && let Some(webview) = app.get_webview_window("main")
                && let Ok(appearance) = apply_theme(&webview, &state, matches!(theme, Theme::Dark))
            {
                let _ = app.emit("theme://changed", appearance);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            // Closing the panel hides it; quitting goes through the tray/app exit.
            api.prevent_close();
            let _ = window.hide();
        }
        _ => {}
    }
}
