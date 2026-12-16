use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Media::Audio::{
    eCapture, AudioSessionStateActive, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_QWORD, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects,
    INFINITE, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, w, Interface, GUID, PCWSTR, PWSTR};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const WEBCAM_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam");

#[implement(IAudioSessionNotification)]
struct CaptureSessionNotifier {
    signal_event: HANDLE,
}

impl IAudioSessionNotification_Impl for CaptureSessionNotifier_Impl {
    fn OnSessionCreated(
        &self,
        _newsession: Option<&IAudioSessionControl>,
    ) -> windows::core::Result<()> {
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
    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnStateChanged(
        &self,
        _newstate: windows::Win32::Media::Audio::AudioSessionState,
    ) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.signal_event);
        }
        Ok(())
    }
    fn OnSessionDisconnected(
        &self,
        _: windows::Win32::Media::Audio::AudioSessionDisconnectReason,
    ) -> windows::core::Result<()> {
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
    let audio_event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();

    let cam_key = open_notify_key(WEBCAM_SUBKEY);
    let capture_managers = init_capture_session_managers();
    let mut notifiers: Vec<(IAudioSessionManager2, IAudioSessionNotification)> = Vec::new();
    for mgr in &capture_managers {
        let cb: IAudioSessionNotification = CaptureSessionNotifier {
            signal_event: audio_event,
        }
        .into();
        if unsafe { mgr.RegisterSessionNotification(&cb) }.is_ok() {
            notifiers.push((mgr.clone(), cb));
        }
    }

    let mut last_state: (bool, bool, Option<String>) = (false, false, None);
    let mut registered_sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)> = Vec::new();

    loop {
        if let Some(key) = cam_key {
            arm_reg_notify(key, cam_event);
        }

        unregister_sessions(&mut registered_sessions);
        let boot_ft = os_boot_filetime();
        let camera = is_consent_store_active(WEBCAM_SUBKEY, boot_ft);
        let (mic, mic_app) = has_any_active_capture_session(
            &capture_managers,
            audio_event,
            &mut registered_sessions,
        );

        let next_state = (camera, mic, mic_app);
        if next_state != last_state {
            last_state = next_state.clone();
            let _ = event_tx.send(PlatformEvent::PrivacyChanged {
                camera: next_state.0,
                mic: next_state.1,
                mic_app: next_state.2,
            });
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }

        let handles = [stop_event, cam_event, audio_event];
        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if wait == WAIT_OBJECT_0 || wait.0 > WAIT_OBJECT_0.0 + 2 {
            break;
        }
    }

    unregister_sessions(&mut registered_sessions);

    for (mgr, cb) in notifiers {
        unsafe {
            let _ = mgr.UnregisterSessionNotification(&cb);
        }
    }
    if let Some(key) = cam_key {
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    for h in [cam_event, audio_event] {
        if !h.is_invalid() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn os_boot_filetime() -> u64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    let now_100ns = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    let uptime_100ns = unsafe { GetTickCount64() }.saturating_mul(10_000);
    now_100ns.saturating_sub(uptime_100ns)
}

fn is_timestamp_live_since_boot(start: u64, stop: u64, boot_ft: u64) -> bool {
    start > 0 && stop == 0 && start >= boot_ft
}

fn open_notify_key(subkey: PCWSTR) -> Option<HKEY> {
    let mut key = HKEY::default();
    let err =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ | KEY_NOTIFY, &mut key) };
    (err.0 == 0).then_some(key)
}

fn arm_reg_notify(key: HKEY, event: HANDLE) {
    if !event.is_invalid() {
        unsafe {
            let _ = RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_LAST_SET, event, true);
        }
    }
}

fn is_consent_store_active(subkey: PCWSTR, boot_ft: u64) -> bool {
    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut root) }.0 != 0 {
        return false;
    }
    let active = check_key_tree_active(root, 0, boot_ft);
    unsafe {
        let _ = RegCloseKey(root);
    }
    active
}

fn check_key_tree_active(key: HKEY, depth: u8, boot_ft: u64) -> bool {
    if query_last_used_stop_zero(key, boot_ft) {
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
        if unsafe { RegOpenKeyExW(key, PCWSTR(name_buf.as_ptr()), 0, KEY_READ, &mut child) }.0
            == 0
        {
            let found = check_key_tree_active(child, depth + 1, boot_ft);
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

fn query_last_used_stop_zero(key: HKEY, boot_ft: u64) -> bool {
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
        && ty == REG_QWORD;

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
    .0 == 0
        && ty == REG_QWORD;

    stop_ok && is_timestamp_live_since_boot(start, stop, boot_ft)
}

fn init_capture_session_managers() -> Vec<IAudioSessionManager2> {
    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return Vec::new();
    };
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) })
    else {
        return Vec::new();
    };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(device) = unsafe { collection.Item(i) } {
            if let Ok(mgr) = unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }
            {
                out.push(mgr);
            }
        }
    }
    out
}

fn unregister_sessions(sessions: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>) {
    for (session, ev) in sessions.drain(..) {
        unsafe {
            let _ = session.UnregisterAudioSessionNotification(&ev);
        }
    }
}

fn has_any_active_capture_session(
    managers: &[IAudioSessionManager2],
    signal_event: HANDLE,
    registered: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>,
) -> (bool, Option<String>) {
    let mut any_active = false;
    let mut active_app = None;
    for mgr in managers {
        let Ok(enumerator) = (unsafe { mgr.GetSessionEnumerator() }) else {
            continue;
        };
        let Ok(count) = (unsafe { enumerator.GetCount() }) else {
            continue;
        };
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
                    if active_app.is_none() {
                        active_app = query_session_app_name(&session);
                    }
                }
            }
        }
    }
    (any_active, active_app)
}

fn query_session_app_name(session: &IAudioSessionControl) -> Option<String> {
    let ctrl2: IAudioSessionControl2 = session.cast().ok()?;
    let pid = unsafe { ctrl2.GetProcessId().ok()? };
    if pid == 0 {
        return None;
    }
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(proc_handle);
    }
    if !ok || len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let stem = std::path::Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())?
        .trim();
    if stem.is_empty() {
        return None;
    }
    let lower = stem.to_ascii_lowercase();
    let nice = match lower.as_str() {
        "discord" | "discordptb" | "discordcanary" => "Discord".to_string(),
        "chrome" => "Chrome".to_string(),
        "brave" => "Brave".to_string(),
        "msedge" => "Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "teams" | "ms-teams" => "Teams".to_string(),
        "zoom" => "Zoom".to_string(),
        "obs64" | "obs32" => "OBS".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => return None,
            }
        }
    };
    Some(nice)
}

#[cfg(test)]
mod tests {
    use super::is_timestamp_live_since_boot;

    #[test]
    fn rejects_stale_pre_boot_consent_store_timestamps() {
        let boot_ft = 134_700_000_000_000_000_u64;
        // Sept 2026 stale Brave timestamp (< boot_ft) with Stop=0 must NOT light indicator.
        assert!(!is_timestamp_live_since_boot(134_328_321_863_145_951, 0, boot_ft));
        // Stopped session after boot must NOT light indicator.
        assert!(!is_timestamp_live_since_boot(boot_ft + 10_000, boot_ft + 20_000, boot_ft));
        // Active session started since current boot with Stop=0 IS live.
        assert!(is_timestamp_live_since_boot(boot_ft + 10_000, 0, boot_ft));
    }
}
