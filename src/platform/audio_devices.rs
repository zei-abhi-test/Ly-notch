use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, interface, GUID, HRESULT, PCWSTR, Result};

use crate::core::events::{AudioOutputDevice, PlatformEvent};
use crate::platform::window::WM_APP_WAKE;

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    unsafe fn get_mix_format(&self, id: PCWSTR, fmt: *mut *mut c_void) -> HRESULT;
    unsafe fn get_device_format(&self, id: PCWSTR, default: i32, fmt: *mut *mut c_void) -> HRESULT;
    unsafe fn reset_device_format(&self, id: PCWSTR) -> HRESULT;
    unsafe fn set_device_format(
        &self,
        id: PCWSTR,
        fmt: *const c_void,
        mix_fmt: *const c_void,
    ) -> HRESULT;
    unsafe fn get_processing_period(&self, id: PCWSTR, default: i32, p1: *mut i64, p2: *mut i64) -> HRESULT;
    unsafe fn set_processing_period(&self, id: PCWSTR, period: *const i64) -> HRESULT;
    unsafe fn get_share_mode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn set_share_mode(&self, id: PCWSTR, mode: *const c_void) -> HRESULT;
    unsafe fn get_property_value(&self, id: PCWSTR, store: i32, key: *const c_void, val: *mut c_void) -> HRESULT;
    unsafe fn set_property_value(&self, id: PCWSTR, store: i32, key: *const c_void, val: *const c_void) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

#[implement(IMMNotificationClient)]
struct AudioDeviceCallback {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    enumerator: IMMDeviceEnumerator,
    last_device_id: Mutex<String>,
}

impl AudioDeviceCallback {
    fn emit_device_list(&self) {
        let list = enumerate_render_devices(&self.enumerator);
        let _ = self.event_tx.send(PlatformEvent::AudioDeviceListUpdated(list));
    }
}

impl IMMNotificationClient_Impl for AudioDeviceCallback_Impl {
    fn OnDeviceStateChanged(&self, _pwstrdeviceid: &PCWSTR, _dwnewstate: DEVICE_STATE) -> Result<()> {
        self.emit_device_list();
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> Result<()> {
        self.emit_device_list();
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> Result<()> {
        self.emit_device_list();
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        pwstrdefaultdeviceid: &PCWSTR,
    ) -> Result<()> {
        if flow != eRender || role != eConsole || pwstrdefaultdeviceid.is_null() {
            return Ok(());
        }
        self.emit_device_list();

        let id_str = unsafe { pwstrdefaultdeviceid.to_string().unwrap_or_default() };
        if id_str.is_empty() {
            return Ok(());
        }
        if let Ok(mut last) = self.last_device_id.lock() {
            if *last == id_str {
                return Ok(());
            }
            *last = id_str.clone();
        }
        if let Ok(device) = unsafe { self.enumerator.GetDevice(*pwstrdefaultdeviceid) } {
            let (device_name, is_bluetooth) = resolve_device_friendly_name(&device, &id_str);
            let _ = self.event_tx.send(PlatformEvent::AudioOutputChanged {
                device_name,
                is_bluetooth,
            });
            unsafe {
                let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _pwstrdeviceid: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub struct AudioDeviceMonitor {
    enumerator: IMMDeviceEnumerator,
    callback: IMMNotificationClient,
}

impl AudioDeviceMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> Result<Self> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let initial_id = default_render_id(&enumerator);
        let initial_list = enumerate_render_devices(&enumerator);
        let _ = event_tx.send(PlatformEvent::AudioDeviceListUpdated(initial_list));

        let callback: IMMNotificationClient = AudioDeviceCallback {
            hwnd,
            event_tx,
            enumerator: enumerator.clone(),
            last_device_id: Mutex::new(initial_id),
        }
        .into();

        unsafe {
            enumerator.RegisterEndpointNotificationCallback(&callback)?;
        }

        Ok(Self {
            enumerator,
            callback,
        })
    }
}

impl Drop for AudioDeviceMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.callback);
        }
    }
}

pub fn set_default_audio_endpoint(device_id: &str) -> bool {
    if device_id.is_empty() {
        return false;
    }
    let wide: Vec<u16> = std::ffi::OsStr::new(device_id)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let Ok(policy): Result<IPolicyConfig> =
        (unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_INPROC_SERVER) })
    else {
        return false;
    };
    let pcw = PCWSTR(wide.as_ptr());
    unsafe {
        let hr1 = policy.set_default_endpoint(pcw, eConsole);
        let hr2 = policy.set_default_endpoint(pcw, eMultimedia);
        let hr3 = policy.set_default_endpoint(pcw, eCommunications);
        hr1.is_ok() && hr2.is_ok() && hr3.is_ok()
    }
}

fn default_render_id(enumerator: &IMMDeviceEnumerator) -> String {
    unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|dev| dev.GetId().ok())
            .map(|pwstr| {
                let s = pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                s
            })
            .unwrap_or_default()
    }
}

fn enumerate_render_devices(enumerator: &IMMDeviceEnumerator) -> Vec<AudioOutputDevice> {
    let default_id = default_render_id(enumerator);
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
    else {
        return Vec::new();
    };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut devices = Vec::with_capacity(count as usize);

    for i in 0..count {
        let Ok(dev) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let id = unsafe {
            dev.GetId()
                .ok()
                .map(|pwstr| {
                    let s = pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                    s
                })
                .unwrap_or_default()
        };
        if id.is_empty() {
            continue;
        }
        let (name, is_bluetooth) = resolve_device_friendly_name(&dev, &id);
        let is_default = id == default_id;
        devices.push(AudioOutputDevice {
            id,
            name,
            is_default,
            is_bluetooth,
        });
    }
    devices
}

fn resolve_device_friendly_name(device: &IMMDevice, id_str: &str) -> (String, bool) {
    let store = unsafe { device.OpenPropertyStore(STGM_READ).ok() };
    let name = store
        .and_then(|s| unsafe { s.GetValue(&PKEY_Device_FriendlyName).ok() })
        .and_then(|mut prop| unsafe {
            let alloc = PropVariantToStringAlloc(&prop).ok();
            let _ = PropVariantClear(&mut prop);
            alloc.and_then(|pwstr| {
                if pwstr.is_null() {
                    None
                } else {
                    let out = pwstr.to_string().ok();
                    CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                    out
                }
            })
        })
        .unwrap_or_else(|| "Audio Output".to_string());

    let lower_name = name.to_ascii_lowercase();
    let lower_id = id_str.to_ascii_lowercase();
    let is_bt = lower_id.contains("bth")
        || lower_name.contains("bluetooth")
        || lower_name.contains("airpods")
        || lower_name.contains("buds")
        || lower_name.contains("hands-free")
        || lower_name.contains("headset")
        || lower_name.contains("wh-")
        || lower_name.contains("wf-");

    (name, is_bt)
}
