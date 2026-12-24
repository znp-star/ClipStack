//! Retention cleanup for stored history and the in-memory sensitive queue.
//!
//! Cleanup runs on startup, when settings are saved, on exit, and on an hourly timer so a
//! long-running instance does not keep expired entries forever.

use std::time::Duration;

use clipstack_core::logging;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, now_ms};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Older-than cutoff for unpinned rows. Pinned items are exempt in the store query.
pub fn cutoff_ms(now_ms: i64, retention_days: i32) -> i64 {
    now_ms - i64::from(retention_days.clamp(1, 30)) * DAY_MS
}

/// Deletes expired history rows and sensitive entries. Returns `(removed, dropped)`.
/// Errors are logged instead of propagated so the next sweep retries.
pub fn sweep_state(state: &AppState, now: i64) -> (usize, usize) {
    let retention_days = state
        .settings
        .lock()
        .map(|settings| settings.current().retention_days)
        .unwrap_or(2);
    let cutoff = cutoff_ms(now, retention_days);
    let removed = match state.store.lock() {
        Ok(store) => match store.delete_older_than(cutoff) {
            Ok(removed) => removed,
            Err(error) => {
                logging::error("Failed to purge expired items", Some(&error));
                0
            }
        },
        Err(_) => {
            logging::error("Failed to purge expired items: store unavailable", None);
            0
        }
    };
    let dropped = state.queue.purge(now);
    (removed, dropped)
}

/// Sweeps and tells the panel to reload when anything changed.
pub fn run_sweep(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let (removed, dropped) = sweep_state(&state, now_ms());
    if removed > 0 {
        logging::info(format!("Purged {removed} expired items"));
    }
    if removed > 0 || dropped > 0 {
        let revision = state.bump_revision();
        let _ = app.emit(
            "clip://changed",
            serde_json::json!({ "revision": revision }),
        );
    }
}

/// Starts the hourly cleanup thread.
pub fn start_hourly(app: AppHandle) {
    spawn_periodic(SWEEP_INTERVAL, move || {
        run_sweep(&app);
        true
    });
}

/// Runs `task` after each interval until it returns false. Split out from `start_hourly` so
/// the scheduling loop can be tested without a Tauri app handle.
fn spawn_periodic(interval: Duration, mut task: impl FnMut() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(interval);
            if !task() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use clipstack_core::models::ClipPayload;
    use clipstack_core::paths::AppPaths;
    use clipstack_core::settings::SettingsStore;
    use clipstack_core::storage::{ItemStore, SensitiveQueue};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "clipstack-retention-{name}-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("create temp root");
        root
    }

    fn test_state(root: &PathBuf, retention_days: i32) -> AppState {
        let paths = AppPaths::new(root);
        paths.ensure_created().expect("create data dirs");
        let store = ItemStore::open(paths.database(), Some(&paths.images())).expect("open store");
        let mut settings = SettingsStore::new(paths.settings());
        settings.current_mut().retention_days = retention_days;
        let queue =
            SensitiveQueue::with_limits(50, 100 * 1024 * 1024, Duration::from_secs(10 * 60));
        AppState::new(paths, settings, store, queue, true)
    }

    #[test]
    fn sweep_removes_expired_unpinned_rows_and_sensitive_items() {
        let root = temp_root("sweep");
        let state = test_state(&root, 1);
        let now = 1_800_000_000_000;
        let old = now - 25 * 60 * 60 * 1000;
        let fresh = now - 60 * 1000;

        let (expired_id, pinned_id, image_path) = {
            let store = state.store.lock().expect("store lock");
            let expired = store
                .add_or_touch(&ClipPayload::for_text("old", None, None), old)
                .expect("insert expired");
            let pinned = store
                .add_or_touch(&ClipPayload::for_text("pinned", None, None), old)
                .expect("insert pinned");
            store.set_pinned(pinned.id, true, old).expect("pin");
            store
                .add_or_touch(&ClipPayload::for_text("fresh", None, None), fresh)
                .expect("insert fresh");
            let image = store
                .add_or_touch(&ClipPayload::for_image(b"expired image".to_vec()), old)
                .expect("insert image");
            (expired.id, pinned.id, image.image_path.expect("image path"))
        };
        assert!(PathBuf::from(&image_path).is_file());

        state
            .queue
            .add(&ClipPayload::for_text("fresh secret", None, None), fresh);
        state
            .queue
            .add(&ClipPayload::for_text("old secret", None, None), old);

        let (removed, dropped) = sweep_state(&state, now);
        assert_eq!(removed, 2, "expired text and image rows are removed");
        assert_eq!(dropped, 1, "expired sensitive entry is removed");

        let store = state.store.lock().expect("store lock");
        assert!(store.get_by_id(expired_id).expect("get expired").is_none());
        assert!(store.get_by_id(pinned_id).expect("get pinned").is_some());
        assert_eq!(store.count().expect("count rows"), 2);
        drop(store);
        assert!(
            !PathBuf::from(&image_path).exists(),
            "image file is deleted"
        );
        assert_eq!(state.queue.count(), 1, "fresh sensitive entry survives");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pinned_items_survive_any_retention_window() {
        let root = temp_root("pinned");
        let state = test_state(&root, 1);
        let now = 1_800_000_000_000;
        let very_old = now - 30 * 24 * 60 * 60 * 1000;
        let pinned_id = {
            let store = state.store.lock().expect("store lock");
            let pinned = store
                .add_or_touch(&ClipPayload::for_text("pinned", None, None), very_old)
                .expect("insert pinned");
            store.set_pinned(pinned.id, true, very_old).expect("pin");
            pinned.id
        };

        assert_eq!(sweep_state(&state, now).0, 0);
        let store = state.store.lock().expect("store lock");
        assert!(store.get_by_id(pinned_id).expect("get pinned").is_some());
        drop(store);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn periodic_task_repeats_until_stopped() {
        let (tx, rx) = mpsc::channel();
        let mut ticks = 0;
        spawn_periodic(Duration::from_millis(5), move || {
            ticks += 1;
            let _ = tx.send(ticks);
            ticks < 2
        });

        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).expect("first tick"),
            1
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("second tick"),
            2
        );
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "scheduler stops once the task returns false"
        );
    }
}
