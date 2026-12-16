use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateInactive, IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents,
    IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects,
    INFINITE, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::{RoGetActivationFactory, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};
use windows::core::{implement, w, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

use crate::core::events::{AudioSessionInfo, PlatformEvent};
use crate::platform::window::WM_APP_WAKE;

const IID_AUDIO_POLICY_WIN11: GUID = GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324);
const IID_AUDIO_POLICY_WIN10: GUID = GUID::from_u128(0x2a59116d_6c4f_45e0_a74f_707e3fef9258);
const DEVINTERFACE_AUDIO_RENDER_GUID: &str = "{e6327cad-dcec-4949-ae8a-991e976a79d2}";
const E_RENDER_FLOW: u32 = 0;

enum MixerCommand {
    Refresh,
    SetAppVolume { pid: u32, level: f32 },
    ToggleAppMute { pid: u32 },
    SetAppRoute { pid: u32, device_id: Option<String> },
}

#[implement(IAudioSessionNotification)]
struct MixerSessionNotifier {
    signal_event: HANDLE,
}

impl IAudioSessionNotification_Impl for MixerSessionNotifier_Impl {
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
struct MixerSessionEvents {
    signal_event: HANDLE,
}

impl IAudioSessionEvents_Impl for MixerSessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.signal_event);
        }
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

pub struct AudioMixerManager {
    stop_event: HANDLE,
    wake_event: HANDLE,
    cmd_tx: Mutex<Sender<MixerCommand>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioMixerManager {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> windows::core::Result<Self> {
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let wake_event = unsafe { CreateEventW(None, false, false, None)? };
        let (cmd_tx, cmd_rx) = mpsc::channel();

        let stop_raw = stop_event.0 as usize;
        let wake_raw = wake_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-audio-mixer".to_string())
            .spawn(move || {
                mixer_worker(
                    HANDLE(stop_raw as *mut c_void),
                    HANDLE(wake_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    cmd_rx,
                    event_tx,
                );
            })
            .expect("spawn audio mixer thread");

        Ok(Self {
            stop_event,
            wake_event,
            cmd_tx: Mutex::new(cmd_tx),
            thread: Some(thread),
        })
    }

    pub fn request_refresh(&self) {
        self.send_cmd(MixerCommand::Refresh);
    }

    pub fn set_app_volume(&self, pid: u32, level: f32) {
        self.send_cmd(MixerCommand::SetAppVolume { pid, level });
    }

    pub fn toggle_app_mute(&self, pid: u32) {
        self.send_cmd(MixerCommand::ToggleAppMute { pid });
    }

    pub fn set_app_route(&self, pid: u32, device_id: Option<String>) {
        self.send_cmd(MixerCommand::SetAppRoute { pid, device_id });
    }

    fn send_cmd(&self, cmd: MixerCommand) {
        if let Ok(tx) = self.cmd_tx.lock() {
            let _ = tx.send(cmd);
        }
        unsafe {
            let _ = SetEvent(self.wake_event);
        }
    }
}

impl Drop for AudioMixerManager {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop_event);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.wake_event);
            let _ = CloseHandle(self.stop_event);
        }
    }
}

pub fn open_windows_app_volume_mixer() {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:apps-volume"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

struct SessionEntry {
    pid: u32,
    session_id: String,
    name: String,
    exe_path: String,
    is_system_sounds: bool,
    volume: f32,
    muted: bool,
    active: bool,
    simple_vol: ISimpleAudioVolume,
}

struct AudioPolicyClient {
    raw: *mut c_void,
}

impl AudioPolicyClient {
    fn acquire() -> Option<Self> {
        let class_name = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        for iid in [IID_AUDIO_POLICY_WIN11, IID_AUDIO_POLICY_WIN10] {
            let unknown: IUnknown =
                unsafe { RoGetActivationFactory(&class_name) }.ok()?;
            let mut target_ptr: *mut c_void = std::ptr::null_mut();
            let hr = unsafe { unknown.query(&iid, &mut target_ptr) };
            if hr.is_ok() && !target_ptr.is_null() {
                return Some(Self { raw: target_ptr });
            }
        }
        None
    }

    unsafe fn vtable(&self) -> *const *const c_void {
        unsafe { *(self.raw as *const *const *const c_void) }
    }

    fn set_persisted_endpoint(&self, pid: u32, mmdevice_id: Option<&str>) -> bool {
        if self.raw.is_null() || pid == 0 {
            return false;
        }
        let hstr = match mmdevice_id {
            Some(id) if !id.is_empty() => HSTRING::from(format!(
                r"\\?\SWD#MMDEVAPI#{id}#{DEVINTERFACE_AUDIO_RENDER_GUID}"
            )),
            _ => HSTRING::new(),
        };
        let raw_hstr: *mut c_void = unsafe { std::mem::transmute_copy(&hstr) };

        type SetFn = unsafe extern "system" fn(
            this: *mut c_void,
            process_id: u32,
            flow: u32,
            role: u32,
            device_id: *mut c_void,
        ) -> HRESULT;

        unsafe {
            let fn_ptr: SetFn = std::mem::transmute(*self.vtable().add(25));
            let hr1 = fn_ptr(self.raw, pid, E_RENDER_FLOW, eConsole.0 as u32, raw_hstr);
            let hr2 = fn_ptr(self.raw, pid, E_RENDER_FLOW, eMultimedia.0 as u32, raw_hstr);
            let _ = fn_ptr(self.raw, pid, E_RENDER_FLOW, eCommunications.0 as u32, raw_hstr);
            drop(hstr);
            hr1.is_ok() && hr2.is_ok()
        }
    }

    fn get_persisted_endpoint(&self, pid: u32) -> Option<String> {
        if self.raw.is_null() || pid == 0 {
            return None;
        }
        type GetFn = unsafe extern "system" fn(
            this: *mut c_void,
            process_id: u32,
            flow: u32,
            role: u32,
            device_id: *mut *mut c_void,
        ) -> HRESULT;

        let mut out_raw: *mut c_void = std::ptr::null_mut();
        let hr = unsafe {
            let fn_ptr: GetFn = std::mem::transmute(*self.vtable().add(26));
            fn_ptr(self.raw, pid, E_RENDER_FLOW, eConsole.0 as u32, &mut out_raw)
        };
        if hr.is_err() || out_raw.is_null() {
            return None;
        }
        let owned: HSTRING = unsafe { std::mem::transmute(out_raw) };
        let full = owned.to_string();
        extract_mmdevice_id_from_interface(&full)
    }
}

impl Drop for AudioPolicyClient {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            type ReleaseFn = unsafe extern "system" fn(this: *mut c_void) -> u32;
            unsafe {
                let release: ReleaseFn = std::mem::transmute(*self.vtable().add(2));
                release(self.raw);
            }
            self.raw = std::ptr::null_mut();
        }
    }
}

pub fn extract_mmdevice_id_from_interface(interface_id: &str) -> Option<String> {
    let body = interface_id
        .strip_prefix(r"\\?\SWD#MMDEVAPI#")
        .or_else(|| interface_id.strip_prefix(r"\\.\SWD#MMDEVAPI#"))?;
    let (dev_id, _) = body.split_once('#')?;
    let trimmed = dev_id.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn mixer_worker(
    stop_event: HANDLE,
    wake_event: HANDLE,
    hwnd: HWND,
    cmd_rx: Receiver<MixerCommand>,
    event_tx: Sender<PlatformEvent>,
) {
    let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

    let enumerator: Option<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();
    let policy = AudioPolicyClient::acquire();
    if policy.is_none() {
        eprintln!("ly-notch: AudioPolicyConfig unavailable on this Windows build; per-app routing will use Win Mixer fallback.");
    }

    let mut mgrs: Vec<IAudioSessionManager2> = Vec::new();
    let mut notifiers: Vec<(IAudioSessionManager2, IAudioSessionNotification)> = Vec::new();
    if let Some(ref en) = enumerator {
        mgrs = init_render_session_managers(en);
        for mgr in &mgrs {
            let cb: IAudioSessionNotification = MixerSessionNotifier {
                signal_event: wake_event,
            }
            .into();
            if unsafe { mgr.RegisterSessionNotification(&cb) }.is_ok() {
                notifiers.push((mgr.clone(), cb));
            }
        }
    }

    let mut reg_events: Vec<(IAudioSessionControl, IAudioSessionEvents)> = Vec::new();
    let mut entries = collect_sessions(&mgrs, wake_event, &mut reg_events);
    let mut last_snapshot: Vec<AudioSessionInfo> = Vec::new();
    emit_if_changed(
        &entries,
        policy.as_ref(),
        &mut last_snapshot,
        &event_tx,
        hwnd,
    );

    let waits = [stop_event, wake_event];
    loop {
        let wait = unsafe { WaitForMultipleObjects(&waits, false, INFINITE) };
        if wait.0 == 0 {
            break;
        }

        let mut need_refresh = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                MixerCommand::Refresh => {
                    need_refresh = true;
                }
                MixerCommand::SetAppVolume { pid, level } => {
                    let clamped = level.clamp(0.0, 1.0);
                    for ent in entries.iter().filter(|e| e.pid == pid) {
                        unsafe {
                            if clamped > 0.01 && ent.muted {
                                let _ = ent.simple_vol.SetMute(false, std::ptr::null());
                            }
                            let _ = ent.simple_vol.SetMasterVolume(clamped, std::ptr::null());
                        }
                    }
                    need_refresh = true;
                }
                MixerCommand::ToggleAppMute { pid } => {
                    if let Some(first) = entries.iter().find(|e| e.pid == pid) {
                        let next_muted = !first.muted;
                        for ent in entries.iter().filter(|e| e.pid == pid) {
                            unsafe {
                                let _ = ent.simple_vol.SetMute(next_muted, std::ptr::null());
                            }
                        }
                    }
                    need_refresh = true;
                }
                MixerCommand::SetAppRoute { pid, device_id } => {
                    if let Some(ref pol) = policy {
                        if !pol.set_persisted_endpoint(pid, device_id.as_deref()) {
                            eprintln!(
                                "ly-notch: failed setting persisted audio route for pid {pid}"
                            );
                        }
                    }
                    need_refresh = true;
                }
            }
        }

        if need_refresh || mgrs.is_empty() {
            if let Some(ref en) = enumerator {
                unregister_notifiers(&mut notifiers);
                mgrs = init_render_session_managers(en);
                for mgr in &mgrs {
                    let cb: IAudioSessionNotification = MixerSessionNotifier {
                        signal_event: wake_event,
                    }
                    .into();
                    if unsafe { mgr.RegisterSessionNotification(&cb) }.is_ok() {
                        notifiers.push((mgr.clone(), cb));
                    }
                }
            }
        }

        unregister_events(&mut reg_events);
        entries = collect_sessions(&mgrs, wake_event, &mut reg_events);
        emit_if_changed(
            &entries,
            policy.as_ref(),
            &mut last_snapshot,
            &event_tx,
            hwnd,
        );
    }

    unregister_events(&mut reg_events);
    unregister_notifiers(&mut notifiers);
    drop(entries);
    drop(policy);
    drop(enumerator);
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    if ro_ok {
        unsafe {
            RoUninitialize();
        }
    }
}

fn emit_if_changed(
    entries: &[SessionEntry],
    policy: Option<&AudioPolicyClient>,
    last: &mut Vec<AudioSessionInfo>,
    event_tx: &Sender<PlatformEvent>,
    hwnd: HWND,
) {
    let mut by_pid: HashMap<u32, AudioSessionInfo> = HashMap::new();
    for ent in entries {
        if let Some(existing) = by_pid.get_mut(&ent.pid) {
            if ent.active {
                existing.volume = ent.volume;
                existing.muted = ent.muted;
            }
            continue;
        }
        let routed_device_id = if !ent.is_system_sounds && ent.pid != 0 {
            policy.and_then(|p| p.get_persisted_endpoint(ent.pid))
        } else {
            None
        };
        by_pid.insert(
            ent.pid,
            AudioSessionInfo {
                pid: ent.pid,
                session_id: ent.session_id.clone(),
                name: ent.name.clone(),
                exe_path: ent.exe_path.clone(),
                volume: ent.volume,
                muted: ent.muted,
                is_system_sounds: ent.is_system_sounds,
                routed_device_id,
            },
        );
    }

    let mut list: Vec<AudioSessionInfo> = by_pid.into_values().collect();
    list.sort_by(|a, b| {
        a.is_system_sounds
            .cmp(&b.is_system_sounds)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    if *last != list {
        *last = list.clone();
        let _ = event_tx.send(PlatformEvent::AudioSessionsUpdated(list));
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

fn init_render_session_managers(enumerator: &IMMDeviceEnumerator) -> Vec<IAudioSessionManager2> {
    let mut out = Vec::new();
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
    else {
        return out;
    };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    for i in 0..count {
        let Ok(device) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        if let Ok(mgr) = unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            out.push(mgr);
        }
    }
    out
}

fn unregister_notifiers(items: &mut Vec<(IAudioSessionManager2, IAudioSessionNotification)>) {
    for (mgr, cb) in items.drain(..) {
        unsafe {
            let _ = mgr.UnregisterSessionNotification(&cb);
        }
    }
}

fn unregister_events(items: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>) {
    for (ctrl, ev) in items.drain(..) {
        unsafe {
            let _ = ctrl.UnregisterAudioSessionNotification(&ev);
        }
    }
}

fn collect_sessions(
    mgrs: &[IAudioSessionManager2],
    wake_event: HANDLE,
    reg_events: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>,
) -> Vec<SessionEntry> {
    let mut out = Vec::new();
    for mgr in mgrs {
        let Ok(enumerator) = (unsafe { mgr.GetSessionEnumerator() }) else {
            continue;
        };
        let count = unsafe { enumerator.GetCount() }.unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = (unsafe { enumerator.GetSession(i) }) else {
                continue;
            };
            let ev: IAudioSessionEvents = MixerSessionEvents {
                signal_event: wake_event,
            }
            .into();
            if unsafe { ctrl.RegisterAudioSessionNotification(&ev) }.is_ok() {
                reg_events.push((ctrl.clone(), ev));
            }
            let state = unsafe { ctrl.GetState() }.unwrap_or(AudioSessionStateInactive);
            if state != AudioSessionStateActive && state != AudioSessionStateInactive {
                continue;
            }
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(simple_vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let is_sys = unsafe { ctrl2.IsSystemSoundsSession() }.is_ok();
            let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
            if pid == 0 && !is_sys {
                continue;
            }
            let session_id = unsafe {
                ctrl2
                    .GetSessionIdentifier()
                    .ok()
                    .map(|pw| {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.as_ptr().cast()));
                        s
                    })
                    .unwrap_or_default()
            };
            let volume = unsafe { simple_vol.GetMasterVolume() }.unwrap_or(1.0).clamp(0.0, 1.0);
            let muted = unsafe { simple_vol.GetMute() }
                .map(|b| b.as_bool())
                .unwrap_or(false);

            let (name, exe_path) = if is_sys {
                ("System Sounds".to_string(), String::new())
            } else {
                resolve_process_info(pid).unwrap_or_else(|| (format!("App #{pid}"), String::new()))
            };

            out.push(SessionEntry {
                pid,
                session_id,
                name,
                exe_path,
                is_system_sounds: is_sys,
                volume,
                muted,
                active: state == AudioSessionStateActive,
                simple_vol,
            });
        }
    }
    out
}

fn resolve_process_info(pid: u32) -> Option<(String, String)> {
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
    let stem = Path::new(&path).file_stem().and_then(|s| s.to_str())?.trim();
    if stem.is_empty() {
        return None;
    }
    let nice = friendly_exe_name(stem);
    Some((nice, path))
}

fn friendly_exe_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "discord" | "discordptb" | "discordcanary" => "Discord".to_string(),
        "chrome" => "Chrome".to_string(),
        "brave" => "Brave".to_string(),
        "msedge" => "Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "opera" => "Opera".to_string(),
        "spotify" => "Spotify".to_string(),
        "vlc" => "VLC".to_string(),
        "teams" | "ms-teams" => "Teams".to_string(),
        "zoom" => "Zoom".to_string(),
        "obs64" | "obs32" => "OBS".to_string(),
        "steamwebhelper" | "steam" => "Steam".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => stem.to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::extract_mmdevice_id_from_interface;

    #[test]
    fn parses_mmdevice_guid_from_swd_interface_id() {
        let raw = r"\\?\SWD#MMDEVAPI#{0.0.0.00000000}.{11223344-5566-7788-99aa-bbccddeeff00}#{e6327cad-dcec-4949-ae8a-991e976a79d2}";
        assert_eq!(
            extract_mmdevice_id_from_interface(raw),
            Some("{0.0.0.00000000}.{11223344-5566-7788-99aa-bbccddeeff00}".to_string())
        );
        assert_eq!(extract_mmdevice_id_from_interface("invalid"), None);
    }
}
