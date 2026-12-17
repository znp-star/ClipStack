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
}
