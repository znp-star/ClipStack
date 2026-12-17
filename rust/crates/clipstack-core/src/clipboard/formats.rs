//! Clipboard format identifiers. Registered formats resolve once to the same atom for every
//! process on the desktop, so caching them is safe and saves a user32 round trip per read.

use std::sync::LazyLock;

use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;

pub const CF_DIB: u32 = 8;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_HDROP: u32 = 15;
pub const CF_DIBV5: u32 = 17;

/// Registers (or looks up) a clipboard format name, returning its atom.
pub fn register_clipboard_format(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

macro_rules! registered_format {
    ($fn_name:ident, $name:literal) => {
        pub fn $fn_name() -> u32 {
            static ID: LazyLock<u32> = LazyLock::new(|| register_clipboard_format($name));
            *ID
        }
    };
}

pub struct ClipboardFormats;

impl ClipboardFormats {
    registered_format!(ignore_marker, "ClipStack.IgnoreNext");
    registered_format!(html, "HTML Format");
    registered_format!(rtf, "Rich Text Format");
    registered_format!(png, "PNG");
    registered_format!(
        exclude_from_history,
        "ExcludeClipboardContentFromMonitorProcessing"
    );
    registered_format!(
        can_include_in_clipboard_history,
        "CanIncludeInClipboardHistory"
    );
    registered_format!(can_upload_to_cloud_clipboard, "CanUploadToCloudClipboard");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_formats_resolve_to_nonzero_ids() {
        assert_ne!(ClipboardFormats::ignore_marker(), 0);
        assert_ne!(ClipboardFormats::png(), 0);
        assert_ne!(ClipboardFormats::html(), 0);
        assert_ne!(ClipboardFormats::rtf(), 0);
        assert_eq!(
            ClipboardFormats::ignore_marker(),
            ClipboardFormats::ignore_marker()
        );
    }
}
