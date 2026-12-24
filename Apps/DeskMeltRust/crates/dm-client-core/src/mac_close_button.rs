//! The close button a client draws over a Mac window's (or dialog's) own, which macOS covers with its sharing indicator: a
//! press of a trackpad's cursor or a mouse there follows the Close Button setting instead of clicking the covered button
//! (I-60 / A-65). `DMClient/MacCloseButton.swift` is the same rule; both pass `Tests/Fixtures/client/mac-close-button.json`.

use dm_protocol::Point;

/// How far from the button's centre a press counts, across and up and down: about the button's share of the indicator.
const REACH: (f64, f64) = (11.5, 13.0);

/// Whether (`x`, `y`), in the window's points, is on the close button drawn at `origin` (`WindowInfo::close_button_origin`).
// parity: P-mac-close-button
pub fn contains(x: f64, y: f64, origin: Option<Point>) -> bool {
    let Some(origin) = origin else { return false };
    (x - (origin.x + 8.0)).abs() <= REACH.0 && (y - (origin.y + 8.0)).abs() <= REACH.1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/client/mac-close-button.json`, run by the Swift `MacCloseButtonTests` too.
    #[test]
    fn shared_mac_close_button_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/mac-close-button.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 8);
        for case in cases {
            let point = case["point"].as_array().unwrap();
            let origin = case["origin"].as_array().map(|o| Point { x: o[0].as_f64().unwrap(), y: o[1].as_f64().unwrap() });
            let got = contains(point[0].as_f64().unwrap(), point[1].as_f64().unwrap(), origin);
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }
}
