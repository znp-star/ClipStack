//! Real Windows clipboard round trips.
//!
//! The clipboard is machine state shared with whatever else is running, so these tests are
//! ignored by default. Run them on a clean machine/CI runner with:
//! `cargo test -p clipstack-core --test clipboard_roundtrip -- --ignored`

use std::ptr;
use std::thread;
use std::time::Duration;

use clipstack_core::clipboard::formats::register_clipboard_format;
use clipstack_core::clipboard::{
    CF_DIB, ClipboardFormats, ClipboardReader, ClipboardWriter, DropFilesData,
};
use clipstack_core::images::{DibImage, PngEncoder};
use clipstack_core::models::{ClipPayload, ClipType};
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

fn read_with_retry() -> Option<ClipPayload> {
    for attempt in 0..10 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(payload) = ClipboardReader::read(false) {
            return Some(payload);
        }
    }
    None
}

fn set_dword_format(format: u32, value: u32) -> bool {
    if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
        return false;
    }

    let result = (|| -> bool {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>()) };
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
            ptr::write_unaligned(pointer as *mut u32, value);
            GlobalUnlock(handle);
        }
        if unsafe { SetClipboardData(format, handle) }.is_null() {
            unsafe {
                GlobalFree(handle);
            }
            return false;
        }
        true
    })();

    unsafe {
        CloseClipboard();
    }
    result
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn file_payload_comes_back_as_file_drop_not_text() {
    let path = std::env::temp_dir()
        .join("clipstack-roundtrip.png")
        .to_string_lossy()
        .into_owned();
    let payload = ClipPayload::for_files([path.clone()]);
    assert!(ClipboardWriter::try_write(&payload));

    let read = read_with_retry().expect("clipboard should be readable");
    assert_eq!(read.clip_type, ClipType::File);
    assert_eq!(read.file_paths, Some(vec![path]));
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn image_payload_comes_back_byte_for_byte() {
    let png = PngEncoder::encode_rgba(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    )
    .expect("encode png");
    let payload = ClipPayload::for_image(png.clone());
    assert!(ClipboardWriter::try_write(&payload));

    let read = read_with_retry().expect("clipboard should be readable");
    assert_eq!(read.clip_type, ClipType::Image);
    assert_eq!(read.image_png, Some(png));
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn attached_dib_rides_along_with_the_png_format() {
    let png = PngEncoder::encode_rgba(3, 2, &[0; 24]).expect("encode png");
    let dib = DibImage::encode_bgra32(3, 2, &[0; 24]).expect("encode dib");
    assert!(ClipboardWriter::try_write(
        &ClipPayload::for_image(png).with_dib(Some(dib))
    ));

    unsafe {
        assert_ne!(IsClipboardFormatAvailable(CF_DIB), 0);
        assert_ne!(IsClipboardFormatAvailable(ClipboardFormats::png()), 0);
    }
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn writer_marks_own_writes_and_reader_skips_them_when_asked() {
    assert!(ClipboardWriter::try_write(&ClipPayload::for_text(
        "own-write probe",
        None,
        None
    )));
    assert!(ClipboardReader::read(true).is_none());
    let read = read_with_retry().expect("clipboard should be readable");
    assert_eq!(read.text.as_deref(), Some("own-write probe"));
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn zero_value_opt_out_marks_payload_excluded() {
    for format_name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
        assert!(ClipboardWriter::try_write(&ClipPayload::for_text(
            "opt-out probe",
            None,
            None
        )));
        let format = register_clipboard_format(format_name);
        if format == 0 || !set_dword_format(format, 0) {
            continue;
        }

        let read = read_with_retry().expect("clipboard should be readable");
        assert!(read.excluded, "{format_name} value 0 should opt out");
    }
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn nonzero_value_does_not_mark_payload_excluded() {
    assert!(ClipboardWriter::try_write(&ClipPayload::for_text(
        "allowed probe",
        None,
        None
    )));
    let format = register_clipboard_format("CanIncludeInClipboardHistory");
    if format == 0 || !set_dword_format(format, 1) {
        return;
    }

    let read = read_with_retry().expect("clipboard should be readable");
    assert!(!read.excluded);
}

#[test]
#[ignore = "touches the shared Windows clipboard"]
fn drop_files_layout_round_trips_through_win32() {
    // Sanity check that our DROPFILES bytes are accepted by DragQueryFileW when placed on the
    // clipboard directly.
    let path = std::env::temp_dir()
        .join("clipstack drop probe.png")
        .to_string_lossy()
        .into_owned();
    let data = DropFilesData::build(std::slice::from_ref(&path));

    let ok = (|| {
        if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
            return false;
        }
        let written = (|| {
            if unsafe { EmptyClipboard() } == 0 {
                return false;
            }
            let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) };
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
                ptr::copy_nonoverlapping(data.as_ptr(), pointer as *mut u8, data.len());
                GlobalUnlock(handle);
            }
            if unsafe {
                SetClipboardData(15 /* CF_HDROP */, handle)
            }
            .is_null()
            {
                unsafe {
                    GlobalFree(handle);
                }
                return false;
            }
            true
        })();
        unsafe {
            CloseClipboard();
        }
        written
    })();

    if !ok {
        return;
    }
    let read = read_with_retry().expect("clipboard should be readable");
    assert_eq!(read.clip_type, ClipType::File);
    assert_eq!(read.file_paths, Some(vec![path]));
}
