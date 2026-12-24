use std::time::{Duration, Instant};

pub const DEFAULT_ANIM_DURATION: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy)]
pub struct AnimValue {
    current: f32,
    start: f32,
    target: f32,
    started_at: Option<Instant>,
    duration: Duration,
}

impl AnimValue {
    pub fn snap(value: f32) -> Self {
        Self {
            current: value,
            start: value,
            target: value,
            started_at: None,
            duration: DEFAULT_ANIM_DURATION,
        }
    }

    pub fn value(&self) -> f32 {
        self.current
    }

    pub fn is_active(&self) -> bool {
        self.started_at.is_some()
    }

    pub fn set_target(&mut self, target: f32, now: Instant) {
        if (self.target - target).abs() <= 1e-4 {
            return;
        }
        // Advance current value up to `now` so mid-flight reversals start smoothly
        let _ = self.step(now);
        self.start = self.current;
        self.target = target;
        if (self.current - target).abs() <= 1e-4 || self.duration.is_zero() {
            self.current = target;
            self.started_at = None;
        } else {
            self.started_at = Some(now);
        }
    }

    /// Advances the animation to `now`. Returns `true` if the value changed or is still animating.
    pub fn step(&mut self, now: Instant) -> bool {
        let Some(started) = self.started_at else {
            return false;
        };
        let elapsed = now.saturating_duration_since(started).as_secs_f32();
        let total = self.duration.as_secs_f32();
        if total <= 0.0 || elapsed >= total {
            self.current = self.target;
            self.start = self.target;
            self.started_at = None;
            return true;
        }
        let t = (elapsed / total).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.current = self.start + (self.target - self.start) * eased;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_starts_settled_with_zero_animation() {
        let mut a = AnimValue::snap(1.0);
        assert_eq!(a.value(), 1.0);
        assert!(!a.is_active());
        assert!(!a.step(Instant::now()));
    }

    #[test]
    fn cubic_ease_out_midpoint_and_completion() {
        let t0 = Instant::now();
        let mut a = AnimValue::snap(0.0);
        a.set_target(1.0, t0);
        assert!(a.is_active());

        // Midpoint t = 0.5 -> eased = 1 - 0.5^3 = 0.875
        let t_mid = t0 + Duration::from_millis(100);
        assert!(a.step(t_mid));
        assert!(a.is_active());
        assert!((a.value() - 0.875).abs() < 1e-3, "got {}", a.value());

        // Completion at >= 200ms snaps cleanly to target and deactivates
        let t_end = t0 + Duration::from_millis(200);
        assert!(a.step(t_end));
        assert_eq!(a.value(), 1.0);
        assert!(!a.is_active());
        assert!(!a.step(t_end + Duration::from_millis(16)));
    }

    #[test]
    fn reverses_smoothly_mid_flight() {
        let t0 = Instant::now();
        let mut a = AnimValue::snap(0.0);
        a.set_target(1.0, t0);

        let t_rev = t0 + Duration::from_millis(100);
        a.set_target(0.0, t_rev);
        assert!(a.is_active());
        let start_val = a.value();
        assert!((start_val - 0.875).abs() < 1e-3);

        // Halfway through reversal should move smoothly back toward 0.0
        let t_rev_mid = t_rev + Duration::from_millis(100);
        assert!(a.step(t_rev_mid));
        assert!(a.value() < start_val && a.value() > 0.0);

        // Completes back at 0.0
        assert!(a.step(t_rev + Duration::from_millis(200)));
        assert_eq!(a.value(), 0.0);
        assert!(!a.is_active());
    }
}
