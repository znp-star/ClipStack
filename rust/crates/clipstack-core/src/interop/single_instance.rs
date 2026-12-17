//! One running instance per desktop session, with a named event that a second launch uses to
//! bring the existing panel up.
//!
//! The names match the WPF build (`Local\ClipStack.SingleInstance` and `Local\ClipStack.Activate`)
//! so both builds cannot run side by side by accident and point at the same clipboard.

use std::io;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, ReleaseMutex, SetEvent, WaitForSingleObject,
};

const MUTEX_NAME: &str = r"Local\ClipStack.SingleInstance";
const ACTIVATE_EVENT_NAME: &str = r"Local\ClipStack.Activate";
const SYNCHRONIZE: u32 = 0x0010_0000;
const EVENT_MODIFY_STATE: u32 = 0x0002;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub enum SingleInstanceOutcome {
    Acquired(SingleInstance),
    AlreadyRunning,
}

pub struct SingleInstance {
    mutex: HANDLE,
    activate_event: HANDLE,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

// Kernel handles are process-wide and the listener only uses the handle value it captured;
// moving the owner to Tauri's managed state is safe.
unsafe impl Send for SingleInstance {}
unsafe impl Sync for SingleInstance {}

impl SingleInstance {
    /// Uses the production mutex and activation event names.
    pub fn acquire() -> Result<SingleInstanceOutcome, String> {
        Self::acquire_named(MUTEX_NAME, ACTIVATE_EVENT_NAME)
    }

    fn acquire_named(mutex_name: &str, event_name: &str) -> Result<SingleInstanceOutcome, String> {
        let mutex_wide = wide(mutex_name);
        let mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_wide.as_ptr()) };
        if mutex.is_null() {
            return Err(format!(
                "CreateMutexW failed: {}",
                io::Error::last_os_error()
            ));
        }

        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            unsafe {
                CloseHandle(mutex);
            }
            signal_named(event_name);
            return Ok(SingleInstanceOutcome::AlreadyRunning);
        }

        let event_wide = wide(event_name);
        let activate_event = unsafe { CreateEventW(ptr::null(), 0, 0, event_wide.as_ptr()) };
        if activate_event.is_null() {
            let error = io::Error::last_os_error();
            unsafe {
                CloseHandle(mutex);
            }
            return Err(format!("CreateEventW failed: {error}"));
        }

        Ok(SingleInstanceOutcome::Acquired(SingleInstance {
            mutex,
            activate_event,
            stop: Arc::new(AtomicBool::new(false)),
            listener: None,
        }))
    }

    /// Spawns the background thread that waits for a second launch. Only the first callback
    /// registration is kept; calling it again replaces nothing.
    pub fn start_activation_listener(&mut self, on_activate: impl Fn() + Send + 'static) {
        if self.listener.is_some() {
            return;
        }

        let event = self.activate_event as isize;
        let stop = Arc::clone(&self.stop);
        let listener = thread::Builder::new()
            .name("ClipStack.ActivationListener".into())
            .spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    let result = unsafe { WaitForSingleObject(event as HANDLE, 500) };
                    if result == WAIT_OBJECT_0 {
                        on_activate();
                    } else if result == WAIT_TIMEOUT {
                        continue;
                    } else {
                        break;
                    }
                }
            })
            .ok();
        self.listener = listener;
    }
}

fn signal_named(event_name: &str) {
    let event_wide = wide(event_name);
    let access = SYNCHRONIZE | EVENT_MODIFY_STATE;
    let handle = unsafe { OpenEventW(access, 0, event_wide.as_ptr()) };
    if handle.is_null() {
        // The other instance is still starting up; nothing to do.
        return;
    }
    unsafe {
        SetEvent(handle);
        CloseHandle(handle);
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        unsafe {
            ReleaseMutex(self.mutex);
            CloseHandle(self.activate_event);
            CloseHandle(self.mutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn second_launch_signals_the_first_instance() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let suffix = format!("{}-{stamp}-{seq}", std::process::id());
        let mutex_name = format!(r"Local\ClipStack.Test.{suffix}");
        let event_name = format!(r"Local\ClipStack.TestActivate.{suffix}");

        let SingleInstanceOutcome::Acquired(mut instance) =
            SingleInstance::acquire_named(&mutex_name, &event_name).expect("first acquire")
        else {
            panic!("first acquire should own the mutex");
        };

        let (tx, rx) = mpsc::channel();
        instance.start_activation_listener(move || {
            let _ = tx.send(());
        });

        let second = SingleInstance::acquire_named(&mutex_name, &event_name)
            .expect("second acquire should not fail");
        assert!(matches!(second, SingleInstanceOutcome::AlreadyRunning));

        rx.recv_timeout(Duration::from_secs(3))
            .expect("first instance should be notified");

        drop(instance);
    }
}
