use crate::ui::geometry::PillRect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerAction {
    ToggleStartPause,
    Reset,
    Preset25,
    Preset5,
}

#[derive(Debug, Clone, Copy)]
pub struct TimerButtonRects {
    pub toggle: (f32, f32, f32, f32),
    pub reset: (f32, f32, f32, f32),
    pub preset25: (f32, f32, f32, f32),
    pub preset5: (f32, f32, f32, f32),
}

pub fn timer_button_rects(pill: PillRect) -> TimerButtonRects {
    let y = pill.y + pill.height - 32.0;
    let h = 22.0;
    TimerButtonRects {
        toggle: (pill.x + 16.0, y, 64.0, h),
        reset: (pill.x + 86.0, y, 52.0, h),
        preset25: (pill.x + 144.0, y, 42.0, h),
        preset5: (pill.x + 192.0, y, 36.0, h),
    }
}

pub fn hit_test_timer_controls(x: f32, y: f32, pill: PillRect) -> Option<TimerAction> {
    let r = timer_button_rects(pill);
    if in_rect(x, y, r.toggle) {
        Some(TimerAction::ToggleStartPause)
    } else if in_rect(x, y, r.reset) {
        Some(TimerAction::Reset)
    } else if in_rect(x, y, r.preset25) {
        Some(TimerAction::Preset25)
    } else if in_rect(x, y, r.preset5) {
        Some(TimerAction::Preset5)
    } else {
        None
    }
}

fn in_rect(x: f32, y: f32, rect: (f32, f32, f32, f32)) -> bool {
    x >= rect.0 && x <= rect.0 + rect.2 && y >= rect.1 && y <= rect.1 + rect.3
}
