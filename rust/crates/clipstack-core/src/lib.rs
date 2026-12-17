//! Platform-facing core for ClipStack: clipboard payloads, storage, settings, security
//! filtering and Win32 integration.
//!
//! Nothing in this crate depends on Tauri or the UI layer, so every module can be tested
//! on its own and the UI shell can be swapped without touching the business logic.

pub mod clipboard;
pub mod hash;
pub mod images;
pub mod interop;
pub mod link;
pub mod logging;
pub mod models;
pub mod paths;
pub mod security;
pub mod settings;
pub mod storage;
