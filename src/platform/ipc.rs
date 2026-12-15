use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    ReadFile, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{w, HRESULT, PCWSTR};

use crate::core::activities::LiveActivityPayload;
use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const PIPE_NAMES: [PCWSTR; 2] = [w!(r"\\.\pipe\notch-ipc"), w!(r"\\.\pipe\ly-notch-ipc")];
const MAX_CONCURRENT_SLOTS: usize = 32;
const READ_BUF_BYTES: usize = 4096;
const MAX_LINE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Connecting,
    Reading,
}

struct PipeSlot {
    pipe_idx: usize,
    pipe: HANDLE,
    event: HANDLE,
    overlapped: Box<OVERLAPPED>,
    buf: Vec<u8>,
    line_acc: Vec<u8>,
    state: SlotState,
}

impl PipeSlot {
    fn new_connecting(pipe_idx: usize) -> Option<Self> {
        let pipe = unsafe {
            CreateNamedPipeW(
                PIPE_NAMES[pipe_idx],
                PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                0,
                READ_BUF_BYTES as u32,
                0,
                None,
            )
        };
        if pipe.is_invalid() {
            return None;
        }

        let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
            unsafe {
                let _ = CloseHandle(pipe);
            }
            return None;
        };

        let mut slot = Self {
            pipe_idx,
            pipe,
            event,
            overlapped: Box::new(OVERLAPPED {
                hEvent: event,
                ..Default::default()
            }),
            buf: vec![0u8; READ_BUF_BYTES],
            line_acc: Vec::new(),
            state: SlotState::Connecting,
        };

        if !slot.begin_connect() {
            slot.close();
            return None;
        }

        Some(slot)
    }

    fn begin_connect(&mut self) -> bool {
        unsafe {
            let _ = ResetEvent(self.event);
        }
        *self.overlapped = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };

        match unsafe { ConnectNamedPipe(self.pipe, Some(self.overlapped.as_mut())) } {
            Ok(()) => {
                unsafe {
                    let _ = SetEvent(self.event);
                }
                true
            }
            Err(err) => {
                let code = err.code();
                if code == HRESULT::from_win32(ERROR_IO_PENDING.0) {
                    true
                } else if code == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) {
                    unsafe {
                        let _ = SetEvent(self.event);
                    }
                    true
                } else {
                    false
                }
            }
        }
    }

    fn begin_read(&mut self) -> ReadIssue {
        unsafe {
            let _ = ResetEvent(self.event);
        }
        *self.overlapped = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };

        match unsafe {
            ReadFile(
                self.pipe,
                Some(self.buf.as_mut_slice()),
                None,
                Some(self.overlapped.as_mut()),
            )
        } {
            Ok(()) => {
                unsafe {
                    let _ = SetEvent(self.event);
                }
                ReadIssue::PendingOrReady
            }
            Err(err) if err.code() == HRESULT::from_win32(ERROR_IO_PENDING.0) => {
                ReadIssue::PendingOrReady
            }
            Err(_) => ReadIssue::Closed,
        }
    }

    fn close(&mut self) {
        unsafe {
            let _ = CancelIoEx(self.pipe, None);
            if self.state == SlotState::Reading {
                let _ = DisconnectNamedPipe(self.pipe);
            }
            let _ = CloseHandle(self.pipe);
            let _ = CloseHandle(self.event);
        }
    }
}

enum ReadIssue {
    PendingOrReady,
    Closed,
}

pub struct IpcServer {
    stop_event: HANDLE,
    thread: Option<JoinHandle<()>>,
}

impl IpcServer {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> windows::core::Result<Self> {
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let stop_raw = stop_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-ipc".to_string())
            .spawn(move || {
                ipc_worker(
                    HANDLE(stop_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    event_tx,
                );
            })
            .expect("spawn IPC pipe server thread");

        Ok(Self {
            stop_event,
            thread: Some(thread),
        })
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop_event);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop_event);
        }
    }
}

fn ipc_worker(stop_event: HANDLE, hwnd: HWND, event_tx: Sender<PlatformEvent>) {
    let mut slots: Vec<PipeSlot> = Vec::new();
    for pipe_idx in 0..PIPE_NAMES.len() {
        if let Some(initial) = PipeSlot::new_connecting(pipe_idx) {
            slots.push(initial);
        }
    }
    if slots.is_empty() {
        return;
    }

    loop {
        for pipe_idx in 0..PIPE_NAMES.len() {
            if !slots
                .iter()
                .any(|s| s.state == SlotState::Connecting && s.pipe_idx == pipe_idx)
                && slots.len() < MAX_CONCURRENT_SLOTS
            {
                if let Some(listener) = PipeSlot::new_connecting(pipe_idx) {
                    slots.push(listener);
                }
            }
        }

        let mut handles = Vec::with_capacity(1 + slots.len());
        handles.push(stop_event);
        for slot in &slots {
            handles.push(slot.event);
        }

        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        let idx = (wait.0.wrapping_sub(WAIT_OBJECT_0.0 + 1)) as usize;
        if idx >= slots.len() {
            break;
        }

        let mut drop_slot = false;
        let mut spawn_pipe_idx: Option<usize> = None;

        {
            let slot = &mut slots[idx];
            let mut transferred: u32 = 0;
            let res = unsafe {
                GetOverlappedResult(slot.pipe, slot.overlapped.as_ref(), &mut transferred, false)
            };

            match slot.state {
                SlotState::Connecting => {
                    if res.is_ok() {
                        slot.state = SlotState::Reading;
                        spawn_pipe_idx = Some(slot.pipe_idx);
                        if matches!(slot.begin_read(), ReadIssue::Closed) {
                            drop_slot = true;
                        }
                    } else {
                        drop_slot = true;
                    }
                }
                SlotState::Reading => {
                    if res.is_ok() && transferred > 0 {
                        process_ndjson_chunk(slot, transferred as usize, hwnd, &event_tx);
                        if matches!(slot.begin_read(), ReadIssue::Closed) {
                            drop_slot = true;
                        }
                    } else {
                        flush_remaining_line(slot, hwnd, &event_tx);
                        drop_slot = true;
                    }
                }
            }
        }

        if drop_slot {
            let mut removed = slots.swap_remove(idx);
            removed.close();
        }
        if let Some(pipe_idx) = spawn_pipe_idx {
            if slots.len() < MAX_CONCURRENT_SLOTS {
                if let Some(listener) = PipeSlot::new_connecting(pipe_idx) {
                    slots.push(listener);
                }
            }
        }
    }

    for mut slot in slots {
        slot.close();
    }
}

fn process_ndjson_chunk(
    slot: &mut PipeSlot,
    len: usize,
    hwnd: HWND,
    event_tx: &Sender<PlatformEvent>,
) {
    let chunk_len = len.min(slot.buf.len());
    if slot.line_acc.len() + chunk_len > MAX_LINE_BYTES {
        slot.line_acc.clear();
    }
    slot.line_acc.extend_from_slice(&slot.buf[..chunk_len]);

    let mut emitted = false;
    while let Some(pos) = slot.line_acc.iter().position(|&b| b == b'\n') {
        let raw_line = slot.line_acc.drain(..=pos).collect::<Vec<u8>>();
        if emit_activity_line(&raw_line, event_tx) {
            emitted = true;
        }
    }

    if emitted {
        wake_ui(hwnd);
    }
}

fn flush_remaining_line(slot: &mut PipeSlot, hwnd: HWND, event_tx: &Sender<PlatformEvent>) {
    if slot.line_acc.is_empty() {
        return;
    }
    let raw = std::mem::take(&mut slot.line_acc);
    if emit_activity_line(&raw, event_tx) {
        wake_ui(hwnd);
    }
}

fn emit_activity_line(raw_line: &[u8], event_tx: &Sender<PlatformEvent>) -> bool {
    let Ok(text) = std::str::from_utf8(raw_line) else {
        return false;
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(payload) = serde_json::from_str::<LiveActivityPayload>(trimmed) else {
        return false;
    };
    let _ = event_tx.send(PlatformEvent::ActivityReceived(payload));
    true
}

fn wake_ui(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
    }
}
