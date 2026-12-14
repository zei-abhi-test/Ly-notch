use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::Result;

const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;

pub fn register_mouse_raw_input(hwnd: HWND) -> Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_MOUSE,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

pub fn read_cursor_window_coords(hwnd: HWND, lparam: LPARAM) -> Option<(f32, f32)> {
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
    if header.dwType != RIM_TYPEMOUSE.0 || (copied as usize) < size_of::<RAWINPUT>() {
        return None;
    }

    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        if !ScreenToClient(hwnd, &mut pt).as_bool() {
            return None;
        }
    }

    Some((pt.x as f32, pt.y as f32))
}
