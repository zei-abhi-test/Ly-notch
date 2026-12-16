use crate::core::config::parse_hex_color;
use crate::core::state::RgbaColor;

pub fn domain_subtitle(url: &str) -> String {
    let trimmed = url.trim();
    let no_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = no_scheme.split('/').next().unwrap_or(no_scheme);
    let clean = host.strip_prefix("www.").unwrap_or(host);
    clean.split(':').next().unwrap_or(clean).to_string()
}

pub fn short_browser_tag(browser_name: &str) -> &str {
    let lower = browser_name.to_ascii_lowercase();
    if lower.contains("chrome") {
        "Chrome"
    } else if lower.contains("opera") {
        "Opera"
    } else if lower.contains("brave") {
        "Brave"
    } else if lower.contains("edge") {
        "Edge"
    } else if lower.contains("firefox") {
        "Firefox"
    } else if lower.contains("vivaldi") {
        "Vivaldi"
    } else if lower.contains("arc") {
        "Arc"
    } else {
        let trimmed = browser_name.trim();
        if trimmed.is_empty() { "Web" } else { trimmed }
    }
}

pub fn browser_accent_color(
    browser_name: &str,
    accent_hex: &str,
    fallback: RgbaColor,
) -> RgbaColor {
    if let Some(parsed) = parse_hex_color(accent_hex) {
        return parsed;
    }
    match short_browser_tag(browser_name) {
        "Chrome" => RgbaColor::from_rgb_u8(0x42, 0x85, 0xF4),
        "Opera" => RgbaColor::from_rgb_u8(0xFF, 0x1B, 0x2D),
        "Brave" => RgbaColor::from_rgb_u8(0xFB, 0x54, 0x2B),
        "Edge" => RgbaColor::from_rgb_u8(0x00, 0x78, 0xD7),
        "Firefox" => RgbaColor::from_rgb_u8(0xFF, 0x71, 0x39),
        "Vivaldi" => RgbaColor::from_rgb_u8(0xEF, 0x39, 0x39),
        "Arc" => RgbaColor::from_rgb_u8(0x63, 0x66, 0xF1),
        _ => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_domain_and_browser_tag_cleanly() {
        assert_eq!(
            domain_subtitle("https://mail.google.com/mail/u/0/#inbox"),
            "mail.google.com"
        );
        assert_eq!(short_browser_tag("Google Chrome"), "Chrome");
        assert_eq!(short_browser_tag("Opera"), "Opera");
        let fallback = RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8);
        let red = browser_accent_color("Opera", "", fallback);
        assert!(red.r > 0.9 && red.g < 0.2);
    }
}
