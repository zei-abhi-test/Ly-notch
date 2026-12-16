use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::core::calendar::CalendarDate;
use crate::core::todo::ymd_hms_to_unix_secs;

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

pub fn local_calendar_date() -> CalendarDate {
    let st = unsafe { GetLocalTime() };
    CalendarDate {
        year: st.wYear as i32,
        month: st.wMonth.clamp(1, 12) as u8,
        day: st.wDay.clamp(1, 31) as u8,
    }
}

pub fn local_ymd_hms() -> (i32, u8, u8, u8, u8, u8) {
    let st = unsafe { GetLocalTime() };
    (
        st.wYear as i32,
        st.wMonth.clamp(1, 12) as u8,
        st.wDay.clamp(1, 31) as u8,
        st.wHour.min(23) as u8,
        st.wMinute.min(59) as u8,
        st.wSecond.min(59) as u8,
    )
}

pub fn local_epoch_secs() -> i64 {
    let (y, m, d, hh, mm, ss) = local_ymd_hms();
    ymd_hms_to_unix_secs(y, m, d, hh, mm, ss)
}
