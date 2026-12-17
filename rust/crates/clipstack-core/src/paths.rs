//! Data locations for ClipStack.
//!
//! Everything lives under `%LOCALAPPDATA%\ClipStack-data\`, next to (never inside) the install
//! directory. The Rust rewrite keeps that location so an upgrade keeps existing history,
//! settings and images.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Environment variable that redirects the data root, used by tests and development runs so
/// experiments never touch the user's real clipboard history.
pub const DATA_DIR_ENV: &str = "CLIPSTACK_DATA_DIR";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root for production, or `CLIPSTACK_DATA_DIR` when set.
    pub fn discover() -> Self {
        Self::discover_with(std::env::var_os(DATA_DIR_ENV))
    }

    fn discover_with(override_root: Option<OsString>) -> Self {
        match override_root.filter(|value| !value.is_empty()) {
            Some(root) => Self::new(PathBuf::from(root)),
            None => Self::for_local_app_data(local_app_data()),
        }
    }

    /// Production root for a given `%LOCALAPPDATA%`, separated for tests.
    pub fn for_local_app_data(local_app_data: impl AsRef<Path>) -> Self {
        Self::new(local_app_data.as_ref().join("ClipStack-data"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("clipstack.db")
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn images(&self) -> PathBuf {
        self.root.join("images")
    }

    /// Generated list thumbnails and hover previews. Safe to delete: rebuilt on demand.
    pub fn thumbnails(&self) -> PathBuf {
        self.root.join("thumbnails")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn ensure_created(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(self.images())?;
        fs::create_dir_all(self.logs())?;
        Ok(())
    }
}

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Where 0.1.1 and earlier kept their data, inside Velopack's install folder.
pub fn legacy_root_for_local_app_data(local_app_data: &Path) -> PathBuf {
    local_app_data.join("ClipStack")
}

/// Moves data out of the old install folder into `ClipStack-data`, once, on the first launch
/// of a version that no longer writes there.
///
/// Returns `None` when there was nothing to move (or the target already holds a database).
pub fn migrate_legacy_root(local_app_data: &Path) -> Option<Result<String, String>> {
    migrate(
        &legacy_root_for_local_app_data(local_app_data),
        &AppPaths::for_local_app_data(local_app_data).root,
    )
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

/// Takes the directories as arguments so the move can be tested against temp folders.
pub fn migrate(legacy: &Path, target: &Path) -> Option<Result<String, String>> {
    if same_path(legacy, target) {
        return None;
    }

    let database = target.join("clipstack.db");
    if database.exists() || !legacy.is_dir() {
        return None;
    }

    // -wal / -shm travel with the database; a clean shutdown leaves them absent or empty.
    let Ok(entries) = fs::read_dir(legacy) else {
        return Some(Err(format!(
            "Reading legacy data folder {} failed",
            legacy.display()
        )));
    };

    let database_files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("clipstack.db"))
        })
        .collect();

    if database_files.is_empty() {
        return None;
    }

    let result = (|| -> io::Result<()> {
        fs::create_dir_all(target)?;

        for file in database_files {
            if let Some(name) = file.file_name() {
                fs::rename(&file, target.join(name))?;
            }
        }

        let settings = legacy.join("settings.json");
        if settings.is_file() {
            fs::rename(&settings, target.join("settings.json"))?;
        }

        for name in ["images", "logs"] {
            let from = legacy.join(name);
            if from.is_dir() {
                fs::rename(&from, target.join(name))?;
            }
        }

        // Succeeds only when nothing else holds the folder: true when it stored nothing but
        // our own data, false for an installed app that keeps its binaries there.
        if fs::read_dir(legacy)
            .map(|mut dir| dir.next().is_none())
            .unwrap_or(false)
        {
            let _ = fs::remove_dir(legacy);
        }

        Ok(())
    })();

    match result {
        Ok(()) => Some(Ok(format!(
            "Moved data from {} to {}",
            legacy.display(),
            target.display()
        ))),
        Err(error) => Some(Err(format!(
            "Moving data from {} to {} failed: {error}",
            legacy.display(),
            target.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "clipstack-paths-{name}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn production_root_sits_beside_install_directory() {
        let paths = AppPaths::for_local_app_data(Path::new(r"C:\Users\example\AppData\Local"));
        assert_eq!(
            paths.root(),
            Path::new(r"C:\Users\example\AppData\Local\ClipStack-data")
        );
        assert_eq!(paths.database(), paths.root().join("clipstack.db"));
        assert_eq!(paths.settings(), paths.root().join("settings.json"));
        assert_eq!(paths.images(), paths.root().join("images"));
        assert_eq!(paths.thumbnails(), paths.root().join("thumbnails"));
        assert_eq!(paths.logs(), paths.root().join("logs"));
    }

    #[test]
    fn environment_override_wins() {
        let paths = AppPaths::discover_with(Some(OsString::from(r"D:\dev\clipstack-data")));
        assert_eq!(paths.root(), Path::new(r"D:\dev\clipstack-data"));

        let empty = AppPaths::discover_with(Some(OsString::new()));
        assert!(empty.root().ends_with("ClipStack-data"));
    }

    #[test]
    fn ensure_created_makes_directories() {
        let root = temp_root("ensure");
        let paths = AppPaths::new(&root);

        paths
            .ensure_created()
            .expect("directories should be created");
        assert!(paths.root().is_dir());
        assert!(paths.images().is_dir());
        assert!(paths.logs().is_dir());
        assert!(!paths.thumbnails().exists());

        fs::remove_dir_all(&root).expect("cleanup temp root");
    }

    #[test]
    fn migrate_moves_database_settings_images_and_wal() {
        let root = temp_root("migrate");
        let legacy = root.join("legacy");
        let target = root.join("data");
        fs::create_dir_all(legacy.join("images")).expect("legacy images");
        fs::write(legacy.join("clipstack.db"), "db").expect("db");
        fs::write(legacy.join("clipstack.db-wal"), "wal").expect("wal");
        fs::write(legacy.join("settings.json"), "{}").expect("settings");
        fs::write(legacy.join("images").join("a.png"), "png").expect("image");

        let result = migrate(&legacy, &target);
        assert!(matches!(result, Some(Ok(_))));
        assert_eq!(
            fs::read_to_string(target.join("clipstack.db")).unwrap(),
            "db"
        );
        assert_eq!(
            fs::read_to_string(target.join("clipstack.db-wal")).unwrap(),
            "wal"
        );
        assert_eq!(
            fs::read_to_string(target.join("settings.json")).unwrap(),
            "{}"
        );
        assert_eq!(
            fs::read_to_string(target.join("images").join("a.png")).unwrap(),
            "png"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_removes_a_folder_that_held_only_our_data() {
        let root = temp_root("migrate-empty");
        let legacy = root.join("legacy");
        let target = root.join("data");
        fs::create_dir_all(&legacy).expect("legacy");
        fs::write(legacy.join("clipstack.db"), "db").expect("db");

        let _ = migrate(&legacy, &target);

        assert!(!legacy.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_keeps_an_installed_app_in_place() {
        let root = temp_root("migrate-installed");
        let legacy = root.join("legacy");
        let target = root.join("data");
        fs::create_dir_all(legacy.join("current")).expect("legacy current");
        fs::write(legacy.join("clipstack.db"), "db").expect("db");
        fs::write(legacy.join("Update.exe"), "stub").expect("exe");

        let result = migrate(&legacy, &target);
        assert!(matches!(result, Some(Ok(_))));
        assert!(target.join("clipstack.db").exists());
        assert!(legacy.join("current").is_dir());
        assert!(legacy.join("Update.exe").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_does_nothing_when_target_already_has_a_database() {
        let root = temp_root("migrate-existing");
        let legacy = root.join("legacy");
        let target = root.join("data");
        fs::create_dir_all(&legacy).expect("legacy");
        fs::create_dir_all(&target).expect("target");
        fs::write(legacy.join("clipstack.db"), "old").expect("old");
        fs::write(target.join("clipstack.db"), "new").expect("new");

        assert!(migrate(&legacy, &target).is_none());
        assert_eq!(
            fs::read_to_string(target.join("clipstack.db")).unwrap(),
            "new"
        );
        assert!(legacy.join("clipstack.db").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_does_nothing_without_a_legacy_database() {
        let root = temp_root("migrate-none");
        let legacy = root.join("legacy");
        let target = root.join("data");
        fs::create_dir_all(legacy.join("logs")).expect("legacy logs");
        fs::write(legacy.join("settings.json"), "{}").expect("settings");

        assert!(migrate(&legacy, &target).is_none());
        assert!(!target.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
