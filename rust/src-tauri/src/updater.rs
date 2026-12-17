//! Self-update through `tauri-plugin-updater`.
//!
//! The update feed is the static `latest.json` attached to GitHub Releases; no GitHub REST
//! API quota is involved. Tray actions show native confirmations while download progress is
//! mirrored to the panel through `update://status`.

use std::path::Path;
use std::time::Duration;

use clipstack_core::interop::window_info;
use clipstack_core::logging;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::dto::UpdateStatusDto;
use crate::state::AppState;

fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// True for a build run straight out of `target\...`, which cannot replace itself.
fn running_from_build() -> bool {
    std::env::current_exe()
        .ok()
        .map(|path| {
            let text = path.to_string_lossy().to_ascii_lowercase();
            text.contains(r"\target\debug\") || text.contains(r"\target\release\")
        })
        .unwrap_or(false)
}

fn parent_hwnd(app: &AppHandle) -> window_info::WindowHandle {
    app.get_webview_window("main")
        .and_then(|window| crate::window::raw_hwnd(&window).ok())
        .unwrap_or(window_info::NO_WINDOW)
}

fn set_status(
    app: &AppHandle,
    phase: &str,
    version: Option<String>,
    error: Option<String>,
    percent: Option<u32>,
) {
    let state = app.state::<AppState>();
    let dto = UpdateStatusDto {
        phase: phase.to_string(),
        version,
        error,
        percent,
        current_version: current_version(),
    };
    if let Ok(mut slot) = state.update_status.lock() {
        *slot = dto.clone();
    }
    let _ = app.emit("update://status", dto);
}

pub fn status(app: &AppHandle) -> UpdateStatusDto {
    app.state::<AppState>()
        .update_status
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_else(|_| UpdateStatusDto::idle())
}

fn set_pending(app: &AppHandle, version: Option<String>) {
    let state = app.state::<AppState>();
    if let Ok(mut slot) = state.update_version.lock() {
        *slot = version;
    }
    crate::tray::sync_menu(app);
}

/// Tray "检查更新…" / "安装更新 vX…" entry point. Runs off the UI thread and reports with
/// native dialogs, matching the old WPF tray flow.
pub fn tray_update_clicked(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state
        .update_busy
        .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        window_info::message_box(
            parent_hwnd(app),
            "ClipStack",
            "更新已经在进行中，进度在更新面板里。",
            false,
        );
        return;
    }

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = check_and_prompt(&handle).await {
            logging::warn(format!("Update flow failed: {error}"));
            window_info::message_box(parent_hwnd(&handle), "ClipStack", &error, true);
        }
        handle
            .state::<AppState>()
            .update_busy
            .store(false, std::sync::atomic::Ordering::Release);
    });
}

async fn check_and_prompt(app: &AppHandle) -> Result<(), String> {
    let parent = parent_hwnd(app);
    if running_from_build() {
        window_info::message_box(
            parent,
            "ClipStack",
            "这一份不是通过安装包装的，没法自更新。\n先装一次 GitHub Releases 里的安装包，之后的版本就能自动升级。",
            false,
        );
        return Ok(());
    }

    set_status(app, "checking", None, None, None);
    let updater = app.updater().map_err(|error| error.to_string())?;
    let update = match updater.check().await {
        Ok(update) => update,
        Err(error) => {
            let message = format!(
                "检查更新失败：{error}\n\n可以稍后再试，或直接到 GitHub Releases 下载安装包覆盖安装，数据不受影响。"
            );
            set_status(app, "error", None, Some(message.clone()), None);
            return Err(message);
        }
    };

    let Some(update) = update else {
        set_pending(app, None);
        set_status(app, "upToDate", None, None, None);
        logging::info(format!("Update check: up to date ({})", current_version()));
        window_info::message_box(
            parent,
            "ClipStack",
            &format!("已经是最新版本（{}）。", current_version()),
            false,
        );
        return Ok(());
    };

    let version = update.version.clone();
    set_pending(app, Some(version.clone()));
    set_status(app, "available", Some(version.clone()), None, None);
    logging::info(format!("Update {version} available"));

    let confirmed = window_info::confirm_yes_no(
        parent,
        "ClipStack",
        &format!(
            "发现新版本 {version}（当前 {}）。现在下载并重启完成安装吗？",
            current_version()
        ),
    );
    if !confirmed {
        return Ok(());
    }

    download_and_install_from_update(app, update).await
}

#[tauri::command]
pub fn get_update_status(app: AppHandle) -> UpdateStatusDto {
    status(&app)
}

/// Command for the webview: checks and downloads/installs the pending (or freshly checked)
/// update; progress arrives through `update://status`.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> UpdateStatusDto {
    if running_from_build() {
        let dto = UpdateStatusDto {
            phase: "unsupported".to_string(),
            version: None,
            error: Some("这一份不是通过安装包装的，没法自更新。".to_string()),
            percent: None,
            current_version: current_version(),
        };
        if let Ok(mut slot) = app.state::<AppState>().update_status.lock() {
            *slot = dto.clone();
        }
        let _ = app.emit("update://status", dto.clone());
        return dto;
    }

    set_status(&app, "checking", None, None, None);
    match app.updater().map_err(|error| error.to_string()) {
        Ok(updater) => match updater.check().await {
            Ok(Some(update)) => {
                let version = update.version.clone();
                set_pending(&app, Some(version.clone()));
                set_status(&app, "available", Some(version), None, None);
            }
            Ok(None) => {
                set_pending(&app, None);
                set_status(&app, "upToDate", None, None, None);
            }
            Err(error) => {
                set_status(
                    &app,
                    "error",
                    None,
                    Some(format!("检查更新失败：{error}")),
                    None,
                );
            }
        },
        Err(error) => set_status(&app, "error", None, Some(error), None),
    }
    status(&app)
}

#[tauri::command]
pub async fn download_and_install_update(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if state
        .update_busy
        .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return Err("更新已经在进行中".to_string());
    }

    let result = async {
        let updater = app.updater().map_err(|error| error.to_string())?;
        let update = updater
            .check()
            .await
            .map_err(|error| format!("检查更新失败：{error}"))?
            .ok_or_else(|| "当前已经是最新版本".to_string())?;
        set_pending(&app, Some(update.version.clone()));
        download_and_install_update_inner(&app, update).await
    }
    .await;

    state
        .update_busy
        .store(false, std::sync::atomic::Ordering::Release);
    result
}

pub fn start_silent_check(app: &AppHandle) {
    if running_from_build() {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let Ok(updater) = handle.updater() else {
            return;
        };
        match updater.check().await {
            Ok(Some(update)) => {
                let version = update.version.clone();
                set_pending(&handle, Some(version.clone()));
                set_status(&handle, "available", Some(version.clone()), None, None);
                logging::info(format!("Update {version} available"));
            }
            Ok(None) => logging::info("Update check: up to date"),
            Err(error) => {
                // Quiet checks never interrupt the user.
                logging::warn(format!("Update check failed: {error}"));
            }
        }
    });
}

async fn download_and_install_from_update(app: &AppHandle, update: Update) -> Result<(), String> {
    download_and_install_update_inner(app, update).await
}

async fn download_and_install_update_inner(app: &AppHandle, update: Update) -> Result<(), String> {
    let version = update.version.clone();

    // The old progress window appeared even with the panel hidden; show the panel so the
    // in-panel update overlay is visible.
    let show_handle = app.clone();
    let _ = app.run_on_main_thread(move || crate::window::show_panel(&show_handle));

    set_status(app, "downloading", Some(version.clone()), None, Some(0));

    let progress_app = app.clone();
    let progress_version = version.clone();
    let mut downloaded: u64 = 0;
    let mut last_percent: Option<u32> = None;

    let bytes = update
        .download(
            move |chunk_len, content_len| {
                downloaded += chunk_len as u64;
                let percent = content_len
                    .filter(|total| *total > 0)
                    .map(|total| ((downloaded * 100 / total).min(100)) as u32);
                if percent != last_percent || percent.is_none() {
                    last_percent = percent;
                    set_status(
                        &progress_app,
                        "downloading",
                        Some(progress_version.clone()),
                        None,
                        percent,
                    );
                }
            },
            || {},
        )
        .await
        .map_err(|error| {
            let message = format!("下载失败：{error}");
            set_status(
                app,
                "error",
                Some(version.clone()),
                Some(message.clone()),
                None,
            );
            message
        })?;

    set_status(app, "installing", Some(version), None, Some(100));

    // Release what the installer will replace or what can be dropped before exit.
    crate::prepare_for_update(app);

    let result = update.install(bytes).map_err(|error| {
        let message = format!("安装没能启动：{error}");
        set_status(app, "error", None, Some(message.clone()), None);
        message
    });

    match result {
        Ok(()) => {
            // Non-Windows platforms return after installing; restart to run the new build.
            #[cfg(not(windows))]
            app.restart();
            #[cfg(windows)]
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Path helper kept for logging which executable is being updated.
#[allow(dead_code)]
fn executable_name() -> Option<String> {
    std::env::current_exe().ok().and_then(|path| {
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    })
}
