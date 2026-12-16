use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, DEFAULT_GUI_FONT};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, BN_CLICKED, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, ES_AUTOHSCROLL, GWLP_USERDATA, IDCANCEL, IDOK, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSEXW,
    WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_GROUP, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{w, PCWSTR};

use crate::core::config::LinkShortcutConfig;
use crate::core::events::PlatformEvent;
use crate::platform::browsers::{browse_for_browser_exe, discover_installed_browsers, BrowserInfo};
use crate::platform::window::{apply_capture_exclusion, WM_APP_WAKE};

const IDC_NAME_EDIT: isize = 101;
const IDC_URL_EDIT: isize = 102;
const IDC_BROWSER_COMBO: isize = 103;
const IDC_ARGS_EDIT: isize = 104;
const IDC_SAVE_BTN: isize = IDOK.0 as isize;
const IDC_CANCEL_BTN: isize = IDCANCEL.0 as isize;

static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

struct DialogState {
    main_hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    browsers: Vec<BrowserInfo>,
    custom_browser: Option<BrowserInfo>,
    name_edit: HWND,
    url_edit: HWND,
    browser_combo: HWND,
    args_edit: HWND,
}

pub fn open_add_link_dialog(
    main_hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    exclude_capture: bool,
) {
    if DIALOG_OPEN.swap(true, Ordering::SeqCst) {
        return;
    }

    let hwnd_raw = main_hwnd.0 as usize;
    let _ = thread::Builder::new()
        .name("ly-notch-link-dialog".to_string())
        .spawn(move || {
            run_link_dialog(HWND(hwnd_raw as *mut c_void), event_tx, exclude_capture);
            DIALOG_OPEN.store(false, Ordering::SeqCst);
        });
}

fn run_link_dialog(main_hwnd: HWND, event_tx: Sender<PlatformEvent>, exclude_capture: bool) {
    let browsers = discover_installed_browsers();
    let clip_url = read_clipboard_http_url();
    let suggested_name = clip_url
        .as_deref()
        .and_then(suggest_label_from_url)
        .unwrap_or_default();

    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(_) => return,
    };
    let class_name = w!("LY-NOTCH-AddLinkDialog");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(dialog_wnd_proc),
        hInstance: hinstance.into(),
        hbrBackground: HBRUSH(6 as *mut c_void), // COLOR_WINDOW + 1
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let dlg_w = 420;
    let dlg_h = 250;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let x = ((screen_w - dlg_w) / 2).max(0);
    let y = ((screen_h / 5).max(80)).min((screen_h - dlg_h).max(0));

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            class_name,
            w!("Add Link Shortcut — LY-NOTCH"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            dlg_w,
            dlg_h,
            None,
            None,
            hinstance,
            None,
        )
    }) else {
        return;
    };
    apply_capture_exclusion(hwnd, exclude_capture);

    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    let create_ctrl = |class: PCWSTR, text: &str, style: u32, cx: i32, cy: i32, cw: i32, ch: i32, id: isize| -> HWND {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let ctrl = unsafe {
            CreateWindowExW(
                Default::default(),
                class,
                PCWSTR(wide.as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style),
                cx,
                cy,
                cw,
                ch,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut c_void),
                hinstance,
                None,
            )
        }
        .unwrap_or_default();
        if !ctrl.is_invalid() {
            unsafe {
                SendMessageW(ctrl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            }
        }
        ctrl
    };

    let base_static = WS_CHILD.0 | WS_VISIBLE.0;
    let base_edit = WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;

    create_ctrl(w!("STATIC"), "Name:", base_static, 16, 18, 86, 20, 0);
    let name_edit = create_ctrl(w!("EDIT"), &suggested_name, base_edit, 108, 15, 282, 24, IDC_NAME_EDIT);

    create_ctrl(w!("STATIC"), "URL:", base_static, 16, 52, 86, 20, 0);
    let url_edit = create_ctrl(
        w!("EDIT"),
        clip_url.as_deref().unwrap_or("https://"),
        base_edit,
        108,
        49,
        282,
        24,
        IDC_URL_EDIT,
    );

    create_ctrl(w!("STATIC"), "Browser:", base_static, 16, 86, 86, 20, 0);
    let combo_style =
        WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32;
    let browser_combo = create_ctrl(w!("COMBOBOX"), "", combo_style, 108, 83, 282, 180, IDC_BROWSER_COMBO);

    for b in &browsers {
        let wide: Vec<u16> = b.name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            SendMessageW(browser_combo, CB_ADDSTRING, WPARAM(0), LPARAM(wide.as_ptr() as isize));
        }
    }
    let custom_wide: Vec<u16> = "Custom .exe..."
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        SendMessageW(
            browser_combo,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(custom_wide.as_ptr() as isize),
        );
        SendMessageW(browser_combo, CB_SETCURSEL, WPARAM(0), LPARAM(0));
    }

    create_ctrl(w!("STATIC"), "Profile Args:", base_static, 16, 120, 86, 20, 0);
    let args_edit = create_ctrl(w!("EDIT"), "", base_edit, 108, 117, 282, 24, IDC_ARGS_EDIT);

    create_ctrl(
        w!("BUTTON"),
        "Save",
        WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_GROUP.0 | BS_DEFPUSHBUTTON as u32,
        222,
        166,
        80,
        28,
        IDC_SAVE_BTN,
    );
    create_ctrl(
        w!("BUTTON"),
        "Cancel",
        WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
        310,
        166,
        80,
        28,
        IDC_CANCEL_BTN,
    );

    let mut state = Box::new(DialogState {
        main_hwnd,
        event_tx,
        browsers,
        custom_browser: None,
        name_edit,
        url_edit,
        browser_combo,
        args_edit,
    });

    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut DialogState) as isize,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let _ = RECT::default();
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let ctrl_id = (wparam.0 & 0xFFFF) as isize;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut DialogState;

            if !state_ptr.is_null() {
                let state = unsafe { &mut *state_ptr };
                if ctrl_id == IDC_BROWSER_COMBO && code == CBN_SELCHANGE {
                    let sel = unsafe { SendMessageW(state.browser_combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)) }.0;
                    if sel >= 0 && (sel as usize) == state.browsers.len() {
                        if let Some(path) = browse_for_browser_exe(hwnd) {
                            let stem = Path::new(&path)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Custom")
                                .to_string();
                            state.custom_browser = Some(BrowserInfo {
                                name: stem,
                                exe_path: path,
                                accent_hex: "#38BDF8".to_string(),
                            });
                        } else if !state.browsers.is_empty() {
                            unsafe {
                                SendMessageW(state.browser_combo, CB_SETCURSEL, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    return LRESULT(0);
                }

                if ctrl_id == IDC_SAVE_BTN && code == BN_CLICKED {
                    let mut url = get_ctrl_text(state.url_edit).trim().to_string();
                    if url.is_empty() || url == "https://" || url == "http://" {
                        return LRESULT(0);
                    }
                    if !url.contains("://") {
                        url = format!("https://{url}");
                    }
                    let mut label = get_ctrl_text(state.name_edit).trim().to_string();
                    if label.is_empty() {
                        label = suggest_label_from_url(&url).unwrap_or_else(|| "Link".to_string());
                    }

                    let sel = unsafe { SendMessageW(state.browser_combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)) }.0;
                    let selected_browser = if sel >= 0 && (sel as usize) < state.browsers.len() {
                        Some(&state.browsers[sel as usize])
                    } else {
                        state.custom_browser.as_ref()
                    };

                    let Some(browser) = selected_browser else {
                        return LRESULT(0);
                    };

                    let args_raw = get_ctrl_text(state.args_edit);
                    let browser_args: Vec<String> = args_raw
                        .split_whitespace()
                        .map(ToString::to_string)
                        .collect();

                    let shortcut = LinkShortcutConfig {
                        id: String::new(),
                        label,
                        url,
                        browser_name: browser.name.clone(),
                        browser_exe: browser.exe_path.clone(),
                        browser_args,
                        accent: browser.accent_hex.clone(),
                    };
                    let _ = state.event_tx.send(PlatformEvent::LinkSaved(shortcut));
                    unsafe {
                        let _ = PostMessageW(state.main_hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
            }

            if ctrl_id == IDC_CANCEL_BTN && code == BN_CLICKED {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn get_ctrl_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

pub fn read_clipboard_http_url() -> Option<String> {
    if unsafe { OpenClipboard(None) }.is_err() {
        return None;
    }
    let text = (|| unsafe {
        let handle: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
        let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while len < 2048 && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let s = String::from_utf16_lossy(slice);
        let _ = GlobalUnlock(HGLOBAL(handle.0));
        let trimmed = s.trim();
        (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            .then(|| trimmed.to_string())
    })();
    unsafe {
        let _ = CloseClipboard();
    }
    text
}

pub fn suggest_label_from_url(url: &str) -> Option<String> {
    let no_scheme = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let host = no_scheme.split('/').next()?.split(':').next()?;
    let stripped = host.strip_prefix("www.").unwrap_or(host);
    let primary = stripped.split('.').next()?.trim();
    if primary.is_empty() {
        return None;
    }
    let mut chars = primary.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().collect::<String>() + chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::suggest_label_from_url;

    #[test]
    fn suggests_clean_label_from_clipboard_url() {
        assert_eq!(
            suggest_label_from_url("https://mail.google.com/mail/u/0/"),
            Some("Mail".to_string())
        );
        assert_eq!(
            suggest_label_from_url("https://www.github.com/zei-abhi-test"),
            Some("Github".to_string())
        );
    }
}
