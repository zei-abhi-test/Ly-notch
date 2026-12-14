#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerStatus {
    Idle,
    Running,
    Paused,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusTimer {
    pub status: TimerStatus,
    pub total_secs: u32,
    pub remaining_secs: u32,
}

impl Default for FocusTimer {
    fn default() -> Self {
        Self::new(25 * 60)
    }
}

impl FocusTimer {
    pub fn new(total_secs: u32) -> Self {
        let clamped = total_secs.max(1);
        Self {
            status: TimerStatus::Idle,
            total_secs: clamped,
            remaining_secs: clamped,
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == TimerStatus::Running
    }

    pub fn is_visible_badge(&self) -> bool {
        self.status != TimerStatus::Idle
    }

    pub fn set_preset_minutes(&mut self, minutes: u32) {
        let secs = minutes.max(1) * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.status = TimerStatus::Idle;
    }

    pub fn toggle_start_pause(&mut self) {
        match self.status {
            TimerStatus::Idle | TimerStatus::Paused => {
                if self.remaining_secs == 0 {
                    self.remaining_secs = self.total_secs;
                }
                self.status = TimerStatus::Running;
            }
            TimerStatus::Running => {
                self.status = TimerStatus::Paused;
            }
            TimerStatus::Completed => {
                self.remaining_secs = self.total_secs;
                self.status = TimerStatus::Running;
            }
        }
    }

    pub fn reset(&mut self) {
        self.remaining_secs = self.total_secs;
        self.status = TimerStatus::Idle;
    }

    /// Advance by 1 second when `Running`. Returns `true` if the countdown just completed.
    pub fn tick_one_second(&mut self) -> bool {
        if self.status != TimerStatus::Running {
            return false;
        }
        if self.remaining_secs <= 1 {
            self.remaining_secs = 0;
            self.status = TimerStatus::Completed;
            true
        } else {
            self.remaining_secs -= 1;
            false
        }
    }

    pub fn progress(&self) -> f32 {
        if self.total_secs == 0 {
            return 0.0;
        }
        1.0 - (self.remaining_secs as f32 / self.total_secs as f32)
    }

    pub fn formatted_mm_ss(&self) -> String {
        let mins = self.remaining_secs / 60;
        let secs = self.remaining_secs % 60;
        format!("{mins:02}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_pause_reset_and_complete() {
        let mut t = FocusTimer::new(3);
        assert_eq!(t.formatted_mm_ss(), "00:03");
        assert!(!t.is_running());

        t.toggle_start_pause();
        assert!(t.is_running());
        assert!(!t.tick_one_second());
        assert_eq!(t.remaining_secs, 2);

        t.toggle_start_pause();
        assert_eq!(t.status, TimerStatus::Paused);
        assert!(!t.tick_one_second());
        assert_eq!(t.remaining_secs, 2);

        t.toggle_start_pause();
        assert!(!t.tick_one_second());
        assert!(t.tick_one_second());
        assert_eq!(t.status, TimerStatus::Completed);
        assert_eq!(t.formatted_mm_ss(), "00:00");

        t.reset();
        assert_eq!(t.status, TimerStatus::Idle);
        assert_eq!(t.remaining_secs, 3);
    }
}
