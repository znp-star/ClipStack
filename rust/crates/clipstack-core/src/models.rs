//! Clipboard payloads and stored items.

use std::fs;

use serde::{Deserialize, Serialize};

use crate::hash::content_hash;
use crate::link::is_single_link;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipType {
    #[default]
    Text,
    Image,
    File,
}

impl ClipType {
    /// Integer used in the content hash prefix. Must match the legacy enum values.
    pub const fn code(self) -> i32 {
        match self {
            ClipType::Text => 0,
            ClipType::Image => 1,
            ClipType::File => 2,
        }
    }

    pub const fn as_db(self) -> &'static str {
        match self {
            ClipType::Text => "text",
            ClipType::Image => "image",
            ClipType::File => "file",
        }
    }

    /// Unknown database values fall back to text, matching the WPF `ClipTypeNames.FromDbValue`.
    pub fn from_db(value: &str) -> Self {
        match value {
            "image" => ClipType::Image,
            "file" => ClipType::File,
            _ => ClipType::Text,
        }
    }
}

/// A clipboard snapshot as read from the OS, before it is persisted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipPayload {
    pub clip_type: ClipType,
    pub content_hash: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub file_paths: Option<Vec<String>>,
    /// PNG bytes for image items; persisted as a file rather than a database blob.
    pub image_png: Option<Vec<u8>>,
    /// Packed CF_DIB pixels attached before writing back to the clipboard.
    pub image_dib: Option<Vec<u8>>,
    pub source_app: Option<String>,
    pub source_title: Option<String>,
    /// The producer asked clipboard history / cloud sync to skip this content.
    pub excluded: bool,
}

impl ClipPayload {
    pub fn for_text(text: impl Into<String>, html: Option<String>, rtf: Option<String>) -> Self {
        let text = text.into();
        let hash = content_hash(ClipType::Text, text.as_bytes());
        Self {
            clip_type: ClipType::Text,
            content_hash: hash,
            text: Some(text),
            html,
            rtf,
            ..Self::default()
        }
    }

    pub fn for_files(paths: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let paths: Vec<String> = paths.into_iter().map(Into::into).collect();
        let canonical = paths.join("\n");
        let hash = content_hash(ClipType::File, canonical.as_bytes());
        Self {
            clip_type: ClipType::File,
            content_hash: hash,
            text: Some(paths.join("\r\n")),
            file_paths: Some(paths),
            ..Self::default()
        }
    }

    pub fn for_image(png: impl Into<Vec<u8>>) -> Self {
        let png = png.into();
        let hash = content_hash(ClipType::Image, &png);
        Self {
            clip_type: ClipType::Image,
            content_hash: hash,
            image_png: Some(png),
            ..Self::default()
        }
    }

    pub fn with_source(mut self, app: Option<String>, title: Option<String>) -> Self {
        self.source_app = app;
        self.source_title = title;
        self
    }

    pub fn with_excluded(mut self, excluded: bool) -> Self {
        self.excluded = excluded;
        self
    }

    /// Attaches CF_DIB pixels to an image payload; other payload kinds ignore it.
    pub fn with_dib(mut self, dib: Option<Vec<u8>>) -> Self {
        self.image_dib = if self.clip_type == ClipType::Image {
            dib
        } else {
            None
        };
        self
    }
}

/// A clipboard entry as stored in the database or held in the sensitive queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipItem {
    pub id: i64,
    pub content_hash: String,
    pub clip_type: ClipType,
    pub text: Option<String>,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub image_path: Option<String>,
    pub source_app: Option<String>,
    pub source_title: Option<String>,
    pub created_at_ms: i64,
    pub last_used_at_ms: i64,
    pub use_count: i32,
    pub pinned: bool,
    pub pinned_at_ms: Option<i64>,
    pub is_link: bool,
    /// Held in memory only: negative id, never reaches the database.
    pub is_sensitive: bool,
    /// Pixels for a sensitive image, which must not be written to disk.
    pub image_bytes: Option<Vec<u8>>,
}

impl ClipItem {
    /// The payload to put back on the clipboard. `plain_text` drops HTML and RTF.
    pub fn to_paste_payload(&self, plain_text: bool) -> ClipPayload {
        match self.clip_type {
            ClipType::File => {
                let paths = self
                    .text
                    .as_deref()
                    .unwrap_or_default()
                    .split("\r\n")
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned);
                ClipPayload::for_files(paths)
            }
            ClipType::Image => ClipPayload::for_image(self.read_image()),
            ClipType::Text => {
                let text = self.text.clone().unwrap_or_default();
                if plain_text {
                    ClipPayload::for_text(text, None, None)
                } else {
                    ClipPayload::for_text(text, self.html.clone(), self.rtf.clone())
                }
            }
        }
    }

    fn read_image(&self) -> Vec<u8> {
        if let Some(bytes) = self.image_bytes.as_ref().filter(|bytes| !bytes.is_empty()) {
            return bytes.clone();
        }

        match self.image_path.as_deref() {
            Some(path) if !path.is_empty() => fs::read(path).unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

/// True when the item is a text entry whose whole content is a single link.
pub fn is_link_item(clip_type: ClipType, text: Option<&str>) -> bool {
    clip_type == ClipType::Text && is_single_link(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_hash_ignores_rich_formats() {
        let plain = ClipPayload::for_text("same text", None, None);
        let rich = ClipPayload::for_text(
            "same text",
            Some("<b>same text</b>".into()),
            Some(r"{\rtf1 same text}".into()),
        );
        assert_eq!(plain.content_hash, rich.content_hash);
    }

    #[test]
    fn text_and_file_entries_do_not_collide() {
        let text = ClipPayload::for_text(r"C:\temp\a.txt", None, None);
        let file = ClipPayload::for_files([r"C:\temp\a.txt"]);
        assert_ne!(text.content_hash, file.content_hash);
    }

    #[test]
    fn file_payload_joins_paths_with_windows_newlines() {
        let payload = ClipPayload::for_files([r"C:\a.txt", r"C:\b.txt"]);
        assert_eq!(payload.text.as_deref(), Some("C:\\a.txt\r\nC:\\b.txt"));
        assert_eq!(payload.file_paths.as_ref().map(Vec::len), Some(2));
    }

    #[test]
    fn paste_payload_plain_drops_rich_formats() {
        let item = ClipItem {
            id: 1,
            content_hash: String::new(),
            clip_type: ClipType::Text,
            text: Some("hello".into()),
            html: Some("<b>hello</b>".into()),
            rtf: Some(r"{\rtf1 hello}".into()),
            image_path: None,
            source_app: None,
            source_title: None,
            created_at_ms: 0,
            last_used_at_ms: 0,
            use_count: 0,
            pinned: false,
            pinned_at_ms: None,
            is_link: false,
            is_sensitive: false,
            image_bytes: None,
        };

        let rich = item.to_paste_payload(false);
        assert_eq!(rich.html.as_deref(), Some("<b>hello</b>"));

        let plain = item.to_paste_payload(true);
        assert!(plain.html.is_none());
        assert!(plain.rtf.is_none());
        assert_eq!(plain.text.as_deref(), Some("hello"));
    }

    #[test]
    fn db_values_round_trip() {
        for kind in [ClipType::Text, ClipType::Image, ClipType::File] {
            assert_eq!(ClipType::from_db(kind.as_db()), kind);
        }
        assert_eq!(ClipType::from_db("unexpected"), ClipType::Text);
        assert_eq!(ClipType::Text.code(), 0);
        assert_eq!(ClipType::Image.code(), 1);
        assert_eq!(ClipType::File.code(), 2);
    }
}
