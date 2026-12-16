use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::core::theme::{RgbaColor, ThemeConfig, ThemePreset};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorSelection {
    Primary,
    Index(usize),
}

impl Default for MonitorSelection {
    fn default() -> Self {
        Self::Primary
    }
}

impl Serialize for MonitorSelection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Primary => serializer.serialize_str("primary"),
            Self::Index(idx) => serializer.serialize_u64(*idx as u64),
        }
    }
}

impl<'de> Deserialize<'de> for MonitorSelection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawMonitor {
            Text(String),
            Index(usize),
        }

        match RawMonitor::deserialize(deserializer)? {
            RawMonitor::Text(s) if s.eq_ignore_ascii_case("primary") => Ok(Self::Primary),
            RawMonitor::Text(s) => s
                .parse::<usize>()
                .map(Self::Index)
                .map_err(|_| serde::de::Error::custom(format!("invalid monitor selector: {s}"))),
            RawMonitor::Index(idx) => Ok(Self::Index(idx)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyCombo {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub vk: u32,
}

impl HotkeyCombo {
    pub fn default_win_j() -> Self {
        Self {
            win: true,
            ctrl: false,
            alt: false,
            shift: false,
            vk: 0x4A,
        }
    }

    pub fn fallback_ctrl_alt_j() -> Self {
        Self {
            win: false,
            ctrl: true,
            alt: true,
            shift: false,
            vk: 0x4A,
        }
    }
}

pub fn parse_hotkey_spec(raw: &str) -> Option<HotkeyCombo> {
    let mut combo = HotkeyCombo {
        win: false,
        ctrl: false,
        alt: false,
        shift: false,
        vk: 0,
    };
    for part in raw.split('+') {
        let token = part.trim().to_ascii_lowercase();
        if token.is_empty() {
            continue;
        }
        match token.as_str() {
            "win" | "super" | "meta" => combo.win = true,
            "ctrl" | "control" => combo.ctrl = true,
            "alt" => combo.alt = true,
            "shift" => combo.shift = true,
            other => {
                if other.len() == 1 {
                    let ch = other.as_bytes()[0];
                    if ch.is_ascii_alphanumeric() {
                        combo.vk = ch.to_ascii_uppercase() as u32;
                    } else {
                        return None;
                    }
                } else if let Some(num) = other.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
                {
                    if (1..=24).contains(&num) {
                        combo.vk = 0x6F + num;
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            }
        }
    }
    if combo.vk == 0 || (!combo.win && !combo.ctrl && !combo.alt && !combo.shift) {
        None
    } else {
        Some(combo)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GeneralConfig {
    pub monitor: MonitorSelection,
    pub hide_in_fullscreen: bool,
    pub top_margin: i32,
    pub titlebar_dodge: bool,
    pub auto_collapse_on_link_open: bool,
    pub toggle_hotkey: String,
    pub pinned_tab: Option<String>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            monitor: MonitorSelection::Primary,
            hide_in_fullscreen: true,
            top_margin: 0,
            titlebar_dodge: true,
            auto_collapse_on_link_open: true,
            toggle_hotkey: "Win+J".to_string(),
            pinned_tab: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PhysicsConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            stiffness: 380.0,
            damping: 28.0,
            mass: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeToml {
    pub preset: String,
    pub background: Option<String>,
    pub card_surface: Option<String>,
    pub surface: Option<String>,
    pub border: Option<String>,
    pub text: Option<String>,
    pub text_muted: Option<String>,
    pub accent: Option<String>,
    pub corner_radius_idle: f32,
    pub corner_radius_expanded: f32,
}

impl Default for ThemeToml {
    fn default() -> Self {
        Self {
            preset: "obsidian".to_string(),
            background: None,
            card_surface: None,
            surface: None,
            border: None,
            text: None,
            text_muted: None,
            accent: None,
            corner_radius_idle: 16.0,
            corner_radius_expanded: 26.0,
        }
    }
}

impl ThemeToml {
    pub fn to_theme_config(&self) -> ThemeConfig {
        let base = ThemePreset::from_name(&self.preset).to_theme_config();
        let bg = self
            .background
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or(base.background);
        let surf = self
            .surface
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or(base.surface);
        let card = self
            .card_surface
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or(base.card_surface);
        ThemeConfig {
            background: bg,
            card_surface: card,
            surface: surf,
            border: self
                .border
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(base.border),
            text: self
                .text
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(base.text),
            text_muted: self
                .text_muted
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(base.text_muted),
            accent: self
                .accent
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(base.accent),
            corner_radius_idle: self.corner_radius_idle.max(0.0),
            corner_radius_expanded: self.corner_radius_expanded.max(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SizeConfig {
    pub compact_width: f32,
    pub compact_height: f32,
    pub dashboard_width: f32,
    pub dashboard_height: f32,
    pub ui_scale: f32,
}

impl Default for SizeConfig {
    fn default() -> Self {
        Self {
            compact_width: 152.0,
            compact_height: 32.0,
            dashboard_width: 580.0,
            dashboard_height: 280.0,
            ui_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DashboardConfig {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub temperature_unit: String,
    pub widgets: Vec<String>,
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            city: "Bengaluru".to_string(),
            latitude: 12.9716,
            longitude: 77.5946,
            temperature_unit: "celsius".to_string(),
            widgets: vec![
                "media".to_string(),
                "shelf".to_string(),
                "calendar".to_string(),
                "weather".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ModulesConfig {
    pub media: bool,
    pub visualizer: bool,
    pub system_osd: bool,
    pub privacy_dots: bool,
    pub notifications: bool,
    pub file_shelf: bool,
    pub timer: bool,
    pub ipc: bool,
    pub system_monitor: bool,
    pub links: bool,
}

impl Default for ModulesConfig {
    fn default() -> Self {
        Self {
            media: true,
            visualizer: true,
            system_osd: true,
            privacy_dots: true,
            notifications: false,
            file_shelf: true,
            timer: true,
            ipc: true,
            system_monitor: true,
            links: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct LinkShortcutConfig {
    pub id: String,
    pub label: String,
    pub url: String,
    pub browser_name: String,
    pub browser_exe: String,
    pub browser_args: Vec<String>,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScriptModuleConfig {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub mode: String,
    pub interval_ms: u64,
}

impl Default for ScriptModuleConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            command: String::new(),
            args: Vec::new(),
            mode: "interval".to_string(),
            interval_ms: 5000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct NotchConfig {
    pub general: GeneralConfig,
    pub physics: PhysicsConfig,
    pub theme: ThemeToml,
    pub size: SizeConfig,
    pub dashboard: DashboardConfig,
    pub modules: ModulesConfig,
    pub script_modules: Vec<ScriptModuleConfig>,
    pub links: Vec<LinkShortcutConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    Media,
    Visualizer,
    SystemOsd,
    PrivacyDots,
    Notifications,
    FileShelf,
    Timer,
    Ipc,
    SystemMonitor,
    Links,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleDiff {
    pub enabled: Vec<ModuleKind>,
    pub disabled: Vec<ModuleKind>,
}

/// Compare `old` and `new` `[modules]` toggles and return which modules
/// transitioned from `false -> true` (`enabled`) and `true -> false` (`disabled`).
///
/// Unchanged flags MUST NOT appear in either list.
pub fn diff_modules(old: &ModulesConfig, new: &ModulesConfig) -> ModuleDiff {
    let pairs = [
        (ModuleKind::Media, old.media, new.media),
        (ModuleKind::Visualizer, old.visualizer, new.visualizer),
        (ModuleKind::SystemOsd, old.system_osd, new.system_osd),
        (ModuleKind::PrivacyDots, old.privacy_dots, new.privacy_dots),
        (ModuleKind::Notifications, old.notifications, new.notifications),
        (ModuleKind::FileShelf, old.file_shelf, new.file_shelf),
        (ModuleKind::Timer, old.timer, new.timer),
        (ModuleKind::Ipc, old.ipc, new.ipc),
        (ModuleKind::SystemMonitor, old.system_monitor, new.system_monitor),
        (ModuleKind::Links, old.links, new.links),
    ];

    let mut diff = ModuleDiff::default();
    for (kind, was, now) in pairs {
        if !was && now {
            diff.enabled.push(kind);
        } else if was && !now {
            diff.disabled.push(kind);
        }
    }
    diff
}

pub fn parse_config(toml_str: &str) -> Result<NotchConfig, toml::de::Error> {
    toml::from_str(toml_str)
}

pub fn serialize_default_config() -> String {
    toml::to_string_pretty(&NotchConfig::default()).unwrap_or_default()
}

pub fn parse_hex_color(input: &str) -> Option<RgbaColor> {
    let hex = input.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(RgbaColor::from_rgb_u8(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(RgbaColor {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a: a as f32 / 255.0,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spec_toml_and_monitor_variants() {
        let raw = r##"
[general]
monitor = 1
hide_in_fullscreen = false
top_margin = 6
titlebar_dodge = false

[physics]
stiffness = 450.0
damping = 30.0
mass = 1.2

[theme]
background = "#101014"
accent = "#FF550080"
corner_radius_idle = 14.0
corner_radius_expanded = 24.0

[modules]
media = false
notifications = true
"##;

        let cfg = parse_config(raw).expect("valid config.toml");
        assert_eq!(cfg.general.monitor, MonitorSelection::Index(1));
        assert!(!cfg.general.hide_in_fullscreen);
        assert_eq!(cfg.general.top_margin, 6);
        assert_eq!(cfg.physics.stiffness, 450.0);

        let theme = cfg.theme.to_theme_config();
        assert!((theme.accent.r - 1.0).abs() < 1e-3);
        assert!((theme.accent.a - (128.0 / 255.0)).abs() < 1e-2);
        assert!(!cfg.modules.media);
        assert!(cfg.modules.notifications);
        assert!(cfg.modules.ipc);
    }

    #[test]
    fn empty_toml_uses_spec_defaults() {
        let cfg = parse_config("").expect("empty toml uses defaults");
        assert_eq!(cfg, NotchConfig::default());
    }

    #[test]
    fn diff_modules_reports_only_changed_flags() {
        let old = ModulesConfig::default();
        let mut new = old;
        new.media = false;
        new.visualizer = false;
        new.notifications = true;

        let diff = diff_modules(&old, &new);
        assert_eq!(diff.enabled, vec![ModuleKind::Notifications]);
        assert_eq!(diff.disabled, vec![ModuleKind::Media, ModuleKind::Visualizer]);
    }

    #[test]
    fn diff_modules_identical_configs_is_empty() {
        let cfg = ModulesConfig::default();
        let diff = diff_modules(&cfg, &cfg);
        assert!(diff.enabled.is_empty());
        assert!(diff.disabled.is_empty());
    }

    #[test]
    fn parses_browser_pinned_links_toml() {
        let raw = r##"
[[links]]
id = "work-gmail"
label = "Work Gmail"
url = "https://mail.google.com"
browser_name = "Google Chrome"
browser_exe = "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"
browser_args = ["--profile-directory=Profile 1"]
accent = "#4285F4"
"##;
        let cfg = parse_config(raw).expect("valid links toml");
        assert_eq!(cfg.links.len(), 1);
        assert_eq!(cfg.links[0].label, "Work Gmail");
        assert_eq!(cfg.links[0].browser_args, vec!["--profile-directory=Profile 1"]);
    }

    #[test]
    fn parses_toggle_hotkey_combos() {
        assert_eq!(parse_hotkey_spec("Win+J"), Some(HotkeyCombo::default_win_j()));
        assert_eq!(
            parse_hotkey_spec("Ctrl+Alt+J"),
            Some(HotkeyCombo::fallback_ctrl_alt_j())
        );
        assert_eq!(parse_hotkey_spec("invalid"), None);
    }
}
