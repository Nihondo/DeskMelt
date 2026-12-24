//! A small game controller with one control lit, for the rows of a game controller profile (graphical settings, 2026-11-29). Swift's
//! `DMInput/GamepadLocator.swift` is the only copy of the table: its test writes
//! `Packages/DeskMeltKit/Tests/Fixtures/gamepad-locator/locators.json`, which is read here (the shapes are those of
//! `settings_thumbnail`, on the same 160 × 100 grid). Android draws them through `dm-android`.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::settings_thumbnail::{parse_shapes, Shape};

const TABLE: &str = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/gamepad-locator/locators.json");

fn table() -> &'static HashMap<String, Vec<Shape>> {
    static PARSED: OnceLock<HashMap<String, Vec<Shape>>> = OnceLock::new();
    PARSED.get_or_init(|| {
        let root: Value = serde_json::from_str(TABLE).expect("locators.json");
        root["controls"].as_object().expect("controls").iter().map(|(id, shapes)| (id.clone(), parse_shapes(shapes))).collect()
    })
}

// parity: P-gamepad-locator
/// The controller with the control `control_id` lit (`PadControl::id`, as the profiles name it); empty for an unknown id.
pub fn shapes(control_id: &str) -> Vec<Shape> {
    table().get(control_id).cloned().unwrap_or_default()
}

/// How far (in grid units) from a control a touch still counts as on it: the stick directions are small.
pub const TOUCH_TOLERANCE: f64 = 6.0;

/// The control a touch at (`x`, `y`) on the grid picks, as its id (`PadControl::id`): the one it is on, or else the nearest within
/// `TOUCH_TOLERANCE`; `None` away from them all. The same rule as Swift's `GamepadLocator.control(atX:y:)`.
pub fn control_at(x: f64, y: f64) -> Option<&'static str> {
    use crate::gamepad_keys::PadControl;
    let mut best: Option<(&'static str, f64)> = None;
    for control in PadControl::ALL {
        let Some(shape) = shapes(control.id()).into_iter().find(|shape| shape.fill.as_deref() == Some("accent")) else { continue };
        let dx = (shape.x - x).max(0.0).max(x - (shape.x + shape.width));
        let dy = (shape.y - y).max(0.0).max(y - (shape.y + shape.height));
        let distance = (dx * dx + dy * dy).sqrt();
        if distance <= TOUCH_TOLERANCE && best.is_none_or(|(_, nearest)| distance < nearest) {
            best = Some((control.id(), distance));
        }
    }
    best.map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad_keys::PadControl;

    #[test]
    fn every_control_of_a_profile_has_a_picture_that_lights_one_place() {
        for control in PadControl::ALL {
            let shapes = shapes(control.id());
            assert!(!shapes.is_empty(), "{control:?}");
            assert_eq!(shapes.iter().filter(|shape| shape.fill.as_deref() == Some("accent")).count(), 1, "{control:?}");
        }
        assert!(shapes("nothing").is_empty());
    }

    #[test]
    fn a_touch_picks_the_control_it_is_on_or_the_nearest_close() {
        // The same points as Swift's `GamepadLocatorTests`.
        assert_eq!(control_at(40.0, 42.0), Some("leftStickButton"));
        assert_eq!(control_at(122.0, 53.0), Some("a"));
        assert_eq!(control_at(52.0, 58.0), Some("dpadUp"));
        assert_eq!(control_at(110.0, 68.0), Some("rightStickButton"));
        assert_eq!(control_at(30.0, 12.0), Some("leftShoulder"));
        assert_eq!(control_at(40.0, 24.0), Some("leftStickUp"));
        assert_eq!(control_at(150.0, 98.0), None);
        assert_eq!(control_at(0.0, 0.0), None);
    }

    #[test]
    fn the_plain_controller_has_nothing_lit() {
        let plain = shapes("none");
        assert!(!plain.is_empty());
        assert!(plain.iter().all(|shape| shape.fill.as_deref() != Some("accent")));
    }
}
