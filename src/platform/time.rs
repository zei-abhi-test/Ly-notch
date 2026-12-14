use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const MAX_DT_SECS: f32 = 0.033;

pub struct FrameClock {
    freq: f64,
    last_ticks: i64,
}

impl FrameClock {
    pub fn new() -> Self {
        let mut freq = 0i64;
        let mut now = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut freq);
            let _ = QueryPerformanceCounter(&mut now);
        }
        Self {
            freq: (freq.max(1)) as f64,
            last_ticks: now,
        }
    }

    pub fn reset(&mut self) {
        let mut now = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut now);
        }
        self.last_ticks = now;
    }

    pub fn tick(&mut self) -> f32 {
        let mut now = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut now);
        }
        let delta = (now - self.last_ticks).max(0) as f64;
        self.last_ticks = now;
        let dt = (delta / self.freq) as f32;
        dt.min(MAX_DT_SECS)
    }
}
