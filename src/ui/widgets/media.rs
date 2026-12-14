use crate::core::events::MediaControlAction;
use crate::core::state::VISUALIZER_BARS;
use crate::ui::geometry::PillRect;

#[derive(Debug, Clone)]
pub struct AudioVisualizer {
    pub bars: [f32; VISUALIZER_BARS],
    pub targets: [f32; VISUALIZER_BARS],
    pub active: bool,
}

impl Default for AudioVisualizer {
    fn default() -> Self {
        Self {
            bars: [0.0; VISUALIZER_BARS],
            targets: [0.0; VISUALIZER_BARS],
            active: false,
        }
    }
}

impl AudioVisualizer {
    pub fn set_stopped(&mut self) {
        self.active = false;
        self.targets = [0.0; VISUALIZER_BARS];
    }

    pub fn is_active(&self) -> bool {
        self.active || self.bars.iter().any(|&v| v > 0.01)
    }

    /// Analyze a mono PCM frame (`samples` in `[-1.0, 1.0]`) at `sample_rate` Hz
    /// and populate `self.targets` (16 normalized bar heights in `[0.0, 1.0]`).
    ///
    /// Use log-spaced frequency bands (e.g., ~60 Hz to ~14 kHz) via Goertzel/DFT
    /// or windowed FFT magnitude, apply perceptual log/dB compression, and set
    /// `self.active = true` when signal energy is present.
    pub fn push_pcm_samples(&mut self, samples: &[f32], sample_rate: u32) {
        if samples.is_empty() || sample_rate == 0 {
            return;
        }
        let window_len = samples.len().min(512);
        let slice = &samples[samples.len() - window_len..];

        let peak = slice.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        if peak < 1e-4 {
            self.targets = [0.0; VISUALIZER_BARS];
            return;
        }

        let min_freq = 60.0_f32;
        let max_freq = (sample_rate as f32 * 0.42).clamp(min_freq * 2.0, 14_000.0);
        let ratio = (max_freq / min_freq).powf(1.0 / (VISUALIZER_BARS - 1) as f32);
        let n_f32 = window_len as f32;

        for (band, target) in self.targets.iter_mut().enumerate() {
            let freq = min_freq * ratio.powi(band as i32);
            let omega = 2.0 * std::f32::consts::PI * freq / sample_rate as f32;
            let coeff = 2.0 * omega.cos();

            let mut s1 = 0.0_f32;
            let mut s2 = 0.0_f32;
            for (i, &sample) in slice.iter().enumerate() {
                let hann = if window_len > 1 {
                    0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (n_f32 - 1.0)).cos())
                } else {
                    1.0
                };
                let s0 = sample * hann + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }

            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            let mag = (2.0 / n_f32) * power.sqrt();
            *target = ((1.0 + mag * 18.0).ln() / (1.0 + 18.0_f32).ln()).clamp(0.0, 1.0);
        }

        self.active = self.targets.iter().any(|&v| v > 0.01);
    }

    /// Smooth `self.bars[i]` toward `self.targets[i]` using `dt` seconds
    /// (faster attack when rising, smooth exponential decay when falling).
    ///
    /// When `!self.active`, decay bars toward `0.0` and snap values `< 0.01` to `0.0`.
    /// Returns `self.is_active()`.
    pub fn step_bars(&mut self, dt: f32) -> bool {
        if dt <= 0.0 || !dt.is_finite() {
            return self.is_active();
        }
        let dt = dt.min(0.033);
        let attack = 1.0 - (-24.0 * dt).exp();
        let decay = 1.0 - (-10.0 * dt).exp();

        for (bar, &target) in self.bars.iter_mut().zip(self.targets.iter()) {
            let goal = if self.active { target } else { 0.0 };
            let alpha = if goal > *bar { attack } else { decay };
            *bar += (goal - *bar) * alpha;
            if !self.active && *bar < 0.01 {
                *bar = 0.0;
            }
        }

        self.is_active()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MediaButtonRects {
    pub prev: (f32, f32, f32, f32),
    pub play_pause: (f32, f32, f32, f32),
    pub next: (f32, f32, f32, f32),
}

pub fn media_button_rects(pill: PillRect) -> MediaButtonRects {
    let btn_y = pill.y + pill.height - 32.0;
    let btn_size = 24.0;
    let right_edge = pill.x + pill.width - 16.0;
    MediaButtonRects {
        prev: (right_edge - 84.0, btn_y, btn_size, btn_size),
        play_pause: (right_edge - 54.0, btn_y, btn_size, btn_size),
        next: (right_edge - 24.0, btn_y, btn_size, btn_size),
    }
}

pub fn hit_test_media_controls(x: f32, y: f32, pill: PillRect) -> Option<MediaControlAction> {
    let rects = media_button_rects(pill);
    if point_in_rect(x, y, rects.prev) {
        Some(MediaControlAction::Previous)
    } else if point_in_rect(x, y, rects.play_pause) {
        Some(MediaControlAction::TogglePlayPause)
    } else if point_in_rect(x, y, rects.next) {
        Some(MediaControlAction::Next)
    } else {
        None
    }
}

fn point_in_rect(x: f32, y: f32, rect: (f32, f32, f32, f32)) -> bool {
    x >= rect.0 && x <= rect.0 + rect.2 && y >= rect.1 && y <= rect.1 + rect.3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_keeps_bars_settled_at_zero() {
        let mut vis = AudioVisualizer::default();
        let silence = vec![0.0_f32; 512];
        vis.push_pcm_samples(&silence, 48_000);
        vis.set_stopped();
        let active = vis.step_bars(1.0 / 60.0);

        assert!(!active);
        assert!(vis.bars.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn sine_wave_excites_matching_band_and_stays_normalized() {
        let mut vis = AudioVisualizer::default();
        let sr = 48_000u32;
        let freq = 440.0_f32;
        let samples: Vec<f32> = (0..1024)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.8)
            .collect();

        vis.push_pcm_samples(&samples, sr);
        assert!(vis.targets.iter().all(|&t| (0.0..=1.0).contains(&t)));
        assert!(vis.targets.iter().copied().fold(0.0_f32, f32::max) > 0.1);
    }

    #[test]
    fn bars_decay_to_zero_when_stopped() {
        let mut vis = AudioVisualizer {
            bars: [0.9; VISUALIZER_BARS],
            targets: [0.0; VISUALIZER_BARS],
            active: false,
        };

        for _ in 0..180 {
            vis.step_bars(1.0 / 60.0);
        }

        assert!(!vis.is_active());
        assert!(vis.bars.iter().all(|&b| b == 0.0));
    }
}
