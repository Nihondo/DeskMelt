//! `DMProtocol/ChildDialogRule.swift`: the part of "a dialog the parent's stream cannot show" both servers share — a
//! window of at least 100 x 60 points that reaches outside its owner by more than 2. What else makes a window a child
//! (extended styles and window classes here, layer and subrole on the Mac) is each OS's own.

/// Smaller windows are indicators, not dialogs (points).
pub const MINIMUM_SIZE: (f64, f64) = (100.0, 60.0);
/// How far a window may reach beyond its owner and still count as inside it (shadows, rounding). The Windows server
/// compares frames in pixels, so there it is 2 pixels.
pub const TOLERANCE: f64 = 2.0;

// parity: P-child-dialog
/// `width` and `height` in points.
pub fn is_large_enough(width: f64, height: f64) -> bool {
    width >= MINIMUM_SIZE.0 && height >= MINIMUM_SIZE.1
}

// parity: P-child-dialog
/// Frames as (left, top, right, bottom), y growing downwards, in the same unit.
pub fn reaches_outside(child: (f64, f64, f64, f64), owner: (f64, f64, f64, f64)) -> bool {
    let inside = child.0 >= owner.0 - TOLERANCE
        && child.1 >= owner.1 - TOLERANCE
        && child.2 <= owner.2 + TOLERANCE
        && child.3 <= owner.3 + TOLERANCE;
    !inside
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/server/child-dialog.json`, run by the Swift `ChildDialogRuleTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/child-dialog.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let numbers = |value: &serde_json::Value| -> Vec<f64> { value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect() };
        let sizes = fixture["size"].as_array().unwrap();
        assert_eq!(sizes.len(), 4);
        for case in sizes {
            let size = numbers(&case["size"]);
            assert_eq!(is_large_enough(size[0], size[1]), case["large"].as_bool().unwrap(), "{case}");
        }
        let edges = |value: &serde_json::Value| {
            let v = numbers(value);
            (v[0], v[1], v[0] + v[2], v[1] + v[3])
        };
        let outside = fixture["outside"].as_array().unwrap();
        assert_eq!(outside.len(), 7);
        for case in outside {
            assert_eq!(reaches_outside(edges(&case["child"]), edges(&case["owner"])), case["outside"].as_bool().unwrap(), "{}", case["name"]);
        }
    }
}
