use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
    HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::System::Variant::VariantToUInt32;
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemObjectSink, IWbemObjectSink_Impl, WbemLocator,
    WBEM_FLAG_BIDIRECTIONAL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE,
};
use windows::core::{implement, w, BSTR, HRESULT, PCWSTR, VARIANT};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

#[implement(IWbemObjectSink)]
struct BrightnessSink {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
}

impl IWbemObjectSink_Impl for BrightnessSink_Impl {
    fn Indicate(
        &self,
        lobjectcount: i32,
        apobjarray: *const Option<IWbemClassObject>,
    ) -> windows::core::Result<()> {
        if lobjectcount <= 0 || apobjarray.is_null() {
            return Ok(());
        }
        let objects = unsafe { std::slice::from_raw_parts(apobjarray, lobjectcount as usize) };
        for maybe_obj in objects {
            let Some(obj) = maybe_obj else {
                continue;
            };
            let mut val = VARIANT::default();
            if unsafe { obj.Get(w!("Brightness"), 0, &mut val, None, None) }.is_ok() {
                if let Ok(level) = unsafe { VariantToUInt32(&val) } {
                    let _ = self
                        .event_tx
                        .send(PlatformEvent::BrightnessChanged(level.min(100) as u8));
                    unsafe {
                        let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
        Ok(())
    }

    fn SetStatus(
        &self,
        _lflags: i32,
        _hresult: HRESULT,
        _strparam: &BSTR,
        _pobjparam: Option<&IWbemClassObject>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

pub struct SystemOsdMonitor {
    battery_notify: Option<HPOWERNOTIFY>,
    acdc_notify: Option<HPOWERNOTIFY>,
    stop_event: HANDLE,
    wmi_thread: Option<JoinHandle<()>>,
}

impl SystemOsdMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> windows::core::Result<Self> {
        let battery_notify = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(hwnd.0),
                &GUID_BATTERY_PERCENTAGE_REMAINING,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
            .ok()
        };
        let acdc_notify = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(hwnd.0),
                &GUID_ACDC_POWER_SOURCE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
            .ok()
        };

        if let Some((percent, charging)) = query_system_power() {
            let _ = event_tx.send(PlatformEvent::PowerStatusChanged { percent, charging });
        }

        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let stop_raw = stop_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;

        let wmi_thread = thread::Builder::new()
            .name("ly-notch-brightness-wmi".to_string())
            .spawn(move || {
                wmi_brightness_worker(
                    HANDLE(stop_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    event_tx,
                );
            })
            .ok();

        Ok(Self {
            battery_notify,
            acdc_notify,
            stop_event,
            wmi_thread,
        })
    }
}

impl Drop for SystemOsdMonitor {
    fn drop(&mut self) {
        unsafe {
            if let Some(h) = self.battery_notify.take() {
                let _ = UnregisterPowerSettingNotification(h);
            }
            if let Some(h) = self.acdc_notify.take() {
                let _ = UnregisterPowerSettingNotification(h);
            }
            let _ = SetEvent(self.stop_event);
        }
        if let Some(handle) = self.wmi_thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop_event);
        }
    }
}

pub fn handle_power_broadcast(wparam: usize, lparam: isize) -> Option<PlatformEvent> {
    if (wparam as u32) != PBT_POWERSETTINGCHANGE || lparam == 0 {
        return None;
    }
    let setting = unsafe { &*(lparam as *const POWERBROADCAST_SETTING) };
    if setting.PowerSetting == GUID_BATTERY_PERCENTAGE_REMAINING
        || setting.PowerSetting == GUID_ACDC_POWER_SOURCE
    {
        let (percent, charging) = query_system_power()?;
        return Some(PlatformEvent::PowerStatusChanged { percent, charging });
    }
    None
}

pub fn query_system_power() -> Option<(u8, bool)> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe {
        GetSystemPowerStatus(&mut status).ok()?;
    }
    if status.BatteryFlag == 128 || status.BatteryLifePercent == 255 {
        return None;
    }
    Some((
        status.BatteryLifePercent.min(100),
        status.ACLineStatus == 1,
    ))
}

fn wmi_brightness_worker(stop_event: HANDLE, hwnd: HWND, event_tx: Sender<PlatformEvent>) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let _ = run_wmi_brightness_subscription(stop_event, hwnd, event_tx);
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn run_wmi_brightness_subscription(
    stop_event: HANDLE,
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
) -> windows::core::Result<()> {
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)? };
    let services = unsafe {
        locator.ConnectServer(
            &BSTR::from(r"root\wmi"),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )?
    };

    unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
    }

    let sink: IWbemObjectSink = BrightnessSink { hwnd, event_tx }.into();
    unsafe {
        services.ExecNotificationQueryAsync(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
            WBEM_FLAG_BIDIRECTIONAL,
            None,
            &sink,
        )?;
    }

    let wait = unsafe { WaitForSingleObject(stop_event, INFINITE) };
    let _ = wait == WAIT_OBJECT_0;
    unsafe {
        let _ = services.CancelAsyncCall(&sink);
    }
    Ok(())
}
