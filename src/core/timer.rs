use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerMode {
    Countdown,
    Stopwatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerStatus {
    Idle,
    Running,
    Paused,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusTimer {
    pub mode: TimerMode,
    pub status: TimerStatus,
    pub total_ms: u64,
    pub remaining_ms: u64,
    pub elapsed_ms: u64,
    pub started_at: Option<Instant>,
    pub base_ms: u64,
    pub alert_active: bool,
}

impl Default for FocusTimer {
    fn default() -> Self {
        Self::new_countdown(25 * 60)
    }
}

impl FocusTimer {
    pub fn new_countdown(total_secs: u32) -> Self {
        let total_ms = (total_secs.max(1) as u64) * 1000;
        Self {
            mode: TimerMode::Countdown,
            status: TimerStatus::Idle,
            total_ms,
            remaining_ms: total_ms,
            elapsed_ms: 0,
            started_at: None,
            base_ms: total_ms,
            alert_active: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == TimerStatus::Running
    }

    pub fn is_visible_badge(&self) -> bool {
        self.status != TimerStatus::Idle || self.alert_active
    }

    pub fn recommended_tick_ms(&self) -> Option<u32> {
        if !self.is_running() {
            return None;
        }
        match self.mode {
            TimerMode::Countdown => Some(1000),
            TimerMode::Stopwatch => Some(100),
        }
    }

    pub fn set_preset_minutes(&mut self, minutes: u32, now: Instant) {
        let total_ms = (minutes.max(1) as u64) * 60_000;
        self.mode = TimerMode::Countdown;
        self.total_ms = total_ms;
        self.remaining_ms = total_ms;
        self.elapsed_ms = 0;
        self.base_ms = total_ms;
        self.started_at = Some(now);
        self.status = TimerStatus::Running;
        self.alert_active = false;
    }

    pub fn toggle_mode(&mut self, now: Instant) {
        let _ = now;
        self.mode = match self.mode {
            TimerMode::Countdown => TimerMode::Stopwatch,
            TimerMode::Stopwatch => TimerMode::Countdown,
        };
        self.reset();
    }

    pub fn toggle_start_pause(&mut self, now: Instant) {
        self.sync(now);
        match self.status {
            TimerStatus::Idle | TimerStatus::Paused => {
                self.alert_active = false;
                if self.mode == TimerMode::Countdown && self.remaining_ms == 0 {
                    self.remaining_ms = self.total_ms;
                }
                self.base_ms = match self.mode {
                    TimerMode::Countdown => self.remaining_ms,
                    TimerMode::Stopwatch => self.elapsed_ms,
                };
                self.started_at = Some(now);
                self.status = TimerStatus::Running;
            }
            TimerStatus::Running => {
                self.started_at = None;
                self.status = TimerStatus::Paused;
            }
            TimerStatus::Completed => {
                self.alert_active = false;
                self.remaining_ms = self.total_ms;
                self.elapsed_ms = 0;
                self.base_ms = match self.mode {
                    TimerMode::Countdown => self.remaining_ms,
                    TimerMode::Stopwatch => 0,
                };
                self.started_at = Some(now);
                self.status = TimerStatus::Running;
            }
        }
    }

    pub fn add_minute(&mut self, now: Instant) {
        self.sync(now);
        if self.mode == TimerMode::Stopwatch {
            self.mode = TimerMode::Countdown;
            self.total_ms = 60_000;
            self.remaining_ms = 60_000;
            self.base_ms = 60_000;
            self.started_at = Some(now);
            self.status = TimerStatus::Running;
            self.alert_active = false;
            return;
        }

        self.alert_active = false;
        if self.status == TimerStatus::Completed || self.remaining_ms == 0 {
            self.total_ms = 60_000;
            self.remaining_ms = 60_000;
            self.base_ms = 60_000;
            self.started_at = Some(now);
            self.status = TimerStatus::Running;
        } else {
            self.total_ms = self.total_ms.saturating_add(60_000);
            self.remaining_ms = self.remaining_ms.saturating_add(60_000);
            self.base_ms = self.remaining_ms;
            if self.status == TimerStatus::Running {
                self.started_at = Some(now);
            }
        }
    }

    /// Adjust countdown minutes via mouse wheel while paused/idle/completed.
    pub fn adjust_minutes(&mut self, delta_mins: i32) -> bool {
        if self.mode != TimerMode::Countdown || self.status == TimerStatus::Running || delta_mins == 0 {
            return false;
        }
        let cur_mins = (self.remaining_ms / 60_000) as i32;
        let next_mins = (cur_mins + delta_mins).clamp(1, 180) as u64;
        let next_ms = next_mins * 60_000;
        if next_ms == self.total_ms && next_ms == self.remaining_ms && !self.alert_active {
            return false;
        }
        self.alert_active = false;
        if self.status == TimerStatus::Completed {
            self.status = TimerStatus::Idle;
        }
        self.total_ms = next_ms;
        self.remaining_ms = next_ms;
        self.base_ms = next_ms;
        true
    }

    pub fn dismiss_alert(&mut self) {
        self.alert_active = false;
        if self.status == TimerStatus::Completed {
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        self.started_at = None;
        self.alert_active = false;
        self.status = TimerStatus::Idle;
        self.remaining_ms = self.total_ms;
        self.elapsed_ms = 0;
        self.base_ms = match self.mode {
            TimerMode::Countdown => self.total_ms,
            TimerMode::Stopwatch => 0,
        };
    }

    /// Synchronize timer state against monotonic `now`.
    /// Returns `true` only on the transition when a Countdown completes at `00:00`.
    pub fn sync(&mut self, now: Instant) -> bool {
        if self.status != TimerStatus::Running {
            return false;
        }
        let Some(started) = self.started_at else {
            return false;
        };
        let delta_ms = now.saturating_duration_since(started).as_millis() as u64;

        match self.mode {
            TimerMode::Countdown => {
                if delta_ms >= self.base_ms {
                    self.remaining_ms = 0;
                    self.started_at = None;
                    self.status = TimerStatus::Completed;
                    self.alert_active = true;
                    true
                } else {
                    self.remaining_ms = self.base_ms - delta_ms;
                    false
                }
            }
            TimerMode::Stopwatch => {
                self.elapsed_ms = self.base_ms.saturating_add(delta_ms);
                false
            }
        }
    }

    pub fn progress(&self) -> f32 {
        match self.mode {
            TimerMode::Countdown => {
                if self.total_ms == 0 {
                    return 0.0;
                }
                1.0 - (self.remaining_ms as f32 / self.total_ms as f32).clamp(0.0, 1.0)
            }
            TimerMode::Stopwatch => ((self.elapsed_ms % 60_000) as f32 / 60_000.0).clamp(0.0, 1.0),
        }
    }

    pub fn formatted(&self) -> String {
        match self.mode {
            TimerMode::Countdown => {
                let total_secs = self.remaining_ms.div_ceil(1000);
                let mins = total_secs / 60;
                let secs = total_secs % 60;
                format!("{mins:02}:{secs:02}")
            }
            TimerMode::Stopwatch => {
                let total_tenths = self.elapsed_ms / 100;
                let tenths = total_tenths % 10;
                let total_secs = total_tenths / 10;
                let mins = total_secs / 60;
                let secs = total_secs % 60;
                format!("{mins:02}:{secs:02}.{tenths}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn monotonic_countdown_runs_pauses_adds_minute_and_alerts() {
        let t0 = Instant::now();
        let mut timer = FocusTimer::new_countdown(3);
        assert_eq!(timer.formatted(), "00:03");
        assert_eq!(timer.recommended_tick_ms(), None);

        timer.toggle_start_pause(t0);
        assert!(timer.is_running());
        assert_eq!(timer.recommended_tick_ms(), Some(1000));

        assert!(!timer.sync(t0 + Duration::from_millis(1200)));
        assert_eq!(timer.formatted(), "00:02");

        timer.toggle_start_pause(t0 + Duration::from_millis(1500));
        assert_eq!(timer.status, TimerStatus::Paused);
        assert_eq!(timer.recommended_tick_ms(), None);

        timer.toggle_start_pause(t0 + Duration::from_millis(5000));
        assert!(timer.sync(t0 + Duration::from_millis(6600)));
        assert_eq!(timer.status, TimerStatus::Completed);
        assert!(timer.alert_active);
        assert_eq!(timer.formatted(), "00:00");

        timer.add_minute(t0 + Duration::from_millis(7000));
        assert!(timer.is_running());
        assert!(!timer.alert_active);
        assert_eq!(timer.formatted(), "01:00");
    }

    #[test]
    fn stopwatch_tracks_tenths_and_dismiss_clears_alert() {
        let t0 = Instant::now();
        let mut timer = FocusTimer::new_countdown(1);
        timer.toggle_start_pause(t0);
        assert!(timer.sync(t0 + Duration::from_millis(1100)));
        assert!(timer.alert_active);

        timer.dismiss_alert();
        assert!(!timer.alert_active);
        assert_eq!(timer.status, TimerStatus::Idle);

        timer.toggle_mode(t0);
        assert_eq!(timer.mode, TimerMode::Stopwatch);
        timer.toggle_start_pause(t0);
        assert_eq!(timer.recommended_tick_ms(), Some(100));
        assert!(!timer.sync(t0 + Duration::from_millis(12_340)));
        assert_eq!(timer.formatted(), "00:12.3");
    }

    #[test]
    fn wheel_adjust_minutes_works_only_when_paused_countdown() {
        let t0 = Instant::now();
        let mut timer = FocusTimer::new_countdown(25 * 60);
        assert!(timer.adjust_minutes(5));
        assert_eq!(timer.formatted(), "30:00");
        assert!(timer.adjust_minutes(-10));
        assert_eq!(timer.formatted(), "20:00");

        timer.toggle_start_pause(t0);
        assert!(!timer.adjust_minutes(1));
    }
}
