use crate::core::config::NotchConfig;
use crate::core::events::PlatformEvent;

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiSnapshot {
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub content_opacity: f32,
    pub offset_x: f32,
    pub hovered: bool,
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
        }
    }
}

impl NotchCore {
    pub fn target(&self) -> PillTarget {
        if self.hovered && self.is_visible() {
            PillTarget {
                width: 340.0,
                height: 76.0,
                corner_radius: self.theme.corner_radius_expanded,
                content_opacity: 1.0,
                offset_x: 0.0,
            }
        } else {
            PillTarget {
                width: 148.0,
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

    pub fn apply_config(&mut self, config: NotchConfig) -> StateEffects {
        let was_visible = self.is_visible();
        self.theme = config.theme.to_theme_config();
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
