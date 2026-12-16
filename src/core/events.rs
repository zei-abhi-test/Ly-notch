use std::path::PathBuf;

use crate::core::activities::{LiveActivityPayload, ScriptOutputPayload};
use crate::core::config::LinkShortcutConfig;
use crate::core::shelf::ShelfItem;
use crate::core::theme::ThemePreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaTrack {
    pub title: String,
    pub artist: String,
    pub album_art: Option<Vec<u8>>,
    pub source_app: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaControlAction {
    TogglePlayPause,
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherIcon {
    Sun,
    PartlyCloudy,
    Cloudy,
    Rain,
    Storm,
    Snow,
    Fog,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherData {
    pub city: String,
    pub temp_display: String,
    pub condition: String,
    pub icon: WeatherIcon,
    pub loaded: bool,
}

impl Default for WeatherData {
    fn default() -> Self {
        Self {
            city: "Weather".to_string(),
            temp_display: "--°".to_string(),
            condition: "Loading…".to_string(),
            icon: WeatherIcon::Sun,
            loaded: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Dashboard,
    Media,
    Timer,
    Audio,
    SysMon,
    Links,
    Activity,
    Shelf,
    Theme,
}

impl CardKind {
    pub fn from_config_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dashboard" | "home" => Some(Self::Dashboard),
            "media" => Some(Self::Media),
            "timer" => Some(Self::Timer),
            "audio" => Some(Self::Audio),
            "stats" | "sysmon" | "system_monitor" => Some(Self::SysMon),
            "links" => Some(Self::Links),
            "live" | "activity" => Some(Self::Activity),
            "shelf" | "file_shelf" => Some(Self::Shelf),
            "theme" | "customize" => Some(Self::Theme),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_bluetooth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiAction {
    SelectCard(CardKind),
    SwapDetachedBubble,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeekRatio(f32),
    MediaCycleSession,
    TimerToggle,
    TimerReset,
    TimerAddMinute,
    TimerToggleMode,
    TimerSetPreset(u32),
    TimerDismissAlert,
    ShelfClear,
    ShelfRemove(usize),
    ShelfStartDragOut(Option<usize>),
    ShelfToggleAutoCapture,
    ShelfRecallItem(usize),
    ActivityDismiss,
    NotificationDismiss,
    NotificationActivate,
    VolumeScrollDelta(i16),
    VolumeSetLevel(f32),
    VolumeMuteToggle,
    SelectAudioDevice(usize),
    MicMuteToggle,
    OpenLink(usize),
    DeleteLink(usize),
    OpenAddLinkDialog,
    CalendarPrevMonth,
    CalendarNextMonth,
    WeatherRefresh,
    DashboardCycleStatus,
    ThemeSetPreset(ThemePreset),
    ThemeSetAccent(usize),
    ThemeAdjustWidth(f32),
    ThemeAdjustHeight(f32),
    ThemeAdjustScale(f32),
    ThemeResetDefaults,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformCommand {
    SmtcControl(MediaControlAction),
    SmtcSeekRatio(f32),
    SmtcCycleSession,
    SyncFocusTimer(Option<u32>),
    ScheduleAlertTimer(Option<u32>),
    PlayTimerChime,
    StartShelfDragOut(Vec<PathBuf>),
    CopyShelfItem(ShelfItem),
    OpenShelfFile(PathBuf),
    ScheduleShelfFlashTimer(u32),
    AdjustVolumeSteps(i16),
    SetVolumeLevel(f32),
    ToggleRenderMute,
    SetDefaultAudioDevice(String),
    ToggleMicMute,
    LaunchLink(LinkShortcutConfig),
    SaveConfigLinks,
    SaveConfig,
    SyncWindowCanvasSize,
    RefreshWeather,
    OpenAddLinkDialog,
    DismissNotification(u32),
    ActivateNotification {
        id: u32,
        app: String,
        aumid: String,
    },
    RenderNow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPill {
    pub id: u32,
    pub aumid: String,
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformEvent {
    CursorMoved { x: f32, y: f32 },
    PointerMove { x: f32, y: f32 },
    PointerDown { x: f32, y: f32 },
    PointerUp { x: f32, y: f32 },
    PointerCancel,
    MouseWheel { x: f32, y: f32, delta: i16 },
    DragOutRequested { x: f32, y: f32 },
    ForegroundAppChanged,
    FullscreenChanged(bool),
    DpiChanged {
        dpi: u32,
        rect_x: i32,
        rect_y: i32,
    },
    MonitorLayoutChanged,
    ConfigFileChanged,
    MediaMetadataUpdated(Option<MediaTrack>),
    MediaPlaybackChanged(PlaybackState),
    MediaTimeline {
        position_ms: u64,
        duration_ms: u64,
    },
    MediaTick,
    MediaSessionsChanged {
        count: usize,
        active_index: usize,
        app_name: String,
    },
    AudioOutputChanged {
        device_name: String,
        is_bluetooth: bool,
    },
    MicMuteChanged {
        muted: bool,
    },
    AudioPcmFrame {
        samples: Vec<f32>,
        sample_rate: u32,
    },
    VolumeSynced {
        level: f32,
        muted: bool,
    },
    VolumeChanged {
        level: f32,
        muted: bool,
    },
    AudioDeviceListUpdated(Vec<AudioOutputDevice>),
    BrightnessChanged(u8),
    CapsLockChanged(bool),
    PowerStatusChanged {
        percent: u8,
        charging: bool,
    },
    AlertExpired,
    PrivacyChanged {
        camera: bool,
        mic: bool,
        mic_app: Option<String>,
    },
    WeatherUpdated(WeatherData),
    WeatherTick,
    ActivityReceived(LiveActivityPayload),
    ActivityTick,
    ScriptModuleUpdated {
        id: String,
        payload: Option<ScriptOutputPayload>,
    },
    TimerTick,
    SysMonTick,
    LinkSaved(LinkShortcutConfig),
    TrayToggleTimerRequested,
    ShelfDragState(bool),
    FilesDropped(Vec<PathBuf>),
    ClipboardChanged,
    ShelfFlashExpired,
    #[cfg_attr(not(feature = "notifications-winrt"), allow(dead_code))]
    NotificationReceived(NotificationPill),
    #[cfg_attr(not(feature = "notifications-winrt"), allow(dead_code))]
    NotificationRemoved(u32),
    TrayReloadRequested,
    TrayToggleHideRequested,
    HotkeyToggleHide,
    TrayExitRequested,
}
