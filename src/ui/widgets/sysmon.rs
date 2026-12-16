#[derive(Debug, Clone)]
pub struct SysMonAnimator {
    pub disk_display_max: f32,
    pub net_display_max: f32,
}

impl Default for SysMonAnimator {
    fn default() -> Self {
        Self {
            disk_display_max: 5.0,
            net_display_max: 128.0,
        }
    }
}

impl SysMonAnimator {
    pub fn step(&mut self, disk_samples: &[f32], net_samples: &[f32], dt: f32) {
        let target_disk = disk_samples
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .max(1.0);
        let target_net = net_samples
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .max(64.0);

        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let ease = 1.0 - (-8.0 * dt.min(0.033)).exp();
        self.disk_display_max += (target_disk - self.disk_display_max) * ease;
        self.net_display_max += (target_net - self.net_display_max) * ease;
    }
}

/// Convert four consecutive points `(p0, p1, p2, p3)` into the cubic Bezier
/// control points `(c1, c2)` connecting `p1 -> p2` via uniform Catmull-Rom splines
/// (tension = 1/6), clamping `y` within `[min_y, max_y]`.
pub fn catmull_rom_bezier_pair(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    min_y: f32,
    max_y: f32,
) -> ((f32, f32), (f32, f32)) {
    let c1x = p1.0 + (p2.0 - p0.0) / 6.0;
    let c1y = (p1.1 + (p2.1 - p0.1) / 6.0).clamp(min_y, max_y);
    let c2x = p2.0 - (p3.0 - p1.0) / 6.0;
    let c2y = (p2.1 - (p3.1 - p1.1) / 6.0).clamp(min_y, max_y);
    ((c1x, c1y), (c2x, c2y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_control_points_stay_within_vertical_bounds() {
        let ((c1x, c1y), (c2x, c2y)) = catmull_rom_bezier_pair(
            (0.0, 20.0),
            (10.0, 20.0),
            (20.0, 5.0),
            (30.0, 20.0),
            5.0,
            20.0,
        );
        assert!(c1x > 10.0 && c1x < 20.0);
        assert!(c2x > 10.0 && c2x < 20.0);
        assert!((5.0..=20.0).contains(&c1y));
        assert!((5.0..=20.0).contains(&c2y));
    }

    #[test]
    fn y_axis_ceiling_glides_toward_spike_smoothly() {
        let mut anim = SysMonAnimator::default();
        let initial = anim.net_display_max;
        let spike = [2048.0_f32; 4];
        anim.step(&[2.0; 4], &spike, 1.0 / 60.0);
        assert!(anim.net_display_max > initial);
        assert!(anim.net_display_max < 2048.0);
    }
}
