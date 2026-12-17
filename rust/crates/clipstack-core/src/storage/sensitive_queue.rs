//! In-memory holding area for payloads that matched the sensitivity rules.
//!
//! Nothing here ever reaches the database or the disk: entries expire on their own TTL, the
//! queue is capped in item count and byte size, and the whole thing disappears with the
//! process.

use std::sync::Mutex;
use std::time::Duration;

use crate::link::is_single_link;
use crate::models::{ClipItem, ClipPayload, ClipType};

const DEFAULT_MAX_ITEMS: usize = 50;
const DEFAULT_MAX_BYTES: u64 = 100 * 1024 * 1024;
const DEFAULT_TTL_MINUTES: u64 = 10;

pub struct SensitiveQueue {
    inner: Mutex<Inner>,
    max_items: usize,
    max_bytes: u64,
}

struct Inner {
    items: Vec<ClipItem>,
    next_id: i64,
    total_bytes: u64,
    ttl_ms: i64,
}

impl SensitiveQueue {
    pub fn new() -> Self {
        Self::with_limits(
            DEFAULT_MAX_ITEMS,
            DEFAULT_MAX_BYTES,
            Duration::from_secs(DEFAULT_TTL_MINUTES * 60),
        )
    }

    pub fn with_limits(max_items: usize, max_bytes: u64, ttl: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                items: Vec::new(),
                next_id: -1,
                total_bytes: 0,
                ttl_ms: ttl.as_millis() as i64,
            }),
            max_items: if max_items > 0 {
                max_items
            } else {
                DEFAULT_MAX_ITEMS
            },
            max_bytes: if max_bytes > 0 {
                max_bytes
            } else {
                DEFAULT_MAX_BYTES
            },
        }
    }

    pub fn max_items(&self) -> usize {
        self.max_items
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    pub fn ttl(&self) -> Duration {
        let inner = self.inner.lock().expect("sensitive queue lock");
        Duration::from_millis(inner.ttl_ms.max(0) as u64)
    }

    /// Retunes the TTL without restarting the app (the settings window calls this).
    pub fn set_ttl(&self, ttl: Duration) {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        inner.ttl_ms = ttl.as_millis() as i64;
    }

    pub fn count(&self) -> usize {
        self.inner.lock().expect("sensitive queue lock").items.len()
    }

    pub fn total_bytes(&self) -> u64 {
        self.inner.lock().expect("sensitive queue lock").total_bytes
    }

    /// Stores a copy of the payload in memory. The same content copied twice refreshes the
    /// existing entry instead of duplicating it, mirroring the database de-duplication.
    pub fn add(&self, payload: &ClipPayload, now_ms: i64) -> ClipItem {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        inner.purge(now_ms);

        let existing_index = inner
            .items
            .iter()
            .position(|item| item.content_hash == payload.content_hash);

        // Reuse the id of the replaced entry so the panel keeps its selection.
        let id = match existing_index {
            Some(index) => {
                let removed = inner.items.remove(index);
                inner.total_bytes = inner.total_bytes.saturating_sub(estimate_bytes(&removed));
                removed.id
            }
            None => {
                let id = inner.next_id;
                inner.next_id -= 1;
                id
            }
        };

        let item = ClipItem {
            id,
            content_hash: payload.content_hash.clone(),
            clip_type: payload.clip_type,
            text: payload.text.clone(),
            html: payload.html.clone(),
            rtf: payload.rtf.clone(),
            image_path: None,
            source_app: payload.source_app.clone(),
            source_title: payload.source_title.clone(),
            created_at_ms: now_ms,
            last_used_at_ms: now_ms,
            use_count: 1,
            pinned: false,
            pinned_at_ms: None,
            is_link: payload.clip_type == ClipType::Text && is_single_link(payload.text.as_deref()),
            is_sensitive: true,
            image_bytes: if payload.clip_type == ClipType::Image {
                payload.image_png.clone()
            } else {
                None
            },
        };

        inner.total_bytes += estimate_bytes(&item);
        inner.items.push(item.clone());
        inner.trim(self.max_items, self.max_bytes);
        item
    }

    /// Newest first, matching the time flow of the stored history.
    pub fn query(
        &self,
        search: Option<&str>,
        clip_type: Option<ClipType>,
        links_only: bool,
        now_ms: i64,
    ) -> Vec<ClipItem> {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        inner.purge(now_ms);

        let needle = search
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);

        let mut items: Vec<ClipItem> = inner
            .items
            .iter()
            .filter(|item| clip_type.is_none_or(|kind| item.clip_type == kind))
            .filter(|item| !links_only || item.is_link)
            .filter(|item| match needle.as_deref() {
                None => true,
                Some(needle) => item
                    .text
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(needle),
            })
            .cloned()
            .collect();

        items.sort_by(|a, b| {
            b.last_used_at_ms
                .cmp(&a.last_used_at_ms)
                .then_with(|| b.id.cmp(&a.id))
        });
        items
    }

    pub fn get_by_id(&self, id: i64) -> Option<ClipItem> {
        let inner = self.inner.lock().expect("sensitive queue lock");
        inner.items.iter().find(|item| item.id == id).cloned()
    }

    pub fn delete(&self, id: i64) -> bool {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        let Some(index) = inner.items.iter().position(|item| item.id == id) else {
            return false;
        };

        let removed = inner.items.remove(index);
        inner.total_bytes = inner.total_bytes.saturating_sub(estimate_bytes(&removed));
        true
    }

    /// Drops everything past the TTL. Called on every add, query and timer tick.
    pub fn purge(&self, now_ms: i64) -> usize {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        inner.purge(now_ms)
    }

    pub fn clear(&self) {
        let mut inner = self.inner.lock().expect("sensitive queue lock");
        inner.items.clear();
        inner.total_bytes = 0;
    }
}

impl Default for SensitiveQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl Inner {
    fn purge(&mut self, now_ms: i64) -> usize {
        let cutoff = now_ms.saturating_sub(self.ttl_ms);
        let mut removed = 0;

        let mut index = self.items.len();
        while index > 0 {
            index -= 1;
            if self.items[index].created_at_ms < cutoff {
                let item = self.items.remove(index);
                self.total_bytes = self.total_bytes.saturating_sub(estimate_bytes(&item));
                removed += 1;
            }
        }

        removed
    }

    fn trim(&mut self, max_items: usize, max_bytes: u64) {
        while self.items.len() > max_items {
            self.remove_oldest();
        }

        while self.items.len() > 1 && self.total_bytes > max_bytes {
            self.remove_oldest();
        }
    }

    fn remove_oldest(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let oldest = self.items.remove(0);
        self.total_bytes = self.total_bytes.saturating_sub(estimate_bytes(&oldest));
    }
}

fn estimate_bytes(item: &ClipItem) -> u64 {
    if let Some(bytes) = item.image_bytes.as_ref().filter(|bytes| !bytes.is_empty()) {
        return bytes.len() as u64;
    }

    let mut total = 0u64;
    if let Some(text) = &item.text {
        total += text.len() as u64;
    }
    if let Some(html) = &item.html {
        total += html.len() as u64;
    }
    if let Some(rtf) = &item.rtf {
        total += rtf.len() as u64;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    #[test]
    fn add_keeps_item_in_memory_with_negative_id() {
        let queue = SensitiveQueue::new();
        let item = queue.add(&ClipPayload::for_text("secret", None, None), 1_000);

        assert!(item.is_sensitive);
        assert!(item.id < 0);
        assert_eq!(queue.count(), 1);
        assert_eq!(queue.get_by_id(item.id), Some(item));
    }

    #[test]
    fn same_content_refreshes_instead_of_duplicating() {
        let queue = SensitiveQueue::new();
        let first = queue.add(&ClipPayload::for_text("secret", None, None), 1_000);
        let second = queue.add(&ClipPayload::for_text("secret", None, None), 2_000);

        assert_eq!(first.id, second.id);
        assert_eq!(second.last_used_at_ms, 2_000);
        assert_eq!(queue.count(), 1);
    }

    #[test]
    fn image_payloads_keep_their_pixels() {
        let queue = SensitiveQueue::new();
        let item = queue.add(&ClipPayload::for_image([9, 9, 9]), 1_000);

        assert_eq!(item.image_bytes.as_deref(), Some(&[9, 9, 9][..]));
        assert_eq!(item.image_path, None);
        assert_eq!(queue.total_bytes(), 3);
    }

    #[test]
    fn query_is_newest_first_and_filters() {
        let queue = SensitiveQueue::new();
        queue.add(&ClipPayload::for_text("first secret", None, None), 1_000);
        queue.add(
            &ClipPayload::for_text("https://example.com", None, None),
            2_000,
        );
        queue.add(&ClipPayload::for_image([1]), 3_000);

        let all = queue.query(None, None, false, 3_000);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].clip_type, ClipType::Image);

        let text = queue.query(None, Some(ClipType::Text), false, 3_000);
        assert_eq!(text.len(), 2);

        let links = queue.query(None, Some(ClipType::Text), true, 3_000);
        assert_eq!(links.len(), 1);
        assert!(links[0].is_link);

        let searched = queue.query(Some("first"), None, false, 3_000);
        assert_eq!(searched.len(), 1);
    }

    #[test]
    fn entries_expire_after_their_ttl() {
        let queue = SensitiveQueue::with_limits(50, DEFAULT_MAX_BYTES, Duration::from_secs(600));
        queue.add(&ClipPayload::for_text("secret", None, None), 0);

        assert_eq!(queue.query(None, None, false, 9 * MINUTE).len(), 1);
        assert_eq!(queue.purge(9 * MINUTE), 0);

        assert!(queue.query(None, None, false, 11 * MINUTE).is_empty());
        assert_eq!(queue.count(), 0);
    }

    #[test]
    fn queue_drops_oldest_entries_beyond_its_cap() {
        let queue = SensitiveQueue::with_limits(2, DEFAULT_MAX_BYTES, Duration::from_secs(600));
        queue.add(&ClipPayload::for_text("one", None, None), 1_000);
        queue.add(&ClipPayload::for_text("two", None, None), 2_000);
        queue.add(&ClipPayload::for_text("three", None, None), 3_000);

        let remaining = queue.query(None, None, false, 3_000);
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].text.as_deref(), Some("three"));
        assert_eq!(remaining[1].text.as_deref(), Some("two"));
    }

    #[test]
    fn queue_drops_oldest_entries_beyond_its_byte_budget() {
        let queue = SensitiveQueue::with_limits(50, 10, Duration::from_secs(600));
        queue.add(&ClipPayload::for_text("a".repeat(8), None, None), 1_000);
        queue.add(&ClipPayload::for_text("b".repeat(8), None, None), 2_000);

        let remaining = queue.query(None, None, false, 2_000);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].last_used_at_ms, 2_000);
    }

    #[test]
    fn total_bytes_tracks_replacement_and_delete() {
        let queue = SensitiveQueue::new();
        let item = queue.add(&ClipPayload::for_text("abcdef", None, None), 1_000);
        assert_eq!(queue.total_bytes(), 6);

        queue.add(&ClipPayload::for_text("abcdef", None, None), 2_000);
        assert_eq!(queue.total_bytes(), 6);

        assert!(queue.delete(item.id));
        assert_eq!(queue.total_bytes(), 0);
    }

    #[test]
    fn delete_and_clear_remove_entries() {
        let queue = SensitiveQueue::new();
        let item = queue.add(&ClipPayload::for_text("secret", None, None), 1_000);

        assert!(queue.delete(item.id));
        assert!(!queue.delete(item.id));
        assert_eq!(queue.count(), 0);

        queue.add(&ClipPayload::for_text("again", None, None), 2_000);
        queue.clear();
        assert_eq!(queue.count(), 0);
    }
}
