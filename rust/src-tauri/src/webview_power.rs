//! WebView2 power controls used to lower the idle footprint of the panel.
//!
//! `MemoryUsageTargetLevel = Low` lets Chromium shrink its caches, and `TrySuspendAsync`
//! (via `ICoreWebView2_3`) freezes the page while the panel is hidden. Whether the measured
//! saving justifies the complexity is decided by the P0 measurements; the helpers stay
//! isolated here so later phases can wire them into the real hide/show transitions.

use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    ICoreWebView2, ICoreWebView2_3, ICoreWebView2_19,
};
use webview2_com::TrySuspendCompletedHandler;
use windows::core::Interface;

fn with_core(app: &AppHandle, action: impl FnOnce(ICoreWebView2) + Send + 'static) {
    let Some(window) = app.get_webview_window("main") else {
        eprintln!("P0 webview power: main window is missing");
        return;
    };

    let result = window.with_webview(move |webview| {
        let controller = webview.controller();
        match unsafe { controller.CoreWebView2() } {
            Ok(core) => action(core),
            Err(error) => eprintln!("P0 webview power: CoreWebView2 failed: {error}"),
        }
    });

    if let Err(error) = result {
        eprintln!("P0 webview power: with_webview failed: {error}");
    }
}

pub fn set_memory_target(app: &AppHandle, low: bool) {
    with_core(app, move |core| match core.cast::<ICoreWebView2_19>() {
        Ok(core19) => {
            let level = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };

            match unsafe { core19.SetMemoryUsageTargetLevel(level) } {
                Ok(()) => eprintln!(
                    "P0 memory usage target: {}",
                    if low { "low" } else { "normal" }
                ),
                Err(error) => eprintln!("P0 SetMemoryUsageTargetLevel failed: {error}"),
            }
        }
        Err(error) => eprintln!("P0 ICoreWebView2_19 unavailable: {error}"),
    });
}

/// Hides the WebView surface and asks WebView2 to suspend the page. `SetIsVisible(false)` is
/// required before `TrySuspend`: hiding the native window alone leaves the webview visible to
/// WebView2, which rejects the suspend request with ERROR_INVALID_STATE.
pub fn hide_and_suspend(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let result = window.with_webview(|webview| {
        let controller = webview.controller();
        if let Err(error) = unsafe { controller.SetIsVisible(false) } {
            eprintln!("P0 SetIsVisible(false) failed: {error}");
        }

        let core = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(error) => {
                eprintln!("P0 webview power: CoreWebView2 failed: {error}");
                return;
            }
        };

        if let Ok(core19) = core.cast::<ICoreWebView2_19>()
            && let Err(error) = unsafe {
                core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
            }
        {
            eprintln!("P0 SetMemoryUsageTargetLevel failed: {error}");
        }

        match core.cast::<ICoreWebView2_3>() {
            Ok(core3) => {
                let handler = TrySuspendCompletedHandler::create(Box::new(|error, suspended| {
                    eprintln!("P0 TrySuspend completed: error={error:?} suspended={suspended}");
                    Ok(())
                }));

                match unsafe { core3.TrySuspend(&handler) } {
                    Ok(()) => eprintln!("P0 TrySuspend requested"),
                    Err(error) => eprintln!("P0 TrySuspend failed: {error}"),
                }
            }
            Err(error) => eprintln!("P0 ICoreWebView2_3 unavailable: {error}"),
        }
    });

    if let Err(error) = result {
        eprintln!("P0 webview power: with_webview failed: {error}");
    }
}

/// Makes the WebView visible again and resumes a suspended page.
pub fn show_and_resume(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let result = window.with_webview(|webview| {
        let controller = webview.controller();
        if let Err(error) = unsafe { controller.SetIsVisible(true) } {
            eprintln!("P0 SetIsVisible(true) failed: {error}");
        }

        let core = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(error) => {
                eprintln!("P0 webview power: CoreWebView2 failed: {error}");
                return;
            }
        };

        if let Ok(core19) = core.cast::<ICoreWebView2_19>()
            && let Err(error) = unsafe {
                core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL)
            }
        {
            eprintln!("P0 SetMemoryUsageTargetLevel failed: {error}");
        }

        match core.cast::<ICoreWebView2_3>() {
            Ok(core3) => match unsafe { core3.Resume() } {
                Ok(()) => eprintln!("P0 WebView2 resumed"),
                Err(error) => eprintln!("P0 Resume failed: {error}"),
            },
            Err(error) => eprintln!("P0 ICoreWebView2_3 unavailable: {error}"),
        }
    });

    if let Err(error) = result {
        eprintln!("P0 webview power: with_webview failed: {error}");
    }
}
