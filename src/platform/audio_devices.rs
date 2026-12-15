use std::sync::mpsc::Sender;
use std::sync::Mutex;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, PCWSTR, Result};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

#[implement(IMMNotificationClient)]
struct AudioDeviceCallback {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    enumerator: IMMDeviceEnumerator,
    last_device_id: Mutex<String>,
}

impl AudioDeviceCallback {
    fn resolve_device_info(&self, device_id: &PCWSTR) -> Option<(String, bool)> {
        if device_id.is_null() {
            return None;
        }
        let id_str = unsafe { device_id.to_string().ok() }?;
        let device = unsafe { self.enumerator.GetDevice(*device_id).ok() }?;
        let store = unsafe { device.OpenPropertyStore(STGM_READ).ok() }?;
        let mut prop = unsafe { store.GetValue(&PKEY_Device_FriendlyName).ok() }?;
        let name = unsafe {
            let alloc = PropVariantToStringAlloc(&prop).ok();
            let _ = PropVariantClear(&mut prop);
            match alloc {
                Some(pwstr) if !pwstr.is_null() => {
                    let s = pwstr.to_string().ok();
                    CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                    s
                }
                _ => None,
            }
        }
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

        Some((name, is_bt))
    }
}

impl IMMNotificationClient_Impl for AudioDeviceCallback_Impl {
    fn OnDeviceStateChanged(&self, _pwstrdeviceid: &PCWSTR, _dwnewstate: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> Result<()> {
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
        let id_str = unsafe { pwstrdefaultdeviceid.to_string().unwrap_or_default() };
        if id_str.is_empty() {
            return Ok(());
        }
        if let Ok(mut last) = self.last_device_id.lock() {
            if *last == id_str {
                return Ok(());
            }
            *last = id_str;
        }
        if let Some((device_name, is_bluetooth)) = self.resolve_device_info(pwstrdefaultdeviceid) {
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
        let initial_id = unsafe {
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
        };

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
