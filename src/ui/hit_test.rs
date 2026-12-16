use crate::core::events::UiAction;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    pub fn normalized_x(&self, px: f32) -> f32 {
        if self.width <= 0.0 {
            return 0.0;
        }
        ((px - self.x) / self.width).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlId {
    DetachedBubble,
    CardTab(crate::core::events::CardKind),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeekBar,
    MediaSessionSwitch,
    TimerToggle,
    TimerReset,
    TimerAddMinute,
    TimerModeToggle,
    TimerPreset(u32),
    TimerDismissAlert,
    TodoAddBtn,
    TodoCheck(usize),
    TodoDelete(usize),
    TodoAlertDone(u64),
    TodoAlertSnooze(u64),
    ShelfClear,
    ShelfAutoCaptureToggle,
    ShelfChip(usize),
    ShelfRemove(usize),
    ActivityDismiss,
    NotificationDismiss,
    NotificationBody,
    AudioMuteToggle,
    AudioVolumeSlider,
    AudioDevice(usize),
    AudioOpenWinMixer,
    AppMute(u32),
    AppVolumeSlider(u32),
    AppRoutePill(u32),
    LinkTile(usize),
    LinkDelete(usize),
    LinkAdd,
    MicPrivacyDot,
    CalendarPrev,
    CalendarNext,
    WeatherRefresh,
    DashboardStatusCycle,
    QuickShelfHeader,
    QuickShelfTile(usize),
    QuickLinkTile(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollTarget {
    TimerMinutes,
    TodoList,
    AppVolumeRow { pid: u32, cur_pct: u8 },
    AppMixerList,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Default,
    Pointer,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitRegion {
    pub id: ControlId,
    pub rect: RectF,
    pub cursor: CursorKind,
    pub action: UiAction,
    pub draggable: bool,
    pub slider: bool,
}

#[derive(Debug)]
pub struct HitRegistry {
    regions: Vec<HitRegion>,
    scroll_zones: Vec<(RectF, ScrollTarget)>,
    recording: bool,
    pub hovered: Option<ControlId>,
    pub pressed: Option<ControlId>,
    pub captured: Option<ControlId>,
}

impl Default for HitRegistry {
    fn default() -> Self {
        Self {
            regions: Vec::new(),
            scroll_zones: Vec::new(),
            recording: true,
            hovered: None,
            pressed: None,
            captured: None,
        }
    }
}

impl HitRegistry {
    pub fn clear(&mut self) {
        self.regions.clear();
        self.scroll_zones.clear();
        self.recording = true;
    }

    pub fn set_recording(&mut self, enabled: bool) {
        self.recording = enabled;
    }

    pub fn push(&mut self, region: HitRegion) {
        if self.recording {
            self.regions.push(region);
        }
    }

    pub fn push_scroll_zone(&mut self, rect: RectF, target: ScrollTarget) {
        if self.recording {
            self.scroll_zones.push((rect, target));
        }
    }

    pub fn hit_test_scroll(&self, x: f32, y: f32) -> Option<ScrollTarget> {
        self.scroll_zones
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, t)| *t)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<&HitRegion> {
        self.regions.iter().rev().find(|r| r.rect.contains(x, y))
    }

    pub fn find(&self, id: ControlId) -> Option<&HitRegion> {
        self.regions.iter().rev().find(|r| r.id == id)
    }

    pub fn active_cursor(&self) -> CursorKind {
        self.hovered
            .and_then(|id| self.find(id))
            .map(|r| r.cursor)
            .unwrap_or(CursorKind::Default)
    }

    pub fn on_pointer_move(&mut self, x: f32, y: f32) -> (CursorKind, Option<UiAction>, bool) {
        let next_hover = self.hit_test(x, y).map(|r| r.id);
        let dirty = next_hover != self.hovered;
        self.hovered = next_hover;

        let scrub_action = self.captured.and_then(|cap_id| {
            self.find(cap_id).and_then(|region| match region.id {
                ControlId::MediaSeekBar => Some(UiAction::MediaSeekRatio(region.rect.normalized_x(x))),
                ControlId::AudioVolumeSlider => {
                    Some(UiAction::VolumeSetLevel(region.rect.normalized_x(x)))
                }
                ControlId::AppVolumeSlider(pid) => Some(UiAction::AppVolumeSet {
                    pid,
                    level: region.rect.normalized_x(x),
                }),
                _ => None,
            })
        });

        (self.active_cursor(), scrub_action, dirty)
    }

    pub fn on_pointer_down(&mut self, x: f32, y: f32) -> (Option<HitRegion>, bool) {
        let hit = self.hit_test(x, y).copied();
        let next_pressed = hit.map(|r| r.id);
        let dirty = next_pressed != self.pressed || hit.map(|r| r.id) != self.hovered;
        self.hovered = next_pressed;
        self.pressed = next_pressed;
        self.captured = hit.filter(|r| r.slider).map(|r| r.id);
        (hit, dirty)
    }

    pub fn on_pointer_up(&mut self, x: f32, y: f32) -> (Option<UiAction>, bool) {
        let was_pressed = self.pressed.take();
        let was_captured = self.captured.take();
        let next_hover = self.hit_test(x, y).map(|r| r.id);
        let dirty = was_pressed.is_some() || next_hover != self.hovered;
        self.hovered = next_hover;

        if let Some(cap_id) = was_captured {
            if let Some(region) = self.find(cap_id) {
                match region.id {
                    ControlId::MediaSeekBar => {
                        return (
                            Some(UiAction::MediaSeekRatio(region.rect.normalized_x(x))),
                            dirty,
                        );
                    }
                    ControlId::AudioVolumeSlider => {
                        return (
                            Some(UiAction::VolumeSetLevel(region.rect.normalized_x(x))),
                            dirty,
                        );
                    }
                    ControlId::AppVolumeSlider(pid) => {
                        return (
                            Some(UiAction::AppVolumeSet {
                                pid,
                                level: region.rect.normalized_x(x),
                            }),
                            dirty,
                        );
                    }
                    _ => {}
                }
            }
        }

        let action = match (was_pressed, next_hover) {
            (Some(pressed_id), Some(hover_id)) if pressed_id == hover_id => {
                self.find(hover_id).map(|r| r.action)
            }
            _ => None,
        };

        (action, dirty)
    }

    pub fn cancel_interaction(&mut self) -> bool {
        let dirty =
            self.hovered.is_some() || self.pressed.is_some() || self.captured.is_some();
        self.hovered = None;
        self.pressed = None;
        self.captured = None;
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::events::CardKind;

    fn sample_registry() -> HitRegistry {
        let mut reg = HitRegistry::default();
        reg.push(HitRegion {
            id: ControlId::TimerToggle,
            rect: RectF::new(10.0, 20.0, 60.0, 24.0),
            cursor: CursorKind::Pointer,
            action: UiAction::TimerToggle,
            draggable: false,
            slider: false,
        });
        reg.push(HitRegion {
            id: ControlId::MediaSeekBar,
            rect: RectF::new(80.0, 20.0, 100.0, 12.0),
            cursor: CursorKind::Pointer,
            action: UiAction::MediaSeekRatio(0.0),
            draggable: false,
            slider: true,
        });
        reg.push(HitRegion {
            id: ControlId::CardTab(CardKind::Timer),
            rect: RectF::new(10.0, 2.0, 48.0, 14.0),
            cursor: CursorKind::Pointer,
            action: UiAction::SelectCard(CardKind::Timer),
            draggable: false,
            slider: false,
        });
        reg
    }

    #[test]
    fn button_click_requires_release_on_same_control() {
        let mut reg = sample_registry();
        let (hit, dirty) = reg.on_pointer_down(25.0, 30.0);
        assert!(dirty);
        assert_eq!(hit.unwrap().id, ControlId::TimerToggle);

        let (action, _) = reg.on_pointer_up(30.0, 32.0);
        assert_eq!(action, Some(UiAction::TimerToggle));

        // Press inside button, release outside -> cancelled
        let _ = reg.on_pointer_down(25.0, 30.0);
        let (cancelled, _) = reg.on_pointer_up(250.0, 30.0);
        assert_eq!(cancelled, None);
    }

    #[test]
    fn slider_capture_scrubs_ratio_even_outside_bounds() {
        let mut reg = sample_registry();
        let _ = reg.on_pointer_down(100.0, 24.0);
        let (_, scrub, _) = reg.on_pointer_move(130.0, 60.0);
        assert_eq!(scrub, Some(UiAction::MediaSeekRatio(0.5)));

        let (release_action, _) = reg.on_pointer_up(220.0, 80.0);
        assert_eq!(release_action, Some(UiAction::MediaSeekRatio(1.0)));
    }
}
