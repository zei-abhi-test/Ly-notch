use std::collections::BTreeMap;
use std::time::Instant;

use crate::core::activities::{
    ActivityQueue, ActivityStatus, LiveActivityPayload, ScriptOutputPayload,
};
use crate::core::config::{parse_hex_color, NotchConfig};
use crate::core::events::{
    CardKind, MediaControlAction, MediaTrack, NotificationPill, PlatformCommand, PlatformEvent,
    PlaybackState, UiAction,
};
use crate::core::shelf::FileShelf;
use crate::core::timer::{FocusTimer, TimerMode, TimerStatus};

pub const VISUALIZER_BARS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbaColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaColor {
    pub const fn from_rgb_u8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeConfig {
    pub background: RgbaColor,
    pub surface: RgbaColor,
    pub text: RgbaColor,
    pub accent: RgbaColor,
    pub corner_radius_idle: f32,
    pub corner_radius_expanded: f32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            background: RgbaColor::from_rgb_u8(0x09, 0x09, 0x0B),
            surface: RgbaColor::from_rgb_u8(0x18, 0x18, 0x1B),
            text: RgbaColor::from_rgb_u8(0xFA, 0xFA, 0xFA),
            accent: RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
            corner_radius_idle: 16.0,
            corner_radius_expanded: 28.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillTarget {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub content_opacity: f32,
    pub offset_x: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaState {
    pub track: Option<MediaTrack>,
    pub playback: PlaybackState,
    pub art_revision: u64,
    pub position_ratio: f32,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            track: None,
            playback: PlaybackState::Stopped,
            art_revision: 0,
            position_ratio: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SystemOsdKind {
    Volume { level: f32, muted: bool },
    Brightness { percent: u8 },
    CapsLock { enabled: bool },
    Battery { percent: u8, charging: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemOsdState {
    pub active: bool,
    pub kind: SystemOsdKind,
}

impl Default for SystemOsdState {
    fn default() -> Self {
        Self {
            active: false,
            kind: SystemOsdKind::Volume {
                level: 0.0,
                muted: false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryState {
    pub known: bool,
    pub percent: u8,
    pub charging: bool,
}

impl Default for BatteryState {
    fn default() -> Self {
        Self {
            known: false,
            percent: 100,
            charging: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PrivacyState {
    pub camera_active: bool,
    pub mic_active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivitySnapshot {
    pub app: String,
    pub title: String,
    pub subtitle: String,
    pub status: ActivityStatus,
    pub progress: Option<f32>,
    pub accent: Option<RgbaColor>,
    pub total_active: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScriptPillSnapshot {
    pub id: String,
    pub icon: String,
    pub text: String,
    pub progress: Option<f32>,
    pub urgent: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimerSnapshot {
    pub mode: TimerMode,
    pub status: TimerStatus,
    pub alert_active: bool,
    pub progress: f32,
    pub formatted: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShelfSnapshot {
    pub labels: Vec<String>,
    pub drag_hovering: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiSnapshot {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub content_opacity: f32,
    pub offset_x: f32,
    pub hovered: bool,
    pub active_card: CardKind,
    pub available_cards: Vec<CardKind>,
    pub title: String,
    pub artist: String,
    pub playback: PlaybackState,
    pub has_track: bool,
    pub art_revision: u64,
    pub media_position_ratio: f32,
    pub bars: [f32; VISUALIZER_BARS],
    pub osd: SystemOsdState,
    pub battery: BatteryState,
    pub privacy: PrivacyState,
    pub activity: Option<ActivitySnapshot>,
    pub script_pill: Option<ScriptPillSnapshot>,
    pub timer: TimerSnapshot,
    pub shelf: ShelfSnapshot,
    pub notification: Option<NotificationPill>,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        let default_timer = FocusTimer::default();
        Self {
            width: 148.0,
            height: 32.0,
            corner_radius: 16.0,
            content_opacity: 0.0,
            offset_x: 0.0,
            hovered: false,
            active_card: CardKind::Timer,
            available_cards: vec![CardKind::Timer],
            title: String::new(),
            artist: String::new(),
            playback: PlaybackState::Stopped,
            has_track: false,
            art_revision: 0,
            media_position_ratio: 0.0,
            bars: [0.0; VISUALIZER_BARS],
            osd: SystemOsdState::default(),
            battery: BatteryState::default(),
            privacy: PrivacyState::default(),
            activity: None,
            script_pill: None,
            timer: TimerSnapshot {
                mode: default_timer.mode,
                status: default_timer.status,
                alert_active: default_timer.alert_active,
                progress: 0.0,
                formatted: default_timer.formatted(),
            },
            shelf: ShelfSnapshot::default(),
            notification: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateEffects {
    pub targets_changed: bool,
    pub visibility_changed: bool,
    pub visible: bool,
}

pub const CANVAS_MAX_WIDTH: f32 = 440.0;
pub const CANVAS_MAX_HEIGHT: f32 = 160.0;
pub const TOP_PADDING: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct NotchCore {
    pub hovered: bool,
    pub hidden_fullscreen: bool,
    pub dpi_scale: f32,
    pub should_exit: bool,
    pub config: NotchConfig,
    pub theme: ThemeConfig,
    pub media: MediaState,
    pub osd: SystemOsdState,
    pub battery: BatteryState,
    pub privacy: PrivacyState,
    pub activities: ActivityQueue,
    pub scripts: BTreeMap<String, ScriptOutputPayload>,
    pub timer: FocusTimer,
    pub shelf: FileShelf,
    pub notification: Option<NotificationPill>,
    pub active_card: Option<CardKind>,
}

impl Default for NotchCore {
    fn default() -> Self {
        let config = NotchConfig::default();
        let theme = config.theme.to_theme_config();
        Self {
            hovered: false,
            hidden_fullscreen: false,
            dpi_scale: 1.0,
            should_exit: false,
            config,
            theme,
            media: MediaState::default(),
            osd: SystemOsdState::default(),
            battery: BatteryState::default(),
            privacy: PrivacyState::default(),
            activities: ActivityQueue::default(),
            scripts: BTreeMap::new(),
            timer: FocusTimer::default(),
            shelf: FileShelf::default(),
            notification: None,
            active_card: None,
        }
    }
}

impl NotchCore {
    pub fn available_cards(&self) -> Vec<CardKind> {
        let mut cards = Vec::new();
        if self.config.modules.media
            && (self.media.track.is_some() || self.media.playback != PlaybackState::Stopped)
        {
            cards.push(CardKind::Media);
        }
        if self.config.modules.timer {
            cards.push(CardKind::Timer);
        }
        if self.config.modules.ipc && !self.activities.is_empty() {
            cards.push(CardKind::Activity);
        }
        if self.config.modules.file_shelf && (!self.shelf.is_empty() || self.shelf.drag_hovering) {
            cards.push(CardKind::Shelf);
        }
        if cards.is_empty() {
            cards.push(CardKind::Timer);
        }
        cards
    }

    pub fn resolved_card(&self) -> CardKind {
        let cards = self.available_cards();
        if self.shelf.drag_hovering && cards.contains(&CardKind::Shelf) {
            return CardKind::Shelf;
        }
        if self.timer.alert_active && cards.contains(&CardKind::Timer) {
            return CardKind::Timer;
        }
        if let Some(selected) = self.active_card {
            if cards.contains(&selected) {
                return selected;
            }
        }
        if cards.contains(&CardKind::Activity) {
            CardKind::Activity
        } else if cards.contains(&CardKind::Media) {
            CardKind::Media
        } else if cards.contains(&CardKind::Shelf) {
            CardKind::Shelf
        } else {
            cards[0]
        }
    }

    pub fn target(&self) -> PillTarget {
        if !self.is_visible() {
            return PillTarget {
                width: 148.0,
                height: 32.0,
                corner_radius: self.theme.corner_radius_idle,
                content_opacity: 0.0,
                offset_x: 0.0,
            };
        }

        if self.hovered || self.shelf.drag_hovering {
            PillTarget {
                width: 380.0,
                height: 118.0,
                corner_radius: self.theme.corner_radius_expanded,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.timer.alert_active {
            PillTarget {
                width: 280.0,
                height: 44.0,
                corner_radius: 22.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.osd.active {
            PillTarget {
                width: 232.0,
                height: 38.0,
                corner_radius: 19.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.notification.is_some() {
            PillTarget {
                width: 310.0,
                height: 54.0,
                corner_radius: 24.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.activities.active_primary().is_some() {
            PillTarget {
                width: 268.0,
                height: 44.0,
                corner_radius: 22.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.timer.is_visible_badge() {
            PillTarget {
                width: 204.0,
                height: 34.0,
                corner_radius: 17.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.active_script_pill().is_some() {
            PillTarget {
                width: 220.0,
                height: 34.0,
                corner_radius: 17.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else {
            let mut extra_w = 0.0;
            if self.media.playback == PlaybackState::Playing {
                extra_w += 28.0;
            }
            if self.privacy.camera_active || self.privacy.mic_active {
                extra_w += 16.0;
            }
            if !self.shelf.is_empty() {
                extra_w += 24.0;
            }
            PillTarget {
                width: 148.0 + extra_w,
                height: 32.0,
                corner_radius: self.theme.corner_radius_idle,
                content_opacity: 0.0,
                offset_x: 0.0,
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        !(self.hidden_fullscreen && self.config.general.hide_in_fullscreen)
    }

    pub fn apply_fullscreen(&mut self, fullscreen: bool) -> StateEffects {
        let before = self.is_visible();
        self.hidden_fullscreen = fullscreen;
        let after = self.is_visible();

        let mut targets_changed = false;
        if !after && self.hovered {
            self.hovered = false;
            targets_changed = true;
        }

        StateEffects {
            targets_changed,
            visibility_changed: before != after,
            visible: after,
        }
    }

    pub fn apply_hover(&mut self, hovered: bool) -> StateEffects {
        if !self.is_visible() {
            return StateEffects {
                targets_changed: false,
                visibility_changed: false,
                visible: false,
            };
        }

        let changed = self.hovered != hovered;
        self.hovered = hovered;
        StateEffects {
            targets_changed: changed,
            visibility_changed: false,
            visible: true,
        }
    }

    pub fn handle_action(&mut self, action: UiAction, now: Instant) -> Vec<PlatformCommand> {
        let mut cmds = Vec::new();
        match action {
            UiAction::SelectCard(card) => {
                self.active_card = Some(card);
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::MediaPrev => {
                cmds.push(PlatformCommand::SmtcControl(MediaControlAction::Previous));
            }
            UiAction::MediaPlayPause => {
                cmds.push(PlatformCommand::SmtcControl(
                    MediaControlAction::TogglePlayPause,
                ));
            }
            UiAction::MediaNext => {
                cmds.push(PlatformCommand::SmtcControl(MediaControlAction::Next));
            }
            UiAction::MediaSeekRatio(ratio) => {
                self.media.position_ratio = ratio.clamp(0.0, 1.0);
                cmds.push(PlatformCommand::SmtcSeekRatio(self.media.position_ratio));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerToggle => {
                self.timer.toggle_start_pause(now);
                self.active_card = Some(CardKind::Timer);
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerReset => {
                self.timer.reset();
                self.active_card = Some(CardKind::Timer);
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerAddMinute => {
                self.timer.add_minute(now);
                self.active_card = Some(CardKind::Timer);
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerToggleMode => {
                self.timer.toggle_mode(now);
                self.active_card = Some(CardKind::Timer);
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerSetPreset(minutes) => {
                self.timer.set_preset_minutes(minutes, now);
                self.active_card = Some(CardKind::Timer);
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::TimerDismissAlert => {
                self.timer.dismiss_alert();
                cmds.push(PlatformCommand::SyncFocusTimer(self.timer.recommended_tick_ms()));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::ShelfClear => {
                self.shelf.clear();
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::ShelfRemove(idx) => {
                self.shelf.remove_at(idx);
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::ShelfStartDragOut => {
                if !self.shelf.is_empty() {
                    cmds.push(PlatformCommand::StartShelfDragOut(self.shelf.items.clone()));
                }
            }
            UiAction::ActivityDismiss => {
                if let Some(primary) = self.activities.active_primary() {
                    let id = primary.id.clone();
                    self.activities.items.retain(|item| item.id != id);
                    cmds.push(PlatformCommand::RenderNow);
                }
            }
            UiAction::NotificationDismiss => {
                self.notification = None;
                cmds.push(PlatformCommand::DismissNotification);
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::NotificationActivate => {
                self.notification = None;
                cmds.push(PlatformCommand::ActivateNotification);
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::VolumeScrollDelta(delta) => {
                cmds.push(PlatformCommand::AdjustVolumeSteps(delta));
            }
            UiAction::MicMuteToggle => {
                cmds.push(PlatformCommand::ToggleMicMute);
            }
        }
        cmds
    }

    pub fn sync_timer(&mut self, now: Instant) -> Vec<PlatformCommand> {
        let completed = self.timer.sync(now);
        let mut cmds = vec![PlatformCommand::RenderNow];
        if completed {
            cmds.push(PlatformCommand::SyncFocusTimer(None));
            cmds.push(PlatformCommand::PlayTimerChime);
        }
        cmds
    }

    pub fn apply_media_metadata(&mut self, track: Option<MediaTrack>) -> bool {
        if self.media.track == track {
            return false;
        }
        self.media.track = track;
        self.media.art_revision = self.media.art_revision.wrapping_add(1);
        true
    }

    pub fn apply_playback(&mut self, playback: PlaybackState) -> bool {
        if self.media.playback == playback {
            return false;
        }
        self.media.playback = playback;
        true
    }

    pub fn apply_volume(&mut self, level: f32, muted: bool) {
        self.osd = SystemOsdState {
            active: true,
            kind: SystemOsdKind::Volume {
                level: level.clamp(0.0, 1.0),
                muted,
            },
        };
    }

    pub fn apply_brightness(&mut self, percent: u8) {
        self.osd = SystemOsdState {
            active: true,
            kind: SystemOsdKind::Brightness {
                percent: percent.min(100),
            },
        };
    }

    pub fn apply_caps_lock(&mut self, enabled: bool) {
        self.osd = SystemOsdState {
            active: true,
            kind: SystemOsdKind::CapsLock { enabled },
        };
    }

    pub fn apply_power_status(&mut self, percent: u8, charging: bool) -> bool {
        let prev = self.battery;
        let clamped = percent.min(100);
        self.battery = BatteryState {
            known: true,
            percent: clamped,
            charging,
        };
        let charging_toggled = prev.known && prev.charging != charging;
        if charging_toggled {
            self.osd = SystemOsdState {
                active: true,
                kind: SystemOsdKind::Battery {
                    percent: clamped,
                    charging,
                },
            };
        }
        charging_toggled
    }

    pub fn clear_osd(&mut self) -> bool {
        if !self.osd.active {
            return false;
        }
        self.osd.active = false;
        true
    }

    pub fn apply_privacy(&mut self, camera: bool, mic: bool) -> bool {
        if self.privacy.camera_active == camera && self.privacy.mic_active == mic {
            return false;
        }
        self.privacy.camera_active = camera;
        self.privacy.mic_active = mic;
        true
    }

    pub fn apply_activity(&mut self, payload: LiveActivityPayload, now_ms: u64) {
        self.activities.upsert(payload, now_ms);
    }

    pub fn prune_expired_activities(&mut self, now_ms: u64) -> bool {
        self.activities.purge_expired(now_ms)
    }

    pub fn apply_script_output(&mut self, id: String, payload: Option<ScriptOutputPayload>) {
        match payload {
            Some(p) if !p.text.is_empty() || !p.icon.is_empty() => {
                self.scripts.insert(id, p);
            }
            _ => {
                self.scripts.remove(&id);
            }
        }
    }

    pub fn timer_snapshot(&self) -> TimerSnapshot {
        TimerSnapshot {
            mode: self.timer.mode,
            status: self.timer.status,
            alert_active: self.timer.alert_active,
            progress: self.timer.progress(),
            formatted: self.timer.formatted(),
        }
    }

    pub fn shelf_snapshot(&self) -> ShelfSnapshot {
        ShelfSnapshot {
            labels: self.shelf.item_labels(),
            drag_hovering: self.shelf.drag_hovering,
        }
    }

    pub fn active_activity_snapshot(&self) -> Option<ActivitySnapshot> {
        let act = self.activities.active_primary()?;
        Some(ActivitySnapshot {
            app: act.app.clone(),
            title: act.title.clone(),
            subtitle: act.subtitle.clone(),
            status: act.status,
            progress: act.progress,
            accent: act.accent.as_deref().and_then(parse_hex_color),
            total_active: self.activities.len(),
        })
    }

    pub fn active_script_pill(&self) -> Option<ScriptPillSnapshot> {
        let urgent = self.scripts.iter().find(|(_, v)| v.urgent);
        let (id, item) = urgent.or_else(|| self.scripts.iter().next())?;
        Some(ScriptPillSnapshot {
            id: id.clone(),
            icon: item.icon.clone(),
            text: item.text.clone(),
            progress: item.progress.map(|p| p.clamp(0.0, 1.0)),
            urgent: item.urgent,
        })
    }

    pub fn apply_config(&mut self, config: NotchConfig) -> StateEffects {
        let was_visible = self.is_visible();
        self.theme = config.theme.to_theme_config();
        if !config.modules.media {
            self.media = MediaState::default();
        }
        if !config.modules.system_osd {
            self.osd.active = false;
        }
        if !config.modules.privacy_dots {
            self.privacy = PrivacyState::default();
        }
        if !config.modules.ipc {
            self.activities.clear();
        }
        if !config.modules.timer {
            self.timer.reset();
        }
        if !config.modules.file_shelf {
            self.shelf.clear();
        }
        if !config.modules.notifications {
            self.notification = None;
        }
        self.scripts
            .retain(|id, _| config.script_modules.iter().any(|m| &m.id == id));
        self.config = config;
        let now_visible = self.is_visible();
        if !now_visible {
            self.hovered = false;
        }
        StateEffects {
            targets_changed: true,
            visibility_changed: was_visible != now_visible,
            visible: now_visible,
        }
    }

    pub fn handle_event(&mut self, event: PlatformEvent) {
        if matches!(event, PlatformEvent::TrayExitRequested) {
            self.should_exit = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn fullscreen_hides_and_collapses_hover() {
        let mut core = NotchCore::default();
        assert!(core.is_visible());

        let hover_fx = core.apply_hover(true);
        assert!(hover_fx.targets_changed);
        assert!(core.hovered);

        let fs_fx = core.apply_fullscreen(true);
        assert!(fs_fx.visibility_changed);
        assert!(!fs_fx.visible);
        assert!(fs_fx.targets_changed);
        assert!(!core.hovered);
        assert!(!core.is_visible());
    }

    #[test]
    fn hover_is_ignored_while_hidden_in_fullscreen() {
        let mut core = NotchCore::default();
        let _ = core.apply_fullscreen(true);

        let hover_fx = core.apply_hover(true);
        assert!(!hover_fx.targets_changed);
        assert!(!core.hovered);
    }

    #[test]
    fn hide_in_fullscreen_false_keeps_notch_visible() {
        let mut core = NotchCore::default();
        core.config.general.hide_in_fullscreen = false;

        let fs_fx = core.apply_fullscreen(true);
        assert!(!fs_fx.visibility_changed);
        assert!(fs_fx.visible);
        assert!(core.is_visible());
    }

    #[test]
    fn exiting_fullscreen_restores_visibility() {
        let mut core = NotchCore::default();
        let _ = core.apply_fullscreen(true);
        let exit_fx = core.apply_fullscreen(false);

        assert!(exit_fx.visibility_changed);
        assert!(exit_fx.visible);
        assert!(core.is_visible());
    }

    #[test]
    fn action_loop_selects_timer_even_with_active_media() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        core.apply_media_metadata(Some(MediaTrack {
            title: "Song".into(),
            artist: "Artist".into(),
            album_art: None,
        }));
        core.apply_playback(PlaybackState::Paused);

        assert!(core.available_cards().contains(&CardKind::Timer));
        let cmds = core.handle_action(UiAction::SelectCard(CardKind::Timer), t0);
        assert_eq!(core.resolved_card(), CardKind::Timer);
        assert!(cmds.contains(&PlatformCommand::RenderNow));

        let cmds = core.handle_action(UiAction::TimerSetPreset(1), t0);
        assert!(core.timer.is_running());
        assert!(cmds.contains(&PlatformCommand::SyncFocusTimer(Some(1000))));

        let tick_cmds = core.sync_timer(t0 + Duration::from_secs(61));
        assert!(core.timer.alert_active);
        assert!(tick_cmds.contains(&PlatformCommand::SyncFocusTimer(None)));
        assert!(tick_cmds.contains(&PlatformCommand::PlayTimerChime));
    }
}
