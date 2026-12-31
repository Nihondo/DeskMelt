//! A finger that turns the wheel drawn below the window (`DMInput/WheelDrag.swift`).

// parity: P-wheel-drag
/// How many notches a finger has turned the wheel. Down, toward the user, is negative and scrolls down, as on a mouse. Both
/// sides walk `Tests/Fixtures/input/wheel-drag.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelDrag {
    start: f64,
    farthest: f64,
    /// Notches told so far.
    turned: i32,
}

impl WheelDrag {
    /// How far the finger moves for one notch, in dp.
    pub const NOTCH_LENGTH: f64 = 12.0;
    /// A finger that stayed within this distance tapped.
    const TAP_DISTANCE: f64 = 6.0;

    pub fn new(start: f64) -> Self {
        Self { start, farthest: 0.0, turned: 0 }
    }

    /// The finger is at `y` now; returns the notches since the last time.
    pub fn moved_to(&mut self, y: f64) -> i32 {
        self.farthest = self.farthest.max((y - self.start).abs());
        let total = ((self.start - y) / Self::NOTCH_LENGTH).trunc() as i32;
        let since = total - self.turned;
        self.turned = total;
        since
    }

    pub fn is_tap(&self) -> bool {
        self.farthest < Self::TAP_DISTANCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn every_walk_of_the_shared_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/wheel-drag.json")).unwrap();
        for walk in fixture["walks"].as_array().unwrap() {
            let mut drag = WheelDrag::new(walk["start"].as_f64().unwrap());
            for step in walk["steps"].as_array().unwrap() {
                assert_eq!(i64::from(drag.moved_to(step["y"].as_f64().unwrap())), step["notches"].as_i64().unwrap(), "{} {step}", walk["name"]);
                assert_eq!(drag.is_tap(), step["isTap"].as_bool().unwrap(), "{} {step}", walk["name"]);
            }
        }
    }
}
