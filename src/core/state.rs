use std::collections::BTreeMap;

use crate::core::activities::{
    ActivityQueue, ActivityStatus, LiveActivityPayload, ScriptOutputPayload,
};
use crate::core::config::{parse_hex_color, NotchConfig};
use crate::core::events::{MediaTrack, PlatformEvent, PlaybackState};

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
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            track: None,
            playback: PlaybackState::Stopped,
            art_revision: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeOsdState {
    pub active: bool,
    pub level: f32,
    pub muted: bool,
}

impl Default for VolumeOsdState {
    fn default() -> Self {
        Self {
            active: false,
            level: 0.0,
            muted: false,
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
pub struct UiSnapshot {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub content_opacity: f32,
    pub offset_x: f32,
    pub hovered: bool,
    pub title: String,
    pub artist: String,
    pub playback: PlaybackState,
    pub has_track: bool,
    pub art_revision: u64,
    pub bars: [f32; VISUALIZER_BARS],
    pub osd: VolumeOsdState,
    pub privacy: PrivacyState,
    pub activity: Option<ActivitySnapshot>,
    pub script_pill: Option<ScriptPillSnapshot>,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            width: 148.0,
            height: 32.0,
            corner_radius: 16.0,
            content_opacity: 0.0,
            offset_x: 0.0,
            hovered: false,
            title: String::new(),
            artist: String::new(),
            playback: PlaybackState::Stopped,
            has_track: false,
            art_revision: 0,
            bars: [0.0; VISUALIZER_BARS],
            osd: VolumeOsdState::default(),
            privacy: PrivacyState::default(),
            activity: None,
            script_pill: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateEffects {
    pub targets_changed: bool,
    pub visibility_changed: bool,
    pub visible: bool,
}

pub const CANVAS_MAX_WIDTH: f32 = 420.0;
pub const CANVAS_MAX_HEIGHT: f32 = 140.0;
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
    pub osd: VolumeOsdState,
    pub privacy: PrivacyState,
    pub activities: ActivityQueue,
    pub scripts: BTreeMap<String, ScriptOutputPayload>,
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
            osd: VolumeOsdState::default(),
            privacy: PrivacyState::default(),
            activities: ActivityQueue::default(),
            scripts: BTreeMap::new(),
        }
    }
}

impl NotchCore {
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

        if self.hovered {
            PillTarget {
                width: 360.0,
                height: 96.0,
                corner_radius: self.theme.corner_radius_expanded,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else if self.osd.active {
            PillTarget {
                width: 224.0,
                height: 38.0,
                corner_radius: 19.0,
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
        } else if self.active_script_pill().is_some() {
            PillTarget {
                width: 220.0,
                height: 34.0,
                corner_radius: 17.0,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else {
            let extra_w = if self.media.playback == PlaybackState::Playing {
                28.0
            } else if self.privacy.camera_active || self.privacy.mic_active {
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
            }
        }
    }

    /// Returns `false` when `hidden_fullscreen && config.general.hide_in_fullscreen`,
    /// and `true` otherwise.
    pub fn is_visible(&self) -> bool {
        todo!("Implement notch visibility rule")
    }

    /// Update fullscreen state and return transition effects:
    /// - Recompute visibility (`before` vs `after`) using `is_visible()`.
    /// - If the notch becomes hidden, force `hovered = false` and set `targets_changed = true`
    ///   when `hovered` changed.
    pub fn apply_fullscreen(&mut self, fullscreen: bool) -> StateEffects {
        let _ = fullscreen;
        todo!("Implement fullscreen state transition rule")
    }

    /// Update hover state and return transition effects:
    /// - When `!self.is_visible()`, ignore hover (`hovered` stays `false`).
    /// - Otherwise update `hovered` and set `targets_changed = true` only if it changed.
    pub fn apply_hover(&mut self, hovered: bool) -> StateEffects {
        let _ = hovered;
        todo!("Implement hover state transition rule")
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
        self.osd = VolumeOsdState {
            active: true,
            level: level.clamp(0.0, 1.0),
            muted,
        };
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
        self.scripts.retain(|id, _| {
            config.script_modules.iter().any(|m| &m.id == id)
        });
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
}
