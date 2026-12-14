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

pub const CANVAS_MAX_WIDTH: f32 = 420.0;
pub const CANVAS_MAX_HEIGHT: f32 = 140.0;
pub const TOP_PADDING: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct NotchCore {
    pub hovered: bool,
    pub should_exit: bool,
    pub theme: ThemeConfig,
}

impl Default for NotchCore {
    fn default() -> Self {
        Self {
            hovered: false,
            should_exit: false,
            theme: ThemeConfig::default(),
        }
    }
}

impl NotchCore {
    pub fn target(&self) -> PillTarget {
        if self.hovered {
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

    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        true
    }

    pub fn handle_event(&mut self, event: PlatformEvent) {
        match event {
            PlatformEvent::CursorMoved { .. } => {}
            PlatformEvent::TrayReloadRequested => {}
            PlatformEvent::TrayExitRequested => {
                self.should_exit = true;
            }
        }
    }
}
