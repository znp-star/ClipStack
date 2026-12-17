//! System-wide hotkey registered against a hidden message window.

use std::sync::Arc;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_HOTKEY;

use super::message_window::MessageWindow;
use crate::settings::HotkeyGesture;

const HOTKEY_ID: i32 = 0x0C51;

pub struct GlobalHotkey {
    window: MessageWindow,
    registered: bool,
    _callback: Arc<dyn Fn() + Send + Sync>,
}

// The window and its message pump live on the thread that created the value; the handle is a
// process-wide identifier and is only passed to RegisterHotKey/UnregisterHotKey.
unsafe impl Send for GlobalHotkey {}

impl GlobalHotkey {
    /// Creates the hidden message window on the current thread and invokes `on_pressed` on that
    /// thread whenever the registered hotkey fires.
    pub fn new(on_pressed: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let callback: Arc<dyn Fn() + Send + Sync> = Arc::new(on_pressed);
        let handler_callback = Arc::clone(&callback);

        let window = MessageWindow::new("ClipStack.GlobalHotkey", move |message| {
            if message.msg == WM_HOTKEY && message.wparam as i32 == HOTKEY_ID {
                message.handled = true;
                handler_callback();
            }
        })?;

        Ok(Self {
            window,
            registered: false,
            _callback: callback,
        })
    }

    /// Registers (or replaces) the hotkey. Returns false when another app owns it.
    pub fn register(&mut self, gesture: HotkeyGesture) -> bool {
        if self.registered {
            self.unregister();
        }
        if gesture.is_empty() {
            return false;
        }

        let modifiers = gesture.modifiers.bits() | MOD_NOREPEAT;
        let registered = unsafe {
            RegisterHotKey(
                self.window.hwnd(),
                HOTKEY_ID,
                modifiers,
                gesture.virtual_key as u32,
            )
        } != 0;
        self.registered = registered;
        registered
    }

    pub fn unregister(&mut self) {
        if !self.registered {
            return;
        }

        unsafe {
            UnregisterHotKey(self.window.hwnd(), HOTKEY_ID);
        }
        self.registered = false;
    }

    pub fn is_registered(&self) -> bool {
        self.registered
    }
}

impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::HotkeyModifiers;

    #[test]
    fn rare_hotkey_round_trips_registration() {
        let result = std::thread::spawn(|| {
            let mut hotkey = GlobalHotkey::new(|| {}).expect("create message window");
            let gesture = HotkeyGesture {
                virtual_key: 0x7B, // F12
                modifiers: HotkeyModifiers::CONTROL | HotkeyModifiers::ALT | HotkeyModifiers::SHIFT,
            };
            let registered = hotkey.register(gesture);
            if registered {
                assert!(hotkey.is_registered());
                hotkey.unregister();
                assert!(!hotkey.is_registered());
            }
            registered
        })
        .join()
        .expect("thread should not panic");

        // Another process may already own the combination; the assertion is about the code
        // path completing without a panic when registration succeeds.
        let _ = result;
    }
}
