use crate::core::theme::RgbaColor;
use crate::ui::geometry::PillRect;
use crate::ui::hit_test::RectF;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BentoGridLayout {
    pub top_left: RectF,
    pub top_right: RectF,
    pub bottom_left: RectF,
    pub bottom_right: RectF,
}

pub fn compute_bento_layout(pill: PillRect, content_top_offset: f32) -> BentoGridLayout {
    let pad_x = 14.0;
    let gap = 10.0;
    let bottom_pad = 12.0;

    let inner_x = pill.x + pad_x;
    let inner_y = pill.y + content_top_offset;
    let inner_w = (pill.width - pad_x * 2.0).max(200.0);
    let inner_h = (pill.height - content_top_offset - bottom_pad).max(160.0);

    let left_w = ((inner_w - gap) * 0.54).round();
    let right_w = (inner_w - gap - left_w).max(80.0);
    let top_h = ((inner_h - gap) * 0.50).round();
    let bot_h = (inner_h - gap - top_h).max(76.0);

    BentoGridLayout {
        top_left: RectF::new(inner_x, inner_y, left_w, top_h),
        top_right: RectF::new(inner_x + left_w + gap, inner_y, right_w, top_h),
        bottom_left: RectF::new(inner_x, inner_y + top_h + gap, left_w, bot_h),
        bottom_right: RectF::new(inner_x + left_w + gap, inner_y + top_h + gap, right_w, bot_h),
    }
}

pub fn short_source_badge(source_app: &str) -> (&'static str, RgbaColor) {
    let lower = source_app.to_ascii_lowercase();
    if lower.contains("spotify") {
        ("Spotify", RgbaColor::from_rgb_u8(0x1D, 0xB9, 0x54))
    } else if lower.contains("brave") {
        ("Brave", RgbaColor::from_rgb_u8(0xFB, 0x92, 0x3C))
    } else if lower.contains("chrome") {
        ("Chrome", RgbaColor::from_rgb_u8(0x42, 0x85, 0xF4))
    } else if lower.contains("edge") || lower.contains("msedge") {
        ("Edge", RgbaColor::from_rgb_u8(0x0E, 0xA5, 0xE9))
    } else if lower.contains("firefox") {
        ("Firefox", RgbaColor::from_rgb_u8(0xF9, 0x73, 0x16))
    } else if lower.contains("music") || lower.contains("itunes") {
        ("Music", RgbaColor::from_rgb_u8(0xFB, 0x71, 0x85))
    } else if lower.contains("vlc") {
        ("VLC", RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B))
    } else if source_app.trim().is_empty() {
        ("Media", RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8))
    } else {
        ("Playing", RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bento_grid_stays_inside_580x280_pill() {
        let pill = PillRect {
            x: 42.0,
            y: 8.0,
            width: 580.0,
            height: 280.0,
            radius: 26.0,
        };
        let grid = compute_bento_layout(pill, 34.0);
        assert!(grid.top_left.x >= pill.x + 14.0);
        assert!(grid.top_right.x + grid.top_right.width <= pill.x + pill.width - 13.5);
        assert!(grid.bottom_right.y + grid.bottom_right.height <= pill.y + pill.height - 11.5);
    }
}
