//! Process-wide application state shared by Tauri commands, the clipboard worker and the
//! custom protocol handler.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use clipstack_core::clipboard::ClipboardMonitor;
use clipstack_core::interop::{FocusRestore, GlobalHotkey, WindowHandle};
use clipstack_core::paths::AppPaths;
use clipstack_core::settings::{SettingsStore, resolve_hotkeys};
use clipstack_core::storage::{ItemStore, SensitiveQueue};

use crate::dto::UpdateStatusDto;

/// Base URL of the custom protocol. On Windows Tauri maps `clipstack://` to
/// `http://clipstack.localhost`.
pub const PROTOCOL_BASE: &str = "http://clipstack.localhost";
pub const MAX_ROWS: i64 = 200;

#[derive(Default)]
pub struct PasteTarget {
    pub hwnd: WindowHandle,
    pub focus: Option<FocusRestore>,
}

/// The hover preview currently requested for the preview window.
#[derive(Clone, Debug)]
pub struct PreviewState {
    pub id: i64,
    pub anchor_y: f64,
    /// "right" or "left" of the panel.
    pub side: &'static str,
    /// Maximum width in CSS pixels that fits beside the panel.
    pub max_width: f64,
}

pub struct AppState {
    pub paths: AppPaths,
    pub dev: bool,
    /// Test-only switch for automation on a locked desktop, where the secure desktop keeps
    /// stealing focus from the panel; never set in normal use.
    pub dev_keep_visible: bool,
    pub settings: Mutex<SettingsStore>,
    pub store: Arc<Mutex<ItemStore>>,
    pub queue: Arc<SensitiveQueue>,
    pub monitor: Mutex<Option<ClipboardMonitor>>,
    pub hotkey: Mutex<Option<GlobalHotkey>>,
    pub revision: AtomicU64,
    pub paused: AtomicBool,
    pub dark: AtomicBool,
    pub mica: AtomicBool,
    pub target: Mutex<PasteTarget>,
    pub preview: Mutex<Option<PreviewState>>,
    /// Serialises lazy preview-window creation across overlapping hover commands.
    pub preview_init: Mutex<()>,
    pub update_version: Mutex<Option<String>>,
    pub update_status: Mutex<UpdateStatusDto>,
    pub update_busy: AtomicBool,
    pub last_target: Mutex<WindowHandle>,
    /// Collapses the burst of clipboard updates a single copy can produce.
    pub last_hash: Mutex<Option<(String, i64)>>,
    /// While true the panel does not hide itself when it loses focus (own dialogs/overlays).
    pub suppress_deactivate: AtomicBool,
}

impl AppState {
    pub fn new(
        paths: AppPaths,
        settings: SettingsStore,
        store: ItemStore,
        queue: SensitiveQueue,
        dev: bool,
    ) -> Self {
        Self {
            paths,
            dev,
            dev_keep_visible: std::env::var("CLIPSTACK_DEV_KEEP_VISIBLE").as_deref() == Ok("1"),
            settings: Mutex::new(settings),
            store: Arc::new(Mutex::new(store)),
            queue: Arc::new(queue),
            monitor: Mutex::new(None),
            hotkey: Mutex::new(None),
            revision: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            dark: AtomicBool::new(false),
            mica: AtomicBool::new(false),
            target: Mutex::new(PasteTarget::default()),
            preview: Mutex::new(None),
            preview_init: Mutex::new(()),
            update_version: Mutex::new(None),
            update_status: Mutex::new(UpdateStatusDto::idle()),
            update_busy: AtomicBool::new(false),
            last_target: Mutex::new(0),
            last_hash: Mutex::new(None),
            suppress_deactivate: AtomicBool::new(false),
        }
    }

    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Effective hotkey table, formatted for the frontend and hotkey registration.
    pub fn hotkey_strings(&self) -> std::collections::BTreeMap<String, String> {
        let stored = self
            .settings
            .lock()
            .map(|settings| settings.current().hotkeys.clone())
            .unwrap_or_default();
        resolve_hotkeys(Some(&stored))
            .into_iter()
            .map(|(action, gesture)| (action.id().to_string(), gesture.format()))
            .collect()
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
