//! Platform-facing core for ClipStack: clipboard, storage, settings and Win32 integration.
//!
//! Nothing in this crate depends on Tauri or the UI layer, so every module can be tested
//! on its own and the UI shell can be swapped without touching the business logic.

pub mod paths;
