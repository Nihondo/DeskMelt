//! The small pictures that stand for a choice in the settings (graphical settings, 2026-11-29): rectangles and ellipses on a
//! 160 × 100 grid, with the colours named by role (`screen`, `window`, `accent`, …). The table is not written twice: Swift's
//! `DMInput/SettingsThumbnail.swift` is the source and its test writes
//! `Packages/DeskMeltKit/Tests/Fixtures/settings-thumbnail/thumbnails.json`, which is read here. Android draws the shapes with a
//! Compose `Canvas` (through `dm-android`), the Windows client with Direct2D. The table lives in dm-core (not dm-client-core,
//! G-83 E1) so that the Windows server, which does not link dm-client-core, can draw the same pictures; dm-client-core
//! re-exports it.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

const TABLE: &str = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/settings-thumbnail/thumbnails.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rect,
    Ellipse,
}

// parity: P-settings-thumbnail
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub corner_radius: f64,
    /// The role of the fill colour, if filled (`screen`, `letterbox`, `window`, `macBar`, `windowsBar`, `muted`, `outline`,
    /// `accent`, `serverColor`, `closeDot`, `minimizeDot`, `zoomDot`).
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub stroke_width: f64,
    pub is_dashed: bool,
}

struct Table {
    width: f64,
    height: f64,
    thumbnails: HashMap<String, Vec<Shape>>,
    /// Each role's (light, dark) colour, red, green and blue in 0...1 (`SettingsThumbnail.Role.components`).
    colors: HashMap<String, ([f64; 3], [f64; 3])>,
}

/// The shapes of one picture as the fixtures write them (an array of objects).
pub fn parse_shapes(shapes: &Value) -> Vec<Shape> {
    let number = |value: &Value, key: &str| value[key].as_f64().unwrap_or(0.0);
    shapes
        .as_array()
        .expect("shapes")
        .iter()
        .map(|shape| Shape {
            kind: if shape["kind"] == "ellipse" { ShapeKind::Ellipse } else { ShapeKind::Rect },
            x: number(shape, "x"),
            y: number(shape, "y"),
            width: number(shape, "width"),
            height: number(shape, "height"),
            corner_radius: number(shape, "cornerRadius"),
            fill: shape["fill"].as_str().map(str::to_string),
            stroke: shape["stroke"].as_str().map(str::to_string),
            stroke_width: number(shape, "strokeWidth"),
            is_dashed: shape["isDashed"].as_bool().unwrap_or(false),
        })
        .collect()
}

fn table() -> &'static Table {
    static TABLE_PARSED: OnceLock<Table> = OnceLock::new();
    TABLE_PARSED.get_or_init(|| {
        let root: Value = serde_json::from_str(TABLE).expect("thumbnails.json");
        let thumbnails = root["thumbnails"].as_object().expect("thumbnails").iter().map(|(name, shapes)| (name.clone(), parse_shapes(shapes))).collect();
        let triple = |value: &Value| -> [f64; 3] {
            let v: Vec<f64> = value.as_array().expect("colour").iter().map(|n| n.as_f64().unwrap_or(0.0)).collect();
            [v[0], v[1], v[2]]
        };
        let colors = root["colors"].as_object().expect("colors").iter()
            .map(|(role, value)| (role.clone(), (triple(&value["light"]), triple(&value["dark"])))).collect();
        Table { width: root["width"].as_f64().unwrap_or(0.0), height: root["height"].as_f64().unwrap_or(0.0), thumbnails, colors }
    })
}

/// The width of the grid.
pub fn width() -> f64 {
    table().width
}

/// The height of the grid.
pub fn height() -> f64 {
    table().height
}

/// The shapes of a picture by its name (`windowSizeFit`, `closeStopViewing`, …); empty for a name that is not in the table.
pub fn shapes(name: &str) -> Vec<Shape> {
    table().thumbnails.get(name).cloned().unwrap_or_default()
}

/// The colour of a role as (red, green, blue), for clients that draw the pictures themselves (the Windows client with GDI,
/// Android with Compose): the light and the dark variants of Swift's `SettingsThumbnail.Role.components`, from the shared
/// table. `None` for a role that is not known. The accent is the brand blue (Android uses its theme's primary colour).
// parity: P-settings-thumbnail
pub fn role_rgb(role: &str, is_dark: bool) -> Option<(u8, u8, u8)> {
    if role == "accent" {
        return Some((0x56, 0x74, 0xB9));
    }
    let (light, dark) = table().colors.get(role)?;
    let [r, g, b] = (if is_dark { dark } else { light }).map(|value| (value * 255.0).round().clamp(0.0, 255.0) as u8);
    Some((r, g, b))
}

/// Every name in the table, sorted.
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = table().thumbnails.keys().cloned().collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROLES: [&str; 12] =
        ["screen", "letterbox", "window", "macBar", "windowsBar", "muted", "outline", "accent", "serverColor", "closeDot", "minimizeDot", "zoomDot"];

    #[test]
    fn every_picture_the_settings_use_is_in_the_table() {
        for name in [
            "windowSizeFit", "windowSizeKeep", "closeStopViewing", "closeOnRemote", "titleBarMacAbove", "titleBarWindowsOnly", "borderOff",
            "borderAccent", "borderServer", "cornerTopLeading", "cornerTopTrailing", "cornerBottomLeading", "cornerBottomTrailing",
            "statisticsCompact", "statisticsDetailed", "touchDirect", "touchTrackpad", "soundOff", "soundViewedApps", "soundEntireMachine", "scopeLocal", "scopeEntireScreen",
            "scopeAlways", "qualityStandard", "qualityHigh", "qualityLow", "resolutionAutomatic",
            "resolutionRetina", "resolutionOneX", "fadeScreen", "fadeInactiveWindow", "fadeActiveWindow", "sendAsKeys", "sendAsController",
            "edgeScroll", "tailscaleOwnDevices", "tailscaleOtherUsers",
        ] {
            assert!(!shapes(name).is_empty(), "{name}");
        }
        assert_eq!(names().len(), 37);
        assert!(shapes("nothing").is_empty());
    }

    /// The colours the Windows client and Android drew before they came from the table.
    #[test]
    fn the_colours_from_the_table_are_the_ones_drawn_before() {
        let grey = |v: u8| (v, v, v);
        for (role, light, dark) in [
            ("screen", grey(219), grey(43)), ("letterbox", grey(158), grey(18)), ("window", grey(252), grey(77)),
            ("macBar", grey(224), grey(102)), ("windowsBar", grey(242), grey(61)), ("muted", grey(158), grey(140)),
            ("outline", grey(140), grey(153)), ("serverColor", (51, 184, 102), (51, 184, 102)),
            ("closeDot", (237, 107, 97), (237, 107, 97)), ("minimizeDot", (245, 191, 69), (245, 191, 69)),
            ("zoomDot", (89, 196, 87), (89, 196, 87)),
        ] {
            assert_eq!(role_rgb(role, false), Some(light), "{role} light");
            assert_eq!(role_rgb(role, true), Some(dark), "{role} dark");
        }
    }

    #[test]
    fn every_role_has_a_colour_in_both_schemes() {
        for role in ROLES {
            assert!(role_rgb(role, false).is_some() && role_rgb(role, true).is_some(), "{role}");
        }
        assert_eq!(role_rgb("nothing", false), None);
        // A window is lighter than the screen it is on, in both schemes.
        for is_dark in [false, true] {
            let (screen, window) = (role_rgb("screen", is_dark).unwrap().0, role_rgb("window", is_dark).unwrap().0);
            assert!(window > screen, "{is_dark}");
        }
    }

    #[test]
    fn shapes_stay_in_the_grid_and_use_known_roles() {
        assert_eq!((width(), height()), (160.0, 100.0));
        for name in names() {
            for shape in shapes(&name) {
                assert!(shape.x >= 0.0 && shape.y >= 0.0, "{name}");
                assert!(shape.x + shape.width <= width() + 1e-9 && shape.y + shape.height <= height() + 1e-9, "{name}");
                assert!(shape.fill.is_some() || shape.stroke.is_some(), "{name} draws nothing");
                for role in shape.fill.iter().chain(shape.stroke.iter()) {
                    assert!(ROLES.contains(&role.as_str()), "{name}: unknown role {role}");
                }
            }
        }
    }
}
