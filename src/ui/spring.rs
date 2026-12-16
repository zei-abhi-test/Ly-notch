use crate::core::state::{NotchCore, PillTarget, UiSnapshot};

pub const SETTLE_EPSILON: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl Default for SpringParams {
    fn default() -> Self {
        Self {
            stiffness: 380.0,
            damping: 28.0,
            mass: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring {
    pub fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Integrate one step of the second-order mass-spring-damper system:
    /// `F = -k * (value - target) - c * velocity`, `a = F / mass`.
    ///
    /// - Clamp or guard `dt <= 0.0` (no-op) and `dt > 0.033` (cap to `0.033`).
    /// - When `!self.is_active()` after stepping (or when within `SETTLE_EPSILON`),
    ///   snap `value = target` and `velocity = 0.0`.
    pub fn step(&mut self, params: SpringParams, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let dt = dt.min(0.033);
        let mass = params.mass.max(0.01);
        let force = -params.stiffness * (self.value - self.target) - params.damping * self.velocity;
        let accel = force / mass;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        if !self.is_active() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// Returns `true` while the spring has not settled within `SETTLE_EPSILON`:
    /// `|value - target| >= 0.05 || |velocity| >= 0.05`.
    pub fn is_active(&self) -> bool {
        (self.value - self.target).abs() >= SETTLE_EPSILON || self.velocity.abs() >= SETTLE_EPSILON
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NotchSprings {
    pub width: Spring,
    pub height: Spring,
    pub corner_radius: Spring,
    pub content_opacity: Spring,
    pub offset_x: Spring,
    pub offset_y: Spring,
    pub bubble_width: Spring,
    pub bubble_offset_x: Spring,
    pub bubble_opacity: Spring,
}

impl NotchSprings {
    pub fn from_core(core: &NotchCore) -> Self {
        let target = core.target();
        Self {
            width: Spring::new(target.width),
            height: Spring::new(target.height),
            corner_radius: Spring::new(target.corner_radius),
            content_opacity: Spring::new(target.content_opacity),
            offset_x: Spring::new(target.offset_x),
            offset_y: Spring::new(target.offset_y),
            bubble_width: Spring::new(target.bubble_width),
            bubble_offset_x: Spring::new(target.bubble_offset_x),
            bubble_opacity: Spring::new(target.bubble_opacity),
        }
    }

    pub fn set_targets(&mut self, target: PillTarget) {
        self.width.set_target(target.width);
        self.height.set_target(target.height);
        self.corner_radius.set_target(target.corner_radius);
        self.content_opacity.set_target(target.content_opacity);
        self.offset_x.set_target(target.offset_x);
        self.offset_y.set_target(target.offset_y);
        self.bubble_width.set_target(target.bubble_width);
        self.bubble_offset_x.set_target(target.bubble_offset_x);
        self.bubble_opacity.set_target(target.bubble_opacity);
    }

    pub fn step_all(&mut self, params: SpringParams, dt: f32) {
        self.width.step(params, dt);
        self.height.step(params, dt);
        self.corner_radius.step(params, dt);
        self.content_opacity.step(params, dt);
        self.offset_x.step(params, dt);
        self.offset_y.step(params, dt);
        self.bubble_width.step(params, dt);
        self.bubble_offset_x.step(params, dt);
        self.bubble_opacity.step(params, dt);
    }

    pub fn any_active(&self) -> bool {
        self.width.is_active()
            || self.height.is_active()
            || self.corner_radius.is_active()
            || self.content_opacity.is_active()
            || self.offset_x.is_active()
            || self.offset_y.is_active()
            || self.bubble_width.is_active()
            || self.bubble_offset_x.is_active()
            || self.bubble_opacity.is_active()
    }

    pub fn snapshot(&self, hovered: bool) -> UiSnapshot {
        UiSnapshot {
            width: self.width.value,
            height: self.height.value,
            corner_radius: self.corner_radius.value,
            content_opacity: self.content_opacity.value.clamp(0.0, 1.0),
            offset_x: self.offset_x.value,
            offset_y: self.offset_y.value,
            bubble_width: self.bubble_width.value.max(0.0),
            bubble_offset_x: self.bubble_offset_x.value,
            bubble_opacity: self.bubble_opacity.value.clamp(0.0, 1.0),
            hovered,
            ..UiSnapshot::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_settles_to_target() {
        let params = SpringParams::default();
        let mut spring = Spring::new(148.0);
        spring.set_target(340.0);

        for _ in 0..240 {
            spring.step(params, 1.0 / 60.0);
        }

        assert!(!spring.is_active());
        assert_eq!(spring.value, 340.0);
        assert_eq!(spring.velocity, 0.0);
    }

    #[test]
    fn underdamped_spring_exhibits_overshoot() {
        let params = SpringParams {
            stiffness: 380.0,
            damping: 18.0,
            mass: 1.0,
        };
        let mut spring = Spring::new(100.0);
        spring.set_target(200.0);

        let mut max_val = 100.0_f32;
        for _ in 0..120 {
            spring.step(params, 1.0 / 120.0);
            max_val = max_val.max(spring.value);
        }

        assert!(max_val > 200.0, "expected spring overshoot, peak was {max_val}");
    }

    #[test]
    fn zero_or_negative_dt_is_safe_noop() {
        let params = SpringParams::default();
        let mut spring = Spring::new(10.0);
        spring.set_target(50.0);

        spring.step(params, 0.0);
        spring.step(params, -0.016);

        assert_eq!(spring.value, 10.0);
        assert_eq!(spring.velocity, 0.0);
        assert!(spring.is_active());
    }

    #[test]
    fn settle_epsilon_contract() {
        let settled = Spring {
            value: 100.04,
            velocity: 0.04,
            target: 100.0,
        };
        assert!(!settled.is_active());

        let moving_pos = Spring {
            value: 100.06,
            velocity: 0.0,
            target: 100.0,
        };
        assert!(moving_pos.is_active());

        let moving_vel = Spring {
            value: 100.0,
            velocity: -0.06,
            target: 100.0,
        };
        assert!(moving_vel.is_active());
    }
}
