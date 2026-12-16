use std::collections::VecDeque;

use crate::core::events::NotificationPill;
use crate::core::state::SystemOsdKind;
use crate::core::theme::RgbaColor;

const MAX_QUEUED_POPUPS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PopupPriority {
    /// P1: Timer alarm or urgent attention call/alert.
    #[allow(dead_code)]
    Urgent = 1,
    /// P2: Privacy sensors ("Microphone in use") & hardware banners (Battery, Bluetooth, Volume OSD).
    HardwarePrivacy = 2,
    /// P3: Windows toast notifications & live IPC attention banners.
    Notification = 3,
    /// P4: Shelf saved confirmation toast (strict <= 3000ms).
    ShelfToast = 4,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransientAlert {
    SystemOsd(SystemOsdKind),
    Notification(NotificationPill),
    DeviceBanner {
        title: String,
        subtitle: String,
        accent: RgbaColor,
    },
    PrivacyBanner {
        title: String,
        app: String,
        is_camera: bool,
        accent: RgbaColor,
    },
}

impl TransientAlert {
    pub fn priority(&self) -> PopupPriority {
        match self {
            Self::SystemOsd(SystemOsdKind::ShelfSaved { .. }) => PopupPriority::ShelfToast,
            Self::SystemOsd(_) | Self::DeviceBanner { .. } | Self::PrivacyBanner { .. } => {
                PopupPriority::HardwarePrivacy
            }
            Self::Notification(_) => PopupPriority::Notification,
        }
    }

    pub fn duration_ms(&self) -> u32 {
        match self {
            Self::SystemOsd(SystemOsdKind::ShelfSaved { .. }) => 3000,
            Self::SystemOsd(SystemOsdKind::Battery { .. }) => 3000,
            Self::SystemOsd(_) => 2200,
            Self::PrivacyBanner { .. } => 3000,
            Self::Notification(_) => 4000,
            Self::DeviceBanner { .. } => 3000,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PopupQueue {
    pub active: Option<TransientAlert>,
    pub queued: VecDeque<TransientAlert>,
}

impl PopupQueue {
    pub fn push(&mut self, alert: TransientAlert) -> Option<u32> {
        let dur = alert.duration_ms();
        let incoming_prio = alert.priority();

        if let Some(current) = self.active.take() {
            // Coalesce matching transient OSD or Privacy updates in place.
            match (&current, &alert) {
                (
                    TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { .. }),
                    TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { .. }),
                )
                | (TransientAlert::SystemOsd(_), TransientAlert::SystemOsd(_))
                    if current.priority() == incoming_prio =>
                {
                    self.active = Some(alert);
                    return Some(dur);
                }
                (TransientAlert::PrivacyBanner { .. }, TransientAlert::PrivacyBanner { .. }) => {
                    self.active = Some(alert);
                    return Some(dur);
                }
                _ => {}
            }

            if incoming_prio < current.priority() {
                // Strictly higher priority interrupts immediately; preserve interrupted popup in priority order.
                self.insert_sorted(current);
                self.active = Some(alert);
                return Some(dur);
            }

            self.active = Some(current);
            if matches!(alert, TransientAlert::SystemOsd(_)) {
                if let Some(existing) = self
                    .queued
                    .iter_mut()
                    .find(|a| matches!(a, TransientAlert::SystemOsd(_)) && a.priority() == incoming_prio)
                {
                    *existing = alert;
                    return None;
                }
            }
            self.insert_sorted(alert);
            None
        } else {
            self.active = Some(alert);
            Some(dur)
        }
    }

    pub fn advance(&mut self) -> Option<u32> {
        if let Some(next) = self.queued.pop_front() {
            let dur = next.duration_ms();
            self.active = Some(next);
            Some(dur)
        } else {
            self.active = None;
            None
        }
    }

    pub fn remove_notification(&mut self, id: u32) -> Option<Option<u32>> {
        self.queued
            .retain(|a| !matches!(a, TransientAlert::Notification(n) if n.id == id));
        if matches!(self.active, Some(TransientAlert::Notification(ref n)) if n.id == id) {
            Some(self.advance())
        } else {
            None
        }
    }

    pub fn retain<F: FnMut(&TransientAlert) -> bool>(&mut self, mut pred: F) {
        if let Some(ref act) = self.active {
            if !pred(act) {
                self.active = None;
            }
        }
        self.queued.retain(|a| pred(a));
        if self.active.is_none() {
            let _ = self.advance();
        }
    }

    fn insert_sorted(&mut self, alert: TransientAlert) {
        let prio = alert.priority();
        if self.queued.len() >= MAX_QUEUED_POPUPS {
            // Drop lowest priority trailing item if full.
            if let Some(back) = self.queued.back() {
                if back.priority() > prio {
                    self.queued.pop_back();
                } else {
                    return;
                }
            }
        }
        let pos = self
            .queued
            .iter()
            .position(|item| item.priority() > prio)
            .unwrap_or(self.queued.len());
        self.queued.insert(pos, alert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn higher_priority_privacy_preempts_shelf_toast_and_restores_on_advance() {
        let mut q = PopupQueue::default();
        assert_eq!(
            q.push(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { count: 1 })),
            Some(3000)
        );
        // P2 preempts P4 immediately
        assert_eq!(
            q.push(TransientAlert::PrivacyBanner {
                title: "Microphone in use".into(),
                app: "Discord".into(),
                is_camera: false,
                accent: RgbaColor::from_rgb_u8(0xF9, 0x73, 0x16),
            }),
            Some(3000)
        );
        assert!(matches!(q.active, Some(TransientAlert::PrivacyBanner { .. })));
        assert_eq!(q.queued.len(), 1);

        // Advancing restores ShelfSaved toast
        assert_eq!(q.advance(), Some(3000));
        assert!(matches!(
            q.active,
            Some(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { count: 1 }))
        ));
    }

    #[test]
    fn queued_items_stay_ordered_by_priority() {
        let mut q = PopupQueue::default();
        q.push(TransientAlert::PrivacyBanner {
            title: "Microphone in use".into(),
            app: "Chrome".into(),
            is_camera: false,
            accent: RgbaColor::from_rgb_u8(0xF9, 0x73, 0x16),
        });
        assert!(q
            .push(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { count: 1 }))
            .is_none());
        assert!(q
            .push(TransientAlert::Notification(NotificationPill {
                id: 1,
                aumid: "App".into(),
                app: "Mail".into(),
                title: "Hi".into(),
                body: "Body".into(),
            }))
            .is_none());

        assert_eq!(q.advance(), Some(4000));
        assert!(matches!(q.active, Some(TransientAlert::Notification(_))));
        assert_eq!(q.advance(), Some(3000));
        assert!(matches!(
            q.active,
            Some(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { .. }))
        ));
    }
}
