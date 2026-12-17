//! SQLite-backed item store.
//!
//! The schema, column names, indexes and `user_version` are the same as the WPF build's, so
//! both applications can open the same `clipstack.db`. WAL mode keeps reads from blocking
//! clipboard ingestion; all access goes through one connection owned by the storage worker.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, named_params};

use crate::link::is_single_link;
use crate::models::{ClipItem, ClipPayload, ClipType};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

const SELECT_COLUMNS: &str = "id, content_hash, type, text, html, rtf, image_path, source_app, \
     source_title, created_at, last_used_at, use_count, pinned, pinned_at, is_link";

/// List rows need enough text for the two-line preview and the 4000-char hover tip, not the
/// whole entry: a copied log or base64 blob can be megabytes. HTML and RTF are dropped too;
/// `get_by_id` loads the full row when the user pastes or edits.
const SELECT_SUMMARY_COLUMNS: &str = "id, content_hash, type, \
     CASE WHEN type = 'file' THEN text ELSE substr(text, 1, 4096) END AS text, \
     NULL AS html, NULL AS rtf, image_path, source_app, source_title, \
     created_at, last_used_at, use_count, pinned, pinned_at, is_link";

const SCHEMA: &str = r#"
    CREATE TABLE IF NOT EXISTS items (
        id           INTEGER PRIMARY KEY,
        content_hash TEXT    NOT NULL,
        type         TEXT    NOT NULL CHECK (type IN ('text', 'image', 'file')),
        text         TEXT,
        html         TEXT,
        rtf          TEXT,
        image_path   TEXT,
        source_app   TEXT,
        source_title TEXT,
        created_at   INTEGER NOT NULL,
        last_used_at INTEGER NOT NULL,
        use_count    INTEGER NOT NULL DEFAULT 0,
        pinned       INTEGER NOT NULL DEFAULT 0,
        pinned_at    INTEGER,
        is_link      INTEGER NOT NULL DEFAULT 0
    );

    CREATE UNIQUE INDEX IF NOT EXISTS ux_items_hash   ON items(content_hash);
    CREATE INDEX        IF NOT EXISTS ix_items_recent ON items(last_used_at DESC);
    CREATE INDEX        IF NOT EXISTS ix_items_pinned ON items(pinned, pinned_at DESC);

    PRAGMA user_version = 2;
"#;

pub struct ItemStore {
    connection: Connection,
    images_directory: PathBuf,
}

/// Per-filter totals used by the segmented tab bar. Links are a subset of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemCounts {
    pub text: i64,
    pub links: i64,
    pub images: i64,
    pub files: i64,
}

impl ItemCounts {
    pub const fn total(&self) -> i64 {
        self.text + self.images + self.files
    }
}

impl ItemStore {
    pub fn open(
        database_path: impl AsRef<Path>,
        images_directory: Option<&Path>,
    ) -> Result<Self, StoreError> {
        let database_path = database_path.as_ref();
        if let Some(directory) = database_path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            fs::create_dir_all(directory)?;
        }

        let images_directory = match images_directory {
            Some(directory) => directory.to_path_buf(),
            None => database_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("images"),
        };
        fs::create_dir_all(&images_directory)?;

        let connection = Connection::open(database_path)?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;",
        )?;
        connection.execute_batch(SCHEMA)?;

        let mut store = Self {
            connection,
            images_directory,
        };
        store.ensure_link_column()?;
        store.connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS ix_items_link ON items(is_link, last_used_at DESC);",
        )?;
        Ok(store)
    }

    pub fn images_directory(&self) -> &Path {
        &self.images_directory
    }

    /// Adds the `is_link` column to databases created before it existed (user_version 1) and
    /// classifies their text rows so the link filter works on existing history.
    fn ensure_link_column(&mut self) -> Result<(), StoreError> {
        let present = {
            let mut statement = self.connection.prepare("PRAGMA table_info(items);")?;
            let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
            let mut present = false;
            for column in columns {
                if column?.eq_ignore_ascii_case("is_link") {
                    present = true;
                    break;
                }
            }
            present
        };

        if present {
            return Ok(());
        }

        self.connection
            .execute_batch("ALTER TABLE items ADD COLUMN is_link INTEGER NOT NULL DEFAULT 0;")?;

        let text_items: Vec<(i64, Option<String>)> = {
            let mut statement = self
                .connection
                .prepare("SELECT id, text FROM items WHERE type = 'text';")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row?);
            }
            items
        };

        let mut update = self
            .connection
            .prepare("UPDATE items SET is_link = 1 WHERE id = $id;")?;
        for (id, text) in text_items {
            if is_single_link(text.as_deref()) {
                update.execute(named_params! { "$id": id })?;
            }
        }

        Ok(())
    }

    /// Inserts a new item, or refreshes an existing one with the same content hash (bumping
    /// `last_used_at` / `use_count` instead of creating a duplicate).
    pub fn add_or_touch(&self, payload: &ClipPayload, now_ms: i64) -> Result<ClipItem, StoreError> {
        let image_path = match payload.image_png.as_ref().filter(|png| !png.is_empty()) {
            Some(png) => Some(self.save_image(&payload.content_hash, png)?),
            None => None,
        };
        let image_path = image_path.map(|path| path.to_string_lossy().into_owned());
        let is_link =
            payload.clip_type == ClipType::Text && is_single_link(payload.text.as_deref());

        // RETURNING saves the follow-up SELECT by hash; the upsert already knows the row.
        let sql = format!(
            "INSERT INTO items
                (content_hash, type, text, html, rtf, image_path, source_app, source_title,
                 created_at, last_used_at, use_count, pinned, is_link)
             VALUES
                ($hash, $type, $text, $html, $rtf, $image, $app, $title, $now, $now, 0, 0, $link)
             ON CONFLICT(content_hash) DO UPDATE SET
                last_used_at = $now,
                use_count    = use_count + 1,
                image_path   = COALESCE(image_path, $image),
                is_link      = $link
             RETURNING {SELECT_COLUMNS};"
        );

        let item = self.connection.query_row(
            &sql,
            named_params! {
                "$hash": payload.content_hash.as_str(),
                "$type": payload.clip_type.as_db(),
                "$text": payload.text.as_deref(),
                "$html": payload.html.as_deref(),
                "$rtf": payload.rtf.as_deref(),
                "$image": image_path.as_deref(),
                "$app": payload.source_app.as_deref(),
                "$title": payload.source_title.as_deref(),
                "$now": now_ms,
                "$link": i64::from(is_link),
            },
            map_row,
        )?;

        Ok(item)
    }

    /// Marks an item as used (paste, copy back) without changing its content.
    pub fn touch(&self, id: i64, now_ms: i64) -> Result<usize, StoreError> {
        let changed = self.connection.execute(
            "UPDATE items SET last_used_at = $now, use_count = use_count + 1 WHERE id = $id;",
            named_params! { "$now": now_ms, "$id": id },
        )?;
        Ok(changed)
    }

    /// Pins or unpins an item. Pinned items never expire and sort into their own block.
    pub fn set_pinned(&self, id: i64, pinned: bool, now_ms: i64) -> Result<usize, StoreError> {
        let changed = if pinned {
            self.connection.execute(
                "UPDATE items SET pinned = 1, pinned_at = $now WHERE id = $id;",
                named_params! { "$now": now_ms, "$id": id },
            )?
        } else {
            self.connection.execute(
                "UPDATE items SET pinned = 0, pinned_at = NULL WHERE id = $id;",
                named_params! { "$id": id },
            )?
        };
        Ok(changed)
    }

    pub fn get_by_id(&self, id: i64) -> Result<Option<ClipItem>, StoreError> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM items WHERE id = $id;");
        let item = self
            .connection
            .query_row(&sql, named_params! { "$id": id }, map_row)
            .optional()?;
        Ok(item)
    }

    pub fn query(
        &self,
        search: Option<&str>,
        clip_type: Option<ClipType>,
        limit: i64,
        links_only: bool,
    ) -> Result<Vec<ClipItem>, StoreError> {
        self.query_core(SELECT_COLUMNS, search, clip_type, limit, links_only)
    }

    /// Same selection and order as `query`, but rows carry only what the list renders: text
    /// clipped for the preview/tip and no HTML/RTF. Fetch the full row with `get_by_id`
    /// before pasting or editing.
    pub fn query_for_list(
        &self,
        search: Option<&str>,
        clip_type: Option<ClipType>,
        limit: i64,
        links_only: bool,
    ) -> Result<Vec<ClipItem>, StoreError> {
        self.query_core(SELECT_SUMMARY_COLUMNS, search, clip_type, limit, links_only)
    }

    fn query_core(
        &self,
        columns: &str,
        search: Option<&str>,
        clip_type: Option<ClipType>,
        limit: i64,
        links_only: bool,
    ) -> Result<Vec<ClipItem>, StoreError> {
        let like = search
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| format!("%{}%", escape_like(value)));

        let sql = format!(
            "SELECT {columns}
             FROM items
             WHERE ($type IS NULL OR type = $type)
               AND ($linksOnly = 0 OR is_link = 1)
               AND ($like IS NULL OR text LIKE $like ESCAPE '\\')
             ORDER BY pinned DESC,
                      COALESCE(CASE WHEN pinned = 1 THEN pinned_at END, last_used_at) DESC,
                      id DESC
             LIMIT $limit;"
        );

        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(
            named_params! {
                "$type": clip_type.map(ClipType::as_db),
                "$linksOnly": i64::from(links_only),
                "$like": like.as_deref(),
                "$limit": limit,
            },
            map_row,
        )?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// Replaces the text of a stored item. Pinned state and usage counters survive the edit.
    /// Rich formats are dropped because the edit is plain text. Returns false when another
    /// item already owns the new content hash.
    pub fn update_text(
        &self,
        id: i64,
        text: &str,
        content_hash: &str,
        now_ms: i64,
    ) -> Result<bool, StoreError> {
        let conflict: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM items WHERE content_hash = $hash AND id <> $id;",
            named_params! { "$hash": content_hash, "$id": id },
            |row| row.get(0),
        )?;
        if conflict > 0 {
            return Ok(false);
        }

        let is_link = is_single_link(Some(text));
        let changed = self.connection.execute(
            "UPDATE items
             SET text = $text, content_hash = $hash, html = NULL, rtf = NULL,
                 is_link = $link, last_used_at = $now
             WHERE id = $id;",
            named_params! {
                "$text": text,
                "$hash": content_hash,
                "$link": i64::from(is_link),
                "$now": now_ms,
                "$id": id,
            },
        )?;
        Ok(changed > 0)
    }

    pub fn delete(&self, id: i64) -> Result<(), StoreError> {
        let image_path: Option<String> = self
            .connection
            .query_row(
                "SELECT image_path FROM items WHERE id = $id;",
                named_params! { "$id": id },
                |row| row.get(0),
            )
            .optional()?
            .flatten();

        self.connection.execute(
            "DELETE FROM items WHERE id = $id;",
            named_params! { "$id": id },
        )?;

        if let Some(path) = image_path {
            try_delete_file(Path::new(&path));
        }
        Ok(())
    }

    /// Deletes unpinned items last used before `cutoff_ms`.
    pub fn delete_older_than(&self, cutoff_ms: i64) -> Result<usize, StoreError> {
        let image_paths = self.image_paths_where(
            "SELECT image_path FROM items WHERE pinned = 0 AND last_used_at < $cutoff AND image_path IS NOT NULL;",
            cutoff_ms,
        )?;

        let removed = self.connection.execute(
            "DELETE FROM items WHERE pinned = 0 AND last_used_at < $cutoff;",
            named_params! { "$cutoff": cutoff_ms },
        )?;

        for path in image_paths {
            try_delete_file(Path::new(&path));
        }
        Ok(removed)
    }

    /// Deletes history; pinned items survive unless `include_pinned`.
    pub fn clear(&self, include_pinned: bool) -> Result<usize, StoreError> {
        let image_paths = if include_pinned {
            self.select_image_paths("SELECT image_path FROM items WHERE image_path IS NOT NULL;")?
        } else {
            self.select_image_paths(
                "SELECT image_path FROM items WHERE pinned = 0 AND image_path IS NOT NULL;",
            )?
        };

        let removed = if include_pinned {
            self.connection.execute("DELETE FROM items;", [])?
        } else {
            self.connection
                .execute("DELETE FROM items WHERE pinned = 0;", [])?
        };

        for path in image_paths {
            try_delete_file(Path::new(&path));
        }
        Ok(removed)
    }

    pub fn count(&self) -> Result<i64, StoreError> {
        let count = self
            .connection
            .query_row("SELECT COUNT(*) FROM items;", [], |row| row.get(0))?;
        Ok(count)
    }

    /// Counts for the filter tabs. Links are a subset of text, not a separate type.
    pub fn count_by_category(&self) -> Result<ItemCounts, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT type, is_link, COUNT(*) FROM items GROUP BY type, is_link;")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)? != 0,
                row.get::<_, i64>(2)?,
            ))
        })?;

        let mut counts = ItemCounts::default();
        for row in rows {
            let (kind, is_link, count) = row?;
            match ClipType::from_db(&kind) {
                ClipType::Text => {
                    counts.text += count;
                    if is_link {
                        counts.links += count;
                    }
                }
                ClipType::Image => counts.images += count,
                ClipType::File => counts.files += count,
            }
        }
        Ok(counts)
    }

    fn image_paths_where(&self, sql: &str, cutoff_ms: i64) -> Result<Vec<String>, StoreError> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement.query_map(named_params! { "$cutoff": cutoff_ms }, |row| row.get(0))?;
        let mut paths = Vec::new();
        for row in rows {
            paths.push(row?);
        }
        Ok(paths)
    }

    fn select_image_paths(&self, sql: &str) -> Result<Vec<String>, StoreError> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut paths = Vec::new();
        for row in rows {
            paths.push(row?);
        }
        Ok(paths)
    }

    /// Writes an image once per content hash; identical screenshots share one file.
    fn save_image(&self, hash: &str, png: &[u8]) -> Result<PathBuf, StoreError> {
        let path = self.images_directory.join(format!("{hash}.png"));
        if path.exists() {
            return Ok(path);
        }

        let mut temp = path.clone().into_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        fs::write(&temp, png)?;
        fs::rename(&temp, &path)?;
        Ok(path)
    }
}

fn map_row(row: &Row<'_>) -> rusqlite::Result<ClipItem> {
    Ok(ClipItem {
        id: row.get(0)?,
        content_hash: row.get(1)?,
        clip_type: ClipType::from_db(&row.get::<_, String>(2)?),
        text: row.get(3)?,
        html: row.get(4)?,
        rtf: row.get(5)?,
        image_path: row.get(6)?,
        source_app: row.get(7)?,
        source_title: row.get(8)?,
        created_at_ms: row.get(9)?,
        last_used_at_ms: row.get(10)?,
        use_count: row.get(11)?,
        pinned: row.get::<_, i64>(12)? != 0,
        pinned_at_ms: row.get(13)?,
        is_link: row.get::<_, i64>(14)? != 0,
        is_sensitive: false,
        image_bytes: None,
    })
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn try_delete_file(path: &Path) {
    // A locked image file is harmless; it is retried on the next purge.
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestStore {
        directory: PathBuf,
        store: ItemStore,
    }

    impl TestStore {
        fn new(name: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "clipstack-store-{name}-{}-{stamp}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&directory).expect("create test directory");
            let store = ItemStore::open(directory.join("test.db"), None).expect("open store");
            Self { directory, store }
        }
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn text(value: &str) -> ClipPayload {
        ClipPayload::for_text(value, None, None)
    }

    #[test]
    fn insert_creates_one_item() {
        let test = TestStore::new("insert");
        let item = test
            .store
            .add_or_touch(&text("hello"), 1_000)
            .expect("insert");

        assert!(item.id > 0);
        assert_eq!(item.clip_type, ClipType::Text);
        assert_eq!(item.text.as_deref(), Some("hello"));
        assert_eq!(item.use_count, 0);
        assert_eq!(test.store.count().expect("count"), 1);
    }

    #[test]
    fn same_content_is_deduplicated_and_bumped() {
        let test = TestStore::new("dedupe");
        let first = test
            .store
            .add_or_touch(&text("hello"), 1_000)
            .expect("first");
        let second = test
            .store
            .add_or_touch(&text("hello"), 2_000)
            .expect("second");

        assert_eq!(first.id, second.id);
        assert_eq!(second.use_count, 1);
        assert_eq!(second.last_used_at_ms, 2_000);
        assert_eq!(test.store.count().expect("count"), 1);
    }

    #[test]
    fn different_content_creates_second_item() {
        let test = TestStore::new("different");
        test.store.add_or_touch(&text("one"), 1_000).expect("one");
        test.store.add_or_touch(&text("two"), 2_000).expect("two");
        assert_eq!(test.store.count().expect("count"), 2);
    }

    #[test]
    fn query_returns_most_recently_used_first() {
        let test = TestStore::new("recent");
        test.store.add_or_touch(&text("old"), 1_000).expect("old");
        test.store.add_or_touch(&text("new"), 2_000).expect("new");

        let items = test.store.query(None, None, 10, false).expect("query");
        let texts: Vec<_> = items.iter().map(|item| item.text.as_deref()).collect();
        assert_eq!(texts, [Some("new"), Some("old")]);
    }

    #[test]
    fn touching_moves_an_item_to_the_top() {
        let test = TestStore::new("touch");
        let old = test.store.add_or_touch(&text("old"), 1_000).expect("old");
        test.store.add_or_touch(&text("new"), 2_000).expect("new");

        test.store.touch(old.id, 3_000).expect("touch");

        let items = test.store.query(None, None, 10, false).expect("query");
        assert_eq!(items[0].text.as_deref(), Some("old"));
    }

    #[test]
    fn search_filters_on_text() {
        let test = TestStore::new("search");
        test.store
            .add_or_touch(&text("docker compose up"), 1_000)
            .expect("first");
        test.store
            .add_or_touch(&text("git status"), 2_000)
            .expect("second");

        let items = test
            .store
            .query(Some("dock"), None, 10, false)
            .expect("query");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text.as_deref(), Some("docker compose up"));
    }

    #[test]
    fn search_treats_like_wildcards_literally() {
        let test = TestStore::new("wildcards");
        test.store
            .add_or_touch(&text("100% done"), 1_000)
            .expect("first");
        test.store
            .add_or_touch(&text("1000 done"), 2_000)
            .expect("second");

        let items = test
            .store
            .query(Some("100%"), None, 10, false)
            .expect("query");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text.as_deref(), Some("100% done"));
    }

    #[test]
    fn expired_items_are_purged_but_pinned_survive() {
        let test = TestStore::new("purge");
        let expired = test
            .store
            .add_or_touch(&text("expired"), 1_000)
            .expect("expired");
        let pinned = test
            .store
            .add_or_touch(&text("pinned"), 1_000)
            .expect("pinned");
        test.store
            .add_or_touch(&text("fresh"), 10_000)
            .expect("fresh");
        test.store.set_pinned(pinned.id, true, 1_000).expect("pin");

        let removed = test.store.delete_older_than(5_000).expect("purge");

        assert_eq!(removed, 1);
        let remaining = test.store.query(None, None, 10, false).expect("query");
        assert_eq!(remaining.len(), 2);
        assert!(
            remaining
                .iter()
                .any(|item| item.text.as_deref() == Some("pinned") && item.pinned)
        );
        assert!(
            remaining
                .iter()
                .any(|item| item.text.as_deref() == Some("fresh"))
        );
        assert!(!remaining.iter().any(|item| item.id == expired.id));
    }

    #[test]
    fn clear_keeps_pinned_items() {
        let test = TestStore::new("clear");
        let pinned = test
            .store
            .add_or_touch(&text("keep me"), 1_000)
            .expect("pinned");
        test.store
            .add_or_touch(&text("drop me"), 2_000)
            .expect("drop");
        test.store.set_pinned(pinned.id, true, 1_000).expect("pin");

        let removed = test.store.clear(false).expect("clear");

        assert_eq!(removed, 1);
        assert_eq!(
            test.store
                .query(None, None, 10, false)
                .expect("query")
                .len(),
            1
        );
    }

    #[test]
    fn pinned_items_sort_above_recent_ones() {
        let test = TestStore::new("pinned-sort");
        let pinned = test
            .store
            .add_or_touch(&text("pinned"), 1_000)
            .expect("pinned");
        test.store
            .add_or_touch(&text("recent"), 5_000)
            .expect("recent");
        test.store.set_pinned(pinned.id, true, 6_000).expect("pin");

        let items = test.store.query(None, None, 10, false).expect("query");
        assert_eq!(items[0].text.as_deref(), Some("pinned"));
        assert!(items[0].pinned);
    }

    #[test]
    fn query_filters_by_type() {
        let test = TestStore::new("type");
        test.store
            .add_or_touch(&text("a snippet"), 1_000)
            .expect("text");
        test.store
            .add_or_touch(&ClipPayload::for_image([1, 2, 3, 4]), 2_000)
            .expect("image");

        let texts = test
            .store
            .query(None, Some(ClipType::Text), 10, false)
            .expect("texts");
        let images = test
            .store
            .query(None, Some(ClipType::Image), 10, false)
            .expect("images");

        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].text.as_deref(), Some("a snippet"));
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].clip_type, ClipType::Image);
    }

    #[test]
    fn counts_group_types_and_links() {
        let test = TestStore::new("counts");
        test.store
            .add_or_touch(&text("plain"), 1_000)
            .expect("plain");
        test.store
            .add_or_touch(&text("https://example.com/docs"), 2_000)
            .expect("link");
        test.store
            .add_or_touch(&ClipPayload::for_image([1, 2, 3]), 3_000)
            .expect("image");
        test.store
            .add_or_touch(&ClipPayload::for_files([r"C:\one.txt"]), 4_000)
            .expect("file");

        let counts = test.store.count_by_category().expect("counts");
        assert_eq!(counts.text, 2);
        assert_eq!(counts.links, 1);
        assert_eq!(counts.images, 1);
        assert_eq!(counts.files, 1);
        assert_eq!(counts.total(), 4);
    }

    #[test]
    fn update_text_rewrites_content_and_drops_rich_formats() {
        let test = TestStore::new("update");
        let item = test
            .store
            .add_or_touch(
                &ClipPayload::for_text("before", Some("<b>before</b>".into()), None),
                1_000,
            )
            .expect("insert");
        test.store.set_pinned(item.id, true, 1_000).expect("pin");

        let saved = test
            .store
            .update_text(
                item.id,
                "after",
                &ClipPayload::for_text("after", None, None).content_hash,
                2_000,
            )
            .expect("update");
        assert!(saved);

        let updated = test
            .store
            .get_by_id(item.id)
            .expect("get")
            .expect("present");
        assert_eq!(updated.text.as_deref(), Some("after"));
        assert_eq!(updated.html, None);
        assert_eq!(
            updated.content_hash,
            ClipPayload::for_text("after", None, None).content_hash
        );
        assert!(updated.pinned);
        assert_eq!(test.store.count().expect("count"), 1);
    }

    #[test]
    fn update_text_refuses_content_owned_by_another_item() {
        let test = TestStore::new("update-conflict");
        test.store
            .add_or_touch(&text("first"), 1_000)
            .expect("first");
        let second = test
            .store
            .add_or_touch(&text("second"), 2_000)
            .expect("second");

        let saved = test
            .store
            .update_text(second.id, "first", &text("first").content_hash, 3_000)
            .expect("update");

        assert!(!saved);
        assert_eq!(
            test.store
                .get_by_id(second.id)
                .expect("get")
                .expect("present")
                .text
                .as_deref(),
            Some("second")
        );
        assert_eq!(test.store.count().expect("count"), 2);
    }

    #[test]
    fn delete_removes_the_image_file() {
        let test = TestStore::new("delete-image");
        let item = test
            .store
            .add_or_touch(&ClipPayload::for_image([9, 8, 7]), 1_000)
            .expect("image");
        let image_path = PathBuf::from(item.image_path.clone().expect("image path"));
        assert!(image_path.exists());

        test.store.delete(item.id).expect("delete");

        assert!(test.store.get_by_id(item.id).expect("get").is_none());
        assert!(!image_path.exists());
        assert_eq!(test.store.count().expect("count"), 0);
    }

    #[test]
    fn link_items_are_flagged_and_filterable() {
        let test = TestStore::new("links");
        test.store
            .add_or_touch(&text("https://example.com/docs"), 1_000)
            .expect("link");
        test.store
            .add_or_touch(&text("see https://example.com/docs for details"), 2_000)
            .expect("plain");

        let links = test
            .store
            .query(None, Some(ClipType::Text), 10, true)
            .expect("links");
        let texts = test
            .store
            .query(None, Some(ClipType::Text), 10, false)
            .expect("texts");

        assert_eq!(links.len(), 1);
        assert!(links[0].is_link);
        assert_eq!(links[0].text.as_deref(), Some("https://example.com/docs"));
        assert_eq!(texts.len(), 2);
        assert!(!texts[0].is_link);
    }

    #[test]
    fn update_text_reclassifies_links() {
        let test = TestStore::new("reclassify");
        let item = test
            .store
            .add_or_touch(&text("plain words"), 1_000)
            .expect("insert");

        test.store
            .update_text(
                item.id,
                "https://example.com",
                &text("https://example.com").content_hash,
                2_000,
            )
            .expect("update");
        assert!(
            test.store
                .get_by_id(item.id)
                .expect("get")
                .expect("present")
                .is_link
        );

        test.store
            .update_text(
                item.id,
                "plain again",
                &text("plain again").content_hash,
                3_000,
            )
            .expect("update");
        assert!(
            !test
                .store
                .get_by_id(item.id)
                .expect("get")
                .expect("present")
                .is_link
        );
    }

    #[test]
    fn query_for_list_clips_text_and_drops_rich_formats() {
        let test = TestStore::new("summary");
        let long_text = "x".repeat(5000);
        let item = test
            .store
            .add_or_touch(
                &ClipPayload::for_text(
                    &long_text,
                    Some("<b>html</b>".into()),
                    Some(r"{\rtf1}".into()),
                ),
                1_000,
            )
            .expect("insert");

        let rows = test
            .store
            .query_for_list(None, None, 10, false)
            .expect("query");
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            row.text.as_deref().map(|text| text.chars().count()),
            Some(4096)
        );
        assert_eq!(row.html, None);
        assert_eq!(row.rtf, None);

        let full = test
            .store
            .get_by_id(item.id)
            .expect("get")
            .expect("present");
        assert_eq!(full.text.as_deref(), Some(long_text.as_str()));
        assert_eq!(full.html.as_deref(), Some("<b>html</b>"));
        assert_eq!(full.rtf.as_deref(), Some(r"{\rtf1}"));
    }

    #[test]
    fn query_for_list_keeps_file_paths_intact() {
        let test = TestStore::new("summary-files");
        let paths = [r"C:\one.txt", r"C:\two.txt"];
        test.store
            .add_or_touch(&ClipPayload::for_files(paths), 1_000)
            .expect("insert");

        let rows = test
            .store
            .query_for_list(None, Some(ClipType::File), 10, false)
            .expect("query");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text.as_deref(), Some("C:\\one.txt\r\nC:\\two.txt"));
    }

    #[test]
    fn existing_database_gains_link_column_and_classification() {
        let test = TestStore::new("legacy");
        let legacy_path = test.directory.join("legacy.db");

        {
            let connection = Connection::open(&legacy_path).expect("open legacy");
            connection
                .execute_batch(
                    r#"
                    CREATE TABLE items (
                        id           INTEGER PRIMARY KEY,
                        content_hash TEXT    NOT NULL,
                        type         TEXT    NOT NULL,
                        text         TEXT,
                        html         TEXT,
                        rtf          TEXT,
                        image_path   TEXT,
                        source_app   TEXT,
                        source_title TEXT,
                        created_at   INTEGER NOT NULL,
                        last_used_at INTEGER NOT NULL,
                        use_count    INTEGER NOT NULL DEFAULT 0,
                        pinned       INTEGER NOT NULL DEFAULT 0,
                        pinned_at    INTEGER
                    );

                    INSERT INTO items (content_hash, type, text, created_at, last_used_at)
                    VALUES ('h1', 'text', 'https://example.com/a', 1, 1),
                           ('h2', 'text', 'ordinary note', 1, 1);
                    "#,
                )
                .expect("seed legacy database");
        }

        let store = ItemStore::open(&legacy_path, None).expect("open migrated store");
        let links = store
            .query(None, Some(ClipType::Text), 10, true)
            .expect("links");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].text.as_deref(), Some("https://example.com/a"));
        assert_eq!(store.query(None, None, 10, false).expect("query").len(), 2);
    }
}
