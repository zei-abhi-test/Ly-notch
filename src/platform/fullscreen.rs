use std::cell::RefCell;
use std::mem::size_of;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsWindowVisible, IsZoomed,
    PostMessageW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GWL_STYLE, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_THICKFRAME,
};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

struct HookState {
    notch_hwnd: HWND,
    target_monitor: HMONITOR,
    target_rect: RECT,
    last_fullscreen: bool,
    sender: Sender<PlatformEvent>,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

pub struct FullscreenWatcher {
    fg_hook: HWINEVENTHOOK,
    loc_hook: HWINEVENTHOOK,
}

impl FullscreenWatcher {
    pub fn install(
        notch_hwnd: HWND,
        target_monitor: HMONITOR,
        target_rect: RECT,
        sender: Sender<PlatformEvent>,
    ) -> Self {
        HOOK_STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState {
                notch_hwnd,
                target_monitor,
                target_rect,
                last_fullscreen: false,
                sender,
            });
        });

        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let fg_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let loc_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };

        let watcher = Self { fg_hook, loc_hook };
        watcher.refresh();
        watcher
    }

    pub fn set_target_monitor(&self, monitor: HMONITOR, rect: RECT) {
        HOOK_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.target_monitor = monitor;
                state.target_rect = rect;
            }
        });
        self.refresh();
    }

    pub fn refresh(&self) {
        evaluate_fullscreen(false);
    }
}

impl Drop for FullscreenWatcher {
    fn drop(&mut self) {
        unsafe {
            if !self.fg_hook.is_invalid() {
                let _ = UnhookWinEvent(self.fg_hook);
            }
            if !self.loc_hook.is_invalid() {
                let _ = UnhookWinEvent(self.loc_hook);
            }
        }
        HOOK_STATE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _event_time: u32,
) {
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if id_object != OBJID_WINDOW.0 {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if hwnd != fg {
            return;
        }
    }

    evaluate_fullscreen(event == EVENT_SYSTEM_FOREGROUND);
}

fn evaluate_fullscreen(foreground_switched: bool) {
    HOOK_STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };

        let is_fs = detect_fullscreen_on_monitor(
            state.notch_hwnd,
            state.target_monitor,
            state.target_rect,
        );
        let mut woke = false;
        if is_fs != state.last_fullscreen {
            state.last_fullscreen = is_fs;
            let _ = state.sender.send(PlatformEvent::FullscreenChanged(is_fs));
            woke = true;
        } else if foreground_switched && !is_fs {
            let _ = state.sender.send(PlatformEvent::ForegroundAppChanged);
            woke = true;
        }
        if woke {
            unsafe {
                let _ = PostMessageW(state.notch_hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn detect_fullscreen_on_monitor(
    notch_hwnd: HWND,
    target_monitor: HMONITOR,
    target_rect: RECT,
) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() || fg == notch_hwnd {
        return false;
    }

    if !unsafe { IsWindowVisible(fg) }.as_bool() {
        return false;
    }

    if is_desktop_or_shell_window(fg) {
        return false;
    }

    let fg_monitor = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) };
    if fg_monitor.is_invalid() {
        return false;
    }

    let mut mon_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(fg_monitor, &mut mon_info) }.as_bool() {
        return false;
    }

    let on_target_monitor =
        fg_monitor == target_monitor || rects_equal(mon_info.rcMonitor, target_rect);
    if !on_target_monitor {
        return false;
    }

    if let Ok(quns) = unsafe { SHQueryUserNotificationState() } {
        if quns == QUNS_RUNNING_D3D_FULL_SCREEN || quns == QUNS_PRESENTATION_MODE {
            return true;
        }
    }

    if unsafe { IsZoomed(fg) }.as_bool() {
        return false;
    }

    let mut fg_rect = RECT::default();
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut fg_rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(fg, &mut fg_rect) }.is_err() {
        return false;
    }

    let style = unsafe { GetWindowLongW(fg, GWL_STYLE) } as u32;
    let has_caption = (style & WS_CAPTION.0) == WS_CAPTION.0;
    let has_thickframe = (style & WS_THICKFRAME.0) != 0;

    let covers_monitor = fg_rect.left <= mon_info.rcMonitor.left
        && fg_rect.top <= mon_info.rcMonitor.top
        && fg_rect.right >= mon_info.rcMonitor.right
        && fg_rect.bottom >= mon_info.rcMonitor.bottom;

    covers_monitor && (!has_caption || !has_thickframe)
}

fn is_desktop_or_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return false;
    }
    let class_name = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(
        class_name.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "TaskListThumbnailWnd"
    )
}

fn rects_equal(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}
