/// Strip verbose Windows audio endpoint suffixes and role prefixes so device
/// chips remain crisp and readable inside compact pill buttons.
pub fn format_audio_device_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Output".to_string();
    }

    let mut core = trimmed.to_string();
    for prefix in [
        "Headphones (",
        "Headset (",
        "Speakers (",
        "Earphones (",
        "Line Out (",
        "Digital Output (",
    ] {
        if let Some(rest) = core.strip_prefix(prefix) {
            core = rest.strip_suffix(')').unwrap_or(rest).to_string();
            break;
        }
    }

    for clutter in [
        "Hands-Free AG Audio",
        "High Definition Audio",
        "HD Audio",
        "USB Audio Device",
        "USB Audio",
        "Stereo",
        "Hands-Free",
        "(R)",
        "(TM)",
    ] {
        core = core.replace(clutter, "");
    }

    let collapsed: Vec<&str> = core.split_whitespace().collect();
    let mut result = collapsed.join(" ");
    if result.ends_with(" Audio") && result.len() > " Audio".len() + 2 {
        result.truncate(result.len() - " Audio".len());
    }
    let final_str = result.trim_matches(|c: char| c == '-' || c == '(' || c == ')' || c.is_whitespace());
    if final_str.is_empty() {
        trimmed.to_string()
    } else {
        final_str.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_verbose_windows_audio_endpoint_names() {
        assert_eq!(
            format_audio_device_name("Headphones (Airdopes 300 Stereo)"),
            "Airdopes 300"
        );
        assert_eq!(
            format_audio_device_name("Headset (WH-1000XM5 Hands-Free AG Audio)"),
            "WH-1000XM5"
        );
        assert_eq!(
            format_audio_device_name("Speakers (Realtek High Definition Audio)"),
            "Realtek"
        );
        assert_eq!(
            format_audio_device_name("Speakers (Realtek(R) Audio)"),
            "Realtek"
        );
    }
}
