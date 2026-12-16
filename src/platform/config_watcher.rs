use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_CREATION,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_INFORMATION,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use crate::core::config::{parse_config, serialize_default_config, NotchConfig};
use crate::core::events::PlatformEvent;
use crate::core::todo::TodoList;
use crate::platform::window::WM_APP_WAKE;

const DEBOUNCE_MS: u32 = 150;

pub fn default_config_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("ly-notch").join("config.toml")
    } else {
        PathBuf::from("config.toml")
    }
}

pub fn default_todos_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("ly-notch").join("todos.json")
    } else {
        PathBuf::from("todos.json")
    }
}

pub fn load_todos_from_disk(path: &Path) -> TodoList {
    let Ok(raw) = fs::read_to_string(path) else {
        return TodoList::default();
    };
    TodoList::from_json(&raw).unwrap_or_default()
}

pub fn save_todos_to_disk(path: &Path, todos: &TodoList) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, todos.to_json());
}

pub fn ensure_and_load_config(path: &Path) -> Option<NotchConfig> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    if !path.exists() {
        let defaults = serialize_default_config();
        let _ = fs::write(path, defaults);
    }

    let content = fs::read_to_string(path).ok()?;
    match parse_config(&content) {
        Ok(cfg) => Some(cfg),
        Err(err) => {
            eprintln!("ly-notch: failed to parse {}: {err}", path.display());
            None
        }
    }
}

pub fn save_config_to_disk(path: &Path, config: &NotchConfig) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(serialized) = toml::to_string_pretty(config) {
        let _ = fs::write(path, serialized);
    }
}

pub struct ConfigWatcher {
    stop_event: HANDLE,
    dir_handle: HANDLE,
    thread: Option<JoinHandle<()>>,
}

impl ConfigWatcher {
    pub fn start(
        config_path: &Path,
        hwnd: HWND,
        sender: Sender<PlatformEvent>,
    ) -> windows::core::Result<Self> {
        let dir = config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let _ = fs::create_dir_all(dir);

        let file_name = config_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml")
            .to_string();

        let dir_wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let dir_handle = unsafe {
            CreateFileW(
                PCWSTR(dir_wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )?
        };

        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let io_event = unsafe { CreateEventW(None, true, false, None)? };

        let hwnd_raw = hwnd.0 as usize;
        let stop_raw = stop_event.0 as usize;
        let io_raw = io_event.0 as usize;
        let dir_raw = dir_handle.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-config-watcher".to_string())
            .spawn(move || {
                watch_loop(
                    HANDLE(dir_raw as *mut c_void),
                    HANDLE(stop_raw as *mut c_void),
                    HANDLE(io_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    &file_name,
                    sender,
                );
                unsafe {
                    let _ = CloseHandle(HANDLE(io_raw as *mut c_void));
                }
            })
            .expect("spawn config watcher thread");

        Ok(Self {
            stop_event,
            dir_handle,
            thread: Some(thread),
        })
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop_event);
            let _ = CancelIoEx(self.dir_handle, None);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop_event);
            let _ = CloseHandle(self.dir_handle);
        }
    }
}

fn watch_loop(
    dir_handle: HANDLE,
    stop_event: HANDLE,
    io_event: HANDLE,
    hwnd: HWND,
    target_file: &str,
    sender: Sender<PlatformEvent>,
) {
    let mut buffer = [0u8; 4096];
    let filter = FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_CREATION;

    let mut pending_debounce = false;

    loop {
        unsafe {
            let _ = ResetEvent(io_event);
        }
        let mut overlapped = OVERLAPPED {
            hEvent: io_event,
            ..Default::default()
        };

        let issue_res = unsafe {
            ReadDirectoryChangesW(
                dir_handle,
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len() as u32,
                false,
                filter,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        if issue_res.is_err() {
            break;
        }

        let handles = [stop_event, io_event];
        loop {
            let timeout = if pending_debounce { DEBOUNCE_MS } else { INFINITE };
            let wait = unsafe { WaitForMultipleObjects(&handles, false, timeout) };

            if wait == WAIT_OBJECT_0 {
                return;
            }

            if wait == WAIT_TIMEOUT {
                pending_debounce = false;
                let _ = sender.send(PlatformEvent::ConfigFileChanged);
                unsafe {
                    let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
                }
                continue;
            }

            if wait.0 == WAIT_OBJECT_0.0 + 1 {
                let mut bytes: u32 = 0;
                if unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut bytes, false) }.is_err()
                {
                    return;
                }
                if bytes == 0 || notify_mentions_file(&buffer[..bytes as usize], target_file) {
                    pending_debounce = true;
                }
                break;
            }

            return;
        }
    }
}

fn notify_mentions_file(bytes: &[u8], target_file: &str) -> bool {
    let mut offset = 0usize;
    while offset + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() <= bytes.len() {
        let info = unsafe {
            std::ptr::read_unaligned(bytes[offset..].as_ptr() as *const FILE_NOTIFY_INFORMATION)
        };
        let _action: FILE_ACTION = info.Action;
        let name_len = info.FileNameLength as usize;
        let name_start = offset + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() - 2;
        if name_start + name_len <= bytes.len() && name_len >= 2 {
            let utf16_slice = unsafe {
                std::slice::from_raw_parts(
                    bytes[name_start..].as_ptr() as *const u16,
                    name_len / 2,
                )
            };
            let name = String::from_utf16_lossy(utf16_slice);
            if name.eq_ignore_ascii_case(target_file) {
                return true;
            }
        }
        if info.NextEntryOffset == 0 {
            break;
        }
        offset += info.NextEntryOffset as usize;
    }
    false
}
