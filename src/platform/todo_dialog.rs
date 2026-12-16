use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, DEFAULT_GUI_FONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, BN_CLICKED, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOHSCROLL,
    GWLP_USERDATA, IDCANCEL, IDOK, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_GROUP,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{w, PCWSTR};

use crate::core::events::PlatformEvent;
use crate::core::todo::{parse_due_input, unix_secs_to_ymd_hms};
use crate::platform::time::{local_epoch_secs, local_ymd_hms};
use crate::platform::window::{apply_capture_exclusion, WM_APP_WAKE};

const IDC_TITLE_EDIT: isize = 201;
const IDC_DUE_EDIT: isize = 202;
const IDC_CHIP_30M: isize = 203;
const IDC_CHIP_1H: isize = 204;
const IDC_CHIP_2100: isize = 205;
const IDC_CHIP_TOM_0900: isize = 206;
const IDC_SAVE_BTN: isize = IDOK.0 as isize;
const IDC_CANCEL_BTN: isize = IDCANCEL.0 as isize;

static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

struct TodoDialogState {
    main_hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    title_edit: HWND,
    due_edit: HWND,
}

pub fn open_add_todo_dialog(
    main_hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    exclude_capture: bool,
) {
    if DIALOG_OPEN.swap(true, Ordering::SeqCst) {
        return;
    }

    let hwnd_raw = main_hwnd.0 as usize;
    let _ = thread::Builder::new()
        .name("ly-notch-todo-dialog".to_string())
        .spawn(move || {
            run_todo_dialog(HWND(hwnd_raw as *mut c_void), event_tx, exclude_capture);
            DIALOG_OPEN.store(false, Ordering::SeqCst);
        });
}

fn run_todo_dialog(main_hwnd: HWND, event_tx: Sender<PlatformEvent>, exclude_capture: bool) {
    let Ok(hinstance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let class_name = w!("LY-NOTCH-AddTodoDialog");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(todo_dialog_wnd_proc),
        hInstance: hinstance.into(),
        hbrBackground: HBRUSH(6 as *mut c_void),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let dlg_w = 420;
    let dlg_h = 212;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let x = ((screen_w - dlg_w) / 2).max(0);
    let y = ((screen_h / 5).max(80)).min((screen_h - dlg_h).max(0));

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            class_name,
            w!("Add Task — LY-NOTCH"),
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
    let create_ctrl =
        |class: PCWSTR, text: &str, style: u32, cx: i32, cy: i32, cw: i32, ch: i32, id: isize| -> HWND {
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
    let btn_style = WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_PUSHBUTTON as u32;

    create_ctrl(w!("STATIC"), "Task:", base_static, 16, 18, 72, 20, 0);
    let title_edit = create_ctrl(w!("EDIT"), "", base_edit, 94, 15, 296, 24, IDC_TITLE_EDIT);

    create_ctrl(
        w!("STATIC"),
        "Due:",
        base_static,
        16,
        52,
        72,
        20,
        0,
    );
    let due_edit = create_ctrl(w!("EDIT"), "", base_edit, 94, 49, 296, 24, IDC_DUE_EDIT);
    create_ctrl(
        w!("STATIC"),
        "Format: HH:MM, YYYY-MM-DD HH:MM, +30m (blank = no due)",
        base_static,
        94,
        76,
        304,
        16,
        0,
    );

    create_ctrl(w!("BUTTON"), "+30m", btn_style, 94, 98, 56, 24, IDC_CHIP_30M);
    create_ctrl(w!("BUTTON"), "+1h", btn_style, 156, 98, 50, 24, IDC_CHIP_1H);
    create_ctrl(
        w!("BUTTON"),
        "Today 21:00",
        btn_style,
        212,
        98,
        82,
        24,
        IDC_CHIP_2100,
    );
    create_ctrl(
        w!("BUTTON"),
        "Tom. 09:00",
        btn_style,
        300,
        98,
        90,
        24,
        IDC_CHIP_TOM_0900,
    );

    let save_style = WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_GROUP.0 | BS_DEFPUSHBUTTON as u32;
    create_ctrl(w!("BUTTON"), "Save", save_style, 218, 136, 82, 28, IDC_SAVE_BTN);
    create_ctrl(w!("BUTTON"), "Cancel", btn_style, 308, 136, 82, 28, IDC_CANCEL_BTN);

    let state = Box::new(TodoDialogState {
        main_hwnd,
        event_tx,
        title_edit,
        due_edit,
    });
    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(title_edit);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN
            && msg.wParam.0 == 0x0D
        {
            unsafe {
                let _ = SendMessageW(hwnd, WM_COMMAND, WPARAM(IDC_SAVE_BTN as usize), LPARAM(0));
            }
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(state_ptr));
    }
}

unsafe extern "system" fn todo_dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TodoDialogState;
            if ptr.is_null() {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            let st = unsafe { &*ptr };

            if code == BN_CLICKED || code == 0 {
                match id {
                    IDC_CHIP_30M => set_hwnd_text(st.due_edit, "+30m"),
                    IDC_CHIP_1H => set_hwnd_text(st.due_edit, "+1h"),
                    IDC_CHIP_2100 => set_hwnd_text(st.due_edit, "21:00"),
                    IDC_CHIP_TOM_0900 => {
                        let tom_epoch = local_epoch_secs() + 86_400;
                        let (ty, tm, td, _, _, _) = unix_secs_to_ymd_hms(tom_epoch);
                        set_hwnd_text(st.due_edit, &format!("{ty:04}-{tm:02}-{td:02} 09:00"));
                    }
                    IDC_SAVE_BTN => {
                        let title = read_hwnd_text(st.title_edit).trim().to_string();
                        if !title.is_empty() {
                            let due_raw = read_hwnd_text(st.due_edit);
                            let (due_epoch_secs, due_label) = match parse_due_input(
                                &due_raw,
                                local_ymd_hms(),
                                local_epoch_secs(),
                            ) {
                                Some((epoch, lbl)) => (Some(epoch), lbl),
                                None => (None, String::new()),
                            };
                            let _ = st.event_tx.send(PlatformEvent::TodoAdded {
                                title,
                                due_epoch_secs,
                                due_label,
                            });
                            unsafe {
                                let _ = PostMessageW(st.main_hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
                                let _ = DestroyWindow(hwnd);
                            }
                        }
                    }
                    IDC_CANCEL_BTN => unsafe {
                        let _ = DestroyWindow(hwnd);
                    },
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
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

fn read_hwnd_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

fn set_hwnd_text(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}
