//! Minimal rolling file log: one file per day, everything older than 7 days removed on
//! startup. No telemetry, no network. Callers must only log hashes and lengths, never
//! clipboard contents.

use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use time::OffsetDateTime;

const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

static GLOBAL: OnceLock<Mutex<Option<Log>>> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct Log {
    directory: PathBuf,
}

impl Log {
    /// Creates the directory and removes log files whose last write is older than 7 days.
    pub fn open(directory: impl AsRef<Path>) -> io::Result<Self> {
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory)?;

        let cutoff = SystemTime::now()
            .checked_sub(RETENTION)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(entries) = fs::read_dir(&directory) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("clipstack-") && name.ends_with(".log")) {
                    continue;
                }
                let is_old = entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .map(|modified| modified < cutoff)
                    .unwrap_or(false);
                if is_old {
                    let _ = fs::remove_file(path);
                }
            }
        }

        Ok(Self { directory })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn current_log_path(&self) -> PathBuf {
        let now = local_now();
        self.directory.join(format!(
            "clipstack-{:04}{:02}{:02}.log",
            now.year(),
            u8::from(now.month()),
            now.day()
        ))
    }

    pub fn info(&self, message: impl AsRef<str>) {
        self.write("INF", message.as_ref());
    }

    pub fn warn(&self, message: impl AsRef<str>) {
        self.write("WRN", message.as_ref());
    }

    pub fn error(&self, message: impl AsRef<str>, error: Option<&dyn Display>) {
        match error {
            Some(error) => self.write("ERR", &format!("{}: {error}", message.as_ref())),
            None => self.write("ERR", message.as_ref()),
        }
    }

    fn write(&self, level: &str, message: &str) {
        let now = local_now();
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} [{level}] {message}\n",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second(),
            now.millisecond()
        );

        // Logging must never take the app down.
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.current_log_path())
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// Installs the process-wide logger. Calling it again replaces the previous directory.
pub fn init(directory: impl AsRef<Path>) -> io::Result<()> {
    let log = Log::open(directory)?;
    let holder = GLOBAL.get_or_init(|| Mutex::new(None));
    *holder.lock().expect("log lock") = Some(log);
    Ok(())
}

pub fn current_log_path() -> Option<PathBuf> {
    let holder = GLOBAL.get()?;
    let guard = holder.lock().ok()?;
    guard.as_ref().map(Log::current_log_path)
}

pub fn info(message: impl AsRef<str>) {
    with_log(|log| log.info(message));
}

pub fn warn(message: impl AsRef<str>) {
    with_log(|log| log.warn(message));
}

pub fn error(message: impl AsRef<str>, error: Option<&dyn Display>) {
    with_log(|log| log.error(message, error));
}

fn with_log(action: impl FnOnce(&Log)) {
    let Some(holder) = GLOBAL.get() else {
        return;
    };
    let Ok(guard) = holder.lock() else {
        return;
    };
    if let Some(log) = guard.as_ref() {
        action(log);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "clipstack-log-{name}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn writes_lines_to_a_daily_file() {
        let dir = temp_dir("write");
        let log = Log::open(&dir).expect("open log");

        log.info("Captured text item #1 (abcdef12, 5 chars)");
        log.warn("Something odd");
        log.error("Read failed", Some(&"boom"));

        let content = fs::read_to_string(log.current_log_path()).expect("read log");
        assert!(content.contains("[INF] Captured text item #1"));
        assert!(content.contains("[WRN] Something odd"));
        assert!(content.contains("[ERR] Read failed: boom"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_logs_are_purged_on_open() {
        let dir = temp_dir("purge");
        fs::create_dir_all(&dir).expect("create dir");
        let old = dir.join("clipstack-20200101.log");
        fs::write(&old, "old").expect("write old");

        let file = OpenOptions::new().write(true).open(&old).expect("open old");
        let stale = SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
        file.set_modified(stale).expect("set modified");
        drop(file);

        let unrelated = dir.join("notes.txt");
        fs::write(&unrelated, "keep").expect("write unrelated");
        let unrelated_file = OpenOptions::new()
            .write(true)
            .open(&unrelated)
            .expect("open");
        unrelated_file.set_modified(stale).expect("set modified");
        drop(unrelated_file);

        let _log = Log::open(&dir).expect("open log");

        assert!(!old.exists());
        assert!(unrelated.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
