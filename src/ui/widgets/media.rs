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
        let _ = (samples, sample_rate);
        todo!("Implement audio spectrum band analysis into 16 normalized bar targets")
    }

    /// Smooth `self.bars[i]` toward `self.targets[i]` using `dt` seconds
    /// (faster attack when rising, smooth exponential decay when falling).
    ///
    /// When `!self.active`, decay bars toward `0.0` and snap values `< 0.01` to `0.0`.
    /// Returns `self.is_active()`.
    pub fn step_bars(&mut self, dt: f32) -> bool {
        let _ = dt;
        todo!("Implement exponential attack/decay bar smoothing and settle-to-zero")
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
