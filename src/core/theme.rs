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
        Self {
            background: RgbaColor::from_rgb_u8(0x08, 0x09, 0x0C),
            card_surface: RgbaColor::from_rgb_u8(0x11, 0x13, 0x18),
            surface: RgbaColor::from_rgb_u8(0x1C, 0x1F, 0x26),
            border: RgbaColor::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x14),
            text: RgbaColor::from_rgb_u8(0xFA, 0xFA, 0xFA),
            text_muted: RgbaColor::from_rgb_u8(0x9C, 0xA3, 0xAF),
            accent: RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
            corner_radius_idle: 16.0,
            corner_radius_expanded: 24.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_obsidian_palette_and_radii_match_spec() {
        let t = ThemeConfig::default();
        assert!((t.corner_radius_idle - 16.0).abs() < 1e-3);
        assert!((t.corner_radius_expanded - 24.0).abs() < 1e-3);
        assert!((t.border.a - (0x14 as f32 / 255.0)).abs() < 1e-3);
    }
}
