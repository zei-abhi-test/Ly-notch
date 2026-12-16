use crate::core::state::RgbaColor;

pub fn shelf_badge_color(tag: &str) -> RgbaColor {
    match tag {
        "IMG" => RgbaColor::from_rgb_u8(0xA7, 0x8B, 0xFA),
        "LINK" => RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
        "FILE" => RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E),
        "TEXT" => RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B),
        _ => RgbaColor::from_rgb_u8(0x94, 0xA3, 0xB8),
    }
}

#[cfg(test)]
mod tests {
    use super::shelf_badge_color;

    #[test]
    fn badge_colors_distinguish_shelf_item_types() {
        assert!(shelf_badge_color("LINK").b > shelf_badge_color("LINK").r);
        assert!(shelf_badge_color("FILE").g > shelf_badge_color("FILE").r);
        assert!(shelf_badge_color("TEXT").r > shelf_badge_color("TEXT").b);
    }
}
