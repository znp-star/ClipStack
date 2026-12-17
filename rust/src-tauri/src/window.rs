//! Panel visibility, focus restoration, hover-preview placement and DWM theme application.

use std::sync::atomic::Ordering;

use clipstack_core::interop::monitors;
use clipstack_core::interop::{FocusRestore, NO_WINDOW, WindowHandle, dwm, window_info};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Theme, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

use crate::dto::Appearance;
use crate::state::{AppState, PasteTarget, PreviewState};

const PREVIEW_WINDOW: &str = "preview";
const PREVIEW_PADDING: f64 = 8.0;
const PREVIEW_GAP: f64 = 8.0;
const PREVIEW_MAX_WIDTH: f64 = 520.0;
const PREVIEW_MIN_WIDTH: f64 = 240.0;
/// Maximum height of the card itself (text cap 440 + border and 4px padding on both sides).
const PREVIEW_MAX_CARD_HEIGHT: f64 = 450.0;
/// Border (1px) + 4px padding on both sides around the tip content.
const PREVIEW_CARD_CHROME: f64 = 10.0;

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

/// Applies a stored theme preference ("system" / "light" / "dark") to the panel and notifies
/// every webview (the preview window uses the same palette).
pub fn apply_theme_preference(
    app: &AppHandle,
    state: &AppState,
    preference: &str,
) -> Result<Appearance, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "main window is missing".to_string())?;
    let dark = match preference {
        "dark" => true,
        "light" => false,
        _ => matches!(window.theme(), Ok(Theme::Dark)),
    };
    let appearance = apply_theme(&window, state, dark)?;
    let _ = app.emit("theme://changed", appearance.clone());
    Ok(appearance)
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

/// The preview window is created lazily on the first hover tip and destroyed whenever the
/// panel hides, so a closed panel only keeps the main WebView2 process group alive.
pub fn ensure_preview_window(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(PREVIEW_WINDOW).is_some() {
        return Ok(());
    }

    let preview =
        WebviewWindowBuilder::new(app, PREVIEW_WINDOW, WebviewUrl::App("index.html".into()))
            .title("ClipStack Preview")
            .inner_size(360.0, 200.0)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .visible(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .focused(false)
            .disable_drag_drop_handler()
            .build()
            .map_err(|error| format!("preview window could not be created: {error}"))?;

    if let Ok(hwnd) = raw_hwnd(&preview) {
        window_info::make_non_activating_overlay(hwnd);
    }
    Ok(())
}

pub fn discard_preview(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        clear_preview(app, &state);
    } else {
        destroy_preview_window(app);
    }
}

pub fn show_panel(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<AppState>();
    clear_preview(app, &state);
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

pub fn hide_preview_window(app: &AppHandle) {
    if let Some(preview) = app.get_webview_window(PREVIEW_WINDOW)
        && let Ok(hwnd) = raw_hwnd(&preview)
    {
        window_info::hide_overlay(hwnd);
    }
}

fn destroy_preview_window(app: &AppHandle) {
    if let Some(preview) = app.get_webview_window(PREVIEW_WINDOW) {
        let _ = preview.destroy();
    }
}

/// Hides the overlay while keeping the preview WebView warm for the next hover on this panel.
fn hide_preview_overlay(app: &AppHandle, state: &AppState) {
    if let Ok(mut slot) = state.preview.lock() {
        *slot = None;
    }
    hide_preview_window(app);
    let _ = app.emit_to(PREVIEW_WINDOW, "preview://hide", ());
}

/// Drops state, hides and destroys the preview window, releasing its WebView2 processes.
fn clear_preview(app: &AppHandle, state: &AppState) {
    if let Ok(mut slot) = state.preview.lock() {
        *slot = None;
    }
    let _ = app.emit_to(PREVIEW_WINDOW, "preview://hide", ());
    destroy_preview_window(app);
}

pub fn hide_panel_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    if let Some(state) = app.try_state::<AppState>() {
        clear_preview(app, &state);
    } else {
        hide_preview_window(app);
    }
    let _ = app.emit("panel://hidden", ());
}

pub fn hide_panel(app: &AppHandle, return_focus: bool) {
    hide_panel_window(app);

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

pub fn hide_preview_tip(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        hide_preview_overlay(app, &state);
    } else {
        hide_preview_window(app);
    }
}

/// Makes the preview window visible beside the panel at the row anchor with a provisional
/// card size; the card measures its content and calls `place_preview` to fit exactly.
pub fn show_preview_window(app: &AppHandle, preview: &PreviewState) -> Result<(), String> {
    place_preview_window(app, preview, 160.0, 44.0)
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

/// Chooses which side of the panel has room for the preview and the maximum card width.
pub fn preview_hint(app: &AppHandle) -> Option<(&'static str, f64)> {
    let main = app.get_webview_window("main")?;
    let hwnd = raw_hwnd(&main).ok()?;
    let monitor = monitors::for_window(hwnd);
    let scale = main
        .scale_factor()
        .ok()
        .filter(|value| *value > 0.0)
        .unwrap_or(f64::from(monitor.dpi) / 96.0);
    let (left, _, width, _) = window_info::window_rect(hwnd)?;

    let gap = PREVIEW_GAP * scale;
    let right_room = (f64::from(monitor.work_x) + f64::from(monitor.work_width)
        - f64::from(left)
        - f64::from(width)
        - gap)
        / scale;
    let left_room = (f64::from(left) - f64::from(monitor.work_x) - gap) / scale;

    // Right first: it is the side the list reads towards. The left side only wins when the
    // right one is too narrow to be worth it, because flipping sides on a near-tie looks random.
    let use_right = right_room >= 300.0 || right_room >= left_room;
    let room = if use_right { right_room } else { left_room };
    let max_width = room.clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH);
    Some((if use_right { "right" } else { "left" }, max_width))
}

/// Sizes and places the preview card next to the panel and shows the overlay window.
pub fn place_preview_window(
    app: &AppHandle,
    preview_state: &PreviewState,
    card_width: f64,
    card_height: f64,
) -> Result<(), String> {
    let preview = app
        .get_webview_window(PREVIEW_WINDOW)
        .ok_or_else(|| "preview window is missing".to_string())?;
    let main = app
        .get_webview_window("main")
        .ok_or_else(|| "main window is missing".to_string())?;
    let hwnd = raw_hwnd(&main)?;
    let monitor = monitors::for_window(hwnd);
    let scale = main
        .scale_factor()
        .ok()
        .filter(|value| *value > 0.0)
        .unwrap_or(f64::from(monitor.dpi) / 96.0);
    let (panel_left, panel_top, panel_width, _panel_height) = window_info::window_rect(hwnd)
        .ok_or_else(|| "panel window rect unavailable".to_string())?;

    let card_width = card_width.clamp(160.0, preview_state.max_width + PREVIEW_CARD_CHROME);
    let card_height = card_height.clamp(32.0, PREVIEW_MAX_CARD_HEIGHT);

    let padding = PREVIEW_PADDING * scale;
    let window_width = (card_width + PREVIEW_PADDING * 2.0) * scale;
    let window_height = (card_height + PREVIEW_PADDING * 2.0) * scale;

    let raw_x = if preview_state.side == "right" {
        f64::from(panel_left) + f64::from(panel_width)
    } else {
        f64::from(panel_left) - window_width
    };

    // Card top hugs the anchor row, offset 8 DIP above like the WPF Popup.
    let raw_card_top = f64::from(panel_top) + preview_state.anchor_y * scale - 8.0 * scale;
    let min_card_top = f64::from(monitor.work_y) + 4.0 * scale;
    let max_card_top =
        f64::from(monitor.work_y + monitor.work_height) - 4.0 * scale - card_height * scale;
    let card_top = raw_card_top.clamp(
        min_card_top.min(max_card_top),
        max_card_top.max(min_card_top),
    );
    let raw_y = card_top - padding;

    let min_x = f64::from(monitor.work_x) + 4.0 * scale;
    let max_x = f64::from(monitor.work_x + monitor.work_width) - window_width - 4.0 * scale;
    let x = raw_x.clamp(min_x.min(max_x), max_x.max(min_x));

    preview
        .set_size(PhysicalSize::new(
            window_width.round().max(1.0) as u32,
            window_height.round().max(1.0) as u32,
        ))
        .map_err(|error| error.to_string())?;
    preview
        .set_position(PhysicalPosition::new(
            x.round() as i32,
            raw_y.round() as i32,
        ))
        .map_err(|error| error.to_string())?;
    let preview_hwnd = raw_hwnd(&preview)?;
    if !window_info::is_window_visible(preview_hwnd) {
        // Show through Win32 directly with SW_SHOWNOACTIVATE (plus NOACTIVATE/TRANSPARENT
        // ex-styles) so the overlay never activates or takes foreground from the panel.
        window_info::make_non_activating_overlay(preview_hwnd);
        window_info::show_overlay_no_activate(preview_hwnd);
    }
    Ok(())
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    if window.label() != "main" {
        return;
    }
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
                    let Some(state) = inner.try_state::<AppState>() else {
                        return;
                    };
                    if state.suppress_deactivate.load(Ordering::Acquire) || state.dev_keep_visible {
                        return;
                    }
                    if window.is_visible().unwrap_or(false) && !window.is_focused().unwrap_or(false)
                    {
                        let preview = inner
                            .get_webview_window("preview")
                            .and_then(|preview| raw_hwnd(&preview).ok());
                        // Our own overlay must never make the panel disappear: if the preview
                        // somehow took the foreground, hand it back to the panel instead.
                        if let Some(preview_hwnd) = preview
                            && window_info::is_window_visible(preview_hwnd)
                            && window_info::get_foreground() == preview_hwnd
                        {
                            if let Ok(main_hwnd) = raw_hwnd(&window) {
                                window_info::force_foreground(main_hwnd);
                            }
                            return;
                        }
                        hide_panel_window(&inner);
                    }
                });
            });
        }
        WindowEvent::ThemeChanged(theme) => {
            // Tauri can raise theme events while creating windows, before `setup` has
            // managed AppState; ignore those until the state exists.
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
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
            hide_panel_window(app);
        }
        _ => {}
    }
}
