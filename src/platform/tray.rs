use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, PostMessageW,
    SetForegroundWindow, TrackPopupMenu, IDI_APPLICATION, MF_CHECKED, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};
use windows::core::{w, PCWSTR};

use crate::core::events::PlatformEvent;

pub const WM_APP_TRAY: u32 = WM_APP + 2;

const TRAY_UID: u32 = 1;
const CMD_HIDE_SHOW: u32 = 999;
const CMD_TIMER: u32 = 1000;
const CMD_ENABLE_NOTIF: u32 = 1003;
const CMD_TOGGLE_CAPTURE: u32 = 1004;
const CMD_RELOAD: u32 = 1001;
const CMD_EXIT: u32 = 1002;

pub struct TrayIcon {
    nid: NOTIFYICONDATAW,
}

impl TrayIcon {
    pub fn add(hwnd: HWND) -> Self {
        let mut sz_tip = [0u16; 128];
        let encoded: Vec<u16> = "LY-NOTCH\0".encode_utf16().collect();
        let len = encoded.len().min(sz_tip.len());
        sz_tip[..len].copy_from_slice(&encoded[..len]);

        let icon = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() };
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon,
            szTip: sz_tip,
            ..Default::default()
        };

        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }

        Self { nid }
    }

    pub fn show_context_menu(
        hwnd: HWND,
        _is_hidden: bool,
        exclude_capture: bool,
        capture_supported: bool,
        capture_status: &str,
        hotkey_label: &str,
        notif_hint: Option<&str>,
    ) -> Option<PlatformEvent> {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return None;
            };

            let status_wide: Vec<u16> = capture_status
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let _ = AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED,
                0,
                PCWSTR(status_wide.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

            let toggle_text = format!("Hide / Show Notch ({hotkey_label})");
            let toggle_wide: Vec<u16> = toggle_text
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_HIDE_SHOW as usize,
                PCWSTR(toggle_wide.as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TIMER as usize,
                w!("Toggle Focus Timer (25m)"),
            );
            let (cap_flags, cap_label) = if capture_supported {
                (
                    MF_STRING | if exclude_capture { MF_CHECKED } else { MF_UNCHECKED },
                    w!("Hide from Screen Share"),
                )
            } else {
                (
                    MF_STRING | MF_GRAYED,
                    w!("Screen-Share Hide (Needs Win10 2004+)"),
                )
            };
            let _ = AppendMenuW(menu, cap_flags, CMD_TOGGLE_CAPTURE as usize, cap_label);
            if let Some(hint) = notif_hint {
                let wide: Vec<u16> = hint.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_ENABLE_NOTIF as usize,
                    PCWSTR(wide.as_ptr()),
                );
            }
            let _ = AppendMenuW(menu, MF_STRING, CMD_RELOAD as usize, w!("Reload Config"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("Exit"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match cmd.0 as u32 {
                CMD_HIDE_SHOW => Some(PlatformEvent::TrayToggleHideRequested),
                CMD_TIMER => Some(PlatformEvent::TrayToggleTimerRequested),
                CMD_TOGGLE_CAPTURE => Some(PlatformEvent::TrayToggleCaptureExclusion),
                CMD_ENABLE_NOTIF => Some(PlatformEvent::TrayEnableNotificationsRequested),
                CMD_RELOAD => Some(PlatformEvent::TrayReloadRequested),
                CMD_EXIT => Some(PlatformEvent::TrayExitRequested),
                _ => None,
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.nid);
        }
    }
}
