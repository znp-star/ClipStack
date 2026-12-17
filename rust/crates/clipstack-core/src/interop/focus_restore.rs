//! Remembers which control had keyboard focus before the panel took the foreground, so it can
//! be handed back afterwards. Re-activating the top-level window alone is not enough: Qt apps
//! put the focus on the first focusable widget on activation, and the synthesized Ctrl+V then
//! lands on a title-bar button instead of the text field.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationElement};

use super::window_info::{self, NO_WINDOW, WindowHandle};
use crate::logging;

pub struct FocusRestore {
    element: IUIAutomationElement,
    description: String,
}

// The automation element is only created and used on the UI thread; carrying it inside the
// app state's mutex needs a `Send` marker for Tauri's managed state bound.
unsafe impl Send for FocusRestore {}

impl FocusRestore {
    /// Snapshots the focused control, but only when it belongs to the target's process: when the
    /// panel is opened from the tray, the focus is still on one of our own windows.
    pub fn capture(target: WindowHandle) -> Option<Self> {
        if target == NO_WINDOW {
            return None;
        }
        let target_pid = window_info::get_process_id(target);
        if target_pid == 0 {
            return None;
        }

        let captured = (|| -> windows::core::Result<Option<Self>> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let automation: IUIAutomation =
                unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? };
            let focused = unsafe { automation.GetFocusedElement()? };
            let focused_pid = unsafe { focused.CurrentProcessId()? };
            if focused_pid != target_pid as i32 {
                return Ok(None);
            }

            let class_name = unsafe { focused.CurrentClassName()? };
            let name = unsafe { focused.CurrentName()? };
            Ok(Some(Self {
                element: focused,
                description: format!("{class_name} \"{name}\""),
            }))
        })();

        match captured {
            Ok(value) => value,
            Err(error) => {
                // UI Automation is best effort; without it the paste behaves as before.
                logging::warn(format!("Could not read the focused control: {error}"));
                None
            }
        }
    }

    /// Gives the target window the foreground and the control the caret back. Runs after the
    /// panel is hidden and before the paste keystroke.
    pub fn restore(&self, target: WindowHandle) {
        if target != NO_WINDOW && window_info::get_foreground() != target {
            window_info::activate(target);
        }

        match unsafe { self.element.SetFocus() } {
            Ok(()) => logging::info(format!("Focus returned to {}", self.description)),
            Err(error) => logging::warn(format!("Could not return the focus: {error}")),
        }
    }
}
