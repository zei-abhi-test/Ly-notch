use std::ffi::c_void;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostQuitMessage, RegisterClassExW, SetWindowLongPtrW, SetWindowPos, TranslateMessage,
    GWLP_USERDATA, GWL_EXSTYLE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SM_CXSCREEN,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_APP, WM_DESTROY,
    WM_INPUT, WM_QUIT, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::{w, Result};

use crate::core::events::PlatformEvent;
use crate::platform::input::{read_cursor_window_coords, register_mouse_raw_input};
use crate::platform::time::FrameClock;
use crate::platform::tray::{TrayIcon, WM_APP_TRAY};

pub const WM_APP_WAKE: u32 = WM_APP + 1;

pub struct NotchWindow {
    pub hwnd: HWND,
    _tray: TrayIcon,
}

impl NotchWindow {
    pub fn create(width: i32, height: i32) -> Result<Self> {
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

        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let pos_x = (screen_w - width) / 2;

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
                pos_x,
                0,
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

    pub fn close(&self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub trait NotchAppHandler {
    fn on_event(&mut self, event: PlatformEvent);
    fn on_frame(&mut self, dt: f32) -> bool;
}

struct LoopBridge {
    handler: *mut c_void,
    dispatch: unsafe fn(*mut c_void, PlatformEvent),
}

unsafe fn dispatch_trampoline<H: NotchAppHandler>(ptr: *mut c_void, event: PlatformEvent) {
    unsafe { &mut *(ptr as *mut H) }.on_event(event);
}

pub fn run_event_loop<H: NotchAppHandler>(
    window: &NotchWindow,
    frame_waitable: HANDLE,
    handler: &mut H,
) {
    let mut bridge = LoopBridge {
        handler: (handler as *mut H) as *mut c_void,
        dispatch: dispatch_trampoline::<H>,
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
            if let Some((x, y)) = read_cursor_window_coords(hwnd, lparam) {
                emit_event(hwnd, PlatformEvent::CursorMoved { x, y });
            }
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
        WM_APP_WAKE => LRESULT(0),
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
