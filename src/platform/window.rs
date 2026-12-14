use std::ffi::c_void;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Input::KeyboardAndMouse::DragDetect;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, KillTimer, MsgWaitForMultipleObjectsEx, PeekMessageW, PostQuitMessage,
    RegisterClassExW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    GWLP_USERDATA, GWL_EXSTYLE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_APP, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_INPUT,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::{w, Result};

use crate::core::events::PlatformEvent;
use crate::platform::input::{read_raw_input, register_mouse_raw_input, RawInputEvent};
use crate::platform::system_osd::handle_power_broadcast;
use crate::platform::time::FrameClock;
use crate::platform::tray::{TrayIcon, WM_APP_TRAY};

pub const WM_APP_WAKE: u32 = WM_APP + 1;
const OSD_TIMER_ID: usize = 1;
const ACTIVITY_TIMER_ID: usize = 2;
const FOCUS_TIMER_ID: usize = 3;
const NOTIFICATION_TIMER_ID: usize = 4;

pub struct NotchWindow {
    pub hwnd: HWND,
    _tray: TrayIcon,
}

impl NotchWindow {
    pub fn create(x: i32, y: i32, width: i32, height: i32) -> Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let class_name = w!("LY-NOTCH");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            ..Default::default()
        };

        unsafe {
            RegisterClassExW(&wc);
        }

        let ex_style = WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TRANSPARENT;

        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                w!("LY-NOTCH"),
                WS_POPUP | WS_VISIBLE,
                x,
                y,
                width,
                height,
                None,
                None,
                hinstance,
                None,
            )?
        };

        register_mouse_raw_input(hwnd)?;
        let tray = TrayIcon::add(hwnd);

        Ok(Self { hwnd, _tray: tray })
    }

    pub fn set_click_through(&self, transparent: bool) {
        unsafe {
            let ex_style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            let has_transparent = (ex_style & WS_EX_TRANSPARENT.0) != 0;
            if has_transparent == transparent {
                return;
            }

            let next_style = if transparent {
                ex_style | WS_EX_TRANSPARENT.0
            } else {
                ex_style & !WS_EX_TRANSPARENT.0
            };

            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next_style as isize);
            let _ = SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let cmd = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            let _ = ShowWindow(self.hwnd, cmd);
        }
    }

    pub fn reposition(&self, x: i32, y: i32, width: i32, height: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn close(&self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub fn start_osd_timer(&self, duration_ms: u32) {
        unsafe {
            let _ = SetTimer(self.hwnd, OSD_TIMER_ID, duration_ms, None);
        }
    }

    pub fn stop_osd_timer(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, OSD_TIMER_ID);
        }
    }

    pub fn start_activity_timer(&self, duration_ms: u32) {
        unsafe {
            let _ = SetTimer(self.hwnd, ACTIVITY_TIMER_ID, duration_ms.max(1), None);
        }
    }

    pub fn stop_activity_timer(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, ACTIVITY_TIMER_ID);
        }
    }

    pub fn start_focus_timer(&self) {
        unsafe {
            let _ = SetTimer(self.hwnd, FOCUS_TIMER_ID, 1000, None);
        }
    }

    pub fn stop_focus_timer(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, FOCUS_TIMER_ID);
        }
    }

    pub fn start_notification_timer(&self, duration_ms: u32) {
        unsafe {
            let _ = SetTimer(self.hwnd, NOTIFICATION_TIMER_ID, duration_ms.max(1), None);
        }
    }

    pub fn stop_notification_timer(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, NOTIFICATION_TIMER_ID);
        }
    }
}

pub trait NotchAppHandler {
    fn on_event(&mut self, event: PlatformEvent);
    fn on_wake(&mut self);
    fn on_frame(&mut self, dt: f32) -> bool;
}

struct LoopBridge {
    handler: *mut c_void,
    dispatch: unsafe fn(*mut c_void, PlatformEvent),
    wake: unsafe fn(*mut c_void),
}

unsafe fn dispatch_trampoline<H: NotchAppHandler>(ptr: *mut c_void, event: PlatformEvent) {
    unsafe { &mut *(ptr as *mut H) }.on_event(event);
}

unsafe fn wake_trampoline<H: NotchAppHandler>(ptr: *mut c_void) {
    unsafe { &mut *(ptr as *mut H) }.on_wake();
}

pub fn run_event_loop<H: NotchAppHandler>(
    window: &NotchWindow,
    frame_waitable: HANDLE,
    handler: &mut H,
) {
    let mut bridge = LoopBridge {
        handler: (handler as *mut H) as *mut c_void,
        dispatch: dispatch_trampoline::<H>,
        wake: wake_trampoline::<H>,
    };
    unsafe {
        SetWindowLongPtrW(
            window.hwnd,
            GWLP_USERDATA,
            (&mut bridge as *mut LoopBridge) as isize,
        );
    }

    let mut clock = FrameClock::new();
    let mut is_animating = false;
    let mut msg = MSG::default();

    'main: loop {
        if !is_animating {
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break 'main;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            is_animating = handler.on_frame(0.0);
            if is_animating {
                clock.reset();
            }
            continue;
        }

        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'main;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let wait_res = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[frame_waitable]),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };

        if wait_res == WAIT_OBJECT_0 {
            let dt = clock.tick();
            is_animating = handler.on_frame(dt);
        }
    }

    unsafe {
        SetWindowLongPtrW(window.hwnd, GWLP_USERDATA, 0);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            match read_raw_input(hwnd, lparam) {
                Some(RawInputEvent::Mouse(x, y)) => {
                    emit_event(hwnd, PlatformEvent::CursorMoved { x, y });
                }
                Some(RawInputEvent::CapsLockToggled(enabled)) => {
                    emit_event(hwnd, PlatformEvent::CapsLockChanged(enabled));
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            emit_event(hwnd, PlatformEvent::PointerDown { x, y });
            let mut screen_pt = POINT::default();
            if unsafe { GetCursorPos(&mut screen_pt) }.is_ok()
                && unsafe { DragDetect(hwnd, screen_pt) }.as_bool()
            {
                emit_event(hwnd, PlatformEvent::DragOutRequested { x, y });
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            emit_event(hwnd, PlatformEvent::PointerClicked { x, y });
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                OSD_TIMER_ID => {
                    unsafe { let _ = KillTimer(hwnd, OSD_TIMER_ID); }
                    emit_event(hwnd, PlatformEvent::OsdExpired);
                }
                ACTIVITY_TIMER_ID => {
                    unsafe { let _ = KillTimer(hwnd, ACTIVITY_TIMER_ID); }
                    emit_event(hwnd, PlatformEvent::ActivityTick);
                }
                FOCUS_TIMER_ID => {
                    emit_event(hwnd, PlatformEvent::TimerSecondTick);
                }
                NOTIFICATION_TIMER_ID => {
                    unsafe { let _ = KillTimer(hwnd, NOTIFICATION_TIMER_ID); }
                    emit_event(hwnd, PlatformEvent::NotificationExpired);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if let Some(ev) = handle_power_broadcast(wparam.0, lparam.0) {
                emit_event(hwnd, ev);
            }
            LRESULT(1)
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as u32;
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            emit_event(
                hwnd,
                PlatformEvent::DpiChanged {
                    dpi,
                    rect_x: suggested.left,
                    rect_y: suggested.top,
                },
            );
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            emit_event(hwnd, PlatformEvent::MonitorLayoutChanged);
            LRESULT(0)
        }
        WM_APP_TRAY => {
            if (lparam.0 as u32) == WM_RBUTTONUP {
                if let Some(event) = TrayIcon::show_context_menu(hwnd) {
                    emit_event(hwnd, event);
                }
            }
            LRESULT(0)
        }
        WM_APP_WAKE => {
            emit_wake(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn emit_event(hwnd: HWND, event: PlatformEvent) {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut c_void;
    if ptr.is_null() {
        return;
    }
    let bridge = unsafe { &mut *(ptr as *mut LoopBridge) };
    unsafe {
        (bridge.dispatch)(bridge.handler, event);
    }
}

fn emit_wake(hwnd: HWND) {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut c_void;
    if ptr.is_null() {
        return;
    }
    let bridge = unsafe { &mut *(ptr as *mut LoopBridge) };
    unsafe {
        (bridge.wake)(bridge.handler);
    }
}
