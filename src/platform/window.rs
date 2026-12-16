use std::cell::Cell;
use std::ffi::c_void;

use windows::Win32::Foundation::{
    GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn, HBRUSH, HRGN,
    RGN_OR,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    DragDetect, RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, HOT_KEY_MODIFIERS,
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, KillTimer, LoadCursorW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostQuitMessage, RegisterClassExW, SetCursor, SetTimer, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA, GWL_EXSTYLE,
    HCURSOR, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MA_NOACTIVATE,
    MB_ICONINFORMATION, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WM_APP, WM_CAPTURECHANGED, WM_CLIPBOARDUPDATE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_HOTKEY, WM_INPUT, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONUP,
    WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::{w, Result};

use crate::core::config::{parse_hotkey_spec, HotkeyCombo};
use crate::core::events::PlatformEvent;
use crate::platform::input::{read_raw_input, register_mouse_raw_input, RawInputEvent};
use crate::platform::system_osd::handle_power_broadcast;
use crate::platform::time::FrameClock;
use crate::platform::tray::{TrayIcon, WM_APP_TRAY};

pub const WM_APP_WAKE: u32 = WM_APP + 1;
const HOTKEY_TOGGLE_NOTCH: i32 = 1;
const ALERT_TIMER_ID: usize = 1;
const ACTIVITY_TIMER_ID: usize = 2;
const FOCUS_TIMER_ID: usize = 3;
const MEDIA_TIMER_ID: usize = 4;
const SYSMON_TIMER_ID: usize = 5;
const SHELF_FLASH_TIMER_ID: usize = 6;
const WEATHER_TIMER_ID: usize = 7;

type PhysRoundedRect = (i32, i32, i32, i32, i32);
type CachedRgnKey = Option<(PhysRoundedRect, Option<PhysRoundedRect>)>;

pub struct NotchWindow {
    pub hwnd: HWND,
    _tray: TrayIcon,
    active_focus_interval: Cell<Option<u32>>,
    active_media_timer: Cell<bool>,
    active_sysmon_timer: Cell<bool>,
    releasing_capture: Cell<bool>,
    hotkey_registered: Cell<bool>,
    exclude_from_capture: Cell<bool>,
    cached_rgn: Cell<CachedRgnKey>,
    rgn_initialized: Cell<bool>,
    arrow_cursor: HCURSOR,
    hand_cursor: HCURSOR,
}

impl NotchWindow {
    pub fn create(x: i32, y: i32, width: i32, height: i32) -> Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let class_name = w!("LY-NOTCH");
        let arrow_cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
        let hand_cursor = unsafe { LoadCursorW(None, IDC_HAND).unwrap_or_default() };

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: arrow_cursor,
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

        Ok(Self {
            hwnd,
            _tray: tray,
            active_focus_interval: Cell::new(None),
            active_media_timer: Cell::new(false),
            active_sysmon_timer: Cell::new(false),
            releasing_capture: Cell::new(false),
            hotkey_registered: Cell::new(false),
            exclude_from_capture: Cell::new(true),
            cached_rgn: Cell::new(None),
            rgn_initialized: Cell::new(false),
            arrow_cursor,
            hand_cursor,
        })
    }

    pub fn register_toggle_hotkey(&self, spec: &str) {
        if self.hotkey_registered.get() {
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_TOGGLE_NOTCH);
            }
            self.hotkey_registered.set(false);
        }

        let primary = parse_hotkey_spec(spec).unwrap_or_else(HotkeyCombo::default_win_j);
        let mods = |combo: HotkeyCombo| -> HOT_KEY_MODIFIERS {
            let mut m = MOD_NOREPEAT;
            if combo.win {
                m |= MOD_WIN;
            }
            if combo.ctrl {
                m |= MOD_CONTROL;
            }
            if combo.alt {
                m |= MOD_ALT;
            }
            if combo.shift {
                m |= MOD_SHIFT;
            }
            m
        };

        let ok = unsafe {
            RegisterHotKey(self.hwnd, HOTKEY_TOGGLE_NOTCH, mods(primary), primary.vk)
        };
        if ok.is_ok() {
            self.hotkey_registered.set(true);
            return;
        }

        eprintln!(
            "ly-notch: failed to register hotkey '{spec}'; falling back to Ctrl+Alt+J"
        );
        let fallback = HotkeyCombo::fallback_ctrl_alt_j();
        if unsafe { RegisterHotKey(self.hwnd, HOTKEY_TOGGLE_NOTCH, mods(fallback), fallback.vk) }
            .is_ok()
        {
            self.hotkey_registered.set(true);
        } else {
            eprintln!("ly-notch: fallback hotkey Ctrl+Alt+J also failed to register");
        }
    }

    /// Clip the OS HWND hit region strictly to the visible pill (+ optional detached bubble)
    /// so transparent space beside the pill passes mouse clicks directly to apps underneath.
    pub fn sync_hit_region(&self, key: CachedRgnKey) {
        if self.rgn_initialized.get() && self.cached_rgn.get() == key {
            return;
        }
        self.rgn_initialized.set(true);
        self.cached_rgn.set(key);

        unsafe {
            let Some((main, bubble)) = key else {
                let _ = SetWindowRgn(self.hwnd, HRGN::default(), false);
                return;
            };
            let main_rgn =
                CreateRoundRectRgn(main.0, main.1, main.2, main.3, main.4, main.4);
            if main_rgn.is_invalid() {
                return;
            }
            if let Some(b) = bubble {
                let b_rgn = CreateRoundRectRgn(b.0, b.1, b.2, b.3, b.4, b.4);
                if !b_rgn.is_invalid() {
                    let _ = CombineRgn(main_rgn, main_rgn, b_rgn, RGN_OR);
                    let _ = DeleteObject(b_rgn);
                }
            }
            if SetWindowRgn(self.hwnd, main_rgn, false) == 0 {
                let _ = DeleteObject(main_rgn);
            }
        }
    }

    pub fn stop_all_timers(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, ALERT_TIMER_ID);
            let _ = KillTimer(self.hwnd, ACTIVITY_TIMER_ID);
            let _ = KillTimer(self.hwnd, FOCUS_TIMER_ID);
            let _ = KillTimer(self.hwnd, MEDIA_TIMER_ID);
            let _ = KillTimer(self.hwnd, SYSMON_TIMER_ID);
            let _ = KillTimer(self.hwnd, SHELF_FLASH_TIMER_ID);
            let _ = KillTimer(self.hwnd, WEATHER_TIMER_ID);
        }
        self.active_focus_interval.set(None);
        self.active_media_timer.set(false);
        self.active_sysmon_timer.set(false);
    }

    pub fn sync_weather_timer(&self, enable: bool) {
        unsafe {
            if enable {
                let _ = SetTimer(self.hwnd, WEATHER_TIMER_ID, 1_800_000, None);
            } else {
                let _ = KillTimer(self.hwnd, WEATHER_TIMER_ID);
            }
        }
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
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn set_capture_exclusion(&self, exclude: bool) {
        self.exclude_from_capture.set(exclude);
        apply_capture_exclusion(self.hwnd, exclude);
    }

    pub fn assert_topmost(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if visible {
            self.assert_topmost();
            // Re-apply display affinity when restoring from SW_HIDE so Windows 11 honors capture exclusion.
            apply_capture_exclusion(self.hwnd, self.exclude_from_capture.get());
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn reposition(&self, x: i32, y: i32, width: i32, height: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE,
            );
        }
    }

    pub fn close(&self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub fn sync_alert_timer(&self, duration_ms: Option<u32>) {
        unsafe {
            match duration_ms {
                Some(ms) => {
                    let _ = SetTimer(self.hwnd, ALERT_TIMER_ID, ms.max(1), None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, ALERT_TIMER_ID);
                }
            }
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

    pub fn sync_focus_timer(&self, interval_ms: Option<u32>) {
        if self.active_focus_interval.get() == interval_ms {
            return;
        }
        unsafe {
            match interval_ms {
                Some(ms) => {
                    let _ = SetTimer(self.hwnd, FOCUS_TIMER_ID, ms.max(50), None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, FOCUS_TIMER_ID);
                }
            }
        }
        self.active_focus_interval.set(interval_ms);
    }

    pub fn sync_media_timer(&self, active: bool) {
        if self.active_media_timer.get() == active {
            return;
        }
        unsafe {
            if active {
                let _ = SetTimer(self.hwnd, MEDIA_TIMER_ID, 1000, None);
            } else {
                let _ = KillTimer(self.hwnd, MEDIA_TIMER_ID);
            }
        }
        self.active_media_timer.set(active);
    }

    pub fn sync_sysmon_timer(&self, active: bool) {
        if self.active_sysmon_timer.get() == active {
            return;
        }
        unsafe {
            if active {
                let _ = SetTimer(self.hwnd, SYSMON_TIMER_ID, 1000, None);
            } else {
                let _ = KillTimer(self.hwnd, SYSMON_TIMER_ID);
            }
        }
        self.active_sysmon_timer.set(active);
    }

    pub fn start_shelf_flash_timer(&self, ms: u32) {
        unsafe {
            let _ = SetTimer(self.hwnd, SHELF_FLASH_TIMER_ID, ms.max(100), None);
        }
    }

    pub fn play_chime(&self) {
        unsafe {
            let _ = MessageBeep(MB_ICONINFORMATION);
        }
    }

    pub fn apply_cursor(&self, pointer: bool) {
        unsafe {
            SetCursor(if pointer {
                self.hand_cursor
            } else {
                self.arrow_cursor
            });
        }
    }
}

pub trait NotchAppHandler {
    fn on_event(&mut self, event: PlatformEvent);
    fn on_wake(&mut self);
    fn on_frame(&mut self, dt: f32) -> bool;
    fn should_drag_out_on_down(&self, x: f32, y: f32) -> bool;
    fn hit_test_island_client(&self, x: f32, y: f32) -> bool;
    fn is_pointer_cursor(&self) -> bool;
    fn is_user_hidden(&self) -> bool;
    fn is_capture_excluded(&self) -> bool;
    fn notification_tray_hint(&self) -> Option<&'static str>;
}

struct LoopBridge {
    handler: *mut c_void,
    window: *const NotchWindow,
    dispatch: unsafe fn(*mut c_void, PlatformEvent),
    wake: unsafe fn(*mut c_void),
    should_drag: unsafe fn(*mut c_void, f32, f32) -> bool,
    hit_test: unsafe fn(*mut c_void, f32, f32) -> bool,
    pointer_cursor: unsafe fn(*mut c_void) -> bool,
    user_hidden: unsafe fn(*const c_void) -> bool,
    capture_excluded: unsafe fn(*const c_void) -> bool,
    notif_hint: unsafe fn(*const c_void) -> Option<&'static str>,
}

unsafe fn dispatch_trampoline<H: NotchAppHandler>(ptr: *mut c_void, event: PlatformEvent) {
    unsafe { &mut *(ptr as *mut H) }.on_event(event);
}

unsafe fn wake_trampoline<H: NotchAppHandler>(ptr: *mut c_void) {
    unsafe { &mut *(ptr as *mut H) }.on_wake();
}

unsafe fn should_drag_trampoline<H: NotchAppHandler>(ptr: *mut c_void, x: f32, y: f32) -> bool {
    unsafe { &*(ptr as *const H) }.should_drag_out_on_down(x, y)
}

unsafe fn hit_test_trampoline<H: NotchAppHandler>(ptr: *mut c_void, x: f32, y: f32) -> bool {
    unsafe { &*(ptr as *const H) }.hit_test_island_client(x, y)
}

unsafe fn pointer_cursor_trampoline<H: NotchAppHandler>(ptr: *mut c_void) -> bool {
    unsafe { &*(ptr as *const H) }.is_pointer_cursor()
}

unsafe fn user_hidden_trampoline<H: NotchAppHandler>(ptr: *const c_void) -> bool {
    unsafe { &*(ptr as *const H) }.is_user_hidden()
}

unsafe fn capture_excluded_trampoline<H: NotchAppHandler>(ptr: *const c_void) -> bool {
    unsafe { &*(ptr as *const H) }.is_capture_excluded()
}

unsafe fn notif_hint_trampoline<H: NotchAppHandler>(ptr: *const c_void) -> Option<&'static str> {
    unsafe { &*(ptr as *const H) }.notification_tray_hint()
}

impl Drop for NotchWindow {
    fn drop(&mut self) {
        if self.hotkey_registered.get() {
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_TOGGLE_NOTCH);
            }
        }
    }
}

pub fn run_event_loop<H: NotchAppHandler>(
    window: &NotchWindow,
    frame_waitable: HANDLE,
    handler: &mut H,
) {
    let mut bridge = LoopBridge {
        handler: (handler as *mut H) as *mut c_void,
        window: window as *const NotchWindow,
        dispatch: dispatch_trampoline::<H>,
        wake: wake_trampoline::<H>,
        should_drag: should_drag_trampoline::<H>,
        hit_test: hit_test_trampoline::<H>,
        pointer_cursor: pointer_cursor_trampoline::<H>,
        user_hidden: user_hidden_trampoline::<H>,
        capture_excluded: capture_excluded_trampoline::<H>,
        notif_hint: notif_hint_trampoline::<H>,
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
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            let (sx, sy) = unpack_lparam_xy(lparam);
            let mut pt = POINT {
                x: sx as i32,
                y: sy as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let inside = get_bridge(hwnd)
                .map(|b| unsafe { (b.hit_test)(b.handler, pt.x as f32, pt.y as f32) })
                .unwrap_or(false);
            if inside {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                if let Some(bridge) = get_bridge(hwnd) {
                    let pointer = unsafe { (bridge.pointer_cursor)(bridge.handler) };
                    unsafe {
                        (*bridge.window).apply_cursor(pointer);
                    }
                    return LRESULT(1);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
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
        WM_MOUSEMOVE => {
            let (x, y) = unpack_lparam_xy(lparam);
            emit_event(hwnd, PlatformEvent::PointerMove { x, y });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = unpack_lparam_xy(lparam);
            let is_drag_item = get_bridge(hwnd)
                .map(|b| unsafe { (b.should_drag)(b.handler, x, y) })
                .unwrap_or(false);

            if is_drag_item {
                let mut screen_pt = POINT::default();
                if unsafe { GetCursorPos(&mut screen_pt) }.is_ok()
                    && unsafe { DragDetect(hwnd, screen_pt) }.as_bool()
                {
                    emit_event(hwnd, PlatformEvent::DragOutRequested { x, y });
                } else {
                    emit_event(hwnd, PlatformEvent::PointerDown { x, y });
                    emit_event(hwnd, PlatformEvent::PointerUp { x, y });
                }
            } else {
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                emit_event(hwnd, PlatformEvent::PointerDown { x, y });
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = unpack_lparam_xy(lparam);
            // Dispatch PointerUp BEFORE ReleaseCapture so synchronous WM_CAPTURECHANGED does not wipe pressed state.
            emit_event(hwnd, PlatformEvent::PointerUp { x, y });
            if let Some(bridge) = get_bridge(hwnd) {
                unsafe {
                    (*bridge.window).releasing_capture.set(true);
                    let _ = ReleaseCapture();
                    (*bridge.window).releasing_capture.set(false);
                }
            } else {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let intentionally_releasing = get_bridge(hwnd)
                .map(|b| unsafe { (*b.window).releasing_capture.get() })
                .unwrap_or(false);
            if !intentionally_releasing {
                emit_event(hwnd, PlatformEvent::PointerCancel);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            let (sx, sy) = unpack_lparam_xy(lparam);
            let mut pt = POINT {
                x: sx as i32,
                y: sy as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            emit_event(
                hwnd,
                PlatformEvent::MouseWheel {
                    x: pt.x as f32,
                    y: pt.y as f32,
                    delta,
                },
            );
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                ALERT_TIMER_ID => {
                    unsafe {
                        let _ = KillTimer(hwnd, ALERT_TIMER_ID);
                    }
                    emit_event(hwnd, PlatformEvent::AlertExpired);
                }
                ACTIVITY_TIMER_ID => {
                    unsafe {
                        let _ = KillTimer(hwnd, ACTIVITY_TIMER_ID);
                    }
                    emit_event(hwnd, PlatformEvent::ActivityTick);
                }
                FOCUS_TIMER_ID => {
                    emit_event(hwnd, PlatformEvent::TimerTick);
                }
                MEDIA_TIMER_ID => {
                    emit_event(hwnd, PlatformEvent::MediaTick);
                }
                SYSMON_TIMER_ID => {
                    emit_event(hwnd, PlatformEvent::SysMonTick);
                }
                SHELF_FLASH_TIMER_ID => {
                    unsafe {
                        let _ = KillTimer(hwnd, SHELF_FLASH_TIMER_ID);
                    }
                    emit_event(hwnd, PlatformEvent::ShelfFlashExpired);
                }
                WEATHER_TIMER_ID => {
                    emit_event(hwnd, PlatformEvent::WeatherTick);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            emit_event(hwnd, PlatformEvent::ClipboardChanged);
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
                let (hidden, exclude_cap, notif_hint) = get_bridge(hwnd)
                    .map(|b| unsafe {
                        (
                            (b.user_hidden)(b.handler as *const c_void),
                            (b.capture_excluded)(b.handler as *const c_void),
                            (b.notif_hint)(b.handler as *const c_void),
                        )
                    })
                    .unwrap_or((false, true, None));
                if let Some(event) =
                    TrayIcon::show_context_menu(hwnd, hidden, exclude_cap, notif_hint)
                {
                    emit_event(hwnd, event);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_TOGGLE_NOTCH as usize {
                emit_event(hwnd, PlatformEvent::HotkeyToggleHide);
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

fn unpack_lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = ((lparam.0 & 0xFFFF) as u16) as i16 as f32;
    let y = (((lparam.0 >> 16) & 0xFFFF) as u16) as i16 as f32;
    (x, y)
}

fn get_bridge(hwnd: HWND) -> Option<&'static mut LoopBridge> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut c_void;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *(ptr as *mut LoopBridge) })
    }
}

fn emit_event(hwnd: HWND, event: PlatformEvent) {
    if let Some(bridge) = get_bridge(hwnd) {
        unsafe {
            (bridge.dispatch)(bridge.handler, event);
        }
    }
}

fn emit_wake(hwnd: HWND) {
    if let Some(bridge) = get_bridge(hwnd) {
        unsafe {
            (bridge.wake)(bridge.handler);
        }
    }
}

pub fn apply_capture_exclusion(hwnd: HWND, exclude: bool) -> bool {
    let affinity = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    let res = unsafe { SetWindowDisplayAffinity(hwnd, affinity) };
    if let Err(err) = res {
        let last_err = unsafe { GetLastError() };
        eprintln!(
            "ly-notch: SetWindowDisplayAffinity(exclude={exclude}) failed: {err} (GetLastError={})",
            last_err.0
        );
        false
    } else {
        true
    }
}
