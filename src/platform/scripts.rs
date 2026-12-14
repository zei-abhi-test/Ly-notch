use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForSingleObject, CREATE_NO_WINDOW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::activities::ScriptOutputPayload;
use crate::core::config::ScriptModuleConfig;
use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const MIN_INTERVAL_MS: u64 = 1000;

struct ScriptHandle {
    stop_flag: Arc<AtomicBool>,
    stop_event: HANDLE,
    active_child: Arc<Mutex<Option<Child>>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ScriptHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        unsafe {
            let _ = SetEvent(self.stop_event);
        }
        if let Ok(mut guard) = self.active_child.lock() {
            if let Some(ref mut child) = *guard {
                let _ = child.kill();
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop_event);
        }
    }
}

pub struct ScriptRunner {
    handles: Vec<ScriptHandle>,
}

impl ScriptRunner {
    pub fn start(
        modules: &[ScriptModuleConfig],
        hwnd: HWND,
        event_tx: &Sender<PlatformEvent>,
    ) -> Self {
        let mut handles = Vec::new();

        for cfg in modules {
            if cfg.id.trim().is_empty() || cfg.command.trim().is_empty() {
                continue;
            }
            let Ok(stop_event) = (unsafe { CreateEventW(None, true, false, None) }) else {
                continue;
            };
            let stop_flag = Arc::new(AtomicBool::new(false));
            let active_child = Arc::new(Mutex::new(None));

            let cfg_clone = cfg.clone();
            let flag_clone = Arc::clone(&stop_flag);
            let child_clone = Arc::clone(&active_child);
            let tx_clone = event_tx.clone();
            let hwnd_raw = hwnd.0 as usize;
            let stop_raw = stop_event.0 as usize;

            let thread = thread::Builder::new()
                .name(format!("ly-notch-script-{}", cfg.id))
                .spawn(move || {
                    let stop_h = HANDLE(stop_raw as *mut c_void);
                    let target_hwnd = HWND(hwnd_raw as *mut c_void);
                    if cfg_clone.mode.eq_ignore_ascii_case("stream") {
                        run_stream_module(&cfg_clone, &flag_clone, stop_h, &child_clone, target_hwnd, &tx_clone);
                    } else {
                        run_interval_module(&cfg_clone, &flag_clone, stop_h, &child_clone, target_hwnd, &tx_clone);
                    }
                })
                .ok();

            handles.push(ScriptHandle {
                stop_flag,
                stop_event,
                active_child,
                thread,
            });
        }

        Self { handles }
    }

    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }
}

fn run_stream_module(
    cfg: &ScriptModuleConfig,
    stop_flag: &AtomicBool,
    stop_event: HANDLE,
    active_child: &Mutex<Option<Child>>,
    hwnd: HWND,
    event_tx: &Sender<PlatformEvent>,
) {
    while !stop_flag.load(Ordering::SeqCst) {
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let Ok(mut child) = cmd.spawn() else {
            if wait_stopped(stop_event, MIN_INTERVAL_MS as u32) {
                break;
            }
            continue;
        };

        let stdout = child.stdout.take();
        if let Ok(mut guard) = active_child.lock() {
            *guard = Some(child);
        }

        if let Some(out) = stdout {
            let reader = BufReader::new(out);
            for line in reader.lines() {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(raw) = line {
                    emit_script_line(&cfg.id, &raw, hwnd, event_tx);
                }
            }
        }

        if let Ok(mut guard) = active_child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.wait();
            }
        }

        if stop_flag.load(Ordering::SeqCst) || wait_stopped(stop_event, MIN_INTERVAL_MS as u32) {
            break;
        }
    }
}

fn run_interval_module(
    cfg: &ScriptModuleConfig,
    stop_flag: &AtomicBool,
    stop_event: HANDLE,
    active_child: &Mutex<Option<Child>>,
    hwnd: HWND,
    event_tx: &Sender<PlatformEvent>,
) {
    let interval_ms = cfg.interval_ms.max(MIN_INTERVAL_MS) as u32;

    while !stop_flag.load(Ordering::SeqCst) {
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        if let Ok(mut child) = cmd.spawn() {
            let stdout = child.stdout.take();
            if let Ok(mut guard) = active_child.lock() {
                *guard = Some(child);
            }

            if let Some(out) = stdout {
                let reader = BufReader::new(out);
                let mut last_line: Option<String> = None;
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        last_line = Some(line);
                    }
                }
                if let Some(raw) = last_line {
                    emit_script_line(&cfg.id, &raw, hwnd, event_tx);
                }
            }

            if let Ok(mut guard) = active_child.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.wait();
                }
            }
        }

        if wait_stopped(stop_event, interval_ms) {
            break;
        }
    }
}

fn wait_stopped(stop_event: HANDLE, ms: u32) -> bool {
    let wait = unsafe { WaitForSingleObject(stop_event, ms) };
    wait == WAIT_OBJECT_0
}

fn emit_script_line(id: &str, raw: &str, hwnd: HWND, event_tx: &Sender<PlatformEvent>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(payload) = serde_json::from_str::<ScriptOutputPayload>(trimmed) {
        let _ = event_tx.send(PlatformEvent::ScriptModuleUpdated {
            id: id.to_string(),
            payload: Some(payload),
        });
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}
