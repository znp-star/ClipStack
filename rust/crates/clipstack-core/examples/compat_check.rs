//! Opens a copy of a legacy data directory with the Rust core and prints structural counts.
//!
//! Usage: `cargo run -p clipstack-core --example compat_check -- <data-dir>`
//!
//! Only counts, types and lengths are printed; clipboard text is never echoed.

use std::path::Path;

use clipstack_core::settings::SettingsStore;
use clipstack_core::storage::ItemStore;

fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: compat_check <data-dir>");
        std::process::exit(2);
    };
    let dir = Path::new(&dir);

    let mut settings = SettingsStore::new(dir.join("settings.json"));
    settings.load();
    let current = settings.current();
    println!(
        "settings: retention_days={} sensitive_ttl_minutes={} max_item_bytes={} theme={} autostart={} preview_tip={} pinned_expanded={} geometry_entries={} stored_hotkeys={} resolved_hotkeys={}",
        current.retention_days,
        current.sensitive_ttl_minutes,
        current.max_item_bytes,
        current.theme,
        current.autostart,
        current.show_preview_tip,
        current.pinned_expanded,
        current.panel_geometry.len(),
        current.hotkeys.len(),
        current.resolved_hotkeys().len(),
    );

    let store = ItemStore::open(dir.join("clipstack.db"), Some(&dir.join("images")))
        .expect("open legacy database copy");
    let counts = store.count_by_category().expect("count legacy rows");
    println!(
        "items: total={} text={} links={} images={} files={}",
        store.count().expect("count"),
        counts.text,
        counts.links,
        counts.images,
        counts.files
    );

    let rows = store
        .query_for_list(None, None, 5, false)
        .expect("query legacy rows");
    for row in rows {
        println!(
            "row: id={} type={} link={} sensitive={} pinned={} text_chars={} image={}",
            row.id,
            row.clip_type.as_db(),
            row.is_link,
            row.is_sensitive,
            row.pinned,
            row.text
                .as_deref()
                .map(|text| text.chars().count())
                .unwrap_or(0),
            row.image_path.is_some(),
        );
    }

    let search_sample = store
        .query(
            None,
            Some(clipstack_core::models::ClipType::Text),
            20,
            false,
        )
        .expect("query text rows");
    println!("text_rows_sample={}", search_sample.len());
}
