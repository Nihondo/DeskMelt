//! The touch logic of `dm_client_core::touch` for the Kotlin stage (A-09): the trackpad's cursor, the glide after a
//! scroll and the count of clicks. Kotlin keeps one of each per stage and feeds them what the fingers do.

use std::sync::{Arc, Mutex};

use dm_client_core::touch;

/// The cursor of the trackpad mode, 0…1 over the picture of the window.
#[derive(uniffi::Object)]
pub struct VirtualCursor(Mutex<touch::VirtualCursor>);

#[uniffi::export]
impl VirtualCursor {
    /// In the middle of the picture.
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(touch::VirtualCursor::default())))
    }

    pub fn x(&self) -> f64 {
        self.0.lock().map(|cursor| cursor.position.x).unwrap_or(0.5)
    }

    pub fn y(&self) -> f64 {
        self.0.lock().map(|cursor| cursor.position.y).unwrap_or(0.5)
    }

    /// Moves by a finger movement of `dx`, `dy` points over a picture of `width` × `height` points (faster movement
    /// goes further), staying on the picture.
    pub fn move_by(&self, dx: f64, dy: f64, width: f64, height: f64) {
        if let Ok(mut cursor) = self.0.lock() {
            cursor.move_by(dx, dy, width, height);
        }
    }

    /// The server's pointer is there now (another client or the server's own mouse moved it): the cursor goes on from it.
    pub fn take_position(&self, x: f64, y: f64) {
        if let Ok(mut cursor) = self.0.lock() {
            cursor.position = dm_protocol::NormalizedPoint { x, y };
            let areas = cursor.areas().to_vec();
            cursor.set_areas(areas);
        }
    }

    /// Moves by a share of the picture, without the speed-up (the view scrolled under the cursor).
    pub fn translate(&self, dx: f64, dy: f64) {
        if let Ok(mut cursor) = self.0.lock() {
            cursor.translate(dx, dy);
        }
    }

    /// The dialogs over the window the cursor may also go over (A-68), four numbers each (x, y, width, height in shares
    /// of the picture, possibly outside 0…1); a cursor over one that went comes back to the nearest place it may be.
    pub fn set_areas(&self, areas: Vec<f64>) {
        if let Ok(mut cursor) = self.0.lock() {
            cursor.set_areas(
                areas.as_chunks::<4>().0.iter().map(|&[x, y, width, height]| touch::CursorArea { x, y, width, height }).collect(),
            );
        }
    }
}

/// How far a glide went in one step, in points of the remote window.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GlideStep {
    pub dx: f64,
    pub dy: f64,
    /// The glide has slowed down enough: this was the last step.
    pub is_finished: bool,
}

/// The glide after a finger lets go of a scroll.
#[derive(uniffi::Object)]
pub struct ScrollGlide(Mutex<touch::ScrollMomentum>);

/// Starts a glide at the speed the fingers lifted off with (points of the remote window per second); `None` when that
/// was too slow to glide.
#[uniffi::export]
pub fn start_scroll_glide(velocity_x: f64, velocity_y: f64) -> Option<Arc<ScrollGlide>> {
    touch::ScrollMomentum::new(velocity_x, velocity_y).map(|glide| Arc::new(ScrollGlide(Mutex::new(glide))))
}

#[uniffi::export]
impl ScrollGlide {
    /// Moves on by `elapsed_seconds`.
    pub fn step(&self, elapsed_seconds: f64) -> GlideStep {
        let Ok(mut glide) = self.0.lock() else {
            return GlideStep { dx: 0.0, dy: 0.0, is_finished: true };
        };
        let (dx, dy) = glide.step(elapsed_seconds);
        GlideStep { dx, dy, is_finished: glide.is_finished() }
    }
}

/// Counts the clicks of a sequence (double click, triple click).
#[derive(uniffi::Object)]
pub struct ClickCounter(Mutex<touch::ClickSequence>);

#[uniffi::export]
impl ClickCounter {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(touch::ClickSequence::new())))
    }

    /// The click count of a click at (`x`, `y`) in points of the view at `time_millis` (any monotonic clock).
    pub fn click(&self, x: f64, y: f64, time_millis: i64) -> i64 {
        self.0.lock().map(|mut clicks| i64::from(clicks.click(x, y, time_millis as f64 / 1000.0))).unwrap_or(1)
    }

    /// Forgets the last click (the mode changed).
    pub fn reset(&self) {
        if let Ok(mut clicks) = self.0.lock() {
            *clicks = touch::ClickSequence::new();
        }
    }
}

/// How many points of the remote window the cursor and a scroll go for one point of a finger when the picture is not seen
/// ("Controls Only", P-control-follow).
#[uniffi::export]
pub fn controls_only_points_per_finger_point() -> f64 {
    dm_client_core::control_follow::ControlFollow::REMOTE_POINTS_PER_FINGER_POINT
}

/// How many points of the remote window one point of the picture shown on the stage is.
#[uniffi::export]
pub fn remote_points_per_view_point(remote_width: f64, displayed_width: f64) -> f64 {
    touch::remote_points_per_view_point(remote_width, displayed_width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_object_follows_the_model() {
        let cursor = VirtualCursor::new();
        cursor.move_by(2.0, 0.0, 400.0, 400.0);
        assert!(cursor.x() > 0.5 && (cursor.y() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn the_cursor_object_goes_over_a_dialog_reaching_outside() {
        let cursor = VirtualCursor::new();
        cursor.set_areas(vec![0.6, 0.2, 0.8, 0.5]);
        cursor.move_by(300.0, 0.0, 1000.0, 500.0);
        assert!((cursor.x() - 1.25).abs() < 1e-9);
        cursor.set_areas(Vec::new());
        assert!((cursor.x() - 1.0).abs() < 1e-9 && (cursor.y() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn the_cursor_object_goes_on_from_where_the_servers_pointer_is() {
        let cursor = VirtualCursor::new();
        cursor.set_areas(vec![1.0, 0.0, 1.0, 1.0]);
        cursor.take_position(1.4, 0.25);
        assert_eq!((cursor.x(), cursor.y()), (1.4, 0.25), "the screen beside this one");
        cursor.take_position(-3.0, 0.25);
        assert_eq!((cursor.x(), cursor.y()), (0.0, 0.25));
    }

    #[test]
    fn a_glide_finishes_after_some_steps() {
        let glide = start_scroll_glide(0.0, 2000.0).expect("fast enough");
        let mut steps = 0;
        loop {
            let step = glide.step(0.016);
            assert!(step.dy >= 0.0);
            steps += 1;
            if step.is_finished || steps > 2000 {
                break;
            }
        }
        assert!(steps < 2000);
        assert!(start_scroll_glide(10.0, 10.0).is_none());
    }

    #[test]
    fn clicks_count_up_and_reset() {
        let clicks = ClickCounter::new();
        assert_eq!(clicks.click(10.0, 10.0, 1000), 1);
        assert_eq!(clicks.click(10.0, 10.0, 1200), 2);
        clicks.reset();
        assert_eq!(clicks.click(10.0, 10.0, 1300), 1);
    }
}
