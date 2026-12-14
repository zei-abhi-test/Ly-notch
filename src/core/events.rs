use std::path::PathBuf;

use crate::core::activities::{LiveActivityPayload, ScriptOutputPayload};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaControlAction {
    TogglePlayPause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPill {
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformEvent {
    CursorMoved { x: f32, y: f32 },
    PointerDown { x: f32, y: f32 },
    PointerClicked { x: f32, y: f32 },
    DragOutRequested { x: f32, y: f32 },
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
    AudioPcmFrame {
        samples: Vec<f32>,
        sample_rate: u32,
    },
    VolumeChanged {
        level: f32,
        muted: bool,
    },
    BrightnessChanged(u8),
    CapsLockChanged(bool),
    PowerStatusChanged {
        percent: u8,
        charging: bool,
    },
    OsdExpired,
    PrivacyChanged {
        camera: bool,
        mic: bool,
    },
    ActivityReceived(LiveActivityPayload),
    ActivityTick,
    ScriptModuleUpdated {
        id: String,
        payload: Option<ScriptOutputPayload>,
    },
    TimerSecondTick,
    TrayToggleTimerRequested,
    ShelfDragState(bool),
    FilesDropped(Vec<PathBuf>),
    NotificationReceived(NotificationPill),
    NotificationExpired,
    TrayReloadRequested,
    TrayExitRequested,
}
