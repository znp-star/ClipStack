//! Row preview and hover-tip text, ported from the WPF `ItemRow` helpers.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use clipstack_core::clipboard::ClipFileTypes;
use clipstack_core::images::png_dimensions;
use clipstack_core::models::{ClipItem, ClipType};

/// Characters the hover tip shows before it stops. Pasted logs can be megabytes.
const TIP_TEXT_LIMIT: usize = 4000;
const PREVIEW_LIMIT: usize = 240;

/// Row text, rendered as at most two wrapped lines in the panel.
pub fn build_preview(item: &ClipItem) -> (String, bool) {
    match item.clip_type {
        ClipType::File => build_file_preview(item.text.as_deref()),
        ClipType::Image => (image_caption(item), false),
        ClipType::Text => build_text_preview(item.text.as_deref()),
    }
}

fn build_file_preview(text: Option<&str>) -> (String, bool) {
    let paths: Vec<&str> = text
        .unwrap_or_default()
        .split("\r\n")
        .filter(|part| !part.is_empty())
        .collect();

    if paths.is_empty() {
        return ("（空文件列表）".to_string(), false);
    }

    let names: Vec<String> = paths
        .iter()
        .take(2)
        .map(|path| {
            let trimmed = path.trim_end_matches(['\\', '/']);
            Path::new(trimmed)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let preview = names.join("，");

    if paths.len() > 2 {
        (format!("{preview} 等 {} 个文件", paths.len()), true)
    } else {
        (preview, false)
    }
}

fn build_text_preview(text: Option<&str>) -> (String, bool) {
    let raw = text.unwrap_or_default();
    let mut normalized = String::with_capacity(raw.len().min(512));
    let mut chars = raw.chars().peekable();
    let mut previous_was_space = false;

    while let Some(ch) = chars.next() {
        let mapped = match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                ' '
            }
            '\n' | '\t' => ' ',
            other => other,
        };

        if mapped.is_whitespace() {
            if previous_was_space {
                continue;
            }
            previous_was_space = true;
            normalized.push(' ');
        } else {
            previous_was_space = false;
            normalized.push(mapped);
        }
    }

    let text = normalized.trim();
    if text.is_empty() {
        return ("（空白内容）".to_string(), false);
    }

    if text.chars().count() > PREVIEW_LIMIT {
        let preview: String = text.chars().take(PREVIEW_LIMIT).collect();
        (format!("{preview}…"), true)
    } else {
        (text.to_string(), false)
    }
}

fn image_caption(item: &ClipItem) -> String {
    let dimensions =
        if let Some(bytes) = item.image_bytes.as_ref().filter(|bytes| !bytes.is_empty()) {
            png_dimensions(bytes)
        } else if let Some(path) = item.image_path.as_deref() {
            read_png_dimensions_from_file(Path::new(path))
        } else {
            None
        };

    match dimensions {
        Some((width, height)) => format!("图片 · {width}×{height}"),
        None => "图片".to_string(),
    }
}

fn read_png_dimensions_from_file(path: &Path) -> Option<(u32, u32)> {
    let mut header = [0u8; 24];
    let mut file = File::open(path).ok()?;
    file.read_exact(&mut header).ok()?;
    png_dimensions(&header)
}

/// Full text for the hover tip, capped: a pasted log can be megabytes.
pub fn clip_tip_text(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    if text.is_empty() {
        return None;
    }

    if text.chars().count() <= TIP_TEXT_LIMIT {
        Some(text.to_string())
    } else {
        let clipped: String = text.chars().take(TIP_TEXT_LIMIT).collect();
        Some(format!("{clipped}\n…（内容过长，已截断）"))
    }
}

/// Path of a single image file entry, if the item is a one-path image file that exists on disk.
pub fn single_image_file(item: &ClipItem) -> Option<String> {
    if item.clip_type != ClipType::File {
        return None;
    }

    let paths: Vec<&str> = item
        .text
        .as_deref()
        .unwrap_or_default()
        .split("\r\n")
        .filter(|part| !part.is_empty())
        .collect();
    if paths.len() != 1 || !ClipFileTypes::is_image_file(paths[0]) {
        return None;
    }

    Path::new(paths[0]).is_file().then(|| paths[0].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_item(text: &str) -> ClipItem {
        ClipItem {
            id: 1,
            content_hash: String::new(),
            clip_type: ClipType::Text,
            text: Some(text.to_string()),
            html: None,
            rtf: None,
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
        }
    }

    #[test]
    fn text_preview_collapses_newlines_and_tabs() {
        let (preview, trimmed) = build_preview(&text_item("hello\r\nworld\t\tagain"));
        assert_eq!(preview, "hello world again");
        assert!(!trimmed);
    }

    #[test]
    fn text_preview_truncates_at_240_chars() {
        let (preview, trimmed) = build_preview(&text_item(&"x".repeat(300)));
        assert!(trimmed);
        assert_eq!(preview.chars().count(), 241);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn file_preview_names_first_two_files() {
        let mut item = text_item("C:\\a\\one.txt\r\nC:\\b\\two.txt\r\nC:\\c\\three.txt");
        item.clip_type = ClipType::File;
        let (preview, trimmed) = build_preview(&item);
        assert_eq!(preview, "one.txt，two.txt 等 3 个文件");
        assert!(trimmed);
    }

    #[test]
    fn tip_text_is_capped_at_4000_chars() {
        let text = "y".repeat(4100);
        let tip = clip_tip_text(Some(&text)).expect("tip");
        assert!(tip.ends_with("…（内容过长，已截断）"));
        assert_eq!(
            tip.chars().count(),
            4000 + "\n…（内容过长，已截断）".chars().count()
        );
    }
}
