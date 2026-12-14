#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlatformEvent {
    CursorMoved { x: f32, y: f32 },
    FullscreenChanged(bool),
    DpiChanged {
        dpi: u32,
        rect_x: i32,
        rect_y: i32,
    },
    MonitorLayoutChanged,
    ConfigFileChanged,
    TrayReloadRequested,
    TrayExitRequested,
}
