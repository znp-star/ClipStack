mod commands;
mod dto;
mod preview;
mod protocol;
mod state;
mod tray;
mod updater;
mod window;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use clipstack_core::clipboard::ClipboardMonitor;
use clipstack_core::interop::window_info::make_non_activating_overlay;
use clipstack_core::interop::{GlobalHotkey, SingleInstance, SingleInstanceOutcome, autostart};
use clipstack_core::logging;
use clipstack_core::models::ClipPayload;
use clipstack_core::paths::{self, AppPaths, DATA_DIR_ENV};
use clipstack_core::security;
use clipstack_core::settings::{HotkeyAction, HotkeyGesture, SettingsStore};
use clipstack_core::storage::{ItemStore, SensitiveQueue};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

use crate::state::{AppState, now_ms};

const DEV_HOTKEY_ENV: &str = "CLIPSTACK_DEV_HOTKEY";
const DEV_DEFAULT_HOTKEY: &str = "Ctrl+Shift+F9";

fn dev_mode() -> bool {
    std::env::var("CLIPSTACK_DEV").as_deref() == Ok("1")
}

fn setup(app: &mut tauri::App, dev: bool) -> Result<(), Box<dyn std::error::Error>> {
    // 1. Data locations. Dev runs always stay out of the real data directory unless the
    // caller explicitly points CLIPSTACK_DATA_DIR somewhere.
    let paths = if dev && std::env::var_os(DATA_DIR_ENV).is_none() {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        AppPaths::new(base.join("ClipStack-data-dev"))
    } else {
        AppPaths::discover()
    };

    let mut migration_message = None;
    if !dev
        && std::env::var_os(DATA_DIR_ENV).is_none()
        && let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        && let Some(result) = paths::migrate_legacy_root(&local)
    {
        migration_message = Some(result);
    }

    paths.ensure_created()?;
    logging::init(paths.logs())?;
    logging::info(format!(
        "ClipStack starting (rust {})",
        env!("CARGO_PKG_VERSION")
    ));
    match migration_message {
        Some(Ok(message)) => logging::info(message),
        Some(Err(message)) => logging::warn(message),
        None => {}
    }

    // 2. Settings and startup side effects.
    let mut settings = SettingsStore::new(paths.settings());
    settings.load();
    if dev {
        logging::info("Dev mode: autostart and single-instance checks are disabled");
    } else if let Err(error) = autostart::apply(settings.current().autostart) {
        logging::warn(format!("Autostart could not be applied: {error}"));
    }

    let retention_days = settings.current().retention_days.clamp(1, 30);
    let sensitive_ttl_minutes = settings.current().sensitive_ttl_minutes.clamp(1, 60);

    // 3. Storage, sensitive queue and startup cleanup.
    let store = ItemStore::open(paths.database(), Some(&paths.images()))?;
    let cutoff = now_ms() - i64::from(retention_days) * 24 * 60 * 60 * 1000;
    if let Ok(removed) = store.delete_older_than(cutoff)
        && removed > 0
    {
        logging::info(format!("Purged {removed} expired items"));
    }

    let queue = SensitiveQueue::with_limits(
        50,
        100 * 1024 * 1024,
        Duration::from_secs(sensitive_ttl_minutes as u64 * 60),
    );
    // Manage state before any webview exists: webviews start loading immediately on creation
    // and their first IPC commands must already see AppState.
    app.manage(AppState::new(paths, settings, store, queue, dev));

    // 4. Create both windows at runtime, after the state is managed.
    let main_window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("ClipStack")
        .inner_size(420.0, 520.0)
        .min_inner_size(320.0, 320.0)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .resizable(true)
        .visible(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .disable_drag_drop_handler()
        .build()?;

    let preview = WebviewWindowBuilder::new(app, "preview", WebviewUrl::App("index.html".into()))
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
        .build()?;
    if let Ok(hwnd) = window::raw_hwnd(&preview) {
        make_non_activating_overlay(hwnd);
    }

    let state = app.state::<AppState>();
    let theme_preference = state
        .settings
        .lock()
        .map(|guard| guard.current().theme.clone())
        .unwrap_or_else(|_| "system".to_string());
    let dark = window::initial_dark(&theme_preference, &main_window);
    if let Err(error) = window::apply_theme(&main_window, &state, dark) {
        logging::warn(format!("Initial theme could not be applied: {error}"));
    }

    if let Err(error) = tray::setup(app.handle()) {
        logging::warn(format!("Tray icon could not be created: {error}"));
    }

    // 5. Single instance (production only).
    if !dev {
        match SingleInstance::acquire()? {
            SingleInstanceOutcome::AlreadyRunning => {
                logging::info("Another instance is running; activating it");
                std::process::exit(0);
            }
            SingleInstanceOutcome::Acquired(mut instance) => {
                let handle = app.handle().clone();
                instance.start_activation_listener(move || {
                    let inner = handle.clone();
                    let _ = handle.run_on_main_thread(move || {
                        window::show_panel(&inner);
                    });
                });
                app.manage(instance);
            }
        }
    }

    // 6. Clipboard monitor.
    let monitor_handle = app.handle().clone();
    let monitor = ClipboardMonitor::start(move |payload| ingest(&monitor_handle, payload))
        .map_err(std::io::Error::other)?;
    {
        let state = app.state::<AppState>();
        if let Ok(mut slot) = state.monitor.lock() {
            *slot = Some(monitor);
        }
    }

    // 7. Global hotkey.
    let hotkey_handle = app.handle().clone();
    let mut hotkey = match GlobalHotkey::new(move || {
        logging::info("Show-panel hotkey pressed");
        let inner = hotkey_handle.clone();
        let _ = hotkey_handle.run_on_main_thread(move || {
            window::toggle_panel(&inner);
        });
    }) {
        Ok(hotkey) => hotkey,
        Err(error) => {
            logging::warn(format!("Global hotkey window failed: {error}"));
            return Err(error.into());
        }
    };

    let gesture = if dev {
        std::env::var(DEV_HOTKEY_ENV)
            .ok()
            .and_then(|text| HotkeyGesture::parse(&text))
            .or_else(|| HotkeyGesture::parse(DEV_DEFAULT_HOTKEY))
    } else {
        let state = app.state::<AppState>();
        let table = state
            .settings
            .lock()
            .map(|guard| guard.current().resolved_hotkeys())
            .unwrap_or_default();
        table.get(&HotkeyAction::ShowPanel).copied()
    };

    let registered = gesture.is_some_and(|gesture| hotkey.register(gesture));
    if !registered {
        logging::warn("Show-panel hotkey could not be registered; it may be owned by another app");
    }
    {
        let state = app.state::<AppState>();
        if let Ok(mut slot) = state.hotkey.lock() {
            *slot = Some(hotkey);
        }
    }

    // 8. First show unless --silent (autostart). Showing from inside `setup` runs before the
    // event loop is pumping; defer briefly so activation and focus behave like a hotkey show.
    let silent = std::env::args().any(|arg| arg.eq_ignore_ascii_case("--silent"));
    if !silent {
        let handle = app.handle().clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            let inner = handle.clone();
            let _ = handle.run_on_main_thread(move || window::show_panel(&inner));
        });
    }

    updater::start_silent_check(app.handle());

    Ok(())
}

/// Releases what the updater installer has to replace before the process exits.
pub fn prepare_for_update(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut monitor) = state.monitor.lock()
            && let Some(mut monitor) = monitor.take()
        {
            monitor.stop();
        }
        if let Ok(mut hotkey) = state.hotkey.lock()
            && let Some(mut hotkey) = hotkey.take()
        {
            hotkey.unregister();
        }
        state.queue.clear();
    }
    app.remove_tray_by_id("main-tray");
    logging::info("Released resources for the update");
}

pub fn quit_app(app: &AppHandle) {
    prepare_for_update(app);
    logging::info("ClipStack exited");
    app.exit(0);
}

/// Stores or holds one clipboard payload and notifies a visible panel.
fn ingest(app: &AppHandle, payload: ClipPayload) {
    let state = app.state::<AppState>();
    if state.paused.load(Ordering::Acquire) {
        return;
    }

    let now = now_ms();
    // One copy can raise several WM_CLIPBOARDUPDATE messages; keep only the first.
    {
        let Ok(mut last) = state.last_hash.lock() else {
            return;
        };
        if let Some((hash, at)) = last.as_ref()
            && *hash == payload.content_hash
            && now - *at < 800
        {
            return;
        }
        *last = Some((payload.content_hash.clone(), now));
    }

    let prefix: String = payload.content_hash.chars().take(8).collect();
    let source = payload.source_app.as_deref().unwrap_or("unknown");

    // Sensitive payloads stop here: held in memory for a few minutes, never written to disk.
    let verdict = security::evaluate(&payload);
    if verdict.is_sensitive {
        let held = state.queue.add(&payload, now);
        logging::info(format!(
            "Held sensitive {} item #{} ({prefix}, {:?}: {}) from {source}",
            payload.clip_type.as_db(),
            held.id,
            verdict.reason,
            verdict.detail.unwrap_or_default()
        ));
    } else {
        let stored = {
            let Ok(store) = state.store.lock() else {
                logging::error("Failed to store clipboard item", None);
                return;
            };
            store.add_or_touch(&payload, now)
        };

        match stored {
            Ok(item) => {
                let chars = payload
                    .text
                    .as_deref()
                    .map(|text| text.chars().count())
                    .unwrap_or(0);
                logging::info(format!(
                    "Captured {} item #{} ({prefix}, {chars} chars, use_count={}) from {source}",
                    payload.clip_type.as_db(),
                    item.id,
                    item.use_count
                ));
            }
            Err(error) => {
                logging::error("Failed to store clipboard item", Some(&error));
                return;
            }
        }
    }

    let revision = state.bump_revision();
    let visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    if visible {
        let _ = app.emit(
            "clip://changed",
            serde_json::json!({ "revision": revision }),
        );
    }
}

pub fn run() {
    let dev = dev_mode();
    let app = tauri::Builder::default()
        .register_uri_scheme_protocol("clipstack", protocol::handle)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::appearance,
            commands::is_panel_visible,
            commands::apply_theme,
            commands::get_settings,
            commands::save_settings,
            updater::get_update_status,
            updater::check_update,
            updater::download_and_install_update,
            commands::get_hotkey_labels,
            commands::get_snapshot,
            commands::get_item_preview,
            commands::get_item_text,
            commands::paste_item,
            commands::pin_item,
            commands::delete_item,
            commands::update_item_text,
            commands::set_pinned_expanded,
            commands::clear_history,
            commands::set_paused,
            commands::hide_panel,
            commands::show_panel,
            commands::get_active_preview,
            commands::show_preview_tip,
            commands::place_preview,
            commands::hide_preview_tip,
            commands::open_settings,
        ])
        .on_window_event(window::on_window_event)
        .setup(move |app| {
            setup(app, dev)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building ClipStack");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event
            && let Some(state) = app_handle.try_state::<AppState>()
        {
            if let Ok(mut monitor) = state.monitor.lock()
                && let Some(mut monitor) = monitor.take()
            {
                monitor.stop();
            }
            state.queue.clear();
            logging::info("ClipStack exited");
        }
    });
}
