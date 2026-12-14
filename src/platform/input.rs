use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::Result;

const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;
const HID_USAGE_GENERIC_KEYBOARD: u16 = 0x06;
const RI_KEY_BREAK_FLAG: u16 = 0x01;

pub enum RawInputEvent {
    Mouse(f32, f32),
    CapsLockToggled(bool),
}

pub fn register_mouse_raw_input(hwnd: HWND) -> Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_MOUSE,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

pub fn set_keyboard_raw_input(hwnd: HWND, enable: bool) -> Result<()> {
    let device = if enable {
        RAWINPUTDEVICE {
            usUsagePage: HID_USAGE_PAGE_GENERIC,
            usUsage: HID_USAGE_GENERIC_KEYBOARD,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        }
    } else {
        RAWINPUTDEVICE {
            usUsagePage: HID_USAGE_PAGE_GENERIC,
            usUsage: HID_USAGE_GENERIC_KEYBOARD,
            dwFlags: RIDEV_REMOVE,
            hwndTarget: HWND::default(),
        }
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

pub fn read_raw_input(hwnd: HWND, lparam: LPARAM) -> Option<RawInputEvent> {
    let h_raw = HRAWINPUT(lparam.0 as *mut c_void);
    let mut size: u32 = 0;
    let header_size = size_of::<RAWINPUTHEADER>() as u32;

    unsafe {
        GetRawInputData(h_raw, RID_INPUT, None, &mut size, header_size);
    }
    if size == 0 {
        return None;
    }

    let mut buffer = vec![0u8; size as usize];
    let copied = unsafe {
        GetRawInputData(
            h_raw,
            RID_INPUT,
            Some(buffer.as_mut_ptr() as *mut c_void),
            &mut size,
            header_size,
        )
    };
    if copied == u32::MAX || (copied as usize) < size_of::<RAWINPUTHEADER>() {
        return None;
    }

    let header = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const RAWINPUTHEADER) };
    if header.dwType == RIM_TYPEMOUSE.0 {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() {
                return None;
            }
            if !ScreenToClient(hwnd, &mut pt).as_bool() {
                return None;
            }
        }
        return Some(RawInputEvent::Mouse(pt.x as f32, pt.y as f32));
    }

    if header.dwType == RIM_TYPEKEYBOARD.0 && (copied as usize) >= size_of::<RAWINPUT>() {
        let raw = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const RAWINPUT) };
        let kbd = unsafe { raw.data.keyboard };
        if kbd.VKey == VK_CAPITAL.0 && (kbd.Flags & RI_KEY_BREAK_FLAG) == 0 {
            let active = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 };
            return Some(RawInputEvent::CapsLockToggled(active));
        }
    }

    None
}
