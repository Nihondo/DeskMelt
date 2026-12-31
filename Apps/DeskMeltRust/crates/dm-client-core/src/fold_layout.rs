//! Where a stage in two halves puts them (A-75): the remote window above, everything that is touched below, and between them a
//! grip that the user drags. The Swift side is `DMInput/FoldLayout.swift`, which also reads the fold of an iPhone Duo; the
//! foldables of Android are not looked at. Both are checked against `Tests/Fixtures/stage/stage-split.json`.

use dm_protocol::{Point, Rect, Size};

/// A half smaller than this is of no use (dp): the stage stays in one piece.
pub const MINIMUM_HALF_HEIGHT: f64 = 240.0;
/// A stage narrower than this has keys too small to type on: it is not split.
pub const MINIMUM_WIDTH: f64 = 600.0;
/// The grip between the halves.
pub const GRIP_HEIGHT: f64 = 20.0;
/// The upper half's share of what the grip leaves.
pub const SHARE_RANGE: (f64, f64) = (0.3, 0.7);
pub const DEFAULT_SHARE: f64 = 0.5;

/// Whether a stage of `size` has room for two halves.
pub fn can_split(size: Size) -> bool {
    size.width >= MINIMUM_WIDTH && size.height >= 2.0 * MINIMUM_HALF_HEIGHT + GRIP_HEIGHT
}

/// The share within what the setting takes; not a number is the default.
pub fn clamped_share(share: f64) -> f64 {
    if share.is_finite() { share.clamp(SHARE_RANGE.0, SHARE_RANGE.1) } else { DEFAULT_SHARE }
}

/// The share with the grip's middle at `y` in a stage of `height`.
pub fn share_with_grip_at(y: f64, height: f64) -> f64 {
    let room = height - GRIP_HEIGHT;
    if room > 0.0 { clamped_share((y - GRIP_HEIGHT / 2.0) / room) } else { DEFAULT_SHARE }
}

// parity: P-stage-split
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldLayout {
    /// The remote window's part.
    pub upper: Rect,
    /// The controls' part.
    pub lower: Rect,
}

impl FoldLayout {
    /// The halves of a stage of `size` that the user split, or `None` where it has no room for them. Neither half gets lower
    /// than [`MINIMUM_HALF_HEIGHT`], whatever the share.
    pub fn new(size: Size, upper_share: f64) -> Option<Self> {
        if !can_split(size) {
            return None;
        }
        let room = size.height - GRIP_HEIGHT;
        let wanted = (room * clamped_share(upper_share)).round();
        let upper = wanted.max(MINIMUM_HALF_HEIGHT).min(room - MINIMUM_HALF_HEIGHT);
        Some(Self {
            upper: Rect { origin: Point::new(0.0, 0.0), size: Size::new(size.width, upper) },
            lower: Rect { origin: Point::new(0.0, upper + GRIP_HEIGHT), size: Size::new(size.width, room - upper) },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn every_case_of_the_shared_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/stage-split.json")).unwrap();
        for case in fixture["layouts"].as_array().unwrap() {
            let size = Size::new(case["width"].as_f64().unwrap(), case["height"].as_f64().unwrap());
            let layout = FoldLayout::new(size, case["share"].as_f64().unwrap());
            assert_eq!(can_split(size), layout.is_some(), "{case}");
            assert_eq!(layout.map(|layout| layout.upper.size.height), case["upperHeight"].as_f64(), "{case}");
            assert_eq!(layout.map(|layout| layout.lower.origin.y), case["lowerY"].as_f64(), "{case}");
            assert_eq!(layout.map(|layout| layout.lower.size.height), case["lowerHeight"].as_f64(), "{case}");
        }
        for case in fixture["grips"].as_array().unwrap() {
            let share = share_with_grip_at(case["y"].as_f64().unwrap(), case["height"].as_f64().unwrap());
            assert!((share - case["share"].as_f64().unwrap()).abs() < 1e-9, "{case}: {share}");
        }
        assert_eq!(clamped_share(f64::NAN), DEFAULT_SHARE);
    }
}
