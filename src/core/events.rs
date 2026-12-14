#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlatformEvent {
    CursorMoved { x: f32, y: f32 },
    TrayReloadRequested,
    TrayExitRequested,
}
