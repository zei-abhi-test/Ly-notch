use std::time::Instant;

pub const SYSMON_HISTORY_LEN: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SysMonSample {
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub disk_pct: f32,
    pub disk_mb_s: f32,
    pub net_kbps: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SysMonSnapshot {
    pub latest: SysMonSample,
    pub cpu_hist: [f32; SYSMON_HISTORY_LEN],
    pub mem_hist: [f32; SYSMON_HISTORY_LEN],
    pub disk_mb_s_hist: [f32; SYSMON_HISTORY_LEN],
    pub net_kbps_hist: [f32; SYSMON_HISTORY_LEN],
    pub sub_t: f32,
}

impl Default for SysMonSnapshot {
    fn default() -> Self {
        Self {
            latest: SysMonSample::default(),
            cpu_hist: [0.0; SYSMON_HISTORY_LEN],
            mem_hist: [0.0; SYSMON_HISTORY_LEN],
            disk_mb_s_hist: [0.0; SYSMON_HISTORY_LEN],
            net_kbps_hist: [0.0; SYSMON_HISTORY_LEN],
            sub_t: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SysMonState {
    pub latest: SysMonSample,
    pub cpu_hist: [f32; SYSMON_HISTORY_LEN],
    pub mem_hist: [f32; SYSMON_HISTORY_LEN],
    pub disk_mb_s_hist: [f32; SYSMON_HISTORY_LEN],
    pub net_kbps_hist: [f32; SYSMON_HISTORY_LEN],
    pub last_sample_at: Option<Instant>,
}

impl Default for SysMonState {
    fn default() -> Self {
        Self {
            latest: SysMonSample::default(),
            cpu_hist: [0.0; SYSMON_HISTORY_LEN],
            mem_hist: [0.0; SYSMON_HISTORY_LEN],
            disk_mb_s_hist: [0.0; SYSMON_HISTORY_LEN],
            net_kbps_hist: [0.0; SYSMON_HISTORY_LEN],
            last_sample_at: None,
        }
    }
}

impl SysMonState {
    pub fn push_sample(&mut self, sample: SysMonSample, now: Instant) {
        self.latest = sample;
        self.last_sample_at = Some(now);
        shift_push(&mut self.cpu_hist, (sample.cpu_pct / 100.0).clamp(0.0, 1.0));
        shift_push(&mut self.mem_hist, (sample.mem_pct / 100.0).clamp(0.0, 1.0));
        let disk_val = if sample.disk_mb_s > 0.0 {
            sample.disk_mb_s.max(0.0)
        } else {
            (sample.disk_pct / 100.0).max(0.0)
        };
        shift_push(&mut self.disk_mb_s_hist, disk_val);
        shift_push(&mut self.net_kbps_hist, sample.net_kbps.max(0.0));
    }

    pub fn snapshot(&self, now: Instant) -> SysMonSnapshot {
        let sub_t = self
            .last_sample_at
            .map(|t| (now.saturating_duration_since(t).as_secs_f32() / 1.0).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        SysMonSnapshot {
            latest: self.latest,
            cpu_hist: self.cpu_hist,
            mem_hist: self.mem_hist,
            disk_mb_s_hist: self.disk_mb_s_hist,
            net_kbps_hist: self.net_kbps_hist,
            sub_t,
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn shift_push(buf: &mut [f32; SYSMON_HISTORY_LEN], val: f32) {
    buf.copy_within(1.., 0);
    buf[SYSMON_HISTORY_LEN - 1] = val;
}

pub fn format_rate_kbps(kbps: f32) -> String {
    let v = kbps.max(0.0);
    if v >= 1024.0 {
        format!("{:.1}M/s", v / 1024.0)
    } else if v >= 10.0 {
        format!("{:.0}K/s", v)
    } else {
        format!("{:.1}K/s", v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sysmon_31_ring_buffer_shifts_and_tracks_sub_t() {
        assert_eq!(SYSMON_HISTORY_LEN, 31);
        let t0 = Instant::now();
        let mut state = SysMonState::default();
        state.push_sample(
            SysMonSample {
                cpu_pct: 50.0,
                mem_pct: 75.0,
                mem_used_gb: 12.0,
                mem_total_gb: 16.0,
                disk_pct: 20.0,
                disk_mb_s: 15.0,
                net_kbps: 2048.0,
            },
            t0,
        );
        let snap = state.snapshot(t0 + Duration::from_millis(450));
        assert!((snap.cpu_hist[SYSMON_HISTORY_LEN - 1] - 0.5).abs() < 1e-4);
        assert!((snap.mem_hist[SYSMON_HISTORY_LEN - 1] - 0.75).abs() < 1e-4);
        assert!((snap.disk_mb_s_hist[SYSMON_HISTORY_LEN - 1] - 15.0).abs() < 1e-4);
        assert!((snap.net_kbps_hist[SYSMON_HISTORY_LEN - 1] - 2048.0).abs() < 1e-4);
        assert!((snap.sub_t - 0.45).abs() < 0.01);
        assert_eq!(format_rate_kbps(2048.0), "2.0M/s");
        assert_eq!(format_rate_kbps(420.0), "420K/s");
    }
}
