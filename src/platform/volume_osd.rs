use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, AUDIO_VOLUME_NOTIFICATION_DATA, IMMDeviceEnumerator,
    MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, Result};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if pnotify.is_null() {
            return Ok(());
        }
        let data = unsafe { &*pnotify };
        let _ = self.event_tx.send(PlatformEvent::VolumeChanged {
            level: data.fMasterVolume.clamp(0.0, 1.0),
            muted: data.bMuted.as_bool(),
        });
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }
}

pub struct VolumeOsdMonitor {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    enumerator: IMMDeviceEnumerator,
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl VolumeOsdMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> Result<Self> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
        let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None)? };

        let callback: IAudioEndpointVolumeCallback = VolumeCallback {
            hwnd,
            event_tx: event_tx.clone(),
        }
        .into();
        unsafe {
            endpoint.RegisterControlChangeNotify(&callback)?;
            if let Ok(level) = endpoint.GetMasterVolumeLevelScalar() {
                let muted = endpoint.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = event_tx.send(PlatformEvent::VolumeSynced {
                    level: level.clamp(0.0, 1.0),
                    muted,
                });
            }
        }

        Ok(Self {
            hwnd,
            event_tx,
            enumerator,
            endpoint,
            callback,
        })
    }

    pub fn rebind_default_render(&mut self) {
        let Ok(device) = (unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole) })
        else {
            return;
        };
        let Ok(next_ep): Result<IAudioEndpointVolume> = (unsafe { device.Activate(CLSCTX_ALL, None) })
        else {
            return;
        };
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
            if next_ep.RegisterControlChangeNotify(&self.callback).is_ok() {
                self.endpoint = next_ep;
            }
        }
    }

    pub fn adjust_volume_steps(&self, wheel_delta: i16) {
        if wheel_delta == 0 {
            return;
        }
        let Ok(current) = (unsafe { self.endpoint.GetMasterVolumeLevelScalar() }) else {
            return;
        };
        let step = (wheel_delta as f32 / 120.0) * 0.04;
        let next = (current + step).clamp(0.0, 1.0);
        unsafe {
            if wheel_delta > 0 {
                if let Ok(muted) = self.endpoint.GetMute() {
                    if muted.as_bool() {
                        let _ = self.endpoint.SetMute(false, std::ptr::null());
                    }
                }
            }
            let _ = self
                .endpoint
                .SetMasterVolumeLevelScalar(next, std::ptr::null());
            let muted = self
                .endpoint
                .GetMute()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let _ = self
                .event_tx
                .send(PlatformEvent::VolumeChanged { level: next, muted });
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn set_volume_scalar(&self, level: f32) {
        let clamped = level.clamp(0.0, 1.0);
        unsafe {
            if clamped > 0.01 {
                if let Ok(muted) = self.endpoint.GetMute() {
                    if muted.as_bool() {
                        let _ = self.endpoint.SetMute(false, std::ptr::null());
                    }
                }
            }
            let _ = self
                .endpoint
                .SetMasterVolumeLevelScalar(clamped, std::ptr::null());
        }
    }

    pub fn toggle_render_mute(&self) {
        unsafe {
            let currently_muted = self.endpoint.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let next_muted = !currently_muted;
            if self.endpoint.SetMute(next_muted, std::ptr::null()).is_ok() {
                let level = self
                    .endpoint
                    .GetMasterVolumeLevelScalar()
                    .unwrap_or(0.5)
                    .clamp(0.0, 1.0);
                let _ = self
                    .event_tx
                    .send(PlatformEvent::VolumeChanged { level, muted: next_muted });
                let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn toggle_mic_mute(&self) {
        let Ok(device) = (unsafe { self.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) })
        else {
            return;
        };
        let Ok(cap_ep): Result<IAudioEndpointVolume> = (unsafe { device.Activate(CLSCTX_ALL, None) })
        else {
            return;
        };
        unsafe {
            let currently_muted = cap_ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let next_muted = !currently_muted;
            if cap_ep.SetMute(next_muted, std::ptr::null()).is_ok() {
                let _ = self
                    .event_tx
                    .send(PlatformEvent::MicMuteChanged { muted: next_muted });
                let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for VolumeOsdMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}
