use std::sync::mpsc::Sender;

use windows::Win32::Foundation::HWND;

use crate::core::events::PlatformEvent;

#[cfg(feature = "notifications-winrt")]
mod winrt_impl {
    use std::sync::mpsc::Sender;

    use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::{
        KnownNotificationBindings, NotificationKinds, UserNotificationChangedEventArgs,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

    use crate::core::events::{NotificationPill, PlatformEvent};
    use crate::platform::window::WM_APP_WAKE;

    pub struct NotificationMonitor {
        listener: UserNotificationListener,
        token: EventRegistrationToken,
    }

    impl NotificationMonitor {
        pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> Option<Self> {
            let listener = UserNotificationListener::Current().ok()?;
            let status = listener.RequestAccessAsync().ok()?.get().ok()?;
            if status != UserNotificationListenerAccessStatus::Allowed {
                return None;
            }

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
                if let Ok(list) = listener.GetNotificationsAsync(NotificationKinds::Toast).and_then(|op| op.get()) {
                    let target_id = args.UserNotificationId().unwrap_or(0);
                    for item in list {
                        if item.Id().unwrap_or(0) == target_id {
                            let app = item
                                .AppInfo()
                                .and_then(|info| info.DisplayInfo())
                                .and_then(|d| d.DisplayName())
                                .map(|s| s.to_string())
                                .unwrap_or_else(|_| "Windows".to_string());

                            let mut title = String::new();
                            let mut body = String::new();
                            if let Ok(notif) = item.Notification() {
                                if let Ok(visual) = notif.Visual() {
                                    if let Ok(template) = KnownNotificationBindings::ToastGeneric() {
                                        if let Ok(binding) = visual.GetBinding(&template) {
                                            if let Ok(texts) = binding.GetTextElements() {
                                                if let Ok(t0) = texts.GetAt(0) {
                                                    title = t0.Text().map(|s| s.to_string()).unwrap_or_default();
                                                }
                                                if let Ok(t1) = texts.GetAt(1) {
                                                    body = t1.Text().map(|s| s.to_string()).unwrap_or_default();
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            let _ = event_tx.send(PlatformEvent::NotificationReceived(
                                NotificationPill { app, title, body },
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

            let token = listener.NotificationChanged(&handler).ok()?;
            Some(Self { listener, token })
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
    use crate::core::events::PlatformEvent;

    pub struct NotificationMonitor;

    impl NotificationMonitor {
        pub fn start(_hwnd: HWND, _event_tx: Sender<PlatformEvent>) -> Option<Self> {
            None
        }
    }
}

#[cfg(feature = "notifications-winrt")]
pub use winrt_impl::NotificationMonitor;

#[cfg(not(feature = "notifications-winrt"))]
pub use noop_impl::NotificationMonitor;

#[allow(dead_code)]
fn _assert_signature(_hwnd: HWND, _tx: Sender<PlatformEvent>) {}
