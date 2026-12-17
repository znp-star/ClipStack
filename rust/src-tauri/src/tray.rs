//! Notification-area icon and native Windows menu.

use std::sync::atomic::Ordering;

use clipstack_core::interop::window_info;
use clipstack_core::logging;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::state::AppState;
use crate::window;

const TRAY_ID: &str = "main-tray";

pub struct TrayHandles {
    pause: CheckMenuItem<Wry>,
    theme_system: CheckMenuItem<Wry>,
    theme_light: CheckMenuItem<Wry>,
    theme_dark: CheckMenuItem<Wry>,
    update: MenuItem<Wry>,
}

pub fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let open = MenuItem::with_id(app, "tray.open", "打开面板", true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "tray.pause", "暂停监听", true, false, None::<&str>)?;
    let separator1 = PredefinedMenuItem::separator(app)?;
    let theme_label = MenuItem::with_id(app, "tray.theme.label", "主题", false, None::<&str>)?;
    let theme_system = CheckMenuItem::with_id(
        app,
        "tray.theme.system",
        "跟随系统",
        true,
        true,
        None::<&str>,
    )?;
    let theme_light =
        CheckMenuItem::with_id(app, "tray.theme.light", "浅色", true, false, None::<&str>)?;
    let theme_dark =
        CheckMenuItem::with_id(app, "tray.theme.dark", "深色", true, false, None::<&str>)?;
    let separator2 = PredefinedMenuItem::separator(app)?;
    let clear = MenuItem::with_id(app, "tray.clear", "清空历史…", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "tray.settings", "设置…", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "tray.update", "检查更新…", true, None::<&str>)?;
    let separator3 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "tray.quit", "退出", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open,
            &pause,
            &separator1,
            &theme_label,
            &theme_system,
            &theme_light,
            &theme_dark,
            &separator2,
            &clear,
            &settings,
            &update,
            &separator3,
            &quit,
        ],
    )?;

    let icon = Image::from_bytes(include_bytes!("../icons/icon.ico"))?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("ClipStack · 监听中")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle().clone();
                let inner = app.clone();
                let _ = app.run_on_main_thread(move || window::show_panel(&inner));
            }
        })
        .build(app)?;

    app.manage(TrayHandles {
        pause,
        theme_system,
        theme_light,
        theme_dark,
        update,
    });
    sync_menu(app);
    logging::info("Tray icon added");
    Ok(())
}

/// Keeps the tray check marks, update caption and tooltip in step with the app state.
pub fn sync_menu(app: &AppHandle) {
    let Some(handles) = app.try_state::<TrayHandles>() else {
        return;
    };
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    let paused = state.paused.load(Ordering::Acquire);
    let _ = handles.pause.set_checked(paused);

    let theme = state
        .settings
        .lock()
        .map(|settings| settings.current().theme.clone())
        .unwrap_or_else(|_| "system".to_string());
    let _ = handles
        .theme_system
        .set_checked(!matches!(theme.as_str(), "light" | "dark"));
    let _ = handles.theme_light.set_checked(theme == "light");
    let _ = handles.theme_dark.set_checked(theme == "dark");

    let pending = state
        .update_version
        .lock()
        .ok()
        .and_then(|slot| slot.clone());
    let update_caption = match pending.as_deref() {
        Some(version) => format!("安装更新 v{version}…"),
        None => "检查更新…".to_string(),
    };
    let _ = handles.update.set_text(update_caption);

    let tooltip = if paused {
        "ClipStack · 已暂停监听".to_string()
    } else if let Some(version) = pending {
        format!("ClipStack · 可更新到 {version}")
    } else {
        "ClipStack · 监听中".to_string()
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip));
    }
}

fn on_menu_event(app: &AppHandle, id: &str) {
    match id {
        "tray.open" => window::show_panel(app),
        "tray.pause" => toggle_pause(app),
        "tray.theme.system" => set_theme(app, "system"),
        "tray.theme.light" => set_theme(app, "light"),
        "tray.theme.dark" => set_theme(app, "dark"),
        "tray.clear" => clear_history_confirmed(app),
        "tray.settings" => open_settings(app),
        "tray.update" => crate::updater::tray_update_clicked(app),
        "tray.quit" => crate::quit_app(app),
        _ => {}
    }
}

fn toggle_pause(app: &AppHandle) {
    let state = app.state::<AppState>();
    let paused = !state.paused.load(Ordering::Acquire);
    state.paused.store(paused, Ordering::Release);
    if let Ok(monitor) = state.monitor.lock()
        && let Some(monitor) = monitor.as_ref()
    {
        monitor.set_paused(paused);
    }
    sync_menu(app);
    let _ = app.emit_to(
        "main",
        "settings://changed",
        crate::commands::settings_dto(&state),
    );
    logging::info(if paused {
        "Clipboard monitoring paused"
    } else {
        "Clipboard monitoring resumed"
    });
}

fn set_theme(app: &AppHandle, preference: &str) {
    let state = app.state::<AppState>();
    if let Ok(mut settings) = state.settings.lock() {
        settings.current_mut().theme = preference.to_string();
        if let Err(error) = settings.save() {
            logging::warn(format!("Theme preference could not be saved: {error}"));
        }
    }
    if let Err(error) = window::apply_theme_preference(app, &state, preference) {
        logging::warn(format!("Theme could not be applied: {error}"));
    }
    let _ = app.emit_to(
        "main",
        "settings://changed",
        crate::commands::settings_dto(&state),
    );
    sync_menu(app);
    logging::info(format!("Theme set to {preference}"));
}

fn clear_history_confirmed(app: &AppHandle) {
    let parent = app
        .get_webview_window("main")
        .and_then(|window| window::raw_hwnd(&window).ok())
        .unwrap_or(window_info::NO_WINDOW);
    let confirmed = window_info::confirm_yes_no(
        parent,
        "ClipStack",
        "清空全部历史记录？置顶条目也会被删除，图片文件一并清理，无法恢复。",
    );
    if !confirmed {
        return;
    }

    let state = app.state::<AppState>();
    let removed = state
        .store
        .lock()
        .ok()
        .and_then(|store| store.clear(true).ok())
        .unwrap_or(0);
    let dropped = state.queue.count();
    state.queue.clear();
    let revision = state.bump_revision();
    let _ = app.emit(
        "clip://changed",
        serde_json::json!({ "revision": revision }),
    );
    logging::info(format!(
        "Cleared {removed} items and {dropped} sensitive entries"
    ));
}

pub fn open_settings(app: &AppHandle) {
    let visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    if !visible {
        window::show_panel(app);
    }
    let _ = app.emit_to("main", "settings://open", ());
}
