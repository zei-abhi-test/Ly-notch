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

    pub const fn from_rgba_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    Obsidian,
    Amoled,
    Midnight,
    Nord,
    Catppuccin,
}

impl ThemePreset {
    pub const ALL: [Self; 5] = [
        Self::Obsidian,
        Self::Amoled,
        Self::Midnight,
        Self::Nord,
        Self::Catppuccin,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Obsidian => "obsidian",
            Self::Amoled => "amoled",
            Self::Midnight => "midnight",
            Self::Nord => "nord",
            Self::Catppuccin => "catppuccin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Amoled => "AMOLED",
            Self::Midnight => "Midnight",
            Self::Nord => "Nord",
            Self::Catppuccin => "Catppuccin",
        }
    }

    pub fn from_name(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "amoled" | "oled" => Self::Amoled,
            "midnight" => Self::Midnight,
            "nord" => Self::Nord,
            "catppuccin" | "mocha" => Self::Catppuccin,
            _ => Self::Obsidian,
        }
    }

    pub fn to_theme_config(self) -> ThemeConfig {
        match self {
            Self::Obsidian => ThemeConfig {
                background: RgbaColor::from_rgb_u8(0x07, 0x08, 0x0A),
                card_surface: RgbaColor::from_rgb_u8(0x11, 0x12, 0x16),
                surface: RgbaColor::from_rgb_u8(0x1B, 0x1C, 0x22),
                border: RgbaColor::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x0F),
                text: RgbaColor::from_rgb_u8(0xFA, 0xFA, 0xFA),
                text_muted: RgbaColor::from_rgb_u8(0x9C, 0xA3, 0xAF),
                accent: RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
                corner_radius_idle: 16.0,
                corner_radius_expanded: 26.0,
            },
            Self::Amoled => ThemeConfig {
                background: RgbaColor::from_rgb_u8(0x00, 0x00, 0x00),
                card_surface: RgbaColor::from_rgb_u8(0x0C, 0x0C, 0x0F),
                surface: RgbaColor::from_rgb_u8(0x18, 0x18, 0x1B),
                border: RgbaColor::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x14),
                text: RgbaColor::from_rgb_u8(0xFF, 0xFF, 0xFF),
                text_muted: RgbaColor::from_rgb_u8(0xA1, 0xA1, 0xAA),
                accent: RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
                corner_radius_idle: 16.0,
                corner_radius_expanded: 26.0,
            },
            Self::Midnight => ThemeConfig {
                background: RgbaColor::from_rgb_u8(0x09, 0x0D, 0x16),
                card_surface: RgbaColor::from_rgb_u8(0x11, 0x18, 0x27),
                surface: RgbaColor::from_rgb_u8(0x1E, 0x29, 0x3B),
                border: RgbaColor::from_rgba_u8(0x93, 0xC5, 0xFD, 0x1A),
                text: RgbaColor::from_rgb_u8(0xF8, 0xFA, 0xFC),
                text_muted: RgbaColor::from_rgb_u8(0x94, 0xA3, 0xB8),
                accent: RgbaColor::from_rgb_u8(0x60, 0xA5, 0xFA),
                corner_radius_idle: 16.0,
                corner_radius_expanded: 26.0,
            },
            Self::Nord => ThemeConfig {
                background: RgbaColor::from_rgb_u8(0x2E, 0x34, 0x40),
                card_surface: RgbaColor::from_rgb_u8(0x3B, 0x42, 0x52),
                surface: RgbaColor::from_rgb_u8(0x43, 0x4C, 0x5E),
                border: RgbaColor::from_rgba_u8(0xEC, 0xEF, 0xF4, 0x1A),
                text: RgbaColor::from_rgb_u8(0xEC, 0xEF, 0xF4),
                text_muted: RgbaColor::from_rgb_u8(0xD8, 0xDE, 0xE9),
                accent: RgbaColor::from_rgb_u8(0x88, 0xC0, 0xD0),
                corner_radius_idle: 16.0,
                corner_radius_expanded: 24.0,
            },
            Self::Catppuccin => ThemeConfig {
                background: RgbaColor::from_rgb_u8(0x1E, 0x1E, 0x2E),
                card_surface: RgbaColor::from_rgb_u8(0x26, 0x26, 0x3A),
                surface: RgbaColor::from_rgb_u8(0x31, 0x32, 0x44),
                border: RgbaColor::from_rgba_u8(0xCD, 0xD6, 0xF4, 0x16),
                text: RgbaColor::from_rgb_u8(0xCD, 0xD6, 0xF4),
                text_muted: RgbaColor::from_rgb_u8(0xA6, 0xAD, 0xC8),
                accent: RgbaColor::from_rgb_u8(0xCB, 0xA6, 0xF7),
                corner_radius_idle: 16.0,
                corner_radius_expanded: 26.0,
            },
        }
    }
}

pub const ACCENT_SWATCHES: [&str; 6] = [
    "#38BDF8", // Sky
    "#FB7185", // Rose (Apple Music feel)
    "#22C55E", // Emerald
    "#A78BFA", // Violet
    "#F59E0B", // Amber
    "#F43F5E", // Crimson
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeConfig {
    pub background: RgbaColor,
    pub card_surface: RgbaColor,
    pub surface: RgbaColor,
    pub border: RgbaColor,
    pub text: RgbaColor,
    pub text_muted: RgbaColor,
    pub accent: RgbaColor,
    pub corner_radius_idle: f32,
    pub corner_radius_expanded: f32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        ThemePreset::Obsidian.to_theme_config()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_presets_resolve_cleanly_and_default_obsidian() {
        assert_eq!(ThemePreset::from_name("unknown"), ThemePreset::Obsidian);
        assert_eq!(ThemePreset::from_name("nord"), ThemePreset::Nord);
        assert_eq!(ThemePreset::from_name("Catppuccin"), ThemePreset::Catppuccin);
        assert_eq!(ThemeConfig::default(), ThemePreset::Obsidian.to_theme_config());
        for p in ThemePreset::ALL {
            assert_eq!(ThemePreset::from_name(p.id()), p);
        }
    }
}
