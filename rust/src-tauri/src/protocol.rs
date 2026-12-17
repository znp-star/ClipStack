//! Serves list thumbnails and hover previews through the `clipstack://` protocol.
//!
//! Requests are keyed by stored item id; sensitive items have negative ids and are never
//! served here. Thumbnails are cached as PNG files under `ClipStack-data\thumbnails\` and
//! rebuilt on demand, so the cache is always safe to delete.

use std::fs;
use std::path::{Path, PathBuf};

use clipstack_core::images;
use clipstack_core::models::{ClipItem, ClipType};
use tauri::http::{Request, Response, StatusCode};
use tauri::{Manager, UriSchemeContext, Wry};

use crate::preview;
use crate::state::AppState;

const THUMB_SIZE: u32 = 112;
const PREVIEW_SIZE: u32 = 800;

pub fn handle(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(state) = ctx.app_handle().try_state::<AppState>() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "state not ready");
    };

    let mut segments = request
        .uri()
        .path()
        .split('/')
        .filter(|part| !part.is_empty());
    let kind = segments.next().unwrap_or_default();
    let max_side = match kind {
        "thumb" => THUMB_SIZE,
        "preview" => PREVIEW_SIZE,
        _ => return error_response(StatusCode::NOT_FOUND, "unknown resource"),
    };

    let Some(id) = segments.next().and_then(|value| value.parse::<i64>().ok()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing item id");
    };
    if id <= 0 {
        // Sensitive entries (negative ids) never go through a URL.
        return error_response(StatusCode::NOT_FOUND, "no such image");
    }

    let item = {
        let Ok(store) = state.store.lock() else {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store busy");
        };
        match store.get_by_id(id) {
            Ok(Some(item)) => item,
            _ => return error_response(StatusCode::NOT_FOUND, "no such image"),
        }
    };

    match cached_png(&state, &item, max_side) {
        Some(bytes) => image_response(bytes),
        None => error_response(StatusCode::NOT_FOUND, "no such image"),
    }
}

fn source_for_item(item: &ClipItem) -> Option<PathBuf> {
    let path = match item.clip_type {
        ClipType::Image => item
            .image_path
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        ClipType::File => preview::single_image_file(item).map(PathBuf::from),
        ClipType::Text => None,
    }?;

    path.is_file().then_some(path)
}

fn cache_key(item: &ClipItem, source: &Path, max_side: u32) -> String {
    let hash: String = item.content_hash.chars().take(16).collect();
    let hash = if hash.is_empty() {
        format!("id{}", item.id)
    } else {
        hash
    };

    if item.clip_type == ClipType::File {
        // A file entry's hash covers its path, not its pixels: include the modification time
        // so replacing the file on disk refreshes its thumbnail.
        let mtime = fs::metadata(source)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        format!("file-{hash}-{mtime}-{max_side}.png")
    } else {
        format!("img-{hash}-{max_side}.png")
    }
}

fn cached_png(state: &AppState, item: &ClipItem, max_side: u32) -> Option<Vec<u8>> {
    let source = source_for_item(item)?;
    let cache_dir = state.paths.thumbnails();
    let _ = fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(cache_key(item, &source, max_side));

    if let Ok(bytes) = fs::read(&cache_path)
        && !bytes.is_empty()
    {
        return Some(bytes);
    }

    let original = fs::read(&source).ok()?;
    let resized = images::resize_to_png(&original, max_side).ok()?;

    let mut temp = cache_path.clone().into_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    if fs::write(&temp, &resized).is_ok() {
        let _ = fs::rename(&temp, &cache_path);
    }

    Some(resized)
}

fn image_response(bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "image/png")
        .header("Cache-Control", "public, max-age=31536000, immutable")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn error_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Access-Control-Allow-Origin", "*")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}
