use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, AudioSessionStateActive, IAudioSessionControl, IAudioSessionEvents,
    IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_QWORD,
    REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, w, GUID, PCWSTR, PWSTR};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const WEBCAM_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam");
const MIC_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone");

#[implement(IAudioSessionNotification)]
struct CaptureSessionNotifier {
    signal_event: HANDLE,
}

impl IAudioSessionNotification_Impl for CaptureSessionNotifier_Impl {
    fn OnSessionCreated(&self, _newsession: Option<&IAudioSessionControl>) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.signal_event);
        }
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct CaptureSessionEvents {
    signal_event: HANDLE,
}

impl IAudioSessionEvents_Impl for CaptureSessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _newstate: windows::Win32::Media::Audio::AudioSessionState) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.signal_event);
        }
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: windows::Win32::Media::Audio::AudioSessionDisconnectReason) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.signal_event);
        }
        Ok(())
    }
}

pub struct PrivacyMonitor {
    stop_event: HANDLE,
    thread: Option<JoinHandle<()>>,
}

impl PrivacyMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> windows::core::Result<Self> {
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let stop_raw = stop_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-privacy".to_string())
            .spawn(move || {
                privacy_worker(
                    HANDLE(stop_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    event_tx,
                );
            })
            .expect("spawn privacy monitor thread");

        Ok(Self {
            stop_event,
            thread: Some(thread),
        })
    }
}

impl Drop for PrivacyMonitor {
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

fn privacy_worker(stop_event: HANDLE, hwnd: HWND, event_tx: Sender<PlatformEvent>) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

    let cam_event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
    let mic_event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
    let audio_event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();

    let cam_key = open_notify_key(WEBCAM_SUBKEY);
    let mic_key = open_notify_key(MIC_SUBKEY);

    let capture_mgr = init_capture_session_manager();
    let notifier: Option<IAudioSessionNotification> = capture_mgr.as_ref().and_then(|mgr| {
        let cb: IAudioSessionNotification = CaptureSessionNotifier {
            signal_event: audio_event,
        }
        .into();
        unsafe { mgr.RegisterSessionNotification(&cb).ok().map(|_| cb) }
    });

    let mut last_state = (false, false);
    let mut registered_sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)> = Vec::new();

    loop {
        if let Some(key) = cam_key {
            arm_reg_notify(key, cam_event);
        }
        if let Some(key) = mic_key {
            arm_reg_notify(key, mic_event);
        }

        unregister_sessions(&mut registered_sessions);
        let camera = is_consent_store_active(WEBCAM_SUBKEY);
        let mic = is_consent_store_active(MIC_SUBKEY)
            || has_active_capture_session(
                capture_mgr.as_ref(),
                audio_event,
                &mut registered_sessions,
            );

        if (camera, mic) != last_state {
            last_state = (camera, mic);
            let _ = event_tx.send(PlatformEvent::PrivacyChanged { camera, mic });
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }

        let handles = [stop_event, cam_event, mic_event, audio_event];
        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if wait == WAIT_OBJECT_0 || wait.0 > WAIT_OBJECT_0.0 + 3 {
            break;
        }
    }

    unregister_sessions(&mut registered_sessions);

    if let (Some(mgr), Some(cb)) = (capture_mgr.as_ref(), notifier.as_ref()) {
        unsafe {
            let _ = mgr.UnregisterSessionNotification(cb);
        }
    }
    if let Some(key) = cam_key {
        unsafe { let _ = RegCloseKey(key); }
    }
    if let Some(key) = mic_key {
        unsafe { let _ = RegCloseKey(key); }
    }
    for h in [cam_event, mic_event, audio_event] {
        if !h.is_invalid() {
            unsafe { let _ = CloseHandle(h); }
        }
    }
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn open_notify_key(subkey: PCWSTR) -> Option<HKEY> {
    let mut key = HKEY::default();
    let err = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ | KEY_NOTIFY, &mut key) };
    (err.0 == 0).then_some(key)
}

fn arm_reg_notify(key: HKEY, event: HANDLE) {
    if !event.is_invalid() {
        unsafe {
            let _ = RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_LAST_SET, event, true);
        }
    }
}

fn is_consent_store_active(subkey: PCWSTR) -> bool {
    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut root) }.0 != 0 {
        return false;
    }
    let active = check_key_tree_active(root, 0);
    unsafe {
        let _ = RegCloseKey(root);
    }
    active
}

fn check_key_tree_active(key: HKEY, depth: u8) -> bool {
    if query_last_used_stop_zero(key) {
        return true;
    }
    if depth >= 2 {
        return false;
    }

    let mut index = 0u32;
    let mut name_buf = [0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let err = unsafe {
            RegEnumKeyExW(
                key,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if err.0 != 0 {
            break;
        }
        index += 1;

        let mut child = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                key,
                PCWSTR(name_buf.as_ptr()),
                0,
                KEY_READ,
                &mut child,
            )
        }
        .0 == 0
        {
            let found = check_key_tree_active(child, depth + 1);
            unsafe {
                let _ = RegCloseKey(child);
            }
            if found {
                return true;
            }
        }
    }
    false
}

fn query_last_used_stop_zero(key: HKEY) -> bool {
    let mut start: u64 = 0;
    let mut start_len = std::mem::size_of::<u64>() as u32;
    let mut ty = REG_VALUE_TYPE::default();
    let has_start = unsafe {
        RegQueryValueExW(
            key,
            w!("LastUsedTimeStart"),
            None,
            Some(&mut ty),
            Some(&mut start as *mut u64 as *mut u8),
            Some(&mut start_len),
        )
    }
    .0 == 0
        && ty == REG_QWORD
        && start > 0;

    if !has_start {
        return false;
    }

    let mut stop: u64 = 1;
    let mut stop_len = std::mem::size_of::<u64>() as u32;
    let stop_ok = unsafe {
        RegQueryValueExW(
            key,
            w!("LastUsedTimeStop"),
            None,
            Some(&mut ty),
            Some(&mut stop as *mut u64 as *mut u8),
            Some(&mut stop_len),
        )
    }
    .0 == 0;

    stop_ok && ty == REG_QWORD && stop == 0
}

fn init_capture_session_manager() -> Option<IAudioSessionManager2> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()? };
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).ok()? };
    unsafe { device.Activate(CLSCTX_ALL, None).ok() }
}

fn unregister_sessions(sessions: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>) {
    for (session, ev) in sessions.drain(..) {
        unsafe {
            let _ = session.UnregisterAudioSessionNotification(&ev);
        }
    }
}

fn has_active_capture_session(
    mgr: Option<&IAudioSessionManager2>,
    signal_event: HANDLE,
    registered: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>,
) -> bool {
    let Some(mgr) = mgr else {
        return false;
    };
    let Ok(enumerator) = (unsafe { mgr.GetSessionEnumerator() }) else {
        return false;
    };
    let Ok(count) = (unsafe { enumerator.GetCount() }) else {
        return false;
    };

    let mut any_active = false;
    for i in 0..count {
        let Ok(session) = (unsafe { enumerator.GetSession(i) }) else {
            continue;
        };
        let ev: IAudioSessionEvents = CaptureSessionEvents { signal_event }.into();
        if unsafe { session.RegisterAudioSessionNotification(&ev) }.is_ok() {
            registered.push((session.clone(), ev));
        }
        if let Ok(state) = unsafe { session.GetState() } {
            if state == AudioSessionStateActive {
                any_active = true;
            }
        }
    }
    any_active
}
