//! Writes content back to the clipboard, tagging it with `ClipStack.IgnoreNext` so our own
//! monitor ignores the resulting update.

use std::fs;
use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

use super::drop_files::DropFilesData;
use super::formats::{CF_DIB, CF_HDROP, CF_UNICODETEXT, ClipboardFormats};
use super::reader::MAX_IMAGE_BYTES;
use crate::images::PngEncoder;
use crate::logging;
use crate::models::ClipPayload;

const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(15);

pub struct ClipboardWriter;

impl ClipboardWriter {
    pub fn try_write(payload: &ClipPayload) -> bool {
        for _ in 0..OPEN_ATTEMPTS {
            if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
                thread::sleep(OPEN_RETRY_DELAY);
                continue;
            }

            let result = write_locked(payload);
            unsafe {
                CloseClipboard();
            }
            return result;
        }

        logging::warn("Failed to write clipboard: it stayed locked by another process");
        false
    }
}

fn write_locked(payload: &ClipPayload) -> bool {
    if unsafe { EmptyClipboard() } == 0 {
        return false;
    }

    if let Some(image) = payload.image_png.as_ref().filter(|image| !image.is_empty()) {
        if !set_bytes(ClipboardFormats::png(), image) {
            return false;
        }

        // Chromium-based apps build paste files from the DIB and ignore the raw PNG format,
        // so the pixels ride along in both shapes.
        if let Some(dib) = payload.image_dib.as_ref().filter(|dib| !dib.is_empty())
            && !set_bytes(CF_DIB, dib)
        {
            logging::warn("Failed to set CF_DIB; keeping PNG only");
        }
    } else if let Some(files) = payload
        .file_paths
        .as_ref()
        .filter(|files| !files.is_empty())
    {
        // Paste a real file drop so Explorer and chat apps receive the file, not its path as text.
        if !set_bytes(CF_HDROP, &DropFilesData::build(files)) {
            return false;
        }

        // PNG pixels ride along, so targets that only accept images get one.
        if files.len() == 1 && files[0].to_ascii_lowercase().ends_with(".png") {
            try_set_file_bytes(&files[0]);
        }
    } else if let Some(text) = payload.text.as_deref().filter(|text| !text.is_empty())
        && !set_unicode_text(text)
    {
        return false;
    }

    set_ignore_marker();
    true
}

fn set_unicode_text(text: &str) -> bool {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    let bytes = unsafe {
        std::slice::from_raw_parts(units.as_ptr() as *const u8, units.len() * size_of::<u16>())
    };
    set_bytes(CF_UNICODETEXT, bytes)
}

/// Adds the PNG pixels of a dropped image file when it can be read cheaply.
fn try_set_file_bytes(path: &str) {
    let Ok(metadata) = fs::metadata(path) else {
        return;
    };
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_IMAGE_BYTES as u64 {
        return;
    }

    match fs::read(path) {
        Ok(bytes) if PngEncoder::looks_like_png(&bytes) => {
            let _ = set_bytes(ClipboardFormats::png(), &bytes);
        }
        Ok(_) => {}
        Err(_) => {
            // The file vanished or is locked; the file drop itself is still valid.
        }
    }
}

fn set_bytes(format: u32, bytes: &[u8]) -> bool {
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
    if handle.is_null() {
        return false;
    }

    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        unsafe {
            GlobalFree(handle);
        }
        return false;
    }

    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), pointer as *mut u8, bytes.len());
        GlobalUnlock(handle);
    }

    if unsafe { SetClipboardData(format, handle) }.is_null() {
        unsafe {
            GlobalFree(handle);
        }
        return false;
    }

    true
}

fn set_ignore_marker() {
    let _ = set_bytes(ClipboardFormats::ignore_marker(), &[0u8]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_payload_prefers_explicit_file_paths() {
        let payload = ClipPayload::for_files([r"C:\temp\shot.png"]);
        assert_eq!(payload.file_paths.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn plain_text_payload_is_not_empty() {
        let payload = ClipPayload::for_text("probe", None, None);
        assert_eq!(payload.text.as_deref(), Some("probe"));
    }
}
