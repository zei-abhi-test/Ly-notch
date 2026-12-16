use std::collections::HashMap;

use crate::core::events::AudioOutputDevice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioDeviceGlyph {
    Speaker,
    Headphones,
    HeadsetMic,
}

fn split_base_and_profile(raw: &str) -> (String, Option<&'static str>, AudioDeviceGlyph) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ("Output".to_string(), None, AudioDeviceGlyph::Speaker);
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut glyph = if lower.starts_with("headset") || lower.contains("hands-free") {
        AudioDeviceGlyph::HeadsetMic
    } else if lower.starts_with("headphones") || lower.starts_with("earphones") || lower.contains("stereo") {
        AudioDeviceGlyph::Headphones
    } else {
        AudioDeviceGlyph::Speaker
    };

    let profile = if lower.contains("hands-free") {
        Some("Hands-Free")
    } else if lower.contains("stereo") {
        Some("Stereo")
    } else {
        None
    };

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
    let base = if final_str.is_empty() {
        trimmed.to_string()
    } else {
        final_str.to_string()
    };

    if glyph == AudioDeviceGlyph::Speaker
        && (lower.contains("bluetooth") || lower.contains("airpods") || lower.contains("buds"))
    {
        glyph = AudioDeviceGlyph::Headphones;
    }

    (base, profile, glyph)
}

/// Strip verbose Windows audio endpoint suffixes so single device chips remain concise.
#[cfg(test)]
pub fn format_audio_device_name(raw: &str) -> String {
    split_base_and_profile(raw).0
}

/// Format output endpoints cleanly while preserving profile labels (`Stereo` vs `Hands-Free`)
/// whenever multiple endpoints share a base device name or a headset exposes a voice profile.
pub fn format_audio_device_chips(devices: &[AudioOutputDevice]) -> Vec<(String, AudioDeviceGlyph)> {
    let parsed: Vec<(String, Option<&'static str>, AudioDeviceGlyph)> = devices
        .iter()
        .map(|d| {
            let (base, prof, mut glyph) = split_base_and_profile(&d.name);
            if d.is_bluetooth && glyph == AudioDeviceGlyph::Speaker {
                glyph = AudioDeviceGlyph::Headphones;
            }
            (base, prof, glyph)
        })
        .collect();

    let mut counts: HashMap<String, usize> = HashMap::new();
    for (base, _, _) in &parsed {
        *counts.entry(base.to_ascii_lowercase()).or_insert(0) += 1;
    }

    parsed
        .into_iter()
        .map(|(base, prof, glyph)| {
            let dup = counts
                .get(&base.to_ascii_lowercase())
                .copied()
                .unwrap_or(1)
                > 1;
            let label = match prof {
                Some(p) if dup || p == "Hands-Free" => format!("{base} · {p}"),
                _ => base,
            };
            (label, glyph)
        })
        .collect()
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

    #[test]
    fn distinguishes_duplicate_bluetooth_profiles() {
        let list = vec![
            AudioOutputDevice {
                id: "1".into(),
                name: "Headphones (Airdopes 300 Stereo)".into(),
                is_default: true,
                is_bluetooth: true,
            },
            AudioOutputDevice {
                id: "2".into(),
                name: "Headset (Airdopes 300 Hands-Free AG Audio)".into(),
                is_default: false,
                is_bluetooth: true,
            },
            AudioOutputDevice {
                id: "3".into(),
                name: "Speakers (Realtek(R) Audio)".into(),
                is_default: false,
                is_bluetooth: false,
            },
        ];
        let chips = format_audio_device_chips(&list);
        assert_eq!(chips[0], ("Airdopes 300 · Stereo".into(), AudioDeviceGlyph::Headphones));
        assert_eq!(
            chips[1],
            ("Airdopes 300 · Hands-Free".into(), AudioDeviceGlyph::HeadsetMic)
        );
        assert_eq!(chips[2], ("Realtek".into(), AudioDeviceGlyph::Speaker));
    }
}
