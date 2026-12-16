pub const SYSMON_HISTORY_LEN: usize = 24;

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
    pub disk_hist: [f32; SYSMON_HISTORY_LEN],
    pub net_hist: [f32; SYSMON_HISTORY_LEN],
}

impl Default for SysMonSnapshot {
    fn default() -> Self {
        Self {
            latest: SysMonSample::default(),
            cpu_hist: [0.0; SYSMON_HISTORY_LEN],
            mem_hist: [0.0; SYSMON_HISTORY_LEN],
            disk_hist: [0.0; SYSMON_HISTORY_LEN],
            net_hist: [0.0; SYSMON_HISTORY_LEN],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SysMonState {
    pub latest: SysMonSample,
    pub cpu_hist: [f32; SYSMON_HISTORY_LEN],
    pub mem_hist: [f32; SYSMON_HISTORY_LEN],
    pub disk_hist: [f32; SYSMON_HISTORY_LEN],
    pub net_hist: [f32; SYSMON_HISTORY_LEN],
}

impl SysMonState {
    pub fn push_sample(&mut self, sample: SysMonSample) {
        self.latest = sample;
        shift_push(&mut self.cpu_hist, (sample.cpu_pct / 100.0).clamp(0.0, 1.0));
        shift_push(&mut self.mem_hist, (sample.mem_pct / 100.0).clamp(0.0, 1.0));
        // Log-compress Disk MB/s (up to ~100 MB/s full scale) & Net KB/s (up to ~10 MB/s).
        let disk_norm = (sample.disk_pct / 100.0)
            .max((1.0 + sample.disk_mb_s.max(0.0)).ln() / (1.0 + 100.0_f32).ln())
            .clamp(0.0, 1.0);
        shift_push(&mut self.disk_hist, disk_norm);

        let net_norm = ((1.0 + sample.net_kbps.max(0.0)).ln() / (1.0 + 10_000.0_f32).ln())
            .clamp(0.0, 1.0);
        shift_push(&mut self.net_hist, net_norm);
    }

    pub fn snapshot(&self) -> SysMonSnapshot {
        SysMonSnapshot {
            latest: self.latest,
            cpu_hist: self.cpu_hist,
            mem_hist: self.mem_hist,
            disk_hist: self.disk_hist,
            net_hist: self.net_hist,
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

    #[test]
    fn sysmon_ring_buffer_shifts_and_normalizes() {
        let mut state = SysMonState::default();
        state.push_sample(SysMonSample {
            cpu_pct: 50.0,
            mem_pct: 75.0,
            mem_used_gb: 12.0,
            mem_total_gb: 16.0,
            disk_pct: 20.0,
            disk_mb_s: 15.0,
            net_kbps: 2048.0,
        });
        assert!((state.cpu_hist[SYSMON_HISTORY_LEN - 1] - 0.5).abs() < 1e-4);
        assert!((state.mem_hist[SYSMON_HISTORY_LEN - 1] - 0.75).abs() < 1e-4);
        assert!(state.net_hist[SYSMON_HISTORY_LEN - 1] > 0.7);
        assert_eq!(format_rate_kbps(2048.0), "2.0M/s");
        assert_eq!(format_rate_kbps(420.0), "420K/s");
    }
}
