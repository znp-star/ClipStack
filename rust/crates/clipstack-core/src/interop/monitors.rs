//! Monitor lookup for panel placement. Bounds are kept in device pixels in the settings file
//! and converted with the monitor's own DPI, so a per-monitor scale change never makes the
//! panel drift or grow.

use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForMonitor;

use super::window_info::WindowHandle;

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub device: String,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: i32,
    pub work_height: i32,
    pub dpi: u32,
}

impl MonitorInfo {
    pub fn scale(&self) -> f64 {
        f64::from(self.dpi) / 96.0
    }
}

pub fn for_window(handle: WindowHandle) -> MonitorInfo {
    let fallback = MonitorInfo {
        device: String::new(),
        work_x: 0,
        work_y: 0,
        work_width: 1920,
        work_height: 1080,
        dpi: 96,
    };

    let monitor =
        unsafe { MonitorFromWindow(handle as *mut std::ffi::c_void, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return fallback;
    }

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return fallback;
    }

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let dpi_result = unsafe { GetDpiForMonitor(monitor, 0, &mut dpi_x, &mut dpi_y) };
    let dpi = if dpi_result >= 0 && dpi_x > 0 {
        dpi_x
    } else {
        96
    };

    let device_units = info
        .szDevice
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(info.szDevice.len());

    let work = info.monitorInfo.rcWork;
    MonitorInfo {
        device: String::from_utf16_lossy(&info.szDevice[..device_units]),
        work_x: work.left,
        work_y: work.top,
        work_width: work.right - work.left,
        work_height: work.bottom - work.top,
        dpi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_is_dpi_over_96() {
        let info = MonitorInfo {
            device: r"\\.\DISPLAY1".into(),
            work_x: 0,
            work_y: 0,
            work_width: 1920,
            work_height: 1040,
            dpi: 144,
        };
        assert!((info.scale() - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn primary_monitor_lookup_returns_usable_bounds() {
        let info = for_window(0);
        assert!(info.work_width > 0);
        assert!(info.work_height > 0);
        assert!(info.dpi >= 96);
    }
}
