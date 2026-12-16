use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IApplicationActivationManager, ShellExecuteW, AO_NONE,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{w, PCWSTR};

use crate::core::events::PlatformEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationAccessState {
    NotEnabled,
    Allowed,
    Denied,
    NoPackageIdentity,
}

impl NotificationAccessState {
    pub fn tray_hint(self) -> Option<&'static str> {
        match self {
            Self::Denied => Some("Enable Notifications (Settings)..."),
            Self::NoPackageIdentity => Some("Enable Notifications (Run setup-dev-identity.ps1)..."),
            Self::NotEnabled | Self::Allowed => None,
        }
    }
}

#[cfg(feature = "notifications-winrt")]
mod winrt_impl {
    use std::collections::HashSet;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    use windows::Foundation::{EventRegistrationToken, Size, TypedEventHandler};
    use windows::Storage::Streams::{DataReader, InputStreamOptions};
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::{
        KnownNotificationBindings, NotificationKinds, UserNotification,
        UserNotificationChangedEventArgs, UserNotificationChangedKind,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

    use super::NotificationAccessState;
    use crate::core::events::{NotificationPill, PlatformEvent};
    use crate::platform::window::WM_APP_WAKE;

    pub struct NotificationMonitor {
        listener: UserNotificationListener,
        token: EventRegistrationToken,
    }

    fn read_app_logo_bytes(item: &UserNotification) -> Option<Vec<u8>> {
        let info = item.AppInfo().ok()?;
        let disp = info.DisplayInfo().ok()?;
        let logo = disp
            .GetLogo(Size {
                Width: 48.0,
                Height: 48.0,
            })
            .ok()?;
        let stream = logo.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()?.min(131_072) as u32;
        if size == 0 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        let _ = reader.SetInputStreamOptions(InputStreamOptions::Partial);
        let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
        if loaded == 0 {
            return None;
        }
        let mut buf = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut buf).ok()?;
        Some(buf)
    }

    impl NotificationMonitor {
        pub fn start(
            hwnd: HWND,
            event_tx: Sender<PlatformEvent>,
        ) -> (Option<Self>, NotificationAccessState) {
            let Ok(listener) = UserNotificationListener::Current() else {
                eprintln!(
                    "ly-notch: UserNotificationListener unavailable (missing sparse package identity)."
                );
                return (None, NotificationAccessState::NoPackageIdentity);
            };
            let status = match listener.RequestAccessAsync().and_then(|op| op.get()) {
                Ok(st) => st,
                Err(_) => {
                    eprintln!("ly-notch: RequestAccessAsync failed for UserNotificationListener.");
                    return (None, NotificationAccessState::NoPackageIdentity);
                }
            };
            if status != UserNotificationListenerAccessStatus::Allowed {
                eprintln!(
                    "ly-notch: Windows notification access denied ({status:?}). Grant access in Settings -> Privacy & security -> Notifications."
                );
                return (None, NotificationAccessState::Denied);
            }

            let seen_ids: Arc<Mutex<HashSet<u32>>> = Arc::new(Mutex::new(HashSet::new()));
            if let Ok(existing) = listener
                .GetNotificationsAsync(NotificationKinds::Toast)
                .and_then(|op| op.get())
            {
                if let Ok(mut guard) = seen_ids.lock() {
                    for item in existing {
                        if let Ok(id) = item.Id() {
                            guard.insert(id);
                        }
                    }
                }
            }

            let seen_clone = Arc::clone(&seen_ids);
            let hwnd_raw = hwnd.0 as usize;
            let handler = TypedEventHandler::<
                UserNotificationListener,
                UserNotificationChangedEventArgs,
            >::new(move |sender, args| {
                let Some(listener) = sender.as_ref() else {
                    return Ok(());
                };
                let Some(args) = args.as_ref() else {
                    return Ok(());
                };
                let target_id = args.UserNotificationId().unwrap_or(0);
                let kind = args
                    .ChangeKind()
                    .unwrap_or(UserNotificationChangedKind::Added);

                if kind == UserNotificationChangedKind::Removed {
                    if let Ok(mut guard) = seen_clone.lock() {
                        guard.remove(&target_id);
                    }
                    let _ = event_tx.send(PlatformEvent::NotificationRemoved(target_id));
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut std::ffi::c_void),
                            WM_APP_WAKE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return Ok(());
                }

                if target_id == 0 {
                    return Ok(());
                }
                if let Ok(mut guard) = seen_clone.lock() {
                    if !guard.insert(target_id) {
                        return Ok(());
                    }
                    if guard.len() > 256 {
                        guard.clear();
                        guard.insert(target_id);
                    }
                }

                if let Ok(list) = listener
                    .GetNotificationsAsync(NotificationKinds::Toast)
                    .and_then(|op| op.get())
                {
                    for item in list {
                        if item.Id().unwrap_or(0) == target_id {
                            let app = item
                                .AppInfo()
                                .and_then(|info| info.DisplayInfo())
                                .and_then(|d| d.DisplayName())
                                .map(|s| s.to_string())
                                .unwrap_or_else(|_| "Windows".to_string());
                            let aumid = item
                                .AppInfo()
                                .and_then(|info| info.AppUserModelId())
                                .map(|s| s.to_string())
                                .unwrap_or_default();
                            let icon_bytes = read_app_logo_bytes(&item);

                            let mut title = String::new();
                            let mut body = String::new();
                            if let Ok(notif) = item.Notification() {
                                if let Ok(visual) = notif.Visual() {
                                    if let Ok(template) = KnownNotificationBindings::ToastGeneric()
                                    {
                                        if let Ok(binding) = visual.GetBinding(&template) {
                                            if let Ok(texts) = binding.GetTextElements() {
                                                let count = texts.Size().unwrap_or(0);
                                                if count > 0 {
                                                    if let Ok(t0) = texts.GetAt(0) {
                                                        title = t0
                                                            .Text()
                                                            .map(|s| s.to_string())
                                                            .unwrap_or_default();
                                                    }
                                                }
                                                if count > 1 {
                                                    let mut parts = Vec::new();
                                                    for i in 1..count.min(4) {
                                                        if let Ok(ti) = texts.GetAt(i) {
                                                            if let Ok(s) = ti.Text() {
                                                                let st = s.to_string();
                                                                if !st.trim().is_empty() {
                                                                    parts.push(st);
                                                                }
                                                            }
                                                        }
                                                    }
                                                    body = parts.join(" · ");
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if title.is_empty() {
                                title = app.clone();
                            }

                            let _ = event_tx.send(PlatformEvent::NotificationReceived(
                                NotificationPill {
                                    id: target_id,
                                    aumid,
                                    app,
                                    title,
                                    body,
                                    icon_bytes,
                                },
                            ));
                            unsafe {
                                let _ = PostMessageW(
                                    HWND(hwnd_raw as *mut std::ffi::c_void),
                                    WM_APP_WAKE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            break;
                        }
                    }
                }
                Ok(())
            });

            let Ok(token) = listener.NotificationChanged(&handler) else {
                return (None, NotificationAccessState::Denied);
            };
            (
                Some(Self { listener, token }),
                NotificationAccessState::Allowed,
            )
        }

        pub fn remove_notification(&self, id: u32) {
            if id != 0 {
                let _ = self.listener.RemoveNotification(id);
            }
        }
    }

    impl Drop for NotificationMonitor {
        fn drop(&mut self) {
            let _ = self.listener.RemoveNotificationChanged(self.token);
        }
    }
}

#[cfg(not(feature = "notifications-winrt"))]
mod noop_impl {
    use std::sync::mpsc::Sender;
    use windows::Win32::Foundation::HWND;

    use super::NotificationAccessState;
    use crate::core::events::PlatformEvent;

    pub struct NotificationMonitor;

    impl NotificationMonitor {
        pub fn start(
            _hwnd: HWND,
            _event_tx: Sender<PlatformEvent>,
        ) -> (Option<Self>, NotificationAccessState) {
            (None, NotificationAccessState::NoPackageIdentity)
        }

        pub fn remove_notification(&self, _id: u32) {}
    }
}

#[cfg(feature = "notifications-winrt")]
pub use winrt_impl::NotificationMonitor;

#[cfg(not(feature = "notifications-winrt"))]
pub use noop_impl::NotificationMonitor;

pub fn activate_notification_app(aumid: &str) {
    if aumid.is_empty() {
        return;
    }
    let wide: Vec<u16> = std::ffi::OsStr::new(aumid)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    if let Ok(mgr) =
        unsafe { CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
    {
        let _ = unsafe { mgr.ActivateApplication(PCWSTR(wide.as_ptr()), None, AO_NONE) };
    }
}

pub fn open_windows_notification_settings() {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:notifications"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

#[allow(dead_code)]
fn _assert_signature(_hwnd: HWND, _tx: Sender<PlatformEvent>, _v: *mut c_void) {}
