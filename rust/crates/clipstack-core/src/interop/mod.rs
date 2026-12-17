//! Win32 integration: windows, clipboard support, hotkeys, paste, startup and monitors.

pub mod autostart;
pub mod dwm;
pub mod focus_restore;
pub mod hotkey;
pub mod message_window;
pub mod monitors;
pub mod paste;
pub mod single_instance;
pub mod window_info;

pub use focus_restore::FocusRestore;
pub use hotkey::GlobalHotkey;
pub use message_window::{MessageWindow, WindowMessage};
pub use monitors::MonitorInfo;
pub use paste::{PasteOutcome, PasteResult, paste};
pub use single_instance::{SingleInstance, SingleInstanceOutcome};
pub use window_info::{NO_WINDOW, WindowHandle};
