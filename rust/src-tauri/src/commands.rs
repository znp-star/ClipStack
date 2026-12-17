//! Tauri commands invoked by the React frontend.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use base64::Engine as _;
use clipstack_core::images;
use clipstack_core::interop::{self, PasteOutcome, autostart};
use clipstack_core::logging;
use clipstack_core::models::{ClipItem, ClipPayload, ClipType};
use clipstack_core::settings::{
    HotkeyAction, HotkeyGesture, HotkeyTable, hotkeys_to_settings, validate_hotkey,
};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::dto::{
    Appearance, CountsDto, ItemSummary, PasteResultDto, PreviewDto, PreviewHintDto, SettingsDto,
    SettingsPatchDto, SnapshotDto,
};
use crate::preview;
use crate::state::{AppState, MAX_ROWS, PROTOCOL_BASE, PreviewState, now_ms};
use crate::window;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Text,
    Link,
    Image,
    File,
    Sensitive,
}

impl Filter {
    fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or("all") {
            "text" => Filter::Text,
            "link" => Filter::Link,
            "image" => Filter::Image,
            "file" => Filter::File,
            "sensitive" => Filter::Sensitive,
            _ => Filter::All,
        }
    }

    fn clip_type(self) -> Option<ClipType> {
        match self {
            Filter::Text | Filter::Link => Some(ClipType::Text),
            Filter::Image => Some(ClipType::Image),
            Filter::File => Some(ClipType::File),
            Filter::All | Filter::Sensitive => None,
        }
    }

    fn links_only(self) -> bool {
        self == Filter::Link
    }
}

#[tauri::command]
pub fn appearance(state: State<'_, AppState>) -> Appearance {
    window::appearance(&state)
}

#[tauri::command]
pub fn is_panel_visible(app: AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

#[tauri::command]
pub fn apply_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    dark: bool,
) -> Result<Appearance, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "main window is missing".to_string())?;
    window::apply_theme(&window, &state, dark)
}

pub(crate) fn settings_dto(state: &AppState) -> SettingsDto {
    let settings = state
        .settings
        .lock()
        .map(|guard| guard.current().clone())
        .unwrap_or_default();

    SettingsDto {
        retention_days: settings.retention_days,
        sensitive_ttl_minutes: settings.sensitive_ttl_minutes,
        theme: settings.theme,
        autostart: settings.autostart,
        show_preview_tip: settings.show_preview_tip,
        pinned_expanded: settings.pinned_expanded,
        hotkeys: state.hotkey_strings(),
        paused: state.paused.load(Ordering::Acquire),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> SettingsDto {
    settings_dto(&state)
}

/// Validates and stores the settings page draft, rebinds the global hotkey first (restoring
/// the previous binding on failure) and applies every changed value immediately.
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: SettingsPatchDto,
) -> Result<SettingsDto, String> {
    if !(1..=30).contains(&patch.retention_days) {
        return Err("保留天数请填 1–30 之间的整数".to_string());
    }
    if !(1..=60).contains(&patch.sensitive_ttl_minutes) {
        return Err("敏感内容保留分钟请填 1–60 之间的整数".to_string());
    }

    let theme = match patch.theme.trim().to_ascii_lowercase().as_str() {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
    .to_string();

    let mut table: HotkeyTable = BTreeMap::new();
    for action in HotkeyAction::ALL {
        let text = patch
            .hotkeys
            .get(action.id())
            .map(String::as_str)
            .unwrap_or("");
        let gesture = HotkeyGesture::parse(text)
            .ok_or_else(|| format!("{}：快捷键格式无效", action.label()))?;
        table.insert(action, gesture);
    }

    for action in HotkeyAction::ALL {
        let gesture = table[&action];
        validate_hotkey(action, gesture, &table)
            .map_err(|error| format!("{}：{}", action.label(), error))?;
    }

    let old_table = state
        .settings
        .lock()
        .map(|settings| settings.current().resolved_hotkeys())
        .unwrap_or_else(|_| {
            let mut defaults = BTreeMap::new();
            for action in HotkeyAction::ALL {
                defaults.insert(action, action.default_gesture());
            }
            defaults
        });
    let old_global = old_table[&HotkeyAction::ShowPanel];
    let new_global = table[&HotkeyAction::ShowPanel];

    if new_global != old_global {
        let mut hotkey_guard = state
            .hotkey
            .lock()
            .map_err(|_| "热键状态不可用".to_string())?;
        let Some(hotkey) = hotkey_guard.as_mut() else {
            return Err("热键服务还没就绪".to_string());
        };
        if !hotkey.register(new_global) {
            // Accepting a gesture Windows refuses would leave the panel unreachable.
            let _ = hotkey.register(old_global);
            return Err(format!(
                "全局快捷键 {} 被其他程序占用，请换一个",
                new_global.format()
            ));
        }
    }

    let stored_hotkeys = hotkeys_to_settings(&table);
    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置暂时不可用".to_string())?;
        let current = settings.current_mut();
        current.retention_days = patch.retention_days;
        current.sensitive_ttl_minutes = patch.sensitive_ttl_minutes;
        current.autostart = patch.autostart;
        current.theme = theme.clone();
        current.show_preview_tip = patch.show_preview_tip;
        current.hotkeys = stored_hotkeys;
        settings
            .save()
            .map_err(|error| format!("设置保存失败：{error}"))?;
    }

    state
        .queue
        .set_ttl(Duration::from_secs(patch.sensitive_ttl_minutes as u64 * 60));

    // A shorter retention window may make existing rows expire right away.
    let cutoff = now_ms() - i64::from(patch.retention_days) * 24 * 60 * 60 * 1000;
    let removed = {
        let store = state
            .store
            .lock()
            .map_err(|_| "存储暂时不可用".to_string())?;
        store
            .delete_older_than(cutoff)
            .map_err(|error| error.to_string())?
    };
    let dropped = state.queue.purge(now_ms());
    if removed > 0 || dropped > 0 {
        let revision = state.bump_revision();
        let _ = app.emit(
            "clip://changed",
            serde_json::json!({ "revision": revision }),
        );
    }

    if !state.dev
        && let Err(error) = autostart::apply(patch.autostart)
    {
        logging::warn(format!("Autostart could not be applied: {error}"));
    }

    if let Err(error) = window::apply_theme_preference(&app, &state, &theme) {
        logging::warn(format!("Theme could not be applied: {error}"));
    }

    if !patch.show_preview_tip {
        window::discard_preview(&app);
    }

    let dto = settings_dto(&state);
    let _ = app.emit_to("main", "settings://changed", dto.clone());
    crate::tray::sync_menu(&app);
    logging::info("Settings saved");
    Ok(dto)
}

#[tauri::command]
pub fn get_snapshot(
    state: State<'_, AppState>,
    query: Option<String>,
    filter: Option<String>,
) -> Result<SnapshotDto, String> {
    let search = query
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let filter = Filter::parse(filter.as_deref());
    let now = now_ms();
    let pinned_expanded = state
        .settings
        .lock()
        .map(|settings| settings.current().pinned_expanded)
        .unwrap_or(true);
    let sensitive_only = filter == Filter::Sensitive;

    let (stored, sensitive, stored_counts, sensitive_all) = {
        let store = state
            .store
            .lock()
            .map_err(|_| "存储暂时不可用".to_string())?;

        let stored_counts = store
            .count_by_category()
            .map_err(|error| error.to_string())?;
        let stored = if sensitive_only {
            Vec::new()
        } else {
            store
                .query_for_list(search, filter.clip_type(), MAX_ROWS, filter.links_only())
                .map_err(|error| error.to_string())?
        };

        let sensitive_all = state.queue.query(None, None, false, now);
        let sensitive = if sensitive_only {
            state.queue.query(search, None, false, now)
        } else {
            state
                .queue
                .query(search, filter.clip_type(), filter.links_only(), now)
        };

        (stored, sensitive, stored_counts, sensitive_all)
    };

    let sensitive_text = sensitive_all
        .iter()
        .filter(|item| item.clip_type == ClipType::Text)
        .count() as i64;
    let sensitive_links = sensitive_all.iter().filter(|item| item.is_link).count() as i64;
    let sensitive_images = sensitive_all
        .iter()
        .filter(|item| item.clip_type == ClipType::Image)
        .count() as i64;
    let sensitive_files = sensitive_all
        .iter()
        .filter(|item| item.clip_type == ClipType::File)
        .count() as i64;

    let counts = CountsDto {
        all: stored_counts.total() + sensitive_all.len() as i64,
        text: stored_counts.text + sensitive_text,
        links: stored_counts.links + sensitive_links,
        images: stored_counts.images + sensitive_images,
        files: stored_counts.files + sensitive_files,
        sensitive: sensitive_all.len() as i64,
    };

    let pinned: Vec<ClipItem> = stored.iter().filter(|item| item.pinned).cloned().collect();
    let pinned_count = if sensitive_only {
        0
    } else {
        pinned.len() as i64
    };

    let mut flow: Vec<ClipItem> = stored
        .iter()
        .filter(|item| !item.pinned)
        .cloned()
        .chain(sensitive.iter().cloned())
        .collect();
    // Stable sort keeps stored rows ahead of sensitive rows on equal timestamps.
    flow.sort_by_key(|item| std::cmp::Reverse(item.last_used_at_ms));

    let mut visible: Vec<ClipItem> = if sensitive_only {
        sensitive
    } else {
        let mut combined = Vec::with_capacity(pinned.len() + flow.len());
        if pinned_expanded {
            combined.extend(pinned.iter().cloned());
        }
        combined.extend(flow);
        combined
    };
    visible.truncate(MAX_ROWS as usize);

    let visible_pinned = visible.iter().filter(|item| item.pinned).count();
    let items: Vec<ItemSummary> = visible
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let (preview_text, is_preview_trimmed) = preview::build_preview(item);
            ItemSummary {
                id: item.id,
                clip_type: item.clip_type.as_db(),
                is_link: item.is_link,
                is_pinned: item.pinned,
                is_sensitive: item.is_sensitive,
                preview: preview_text,
                is_preview_trimmed,
                thumb_url: thumb_url(item),
                show_pinned_header: item.pinned && index == 0,
                show_pinned_divider: item.pinned
                    && index + 1 == visible_pinned
                    && visible.len() > visible_pinned,
            }
        })
        .collect();

    Ok(SnapshotDto {
        revision: state.revision(),
        counts,
        pinned_count,
        pinned_expanded,
        items,
    })
}

fn thumb_url(item: &ClipItem) -> Option<String> {
    if item.is_sensitive || item.id <= 0 {
        return None;
    }

    let has_thumbnail = match item.clip_type {
        ClipType::Image => item
            .image_path
            .as_deref()
            .is_some_and(|path| !path.is_empty() && Path::new(path).is_file()),
        ClipType::File => preview::single_image_file(item).is_some(),
        ClipType::Text => false,
    };
    if !has_thumbnail {
        return None;
    }

    let version: String = item.content_hash.chars().take(12).collect();
    Some(format!("{PROTOCOL_BASE}/thumb/{}?v={version}", item.id))
}

fn preview_url(item: &ClipItem) -> Option<String> {
    if item.is_sensitive || item.id <= 0 {
        return None;
    }
    let has_image = match item.clip_type {
        ClipType::Image => item
            .image_path
            .as_deref()
            .is_some_and(|path| !path.is_empty() && Path::new(path).is_file()),
        ClipType::File => preview::single_image_file(item).is_some(),
        ClipType::Text => false,
    };
    if !has_image {
        return None;
    }

    let version: String = item.content_hash.chars().take(12).collect();
    Some(format!("{PROTOCOL_BASE}/preview/{}?v={version}", item.id))
}

fn get_item_by_id(state: &AppState, id: i64) -> Result<Option<ClipItem>, String> {
    if id < 0 {
        Ok(state.queue.get_by_id(id))
    } else {
        let store = state
            .store
            .lock()
            .map_err(|_| "存储暂时不可用".to_string())?;
        store.get_by_id(id).map_err(|error| error.to_string())
    }
}

#[tauri::command]
pub fn get_item_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
) -> Result<PreviewDto, String> {
    let item = get_item_by_id(&state, id)?.ok_or_else(|| "这条记录已经不存在了".to_string())?;

    if item.clip_type == ClipType::Image {
        if item.is_sensitive || item.id < 0 {
            let Some(bytes) = item.image_bytes.filter(|bytes| !bytes.is_empty()) else {
                return Ok(PreviewDto {
                    text: None,
                    image_base64: None,
                    image_url: None,
                });
            };
            let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
            return Ok(PreviewDto {
                text: None,
                image_base64: Some(encoded),
                image_url: None,
            });
        }

        return Ok(PreviewDto {
            text: None,
            image_base64: None,
            image_url: preview_url(&item),
        });
    }

    if item.clip_type == ClipType::File {
        // A single image file shows its pixels; every other file row shows its path list.
        if preview::single_image_file(&item).is_some() {
            return Ok(PreviewDto {
                text: None,
                image_base64: None,
                image_url: preview_url(&item),
            });
        }
    }

    let _ = app;
    Ok(PreviewDto {
        text: preview::clip_tip_text(item.text.as_deref()),
        image_base64: None,
        image_url: None,
    })
}

#[tauri::command]
pub fn get_item_text(state: State<'_, AppState>, id: i64) -> Result<String, String> {
    if id < 0 {
        return Err("敏感内容只留在内存里，不能编辑".to_string());
    }

    let store = state
        .store
        .lock()
        .map_err(|_| "存储暂时不可用".to_string())?;
    let item = store
        .get_by_id(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "这条记录已经不存在了".to_string())?;
    if item.clip_type != ClipType::Text {
        return Err("只有文本条目可以编辑".to_string());
    }
    Ok(item.text.unwrap_or_default())
}

#[tauri::command]
pub fn paste_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    plain: bool,
) -> Result<PasteResultDto, String> {
    let Some(item) = get_item_by_id(&state, id)? else {
        return Ok(PasteResultDto {
            outcome: "failed",
            reason: Some("这条记录已经不存在了".to_string()),
        });
    };

    let payload = item.to_paste_payload(plain);
    let payload = match payload.image_png.as_ref().filter(|png| !png.is_empty()) {
        Some(png) => {
            let dib = images::dib_from_png(png).ok();
            payload.with_dib(dib)
        }
        None => payload,
    };

    if id > 0 {
        if let Ok(store) = state.store.lock()
            && let Err(error) = store.touch(id, now_ms())
        {
            logging::warn(format!("Failed to touch pasted item: {error}"));
        }
        state.bump_revision();
    }

    // Hide the panel before handing the foreground back to the target.
    window::hide_panel_window(&app);

    let (target, focus) = {
        let mut slot = state
            .target
            .lock()
            .map_err(|_| "目标窗口状态不可用".to_string())?;
        let target = slot.hwnd;
        let focus = slot.focus.take();
        (target, focus)
    };

    let on_activated = || {
        if let Some(focus) = focus.as_ref() {
            focus.restore(target);
        }
    };
    let result = interop::paste(&payload, target, Some(&on_activated));
    let outcome = match result.outcome {
        PasteOutcome::Sent => "sent",
        PasteOutcome::CopiedOnly => "copiedOnly",
        PasteOutcome::Failed => "failed",
    };

    if result.outcome != PasteOutcome::Sent {
        // Put the focus snapshot back so a retry can still restore it.
        if let Ok(mut slot) = state.target.lock() {
            slot.focus = focus;
        }
        window::show_panel_after_failure(&app);
    }

    Ok(PasteResultDto {
        outcome,
        reason: result.reason,
    })
}

#[tauri::command]
pub fn pin_item(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    if id < 0 {
        return Err("敏感内容只留在内存里，不能置顶".to_string());
    }

    let store = state
        .store
        .lock()
        .map_err(|_| "存储暂时不可用".to_string())?;
    let item = store
        .get_by_id(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "这条记录已经不存在了".to_string())?;
    store
        .set_pinned(id, !item.pinned, now_ms())
        .map_err(|error| error.to_string())?;
    state.bump_revision();
    Ok(())
}

#[tauri::command]
pub fn delete_item(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    if id < 0 {
        if !state.queue.delete(id) {
            return Err("这条记录已经不存在了".to_string());
        }
    } else {
        let store = state
            .store
            .lock()
            .map_err(|_| "存储暂时不可用".to_string())?;
        store.delete(id).map_err(|error| error.to_string())?;
    }
    state.bump_revision();
    Ok(())
}

#[tauri::command]
pub fn update_item_text(state: State<'_, AppState>, id: i64, text: String) -> Result<(), String> {
    if id < 0 {
        return Err("敏感内容只留在内存里，不能编辑".to_string());
    }

    let store = state
        .store
        .lock()
        .map_err(|_| "存储暂时不可用".to_string())?;
    let item = store
        .get_by_id(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "这条记录已经不存在了".to_string())?;
    if item.clip_type != ClipType::Text {
        return Err("只有文本条目可以编辑".to_string());
    }

    let hash = ClipPayload::for_text(text.clone(), None, None).content_hash;
    let saved = store
        .update_text(id, &text, &hash, now_ms())
        .map_err(|error| error.to_string())?;
    if !saved {
        return Err("相同内容已经存在，这次修改没有保存".to_string());
    }
    state.bump_revision();
    Ok(())
}

#[tauri::command]
pub fn set_pinned_expanded(state: State<'_, AppState>, expanded: bool) -> Result<(), String> {
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| "设置暂时不可用".to_string())?;
    settings.current_mut().pinned_expanded = expanded;
    settings.save().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    {
        let store = state
            .store
            .lock()
            .map_err(|_| "存储暂时不可用".to_string())?;
        store.clear(true).map_err(|error| error.to_string())?;
    }
    state.queue.clear();
    state.bump_revision();
    Ok(())
}

#[tauri::command]
pub fn set_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> Result<bool, String> {
    if let Ok(monitor) = state.monitor.lock()
        && let Some(monitor) = monitor.as_ref()
    {
        monitor.set_paused(paused);
    }
    state.paused.store(paused, Ordering::Release);
    crate::tray::sync_menu(&app);
    let _ = app.emit_to("main", "settings://changed", settings_dto(&state));
    Ok(paused)
}

#[tauri::command]
pub fn hide_panel(app: AppHandle, return_focus: Option<bool>) -> Result<(), String> {
    window::hide_panel(&app, return_focus.unwrap_or(false));
    Ok(())
}

#[tauri::command]
pub fn show_panel(app: AppHandle) -> Result<(), String> {
    window::show_panel(&app);
    Ok(())
}

/// Formatted hotkey table for the footer hints; kept as a command so the frontend does not
/// need to duplicate the gesture parser.
#[tauri::command]
pub fn get_hotkey_labels(state: State<'_, AppState>) -> BTreeMap<String, String> {
    state.hotkey_strings()
}

/// The preview currently requested, so a just-loaded preview window can catch up.
#[tauri::command]
pub fn get_active_preview(state: State<'_, AppState>) -> Option<PreviewHintDto> {
    state.preview.lock().ok().and_then(|slot| {
        slot.as_ref().map(|preview| PreviewHintDto {
            id: preview.id,
            max_width: preview.max_width,
        })
    })
}

/// Asks the hover preview window to load an item and place itself beside the panel.
///
/// Async on purpose: creating the preview window the first time dispatches to the main
/// thread and waits for it, which must not run inside a synchronous command already on
/// the event loop.
#[tauri::command]
pub async fn show_preview_tip(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    anchor_y: f64,
) -> Result<(), String> {
    let Some((side, max_width)) = window::preview_hint(&app) else {
        return Ok(());
    };

    // Tauri delivers events to a hidden webview reliably only once it is shown, so unhide
    // the card at its final row-anchored position before emitting the content request. The
    // card measures itself and calls `place_preview` to fit its content.
    let preview = PreviewState {
        id,
        anchor_y,
        side,
        max_width,
    };
    {
        let mut slot = state
            .preview
            .lock()
            .map_err(|_| "预览状态不可用".to_string())?;
        *slot = Some(preview.clone());
    }

    {
        let _creating = state
            .preview_init
            .lock()
            .map_err(|_| "预览窗口初始化失败".to_string())?;
        window::ensure_preview_window(&app)?;
    }
    window::show_preview_window(&app, &preview)?;

    // The preview webview may still be booting when the first tip arrives; emit as usual and
    // tell it a request is active so it can catch up after its listener is attached.
    let _ = app.emit_to(
        "preview",
        "preview://idle",
        serde_json::json!({ "active": id }),
    );
    let _ = app.emit_to(
        "preview",
        "preview://show",
        serde_json::json!({
            "id": id,
            "maxWidth": max_width,
            "anchorY": anchor_y,
            "side": side,
        }),
    );
    Ok(())
}

/// Sizes and positions the preview card once the preview window has measured its content.
#[tauri::command]
pub fn place_preview(
    app: AppHandle,
    window_: State<'_, AppState>,
    id: i64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let current = window_
        .preview
        .lock()
        .map_err(|_| "预览状态不可用".to_string())?
        .clone();

    let Some(current) = current.filter(|preview| preview.id == id) else {
        return Ok(());
    };

    window::place_preview_window(&app, &current, width, height)
}

#[tauri::command]
pub fn hide_preview_tip(app: AppHandle) -> Result<(), String> {
    window::hide_preview_tip(&app);
    Ok(())
}

/// Opens the settings overlay (same entry the tray "设置…" item uses).
#[tauri::command]
pub fn open_settings(app: AppHandle) {
    crate::tray::open_settings(&app);
}
