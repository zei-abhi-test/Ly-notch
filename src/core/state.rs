use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use crate::core::activities::{
    ActivityQueue, ActivityStatus, LiveActivityPayload, ScriptOutputPayload,
};
use crate::core::config::{parse_hex_color, LinkShortcutConfig, NotchConfig};
use crate::core::events::{
    AudioOutputDevice, CardKind, MediaControlAction, MediaTrack, NotificationPill, PlatformCommand,
    PlatformEvent, PlaybackState, UiAction,
};
use crate::core::shelf::{FileShelf, ShelfItemKind};
use crate::core::sysmon::{SysMonSample, SysMonSnapshot, SysMonState};
use crate::core::timer::{FocusTimer, TimerMode, TimerStatus};

pub const VISUALIZER_BARS: usize = 18;
const MAX_QUEUED_ALERTS: usize = 8;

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
    pub offset_y: f32,
    pub bubble_width: f32,
    pub bubble_offset_x: f32,
    pub bubble_opacity: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaState {
    pub track: Option<MediaTrack>,
    pub playback: PlaybackState,
    pub art_revision: u64,
    pub position_ratio: f32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub timeline_updated_at: Option<Instant>,
    pub session_count: usize,
    pub active_session_index: usize,
    pub source_app: String,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            track: None,
            playback: PlaybackState::Stopped,
            art_revision: 0,
            position_ratio: 0.0,
            position_ms: 0,
            duration_ms: 0,
            timeline_updated_at: None,
            session_count: 0,
            active_session_index: 0,
            source_app: String::new(),
        }
    }
}

impl MediaState {
    pub fn is_extrapolating(&self) -> bool {
        self.playback == PlaybackState::Playing && self.duration_ms > 0
    }

    pub fn live_position_ms(&self, now: Instant) -> u64 {
        if self.duration_ms == 0 {
            return 0;
        }
        let extra = if self.playback == PlaybackState::Playing {
            self.timeline_updated_at
                .map(|t| now.saturating_duration_since(t).as_millis() as u64)
                .unwrap_or(0)
        } else {
            0
        };
        (self.position_ms.saturating_add(extra)).min(self.duration_ms)
    }

    pub fn live_position_ratio(&self, now: Instant) -> f32 {
        if self.duration_ms == 0 {
            return 0.0;
        }
        (self.live_position_ms(now) as f64 / self.duration_ms as f64).clamp(0.0, 1.0) as f32
    }

    pub fn formatted_times_live(&self, now: Instant) -> (String, String) {
        if self.duration_ms == 0 {
            return (String::new(), String::new());
        }
        (
            format_mm_ss(self.live_position_ms(now)),
            format_mm_ss(self.duration_ms),
        )
    }
}

fn format_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SystemOsdKind {
    Volume { level: f32, muted: bool },
    Brightness { percent: u8 },
    CapsLock { enabled: bool },
    Battery { percent: u8, charging: bool },
    MicMute { muted: bool },
    ShelfSaved { count: usize },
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
}

impl TransientAlert {
    pub fn duration_ms(&self) -> u32 {
        match self {
            Self::SystemOsd(SystemOsdKind::ShelfSaved { .. }) => 3000,
            Self::SystemOsd(_) => 2200,
            Self::Notification(_) => 4500,
            Self::DeviceBanner { .. } => 3000,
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
    pub mic_muted: bool,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItemPreview {
    pub id: u64,
    pub kind_tag: &'static str,
    pub title: String,
    pub subtitle: String,
    pub is_file: bool,
    pub bmp_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShelfSnapshot {
    pub items: Vec<ShelfItemPreview>,
    pub drag_hovering: bool,
    pub auto_capture: bool,
    pub copied_flash_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryBubbleSnapshot {
    pub kind: CardKind,
    pub glyph: String,
    pub progress: Option<f32>,
    pub accent: RgbaColor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiSnapshot {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub content_opacity: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub bubble_width: f32,
    pub bubble_offset_x: f32,
    pub bubble_opacity: f32,
    pub hovered: bool,
    pub active_card: CardKind,
    pub primary_compact: Option<CardKind>,
    pub secondary_bubble: Option<SecondaryBubbleSnapshot>,
    pub available_cards: Vec<CardKind>,
    pub title: String,
    pub artist: String,
    pub playback: PlaybackState,
    pub has_track: bool,
    pub art_revision: u64,
    pub media_position_ratio: f32,
    pub media_source_app: String,
    pub media_session_count: usize,
    pub media_session_index: usize,
    pub media_elapsed_text: String,
    pub media_duration_text: String,
    pub bars: [f32; VISUALIZER_BARS],
    pub active_alert: Option<TransientAlert>,
    pub battery: BatteryState,
    pub privacy: PrivacyState,
    pub volume_level: f32,
    pub volume_muted: bool,
    pub audio_devices: Vec<AudioOutputDevice>,
    pub activity: Option<ActivitySnapshot>,
    pub script_pill: Option<ScriptPillSnapshot>,
    pub timer: TimerSnapshot,
    pub shelf: ShelfSnapshot,
    pub sysmon: SysMonSnapshot,
    pub sysmon_disk_ceil: f32,
    pub sysmon_net_ceil: f32,
    pub links: Vec<LinkShortcutConfig>,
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
            offset_y: 0.0,
            bubble_width: 0.0,
            bubble_offset_x: 0.0,
            bubble_opacity: 0.0,
            hovered: false,
            active_card: CardKind::Timer,
            primary_compact: None,
            secondary_bubble: None,
            available_cards: vec![CardKind::Timer],
            title: String::new(),
            artist: String::new(),
            playback: PlaybackState::Stopped,
            has_track: false,
            art_revision: 0,
            media_position_ratio: 0.0,
            media_source_app: String::new(),
            media_session_count: 0,
            media_session_index: 0,
            media_elapsed_text: String::new(),
            media_duration_text: String::new(),
            bars: [0.0; VISUALIZER_BARS],
            active_alert: None,
            battery: BatteryState::default(),
            privacy: PrivacyState::default(),
            volume_level: 1.0,
            volume_muted: false,
            audio_devices: Vec::new(),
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
            sysmon: SysMonSnapshot::default(),
            sysmon_disk_ceil: 5.0,
            sysmon_net_ceil: 128.0,
            links: Vec::new(),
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
    pub hidden_user: bool,
    pub dpi: f32,
    pub dpi_scale: f32,
    pub should_exit: bool,
    pub config: NotchConfig,
    pub theme: ThemeConfig,
    pub media: MediaState,
    pub active_alert: Option<TransientAlert>,
    pub alert_queue: VecDeque<TransientAlert>,
    pub battery: BatteryState,
    pub privacy: PrivacyState,
    pub volume_level: f32,
    pub volume_muted: bool,
    pub audio_devices: Vec<AudioOutputDevice>,
    pub activities: ActivityQueue,
    pub scripts: BTreeMap<String, ScriptOutputPayload>,
    pub timer: FocusTimer,
    pub shelf: FileShelf,
    pub sysmon: SysMonState,
    pub active_card: Option<CardKind>,
}

impl Default for NotchCore {
    fn default() -> Self {
        let config = NotchConfig::default();
        let theme = config.theme.to_theme_config();
        Self {
            hovered: false,
            hidden_fullscreen: false,
            hidden_user: false,
            dpi: 96.0,
            dpi_scale: 1.0,
            should_exit: false,
            config,
            theme,
            media: MediaState::default(),
            active_alert: None,
            alert_queue: VecDeque::new(),
            battery: BatteryState::default(),
            privacy: PrivacyState::default(),
            volume_level: 1.0,
            volume_muted: false,
            audio_devices: Vec::new(),
            activities: ActivityQueue::default(),
            scripts: BTreeMap::new(),
            timer: FocusTimer::default(),
            shelf: FileShelf::default(),
            sysmon: SysMonState::default(),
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
        if self.config.modules.system_osd {
            cards.push(CardKind::Audio);
        }
        if self.config.modules.system_monitor {
            cards.push(CardKind::SysMon);
        }
        if self.config.modules.links {
            cards.push(CardKind::Links);
        }
        if self.config.modules.ipc && !self.activities.is_empty() {
            cards.push(CardKind::Activity);
        }
        if self.config.modules.file_shelf {
            cards.push(CardKind::Shelf);
        }
        if cards.is_empty() {
            cards.push(CardKind::Timer);
        }
        cards
    }

    pub fn default_pinned_card(&self) -> Option<CardKind> {
        self.config
            .general
            .pinned_tab
            .as_deref()
            .and_then(CardKind::from_config_str)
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
        if self.media.playback == PlaybackState::Playing && cards.contains(&CardKind::Media) {
            CardKind::Media
        } else if cards.contains(&CardKind::Activity) {
            CardKind::Activity
        } else if cards.contains(&CardKind::Media) {
            CardKind::Media
        } else {
            cards[0]
        }
    }

    /// Resolve active compact primary + detached secondary slots for Split Dynamic Island mode.
    pub fn resolve_compact_slots(&self) -> (Option<CardKind>, Option<CardKind>) {
        let mut live = Vec::new();
        if self.config.modules.ipc && !self.activities.is_empty() {
            live.push(CardKind::Activity);
        }
        if self.config.modules.timer && self.timer.is_visible_badge() {
            live.push(CardKind::Timer);
        }
        if self.config.modules.media
            && (self.media.playback == PlaybackState::Playing || self.media.track.is_some())
        {
            live.push(CardKind::Media);
        }

        if live.is_empty() {
            return (None, None);
        }

        if let Some(preferred) = self.active_card {
            if let Some(pos) = live.iter().position(|&c| c == preferred) {
                let item = live.remove(pos);
                live.insert(0, item);
            }
        }

        let primary = live.first().copied();
        let secondary = live.get(1).copied();
        (primary, secondary)
    }

    pub fn secondary_bubble_snapshot(&self) -> Option<SecondaryBubbleSnapshot> {
        if self.hovered
            || self.shelf.drag_hovering
            || self.timer.alert_active
            || self.active_alert.is_some()
        {
            return None;
        }
        let (_, Some(sec)) = self.resolve_compact_slots() else {
            return None;
        };
        let snap = match sec {
            CardKind::Timer => SecondaryBubbleSnapshot {
                kind: CardKind::Timer,
                glyph: "T".to_string(),
                progress: Some(self.timer.progress()),
                accent: self.theme.accent,
            },
            CardKind::Media => SecondaryBubbleSnapshot {
                kind: CardKind::Media,
                glyph: if self.media.playback == PlaybackState::Playing {
                    "♫".to_string()
                } else {
                    "||".to_string()
                },
                progress: Some(self.media.position_ratio),
                accent: self.theme.accent,
            },
            CardKind::Activity => SecondaryBubbleSnapshot {
                kind: CardKind::Activity,
                glyph: "⚡".to_string(),
                progress: self.activities.active_primary().and_then(|a| a.progress),
                accent: self
                    .activities
                    .active_primary()
                    .and_then(|a| a.accent.as_deref().and_then(parse_hex_color))
                    .unwrap_or(self.theme.accent),
            },
            CardKind::Shelf => SecondaryBubbleSnapshot {
                kind: CardKind::Shelf,
                glyph: format!("{}", self.shelf.len()),
                progress: None,
                accent: self.theme.accent,
            },
            CardKind::Audio => SecondaryBubbleSnapshot {
                kind: CardKind::Audio,
                glyph: "V".to_string(),
                progress: Some(if self.volume_muted { 0.0 } else { self.volume_level }),
                accent: self.theme.accent,
            },
            CardKind::SysMon => SecondaryBubbleSnapshot {
                kind: CardKind::SysMon,
                glyph: "S".to_string(),
                progress: Some((self.sysmon.latest.cpu_pct / 100.0).clamp(0.0, 1.0)),
                accent: self.theme.accent,
            },
            CardKind::Links => SecondaryBubbleSnapshot {
                kind: CardKind::Links,
                glyph: "L".to_string(),
                progress: None,
                accent: self.theme.accent,
            },
        };
        Some(snap)
    }

    pub fn target(&self) -> PillTarget {
        if self.hidden_user {
            return PillTarget {
                width: 148.0,
                height: 32.0,
                corner_radius: self.theme.corner_radius_idle,
                content_opacity: 0.0,
                offset_x: 0.0,
                offset_y: -(TOP_PADDING + 48.0),
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        if self.is_hidden_fullscreen() {
            return PillTarget {
                width: 148.0,
                height: 32.0,
                corner_radius: self.theme.corner_radius_idle,
                content_opacity: 0.0,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        if self.hovered || self.shelf.drag_hovering {
            return PillTarget {
                width: 380.0,
                height: 118.0,
                corner_radius: self.theme.corner_radius_expanded,
                content_opacity: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        if self.timer.alert_active {
            return PillTarget {
                width: 280.0,
                height: 44.0,
                corner_radius: 22.0,
                content_opacity: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        if let Some(ref alert) = self.active_alert {
            let (w, h, r) = match alert {
                TransientAlert::SystemOsd(_) => (232.0, 38.0, 19.0),
                TransientAlert::Notification(_) => (310.0, 54.0, 24.0),
                TransientAlert::DeviceBanner { .. } => (264.0, 44.0, 22.0),
            };
            return PillTarget {
                width: w,
                height: h,
                corner_radius: r,
                content_opacity: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        let (primary, secondary) = self.resolve_compact_slots();
        if let Some(p_kind) = primary {
            let (base_w, base_h, radius, opacity) = match p_kind {
                CardKind::Activity => (264.0, 42.0, 21.0, 1.0),
                CardKind::Timer => (202.0, 34.0, 17.0, 1.0),
                CardKind::Media => {
                    let w = if self.media.playback == PlaybackState::Playing {
                        184.0
                    } else {
                        164.0
                    };
                    (w, 32.0, 16.0, 1.0)
                }
                CardKind::Shelf => (180.0, 34.0, 17.0, 1.0),
                CardKind::Audio => (180.0, 34.0, 17.0, 1.0),
                CardKind::SysMon => (180.0, 34.0, 17.0, 1.0),
                CardKind::Links => (180.0, 34.0, 17.0, 1.0),
            };

            if secondary.is_some() {
                let offset_x = -20.0;
                let bubble_size = 34.0;
                let gap = 10.0;
                let bubble_offset_x = offset_x + base_w * 0.5 + gap + bubble_size * 0.5;
                return PillTarget {
                    width: base_w,
                    height: base_h,
                    corner_radius: radius,
                    content_opacity: opacity,
                    offset_x,
                    offset_y: 0.0,
                    bubble_width: bubble_size,
                    bubble_offset_x,
                    bubble_opacity: 1.0,
                };
            }

            return PillTarget {
                width: base_w,
                height: base_h,
                corner_radius: radius,
                content_opacity: opacity,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        if self.active_script_pill().is_some() {
            return PillTarget {
                width: 220.0,
                height: 34.0,
                corner_radius: 17.0,
                content_opacity: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
                bubble_width: 0.0,
                bubble_offset_x: 0.0,
                bubble_opacity: 0.0,
            };
        }

        let extra_w = if self.privacy.camera_active || self.privacy.mic_active {
            16.0
        } else {
            0.0
        };
        PillTarget {
            width: 148.0 + extra_w,
            height: 32.0,
            corner_radius: self.theme.corner_radius_idle,
            content_opacity: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            bubble_width: 0.0,
            bubble_offset_x: 0.0,
            bubble_opacity: 0.0,
        }
    }

    pub fn is_hidden_fullscreen(&self) -> bool {
        self.hidden_fullscreen && self.config.general.hide_in_fullscreen
    }

    pub fn is_visible(&self) -> bool {
        !self.hidden_user && !self.is_hidden_fullscreen()
    }

    pub fn toggle_user_hidden(&mut self) -> StateEffects {
        let was_visible = self.is_visible();
        self.hidden_user = !self.hidden_user;
        if self.hidden_user {
            self.hovered = false;
            self.active_card = self.default_pinned_card();
        }
        let now_visible = self.is_visible();
        StateEffects {
            targets_changed: true,
            visibility_changed: was_visible != now_visible,
            visible: now_visible,
        }
    }

    pub fn is_sysmon_active(&self) -> bool {
        self.config.modules.system_monitor
            && self.is_visible()
            && self.hovered
            && self.resolved_card() == CardKind::SysMon
    }

    pub fn apply_sysmon_sample(&mut self, sample: SysMonSample, now: Instant) {
        self.sysmon.push_sample(sample, now);
    }

    pub fn apply_link_saved(&mut self, mut link: LinkShortcutConfig) {
        if link.id.trim().is_empty() {
            let slug: String = link
                .label
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            link.id = format!("{}-{}", slug.trim_matches('-'), self.config.links.len() + 1);
        }
        if let Some(existing) = self.config.links.iter_mut().find(|l| l.id == link.id) {
            *existing = link;
        } else {
            self.config.links.push(link);
        }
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
        if changed && !hovered {
            self.active_card = self.default_pinned_card();
        }
        StateEffects {
            targets_changed: changed,
            visibility_changed: false,
            visible: true,
        }
    }

    pub fn push_alert(&mut self, alert: TransientAlert) -> Option<u32> {
        let dur = alert.duration_ms();
        match (&self.active_alert, &alert) {
            (Some(TransientAlert::SystemOsd(_)), TransientAlert::SystemOsd(_)) => {
                self.active_alert = Some(alert);
                return Some(dur);
            }
            (None, _) => {
                self.active_alert = Some(alert);
                return Some(dur);
            }
            (Some(_), TransientAlert::SystemOsd(_)) => {
                // Coalesce queued SystemOsd or replace front osd
                if let Some(existing) = self
                    .alert_queue
                    .iter_mut()
                    .find(|a| matches!(a, TransientAlert::SystemOsd(_)))
                {
                    *existing = alert;
                } else if self.alert_queue.len() < MAX_QUEUED_ALERTS {
                    self.alert_queue.push_back(alert);
                }
                return None;
            }
            (Some(_), _) => {
                if self.alert_queue.len() < MAX_QUEUED_ALERTS {
                    self.alert_queue.push_back(alert);
                }
                return None;
            }
        }
    }

    pub fn advance_alert(&mut self) -> Option<u32> {
        if let Some(next) = self.alert_queue.pop_front() {
            let dur = next.duration_ms();
            self.active_alert = Some(next);
            Some(dur)
        } else {
            self.active_alert = None;
            None
        }
    }

    #[cfg_attr(not(feature = "notifications-winrt"), allow(dead_code))]
    pub fn remove_notification(&mut self, id: u32) -> Option<Option<u32>> {
        self.alert_queue.retain(|a| {
            !matches!(a, TransientAlert::Notification(n) if n.id == id)
        });
        if matches!(self.active_alert, Some(TransientAlert::Notification(ref n)) if n.id == id) {
            Some(self.advance_alert())
        } else {
            None
        }
    }

    pub fn handle_action(&mut self, action: UiAction, now: Instant) -> Vec<PlatformCommand> {
        let mut cmds = Vec::new();
        match action {
            UiAction::SelectCard(card) => {
                self.active_card = Some(card);
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::SwapDetachedBubble => {
                let (_, secondary) = self.resolve_compact_slots();
                if let Some(sec) = secondary {
                    self.active_card = Some(sec);
                    cmds.push(PlatformCommand::RenderNow);
                }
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
                let clamped = ratio.clamp(0.0, 1.0);
                self.media.position_ratio = clamped;
                if self.media.duration_ms > 0 {
                    self.media.position_ms =
                        ((self.media.duration_ms as f64) * (clamped as f64)).round() as u64;
                }
                cmds.push(PlatformCommand::SmtcSeekRatio(clamped));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::MediaCycleSession => {
                cmds.push(PlatformCommand::SmtcCycleSession);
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
            UiAction::ShelfStartDragOut(maybe_idx) => {
                let paths: Vec<std::path::PathBuf> = match maybe_idx {
                    Some(idx) => self
                        .shelf
                        .items
                        .get(idx)
                        .and_then(|item| match &item.kind {
                            ShelfItemKind::File { path, .. } => Some(path.clone()),
                            _ => None,
                        })
                        .into_iter()
                        .collect(),
                    None => self.shelf.file_paths(),
                };
                if !paths.is_empty() {
                    cmds.push(PlatformCommand::StartShelfDragOut(paths));
                }
            }
            UiAction::ShelfToggleAutoCapture => {
                self.shelf.auto_capture = !self.shelf.auto_capture;
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::ShelfRecallItem(idx) => {
                if let Some(item) = self.shelf.items.get(idx).cloned() {
                    match &item.kind {
                        ShelfItemKind::File { path, .. } => {
                            cmds.push(PlatformCommand::OpenShelfFile(path.clone()));
                        }
                        ShelfItemKind::Image { .. }
                        | ShelfItemKind::Link { .. }
                        | ShelfItemKind::Text { .. } => {
                            self.shelf.copied_flash_id = Some(item.id);
                            cmds.push(PlatformCommand::CopyShelfItem(item));
                            cmds.push(PlatformCommand::ScheduleShelfFlashTimer(1400));
                            cmds.push(PlatformCommand::RenderNow);
                        }
                    }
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
                let notif_id = match &self.active_alert {
                    Some(TransientAlert::Notification(n)) => Some(n.id),
                    _ => None,
                };
                let next = self.advance_alert();
                cmds.push(PlatformCommand::ScheduleAlertTimer(next));
                if let Some(id) = notif_id {
                    cmds.push(PlatformCommand::DismissNotification(id));
                }
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::NotificationActivate => {
                let notif_info = match &self.active_alert {
                    Some(TransientAlert::Notification(n)) => {
                        Some((n.id, n.app.clone(), n.aumid.clone()))
                    }
                    _ => None,
                };
                let next = self.advance_alert();
                cmds.push(PlatformCommand::ScheduleAlertTimer(next));
                if let Some((id, app, aumid)) = notif_info {
                    cmds.push(PlatformCommand::ActivateNotification { id, app, aumid });
                }
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::VolumeScrollDelta(delta) => {
                cmds.push(PlatformCommand::AdjustVolumeSteps(delta));
            }
            UiAction::VolumeSetLevel(level) => {
                let clamped = level.clamp(0.0, 1.0);
                self.volume_level = clamped;
                if clamped > 0.01 {
                    self.volume_muted = false;
                }
                cmds.push(PlatformCommand::SetVolumeLevel(clamped));
                cmds.push(PlatformCommand::RenderNow);
            }
            UiAction::VolumeMuteToggle => {
                cmds.push(PlatformCommand::ToggleRenderMute);
            }
            UiAction::SelectAudioDevice(idx) => {
                if let Some(dev) = self.audio_devices.get(idx) {
                    cmds.push(PlatformCommand::SetDefaultAudioDevice(dev.id.clone()));
                }
            }
            UiAction::MicMuteToggle => {
                cmds.push(PlatformCommand::ToggleMicMute);
            }
            UiAction::OpenLink(idx) => {
                if let Some(link) = self.config.links.get(idx).cloned() {
                    if self.config.general.auto_collapse_on_link_open {
                        self.hovered = false;
                    }
                    cmds.push(PlatformCommand::LaunchLink(link));
                    cmds.push(PlatformCommand::RenderNow);
                }
            }
            UiAction::DeleteLink(idx) => {
                if idx < self.config.links.len() {
                    self.config.links.remove(idx);
                    cmds.push(PlatformCommand::SaveConfigLinks);
                    cmds.push(PlatformCommand::RenderNow);
                }
            }
            UiAction::OpenAddLinkDialog => {
                cmds.push(PlatformCommand::OpenAddLinkDialog);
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
        if let Some(ref t) = track {
            if !t.source_app.is_empty() {
                self.media.source_app = t.source_app.clone();
            }
        } else {
            self.media.position_ms = 0;
            self.media.duration_ms = 0;
            self.media.position_ratio = 0.0;
            self.media.timeline_updated_at = None;
        }
        self.media.track = track;
        self.media.art_revision = self.media.art_revision.wrapping_add(1);
        true
    }

    pub fn apply_playback(&mut self, playback: PlaybackState, now: Instant) -> bool {
        if self.media.playback == playback {
            return false;
        }
        if playback != PlaybackState::Playing && self.media.playback == PlaybackState::Playing {
            self.media.position_ms = self.media.live_position_ms(now);
            self.media.position_ratio = self.media.live_position_ratio(now);
        }
        self.media.timeline_updated_at = Some(now);
        self.media.playback = playback;
        true
    }

    pub fn apply_media_timeline(
        &mut self,
        position_ms: u64,
        duration_ms: u64,
        now: Instant,
    ) -> bool {
        let ratio = if duration_ms > 0 {
            ((position_ms.min(duration_ms)) as f64 / duration_ms as f64) as f32
        } else {
            0.0
        };
        let clamped_pos = position_ms.min(duration_ms);
        let unchanged = self.media.position_ms == clamped_pos
            && self.media.duration_ms == duration_ms
            && (self.media.position_ratio - ratio).abs() < 0.001;
        self.media.position_ms = clamped_pos;
        self.media.duration_ms = duration_ms;
        self.media.position_ratio = ratio.clamp(0.0, 1.0);
        self.media.timeline_updated_at = Some(now);
        !unchanged
    }

    pub fn tick_media_second(&mut self, now: Instant) -> bool {
        if self.media.playback != PlaybackState::Playing || self.media.duration_ms == 0 {
            return false;
        }
        let next = self.media.live_position_ms(now);
        self.apply_media_timeline(next, self.media.duration_ms, now)
    }

    pub fn apply_clipboard_captured(&mut self, entries: Vec<ShelfItemKind>) -> Option<u32> {
        if !self.config.modules.file_shelf || !self.shelf.auto_capture {
            return None;
        }
        let mut added = 0;
        for kind in entries {
            if self.shelf.push_item(kind) {
                added += 1;
            }
        }
        if added > 0 {
            self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved {
                count: self.shelf.len(),
            }))
        } else {
            None
        }
    }

    pub fn apply_files_dropped(&mut self, paths: Vec<std::path::PathBuf>) -> Option<u32> {
        if !self.config.modules.file_shelf {
            return None;
        }
        if self.shelf.add_paths(paths) > 0 {
            self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved {
                count: self.shelf.len(),
            }))
        } else {
            None
        }
    }

    pub fn apply_media_sessions(
        &mut self,
        count: usize,
        active_index: usize,
        app_name: String,
    ) -> bool {
        if self.media.session_count == count
            && self.media.active_session_index == active_index
            && self.media.source_app == app_name
        {
            return false;
        }
        self.media.session_count = count;
        self.media.active_session_index = active_index;
        if !app_name.is_empty() {
            self.media.source_app = app_name;
        }
        true
    }

    pub fn apply_audio_output_changed(
        &mut self,
        device_name: String,
        is_bluetooth: bool,
    ) -> Option<u32> {
        let subtitle = if is_bluetooth {
            "Bluetooth Audio Connected"
        } else {
            "Audio Output Switched"
        };
        let accent = if is_bluetooth {
            RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8)
        } else {
            RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E)
        };
        self.push_alert(TransientAlert::DeviceBanner {
            title: device_name,
            subtitle: subtitle.to_string(),
            accent,
        })
    }

    pub fn apply_mic_mute(&mut self, muted: bool) -> Option<u32> {
        self.privacy.mic_muted = muted;
        self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::MicMute { muted }))
    }

    pub fn sync_volume(&mut self, level: f32, muted: bool) {
        self.volume_level = level.clamp(0.0, 1.0);
        self.volume_muted = muted;
    }

    pub fn apply_audio_devices(&mut self, devices: Vec<AudioOutputDevice>) -> bool {
        if self.audio_devices == devices {
            return false;
        }
        self.audio_devices = devices;
        true
    }

    pub fn apply_volume(&mut self, level: f32, muted: bool) -> Option<u32> {
        let clamped = level.clamp(0.0, 1.0);
        self.volume_level = clamped;
        self.volume_muted = muted;
        self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::Volume {
            level: clamped,
            muted,
        }))
    }

    pub fn apply_brightness(&mut self, percent: u8) -> Option<u32> {
        self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::Brightness {
            percent: percent.min(100),
        }))
    }

    pub fn apply_caps_lock(&mut self, enabled: bool) -> Option<u32> {
        self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::CapsLock { enabled }))
    }

    pub fn apply_power_status(&mut self, percent: u8, charging: bool) -> Option<u32> {
        let prev = self.battery;
        let clamped = percent.min(100);
        self.battery = BatteryState {
            known: true,
            percent: clamped,
            charging,
        };
        let charging_toggled = prev.known && prev.charging != charging;
        let low_hit = (!prev.known || prev.percent > 20) && clamped <= 20 && !charging;
        if charging_toggled || low_hit {
            self.push_alert(TransientAlert::SystemOsd(SystemOsdKind::Battery {
                percent: clamped,
                charging,
            }))
        } else {
            None
        }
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
            items: self
                .shelf
                .items
                .iter()
                .map(|item| ShelfItemPreview {
                    id: item.id,
                    kind_tag: item.kind.kind_tag(),
                    title: item.kind.title(),
                    subtitle: item.kind.subtitle(),
                    is_file: matches!(item.kind, ShelfItemKind::File { .. }),
                    bmp_bytes: match &item.kind {
                        ShelfItemKind::Image { bmp_bytes, .. } => Some(bmp_bytes.clone()),
                        _ => None,
                    },
                })
                .collect(),
            drag_hovering: self.shelf.drag_hovering,
            auto_capture: self.shelf.auto_capture,
            copied_flash_id: self.shelf.copied_flash_id,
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
            if matches!(self.active_alert, Some(TransientAlert::SystemOsd(_))) {
                self.active_alert = None;
            }
            self.alert_queue
                .retain(|a| !matches!(a, TransientAlert::SystemOsd(_)));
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
        if !config.modules.system_monitor {
            self.sysmon.clear();
        }
        if !config.modules.notifications {
            if matches!(self.active_alert, Some(TransientAlert::Notification(_))) {
                self.active_alert = None;
            }
            self.alert_queue
                .retain(|a| !matches!(a, TransientAlert::Notification(_)));
        }
        self.scripts
            .retain(|id, _| config.script_modules.iter().any(|m| &m.id == id));
        self.config = config;
        if let Some(pinned) = self.default_pinned_card() {
            self.active_card = Some(pinned);
        }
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
            source_app: "Spotify".into(),
        }));
        core.apply_playback(PlaybackState::Paused, t0);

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

    #[test]
    fn split_mode_ejects_detached_bubble_and_swaps_on_click() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        core.apply_media_metadata(Some(MediaTrack {
            title: "Track".into(),
            artist: "Artist".into(),
            album_art: None,
            source_app: "Spotify".into(),
        }));
        core.apply_playback(PlaybackState::Playing, t0);
        core.handle_action(UiAction::TimerSetPreset(5), t0);
        // Active card was set to Timer; primary = Timer, secondary = Media
        assert_eq!(
            core.resolve_compact_slots(),
            (Some(CardKind::Timer), Some(CardKind::Media))
        );
        let target = core.target();
        assert!(target.bubble_width > 30.0);
        assert!(target.bubble_opacity > 0.9);

        let bubble = core.secondary_bubble_snapshot().unwrap();
        assert_eq!(bubble.kind, CardKind::Media);

        core.handle_action(UiAction::SwapDetachedBubble, t0);
        assert_eq!(
            core.resolve_compact_slots(),
            (Some(CardKind::Media), Some(CardKind::Timer))
        );
    }

    #[test]
    fn transient_alert_queue_coalesces_osd_and_advances() {
        let mut core = NotchCore::default();
        assert!(core.apply_volume(0.3, false).is_some());
        assert!(core.apply_volume(0.5, false).is_some()); // replaces active SystemOsd & resets timer
        assert!(core.alert_queue.is_empty());

        assert!(core
            .push_alert(TransientAlert::DeviceBanner {
                title: "AirPods Pro".into(),
                subtitle: "Connected".into(),
                accent: RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E),
            })
            .is_none());
        assert_eq!(core.alert_queue.len(), 1);

        let next_dur = core.advance_alert();
        assert!(next_dur.is_some());
        assert!(matches!(
            core.active_alert,
            Some(TransientAlert::DeviceBanner { .. })
        ));
        assert!(core.advance_alert().is_none());
        assert!(core.active_alert.is_none());
    }

    #[test]
    fn media_timeline_scrub_and_1hz_tick() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        core.apply_media_metadata(Some(MediaTrack {
            title: "Track".into(),
            artist: "Artist".into(),
            album_art: None,
            source_app: "Spotify".into(),
        }));
        core.apply_playback(PlaybackState::Playing, t0);
        core.apply_media_timeline(30_000, 120_000, t0);
        assert!((core.media.position_ratio - 0.25).abs() < 0.001);

        assert!(core.tick_media_second(t0 + Duration::from_secs(1)));
        assert_eq!(core.media.position_ms, 31_000);

        let live_half = core.media.live_position_ms(t0 + Duration::from_millis(1500));
        assert_eq!(live_half, 31_500);

        let cmds = core.handle_action(UiAction::MediaSeekRatio(0.5), t0);
        assert_eq!(core.media.position_ms, 60_000);
        assert!(cmds.contains(&PlatformCommand::SmtcSeekRatio(0.5)));
    }

    #[test]
    fn audio_output_and_mic_mute_alerts() {
        let mut core = NotchCore::default();
        let dur = core.apply_audio_output_changed("AirPods Pro".into(), true);
        assert!(dur.is_some());
        assert!(matches!(
            core.active_alert,
            Some(TransientAlert::DeviceBanner { .. })
        ));

        // Coalesce/queue mic mute OSD
        core.advance_alert();
        let mic_dur = core.apply_mic_mute(true);
        assert!(mic_dur.is_some());
        assert!(core.privacy.mic_muted);
        assert!(matches!(
            core.active_alert,
            Some(TransientAlert::SystemOsd(SystemOsdKind::MicMute { muted: true }))
        ));
    }

    #[test]
    fn notification_dismiss_and_external_removal() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        let n1 = NotificationPill {
            id: 42,
            aumid: "App!Id".into(),
            app: "Mail".into(),
            title: "Hello".into(),
            body: "World".into(),
        };
        let n2 = NotificationPill {
            id: 99,
            aumid: "Chat!Id".into(),
            app: "Chat".into(),
            title: "Ping".into(),
            body: "Check in".into(),
        };
        assert!(core.push_alert(TransientAlert::Notification(n1)).is_some());
        assert!(core.push_alert(TransientAlert::Notification(n2)).is_none());

        let cmds = core.handle_action(UiAction::NotificationDismiss, t0);
        assert!(cmds.contains(&PlatformCommand::DismissNotification(42)));
        assert!(matches!(
            core.active_alert,
            Some(TransientAlert::Notification(ref n)) if n.id == 99
        ));

        let next = core.remove_notification(99);
        assert_eq!(next, Some(None));
        assert!(core.active_alert.is_none());
    }

    #[test]
    fn shelf_single_chip_drag_and_all_drag() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        core.shelf.add_paths(vec![
            std::path::PathBuf::from(r"C:\a.txt"),
            std::path::PathBuf::from(r"C:\b.txt"),
        ]);

        // Index 0 is newest ("b.txt"), index 1 is "a.txt"
        let single = core.handle_action(UiAction::ShelfStartDragOut(Some(1)), t0);
        assert_eq!(
            single,
            vec![PlatformCommand::StartShelfDragOut(vec![std::path::PathBuf::from(
                r"C:\a.txt"
            )])]
        );

        let all = core.handle_action(UiAction::ShelfStartDragOut(None), t0);
        assert_eq!(
            all,
            vec![PlatformCommand::StartShelfDragOut(vec![
                std::path::PathBuf::from(r"C:\b.txt"),
                std::path::PathBuf::from(r"C:\a.txt"),
            ])]
        );

        core.apply_clipboard_captured(vec![ShelfItemKind::Text {
            text: "hello clip".into(),
        }]);
        let recall = core.handle_action(UiAction::ShelfRecallItem(0), t0);
        assert!(matches!(recall[0], PlatformCommand::CopyShelfItem(_)));
    }

    #[test]
    fn shelf_capture_triggers_3s_toast_without_pinning_compact_slot() {
        let mut core = NotchCore::default();
        let dur = core.apply_clipboard_captured(vec![ShelfItemKind::Text {
            text: "snippet".into(),
        }]);
        assert_eq!(dur, Some(3000));
        assert!(matches!(
            core.active_alert,
            Some(TransientAlert::SystemOsd(SystemOsdKind::ShelfSaved { count: 1 }))
        ));
        assert_eq!(core.resolve_compact_slots(), (None, None));
        assert_eq!(core.advance_alert(), None);
        assert!(core.active_alert.is_none());
    }

    #[test]
    fn collapsing_hover_resets_transient_tab_and_prefers_playing_media() {
        let t0 = Instant::now();
        let mut core = NotchCore::default();
        core.apply_media_metadata(Some(MediaTrack {
            title: "Song".into(),
            artist: "Artist".into(),
            album_art: None,
            source_app: "Spotify".into(),
        }));
        core.apply_playback(PlaybackState::Playing, t0);

        let _ = core.apply_hover(true);
        let _ = core.handle_action(UiAction::SelectCard(CardKind::Audio), t0);
        assert_eq!(core.resolved_card(), CardKind::Audio);

        let _ = core.apply_hover(false);
        let _ = core.apply_hover(true);
        assert_eq!(core.resolved_card(), CardKind::Media);
    }

    #[test]
    fn user_hide_toggle_slides_upward_and_blocks_hover() {
        let mut core = NotchCore::default();
        let _ = core.apply_hover(true);
        assert!(core.hovered);

        let fx = core.toggle_user_hidden();
        assert!(fx.visibility_changed);
        assert!(!fx.visible);
        assert!(!core.hovered);
        assert!(core.target().offset_y < -40.0);

        let hover_while_hidden = core.apply_hover(true);
        assert!(!hover_while_hidden.targets_changed);
        assert!(!core.hovered);

        let show_fx = core.toggle_user_hidden();
        assert!(show_fx.visibility_changed);
        assert!(show_fx.visible);
        assert_eq!(core.target().offset_y, 0.0);
    }
}
