//! Listens for clipboard updates on a dedicated Win32 thread.
//!
//! Reading the clipboard can block on `OpenClipboard` retries, delayed rendering and DIB to PNG
//! conversion, so keeping it off the UI thread is what keeps the panel and the global hotkey
//! responsive while a large screenshot is being captured.

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_QUIT,
};

use super::reader::ClipboardReader;
use crate::interop::message_window::MessageWindow;
use crate::interop::window_info;
use crate::logging;
use crate::models::ClipPayload;

const WM_CLIPBOARDUPDATE: u32 = 0x031D;

pub struct ClipboardMonitor {
    paused: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    done: Option<mpsc::Receiver<()>>,
    join: Option<JoinHandle<()>>,
}

impl ClipboardMonitor {
    /// Starts the monitor thread and waits until the listener is registered. The callback runs
    /// on that background thread.
    pub fn start(on_changed: impl Fn(ClipPayload) + Send + Sync + 'static) -> Result<Self, String> {
        let paused = Arc::new(AtomicBool::new(false));
        let thread_id = Arc::new(AtomicU32::new(0));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (done_tx, done_rx) = mpsc::channel::<()>();

        let thread_paused = Arc::clone(&paused);
        let thread_id_shared = Arc::clone(&thread_id);
        let callback = Arc::new(on_changed);
        let own_process = std::env::current_exe().ok().and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        });

        let join = thread::Builder::new()
            .name("ClipStack.ClipboardMonitor".into())
            .spawn(move || {
                thread_id_shared.store(unsafe { GetCurrentThreadId() }, Ordering::Release);

                let mut msg: MSG = unsafe { std::mem::zeroed() };
                // Make sure the thread has a message queue before Start returns.
                unsafe {
                    PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                }

                let window =
                    match MessageWindow::new("ClipStack.ClipboardMonitor", move |message| {
                        if message.msg != WM_CLIPBOARDUPDATE {
                            return;
                        }
                        message.handled = true;

                        if thread_paused.load(Ordering::Acquire) {
                            return;
                        }

                        let Some(payload) = ClipboardReader::read(true) else {
                            return;
                        };

                        let foreground = window_info::get_foreground();
                        let (app, title) = window_info::describe(foreground);

                        // When the panel itself owns the foreground window the real source is
                        // unknown; recording "ClipStack" would be misleading.
                        let (app, title) = match app {
                            Some(app)
                                if own_process
                                    .as_deref()
                                    .is_some_and(|own| app.eq_ignore_ascii_case(own)) =>
                            {
                                (None, None)
                            }
                            other => (other, title),
                        };

                        callback(payload.with_source(app, title));
                    }) {
                        Ok(window) => window,
                        Err(error) => {
                            let _ = ready_tx.send(Err(error));
                            return;
                        }
                    };

                if unsafe { AddClipboardFormatListener(window.hwnd()) } == 0 {
                    let error = std::io::Error::last_os_error();
                    let _ =
                        ready_tx.send(Err(format!("AddClipboardFormatListener failed: {error}")));
                    return;
                }

                let _ = ready_tx.send(Ok(()));
                logging::info("Clipboard monitor started");

                let mut msg: MSG = unsafe { std::mem::zeroed() };
                loop {
                    let result = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
                    if result <= 0 {
                        break;
                    }
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                unsafe {
                    RemoveClipboardFormatListener(window.hwnd());
                }
                logging::info("Clipboard monitor stopped");
                let _ = done_tx.send(());
            })
            .map_err(|error| format!("clipboard monitor thread failed to start: {error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                paused,
                thread_id,
                done: Some(done_rx),
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => Err("Clipboard monitor did not start within 5 seconds.".to_string()),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub fn stop(&mut self) {
        let Some(join) = self.join.take() else {
            return;
        };

        let thread_id = self.thread_id.load(Ordering::Acquire);
        if thread_id != 0 {
            unsafe {
                PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
            }
        }

        let stopped = self
            .done
            .take()
            .map(|done| done.recv_timeout(Duration::from_secs(3)).is_ok())
            .unwrap_or(false);
        if stopped {
            let _ = join.join();
        } else {
            logging::warn("Clipboard monitor thread did not stop in time");
        }
    }
}

impl Drop for ClipboardMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}
