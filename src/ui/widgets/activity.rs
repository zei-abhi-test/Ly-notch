use crate::core::activities::ActivityStatus;
use crate::core::state::{RgbaColor, ThemeConfig};

pub fn status_color(status: ActivityStatus, custom_accent: Option<RgbaColor>, theme: &ThemeConfig) -> RgbaColor {
    if let Some(accent) = custom_accent {
        return accent;
    }
    match status {
        ActivityStatus::Running => theme.accent,
        ActivityStatus::NeedsAttention => RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B),
        ActivityStatus::Success => RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E),
        ActivityStatus::Error => RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44),
        ActivityStatus::Dismiss => theme.surface,
    }
}
