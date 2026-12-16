use crate::core::state::{RgbaColor, SystemOsdKind, ThemeConfig};

pub struct OsdPresentation {
    pub label: String,
    pub fill_ratio: Option<f32>,
    pub accent: RgbaColor,
}

pub fn present_system_osd(kind: SystemOsdKind, theme: &ThemeConfig) -> OsdPresentation {
    match kind {
        SystemOsdKind::Volume { level, muted } => OsdPresentation {
            label: if muted {
                "MUTED".to_string()
            } else {
                format!("VOL {}%", (level * 100.0).round() as u32)
            },
            fill_ratio: Some(if muted { 0.0 } else { level.clamp(0.0, 1.0) }),
            accent: theme.accent,
        },
        SystemOsdKind::Brightness { percent } => OsdPresentation {
            label: format!("BRI {percent}%"),
            fill_ratio: Some((percent as f32 / 100.0).clamp(0.0, 1.0)),
            accent: RgbaColor::from_rgb_u8(0xFA, 0xCC, 0x15),
        },
        SystemOsdKind::CapsLock { enabled } => OsdPresentation {
            label: if enabled {
                "CAPS ON".to_string()
            } else {
                "CAPS OFF".to_string()
            },
            fill_ratio: None,
            accent: if enabled {
                theme.accent
            } else {
                theme.surface
            },
        },
        SystemOsdKind::MicMute { muted } => OsdPresentation {
            label: if muted {
                "MIC MUTED".to_string()
            } else {
                "MIC LIVE".to_string()
            },
            fill_ratio: None,
            accent: if muted {
                RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44)
            } else {
                RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E)
            },
        },
        SystemOsdKind::Battery { percent, charging } => OsdPresentation {
            label: if charging {
                format!("CHG {percent}%")
            } else {
                format!("BAT {percent}%")
            },
            fill_ratio: Some((percent as f32 / 100.0).clamp(0.0, 1.0)),
            accent: if charging {
                RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E)
            } else if percent <= 20 {
                RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44)
            } else {
                theme.accent
            },
        },
        SystemOsdKind::ShelfSaved { count } => OsdPresentation {
            label: if count <= 1 {
                "Shelf · Saved".to_string()
            } else {
                format!("Shelf ({count}) · Saved")
            },
            fill_ratio: None,
            accent: theme.accent,
        },
    }
}
