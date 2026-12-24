//! `DMVideo/CaptureScaleController.swift`: the capture scale (pixels per point) of a stream.
//!
//! The scale never exceeds the limit (the client display's scale, the server monitor's scale and the server's own cap)
//! and comes in steps (2x, 1.5x, 1x) so that changes, which restart the encoder with a key frame, stay rare; a server
//! monitor's own scale between them (a 125 % or 175 % Windows monitor) is a step too, so that the picture can be the
//! window's own pixels without any scaling (W-124). With
//! smoothness it drops a step when encoding takes longer than 1.2 frames for two seconds and rises a step when the
//! next step is predicted to take under 0.75 frames for five seconds; sharpness stays at the limit, low quality at 1x.

use dm_protocol::StreamPriority;

// parity: P-capture-scale
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureScaleController {
    scale: f64,
    limit: f64,
    priority: StreamPriority,
    frame_milliseconds: f64,
    /// The server monitor's scale (`with_native_scale`).
    native_scale: f64,
    overloaded_intervals: u32,
    headroom_intervals: u32,
    settling: u32,
}

impl CaptureScaleController {
    pub const STEPS: [f64; 3] = [2.0, 1.5, 1.0];

    const OVERLOAD_RATIO: f64 = 1.2;
    const HEADROOM_RATIO: f64 = 0.75;
    const INTERVALS_BEFORE_DOWN: u32 = 2;
    const INTERVALS_BEFORE_UP: u32 = 5;
    const SETTLING_INTERVALS: u32 = 2;
    /// Intervals with fewer encoded frames say little about encoding time (the window is mostly idle).
    const MINIMUM_FRAMES: u32 = 10;

    pub fn new(limit: f64, priority: StreamPriority, frame_rate: u32) -> Self {
        Self {
            scale: Self::highest_step(&Self::STEPS, Self::effective_limit(limit, priority)),
            limit,
            priority,
            frame_milliseconds: 1000.0 / f64::from(frame_rate.max(1)),
            native_scale: 1.0,
            overloaded_intervals: 0,
            headroom_intervals: 0,
            settling: 0,
        }
    }

    /// The scale of the monitor the server captures from, a step of its own when it lies between the steps (W-124). The
    /// scale starts again from the highest step within the limit.
    pub fn with_native_scale(mut self, native_scale: f64) -> Self {
        self.native_scale = native_scale;
        self.scale = Self::highest_step(&self.steps(), Self::effective_limit(self.limit, self.priority));
        self
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn limit(&self) -> f64 {
        self.limit
    }

    pub fn priority(&self) -> StreamPriority {
        self.priority
    }

    /// Updates the limit or priority. Returns true when the scale changed. A new limit starts again from its highest
    /// step; switching to smoothness keeps the current scale, except from low quality.
    pub fn set_limit(&mut self, limit: f64, priority: StreamPriority) -> bool {
        let limit_changed = limit != self.limit;
        let leaves_low_quality = self.priority == StreamPriority::LowQuality && priority != StreamPriority::LowQuality;
        self.limit = limit;
        self.priority = priority;
        if !limit_changed && !leaves_low_quality && priority == StreamPriority::Smoothness {
            return false;
        }
        self.change(Self::highest_step(&self.steps(), Self::effective_limit(limit, priority)))
    }

    /// Feeds one statistics interval. Returns true when the scale changed.
    pub fn update(&mut self, average_encode_milliseconds: f64, encoded_frames: u32) -> bool {
        if self.priority != StreamPriority::Smoothness {
            return false;
        }
        if self.settling > 0 {
            self.settling -= 1;
            return false;
        }
        if encoded_frames < Self::MINIMUM_FRAMES {
            return false;
        }

        if average_encode_milliseconds > self.frame_milliseconds * Self::OVERLOAD_RATIO {
            self.overloaded_intervals += 1;
            self.headroom_intervals = 0;
            if self.overloaded_intervals >= Self::INTERVALS_BEFORE_DOWN
                && let Some(lower) = self.steps().into_iter().find(|&step| step < self.scale)
            {
                return self.change(lower);
            }
            return false;
        }
        self.overloaded_intervals = 0;
        if let Some(higher) = self.steps().into_iter().rev().find(|&step| step > self.scale)
            && higher <= self.limit + 0.01
        {
            let ratio = higher / self.scale;
            if average_encode_milliseconds * ratio * ratio < self.frame_milliseconds * Self::HEADROOM_RATIO {
                self.headroom_intervals += 1;
                if self.headroom_intervals >= Self::INTERVALS_BEFORE_UP {
                    return self.change(higher);
                }
                return false;
            }
        }
        self.headroom_intervals = 0;
        false
    }

    fn change(&mut self, new_scale: f64) -> bool {
        self.overloaded_intervals = 0;
        self.headroom_intervals = 0;
        if new_scale == self.scale {
            return false;
        }
        self.scale = new_scale;
        self.settling = Self::SETTLING_INTERVALS;
        true
    }

    fn effective_limit(limit: f64, priority: StreamPriority) -> f64 {
        if priority == StreamPriority::LowQuality { limit.min(1.0) } else { limit }
    }

    /// The steps, highest first: `STEPS`, and the native scale when it lies between them.
    fn steps(&self) -> Vec<f64> {
        let mut steps = Self::STEPS.to_vec();
        let native = self.native_scale;
        let is_between = native > 1.0 + 0.01 && native < 2.0 - 0.01;
        if is_between && steps.iter().all(|step| (step - native).abs() > 0.01) {
            steps.push(native);
            steps.sort_by(|a, b| b.total_cmp(a));
        }
        steps
    }

    fn highest_step(steps: &[f64], limit: f64) -> f64 {
        steps.iter().copied().find(|&step| step <= limit + 0.01).unwrap_or(steps[steps.len() - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StreamPriority::{LowQuality, Sharpness, Smoothness};

    fn feed(controller: &mut CaptureScaleController, encode: f64, times: usize, frames: u32) -> Vec<f64> {
        (0..times)
            .map(|_| {
                controller.update(encode, frames);
                controller.scale()
            })
            .collect()
    }

    #[test]
    fn starts_at_the_highest_step_within_the_limit() {
        assert_eq!(CaptureScaleController::new(2.0, Smoothness, 60).scale(), 2.0);
        assert_eq!(CaptureScaleController::new(1.75, Smoothness, 60).scale(), 1.5);
        assert_eq!(CaptureScaleController::new(1.25, Smoothness, 60).scale(), 1.0);
        assert_eq!(CaptureScaleController::new(1.0, Smoothness, 60).scale(), 1.0);
        assert_eq!(CaptureScaleController::new(0.5, Smoothness, 60).scale(), 1.0);
    }

    #[test]
    fn a_monitor_between_the_steps_is_a_step_of_its_own() {
        // A 125 % Windows monitor seen by a 2x client: its own pixels, not 1x (W-124).
        assert_eq!(CaptureScaleController::new(1.25, Smoothness, 60).with_native_scale(1.25).scale(), 1.25);
        assert_eq!(CaptureScaleController::new(1.75, Sharpness, 60).with_native_scale(1.75).scale(), 1.75);
        // A 1x client keeps 1x; low quality too; 1.5x and 2x monitors add nothing.
        assert_eq!(CaptureScaleController::new(1.0, Smoothness, 60).with_native_scale(1.25).scale(), 1.0);
        assert_eq!(CaptureScaleController::new(1.25, LowQuality, 60).with_native_scale(1.25).scale(), 1.0);
        let mut controller = CaptureScaleController::new(1.75, Smoothness, 60).with_native_scale(1.75);
        assert_eq!(feed(&mut controller, 30.0, 2, 50), [1.75, 1.5]);
        assert_eq!(CaptureScaleController::new(2.0, Smoothness, 60).with_native_scale(1.5).steps(), [2.0, 1.5, 1.0]);
        assert_eq!(CaptureScaleController::new(2.0, Smoothness, 60).with_native_scale(2.0).steps(), [2.0, 1.5, 1.0]);
    }

    #[test]
    fn steps_down_after_two_overloaded_seconds_then_settles() {
        let mut controller = CaptureScaleController::new(2.0, Smoothness, 60);
        assert_eq!(feed(&mut controller, 30.0, 2, 50), [2.0, 1.5]);
        // Two settling seconds are ignored even if still slow.
        assert_eq!(feed(&mut controller, 30.0, 2, 50), [1.5, 1.5]);
        assert_eq!(feed(&mut controller, 30.0, 2, 50), [1.5, 1.0]);
        assert_eq!(feed(&mut controller, 30.0, 6, 50), [1.0; 6]);
    }

    #[test]
    fn steps_up_only_with_enough_headroom() {
        let mut controller = CaptureScaleController::new(2.0, Smoothness, 60);
        feed(&mut controller, 30.0, 6, 50);
        assert_eq!(controller.scale(), 1.0);
        // 1x at 5 ms predicts 11.25 ms at 1.5x (< 12.5 ms): up after five seconds (two settling seconds first).
        assert_eq!(feed(&mut controller, 5.0, 7, 50), [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.5]);
        // 1.5x at 12 ms predicts 21 ms at 2x: stays.
        assert!(feed(&mut controller, 12.0, 10, 50).iter().all(|&scale| scale == 1.5));
    }

    #[test]
    fn ignores_idle_intervals() {
        let mut controller = CaptureScaleController::new(2.0, Smoothness, 60);
        assert_eq!(feed(&mut controller, 40.0, 5, 3), [2.0; 5]);
    }

    #[test]
    fn sharpness_keeps_the_limit() {
        let mut controller = CaptureScaleController::new(2.0, Sharpness, 60);
        assert_eq!(feed(&mut controller, 40.0, 5, 50), [2.0; 5]);
        // Switching to smoothness keeps the scale until measurements say otherwise.
        assert!(!controller.set_limit(2.0, Smoothness));
        assert_eq!(feed(&mut controller, 40.0, 2, 50), [2.0, 1.5]);
        // Back to sharpness returns to the limit.
        assert!(controller.set_limit(2.0, Sharpness));
        assert_eq!(controller.scale(), 2.0);
    }

    #[test]
    fn low_quality_stays_at_1x() {
        let mut controller = CaptureScaleController::new(2.0, LowQuality, 60);
        assert_eq!(controller.scale(), 1.0);
        assert!(feed(&mut controller, 1.0, 10, 50).iter().all(|&scale| scale == 1.0));
        assert!(controller.set_limit(2.0, Smoothness));
        assert_eq!(controller.scale(), 2.0);
        assert!(controller.set_limit(2.0, LowQuality));
        assert_eq!(controller.scale(), 1.0);
        assert!(controller.set_limit(2.0, Sharpness));
        assert_eq!(controller.scale(), 2.0);
    }

    #[test]
    fn follows_the_client_display() {
        let mut controller = CaptureScaleController::new(2.0, Smoothness, 60);
        assert!(controller.set_limit(1.0, Smoothness));
        assert_eq!(controller.scale(), 1.0);
        assert!(feed(&mut controller, 2.0, 10, 50).iter().all(|&scale| scale == 1.0));
        assert!(controller.set_limit(2.0, Smoothness));
        assert_eq!(controller.scale(), 2.0);
    }
}
