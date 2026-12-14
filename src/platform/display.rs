use std::mem::size_of;

use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

use crate::core::config::MonitorSelection;

#[derive(Debug, Clone, Copy)]
pub struct MonitorTarget {
    pub handle: HMONITOR,
    pub rect: RECT,
    pub is_primary: bool,
    pub dpi: u32,
}

pub fn enable_per_monitor_dpi_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn enumerate_monitors() -> Vec<MonitorTarget> {
    let mut monitors: Vec<MonitorTarget> = Vec::new();
    unsafe {
        let ptr = (&mut monitors as *mut Vec<MonitorTarget>) as isize;
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(enum_monitor_proc), LPARAM(ptr));
    }
    monitors
}

pub fn select_target_monitor(selection: &MonitorSelection) -> Option<MonitorTarget> {
    let monitors = enumerate_monitors();
    if monitors.is_empty() {
        return None;
    }

    match selection {
        MonitorSelection::Primary => monitors
            .iter()
            .copied()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first().copied()),
        MonitorSelection::Index(idx) => monitors
            .get(*idx)
            .copied()
            .or_else(|| monitors.iter().copied().find(|m| m.is_primary))
            .or_else(|| monitors.first().copied()),
    }
}

pub fn compute_notch_window_rect(
    monitor: &MonitorTarget,
    logical_w: f32,
    logical_h: f32,
    top_margin_logical: i32,
) -> (i32, i32, i32, i32, f32) {
    let scale = (monitor.dpi.max(96) as f32) / 96.0;
    let phys_w = (logical_w * scale).round().max(1.0) as i32;
    let phys_h = (logical_h * scale).round().max(1.0) as i32;
    let phys_margin = (top_margin_logical as f32 * scale).round() as i32;

    let monitor_w = monitor.rect.right - monitor.rect.left;
    let x = monitor.rect.left + (monitor_w - phys_w) / 2;
    let y = monitor.rect.top + phys_margin;

    (x, y, phys_w, phys_h, scale)
}

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let monitors = unsafe { &mut *(lparam.0 as *mut Vec<MonitorTarget>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    if unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool() {
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };

        monitors.push(MonitorTarget {
            handle: hmonitor,
            rect: info.rcMonitor,
            is_primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            dpi: dpi_x.max(96),
        });
    }

    BOOL(1)
}
