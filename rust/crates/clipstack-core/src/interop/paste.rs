//! Copies an item to the clipboard and pastes it into the window that was foreground before
//! the panel opened. Never elevates, never sends input to a window it could not verify.

use std::thread;
use std::time::Duration;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
};

use super::window_info::{self, NO_WINDOW, WindowHandle};
use crate::clipboard::ClipboardWriter;
use crate::logging;
use crate::models::ClipPayload;

const VK_CONTROL: u16 = 0x11;
const VK_SHIFT: u16 = 0x10;
const VK_V: u16 = 0x56;
const VK_INSERT: u16 = 0x2D;

const TERMINAL_PROCESSES: &[&str] = &[
    "windowsterminal",
    "conhost",
    "openconsole",
    "mintty",
    "alacritty",
    "wezterm-gui",
    "wezterm",
    "tabby",
    "hyper",
    "terminus",
];

const COPY_ONLY_PROCESSES: &[&str] = &["mstsc"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    /// Content was copied and the paste keystroke was delivered.
    Sent,
    /// Content was copied but no keystroke was delivered; see the reason.
    CopiedOnly,
    /// Nothing was copied; the clipboard stayed locked.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasteResult {
    pub outcome: PasteOutcome,
    pub reason: Option<String>,
}

impl PasteResult {
    fn sent() -> Self {
        Self {
            outcome: PasteOutcome::Sent,
            reason: None,
        }
    }

    fn copied_only(reason: impl Into<String>) -> Self {
        Self {
            outcome: PasteOutcome::CopiedOnly,
            reason: Some(reason.into()),
        }
    }

    fn failed(reason: impl Into<String>) -> Self {
        Self {
            outcome: PasteOutcome::Failed,
            reason: Some(reason.into()),
        }
    }
}

/// Writes the payload, restores the target window and synthesizes the paste gesture.
/// `on_activated` runs after the target is foreground and before the keystroke, which is where
/// the caller restores the caret to the control that had focus.
pub fn paste(
    payload: &ClipPayload,
    target: WindowHandle,
    on_activated: Option<&dyn Fn()>,
) -> PasteResult {
    if !ClipboardWriter::try_write(payload) {
        return PasteResult::failed("剪贴板被其他程序占用");
    }

    if target == NO_WINDOW || !window_info::is_window(target) {
        return PasteResult::copied_only("目标窗口已关闭，内容已复制");
    }

    let app = window_info::get_process_name(target);
    let app_lower = app.as_deref().map(str::to_lowercase);

    if app_lower
        .as_deref()
        .is_some_and(|name| COPY_ONLY_PROCESSES.contains(&name))
    {
        return PasteResult::copied_only("远程桌面窗口，内容已复制");
    }

    if !window_info::can_query_process(target) {
        return PasteResult::copied_only("目标窗口权限高于本程序，内容已复制");
    }

    if !window_info::activate(target) {
        return PasteResult::copied_only("无法切换到目标窗口，内容已复制");
    }

    if !wait_for_foreground(target, 200) {
        return PasteResult::copied_only("目标窗口未能激活，内容已复制");
    }

    let shift_insert = app_lower
        .as_deref()
        .is_some_and(|name| TERMINAL_PROCESSES.contains(&name));

    // The window is foreground now, but the control that had the caret may not be: Qt apps hand
    // the focus to their first focusable widget when activated again. Give it back, then let it
    // settle before typing.
    if let Some(callback) = on_activated {
        callback();
    }
    thread::sleep(Duration::from_millis(60));
    send_paste_keystroke(shift_insert);

    logging::info(format!(
        "Pasted item into {} ({})",
        app.as_deref().unwrap_or("unknown"),
        if shift_insert {
            "Shift+Insert"
        } else {
            "Ctrl+V"
        }
    ));
    PasteResult::sent()
}

fn wait_for_foreground(target: WindowHandle, timeout_ms: u64) -> bool {
    let mut waited = 0u64;
    while waited < timeout_ms {
        if window_info::get_foreground() == target {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
        waited += 10;
    }
    window_info::get_foreground() == target
}

/// The virtual keys of a paste gesture, in the order they go down and up.
///
/// A terminal pastes on `Shift+Insert` (Windows Terminal, conhost, WezTerm, Alacritty and mintty
/// all bind it) and binds no Ctrl variant, so Ctrl must stay out of this gesture.
pub fn paste_keystrokes(shift_insert: bool) -> [(u16, bool); 4] {
    if shift_insert {
        [
            (VK_SHIFT, false),
            (VK_INSERT, false),
            (VK_INSERT, true),
            (VK_SHIFT, true),
        ]
    } else {
        [
            (VK_CONTROL, false),
            (VK_V, false),
            (VK_V, true),
            (VK_CONTROL, true),
        ]
    }
}

fn send_paste_keystroke(shift_insert: bool) {
    let inputs: Vec<INPUT> = paste_keystrokes(shift_insert)
        .into_iter()
        .map(|(virtual_key, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: virtual_key,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();

    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        logging::warn(format!(
            "SendInput delivered {sent}/{} events",
            inputs.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_paste_is_shift_insert_without_control() {
        assert_eq!(
            paste_keystrokes(true),
            [
                (VK_SHIFT, false),
                (VK_INSERT, false),
                (VK_INSERT, true),
                (VK_SHIFT, true),
            ]
        );
    }

    #[test]
    fn other_windows_paste_is_ctrl_v() {
        assert_eq!(
            paste_keystrokes(false),
            [
                (VK_CONTROL, false),
                (VK_V, false),
                (VK_V, true),
                (VK_CONTROL, true),
            ]
        );
    }
}
