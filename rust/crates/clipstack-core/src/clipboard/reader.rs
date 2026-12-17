//! Reads the current clipboard. Retries briefly because other applications grab the clipboard
//! constantly, and reads producer opt-out flags while the clipboard is still open.

use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use super::drop_files::ClipFileTypes;
use super::formats::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, ClipboardFormats};
use crate::images::{DibImage, PngEncoder};
use crate::logging;
use crate::models::ClipPayload;

const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(15);

/// Single-item ceiling, matching the default `max_item_bytes` setting.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

pub struct ClipboardReader;

impl ClipboardReader {
    /// Returns None when the clipboard holds nothing we handle, or when the content was written
    /// by ClipStack itself and `skip_own_writes` is true.
    pub fn read(skip_own_writes: bool) -> Option<ClipPayload> {
        for _ in 0..OPEN_ATTEMPTS {
            if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
                thread::sleep(OPEN_RETRY_DELAY);
                continue;
            }

            let result = (|| {
                if skip_own_writes && available(ClipboardFormats::ignore_marker()) {
                    return None;
                }

                let payload = read_locked()?;
                // The flags have to be read while the clipboard is still open.
                Some(payload.with_excluded(is_excluded()))
            })();

            unsafe {
                CloseClipboard();
            }
            return result;
        }

        logging::warn("OpenClipboard failed after retries; clipboard update skipped");
        None
    }
}

pub fn is_format_available(format: u32) -> bool {
    available(format)
}

fn available(format: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(format) != 0 }
}

/// The producer opted out if the legacy format is present, or if either Windows 11 flag is
/// present with value 0. A flag that cannot be read is treated as opt-out: keeping a secret in
/// memory for a few minutes is cheaper than writing it to disk.
fn is_excluded() -> bool {
    if available(ClipboardFormats::exclude_from_history()) {
        return true;
    }

    opts_out(ClipboardFormats::can_include_in_clipboard_history())
        || opts_out(ClipboardFormats::can_upload_to_cloud_clipboard())
}

fn opts_out(format: u32) -> bool {
    if !available(format) {
        return false;
    }

    match read_dword(format) {
        Some(value) => value == 0,
        None => true,
    }
}

fn read_dword(format: u32) -> Option<u32> {
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }

    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }

    let result = if unsafe { GlobalSize(handle) } < size_of::<u32>() {
        None
    } else {
        Some(unsafe { ptr::read_unaligned(pointer as *const u32) })
    };

    unsafe {
        GlobalUnlock(handle);
    }
    result
}

fn read_locked() -> Option<ClipPayload> {
    let files = if available(CF_HDROP) {
        read_file_drop()
    } else {
        Vec::new()
    };

    // A single image file copy (screenshot tools, "copy image" in a file manager) usually also
    // carries the pixels. Prefer the pixels: pasting an image beats pasting a path.
    let single_image_file = files.len() == 1 && ClipFileTypes::is_image_file(&files[0]);
    if single_image_file
        && has_image_data()
        && let Some(image) = read_image()
    {
        return Some(image);
    }

    if !files.is_empty() {
        return Some(ClipPayload::for_files(files));
    }

    let text = read_unicode_text();
    if let Some(text) = text.filter(|value| !value.is_empty()) {
        return Some(ClipPayload::for_text(
            text,
            read_registered_string(ClipboardFormats::html(), TextEncoding::Utf8),
            read_registered_string(ClipboardFormats::rtf(), TextEncoding::Latin1),
        ));
    }

    read_image()
}

fn has_image_data() -> bool {
    available(ClipboardFormats::png()) || available(CF_DIBV5) || available(CF_DIB)
}

/// Prefers the "PNG" format (already encoded, keeps alpha) and falls back to a raw DIB, which
/// is what most Windows applications publish.
fn read_image() -> Option<ClipPayload> {
    if available(ClipboardFormats::png())
        && let Some(png) = read_bytes(ClipboardFormats::png())
        && !png.is_empty()
        && png.len() <= MAX_IMAGE_BYTES
        && PngEncoder::looks_like_png(&png)
    {
        return Some(ClipPayload::for_image(png));
    }

    let dib = if available(CF_DIBV5) {
        read_bytes(CF_DIBV5)
    } else if available(CF_DIB) {
        read_bytes(CF_DIB)
    } else {
        None
    }?;

    if dib.is_empty() {
        return None;
    }

    match DibImage::try_convert_to_png(&dib) {
        Ok(converted) if converted.len() <= MAX_IMAGE_BYTES => {
            Some(ClipPayload::for_image(converted))
        }
        Ok(_) => None,
        Err(reason) => {
            logging::warn(format!("Skipped clipboard image: {reason}"));
            None
        }
    }
}

fn read_bytes(format: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }

    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }

    let result = (|| {
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > MAX_IMAGE_BYTES {
            return None;
        }

        let mut bytes = vec![0u8; size];
        unsafe {
            ptr::copy_nonoverlapping(pointer as *const u8, bytes.as_mut_ptr(), size);
        }
        Some(bytes)
    })();

    unsafe {
        GlobalUnlock(handle);
    }
    result
}

fn read_unicode_text() -> Option<String> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        return None;
    }

    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }

    let result = (|| {
        let byte_size = unsafe { GlobalSize(handle) };
        let unit_count = byte_size / size_of::<u16>();
        if unit_count == 0 {
            return None;
        }

        let units = unsafe { std::slice::from_raw_parts(pointer as *const u16, unit_count) };
        let length = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(unit_count);
        let value = String::from_utf16_lossy(&units[..length]);
        let trimmed = value.trim_end_matches('\0').to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })();

    unsafe {
        GlobalUnlock(handle);
    }
    result
}

enum TextEncoding {
    Utf8,
    Latin1,
}

fn read_registered_string(format: u32, encoding: TextEncoding) -> Option<String> {
    if !available(format) {
        return None;
    }

    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }

    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }

    let result = (|| {
        let size = unsafe { GlobalSize(handle) };
        if size <= 1 {
            return None;
        }

        let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, size) };
        let text = match encoding {
            TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            TextEncoding::Latin1 => bytes.iter().map(|byte| char::from(*byte)).collect(),
        };
        let trimmed = text.trim_end_matches('\0').to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })();

    unsafe {
        GlobalUnlock(handle);
    }
    result
}

fn read_file_drop() -> Vec<String> {
    let handle = unsafe { GetClipboardData(CF_HDROP) };
    if handle.is_null() {
        return Vec::new();
    }

    let hdrop = handle;
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0) };
    let mut files = Vec::with_capacity(count as usize);

    for index in 0..count {
        let length = unsafe { DragQueryFileW(hdrop, index, ptr::null_mut(), 0) };
        if length == 0 {
            continue;
        }

        let mut buffer = vec![0u16; length as usize + 1];
        let copied =
            unsafe { DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), buffer.len() as u32) };
        if copied > 0 {
            files.push(String::from_utf16_lossy(&buffer[..copied as usize]));
        }
    }

    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_constants_match_win32() {
        assert_eq!(CF_DIB, 8);
        assert_eq!(CF_UNICODETEXT, 13);
        assert_eq!(CF_HDROP, 15);
        assert_eq!(CF_DIBV5, 17);
    }

    #[test]
    fn read_returns_none_for_empty_clipboard_without_panicking() {
        // This only asserts that the retry loop and clipboard open/close path are safe; it
        // does not assume the shared clipboard is empty.
        let _ = ClipboardReader::read(true);
    }

    #[test]
    fn text_payload_keeps_expected_type() {
        let payload = ClipPayload::for_text("probe", None, None);
        assert_eq!(payload.clip_type, crate::models::ClipType::Text);
    }
}
