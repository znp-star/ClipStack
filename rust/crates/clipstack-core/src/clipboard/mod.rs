//! Clipboard formats, reading, writing and the background monitor.

pub mod drop_files;
pub mod formats;
pub mod monitor;
pub mod reader;
pub mod writer;

pub use drop_files::{ClipFileTypes, DropFilesData};
pub use formats::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, ClipboardFormats};
pub use monitor::ClipboardMonitor;
pub use reader::ClipboardReader;
pub use writer::ClipboardWriter;
