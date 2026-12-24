//! The settings' small pictures for Kotlin: the table is `dm_client_core::settings_thumbnail` (written by Swift's test, read by
//! every client); the app draws the shapes with a Compose `Canvas`, picking the colour of each role.

use dm_client_core::settings_thumbnail as table;

/// One rectangle or ellipse of a picture on the 160 × 100 grid.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ThumbnailShape {
    /// `rect` or `ellipse`.
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub corner_radius: f64,
    /// The role of the fill colour (`screen`, `window`, `accent`, …), if filled.
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub stroke_width: f64,
    pub is_dashed: bool,
}

/// The width of the grid.
#[uniffi::export]
pub fn settings_thumbnail_width() -> f64 {
    table::width()
}

/// The height of the grid.
#[uniffi::export]
pub fn settings_thumbnail_height() -> f64 {
    table::height()
}

pub(crate) fn to_thumbnail_shapes(shapes: Vec<table::Shape>) -> Vec<ThumbnailShape> {
    shapes
        .into_iter()
        .map(|shape| ThumbnailShape {
            kind: if shape.kind == table::ShapeKind::Ellipse { "ellipse" } else { "rect" }.to_string(),
            x: shape.x,
            y: shape.y,
            width: shape.width,
            height: shape.height,
            corner_radius: shape.corner_radius,
            fill: shape.fill,
            stroke: shape.stroke,
            stroke_width: shape.stroke_width,
            is_dashed: shape.is_dashed,
        })
        .collect()
}

/// The colour of a role (`screen`, `window`, …) as 0xRRGGBB in the light or dark appearance, from the table Swift writes;
/// `None` for an unknown role. The app draws `accent` in its theme's primary colour instead.
#[uniffi::export]
pub fn settings_thumbnail_role_rgb(role: String, is_dark: bool) -> Option<u32> {
    table::role_rgb(&role, is_dark).map(|(r, g, b)| (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
}

/// The shapes of a picture by its name (`windowSizeFit` …); empty for an unknown name.
#[uniffi::export]
pub fn settings_thumbnail_shapes(name: String) -> Vec<ThumbnailShape> {
    to_thumbnail_shapes(table::shapes(&name))
}

/// A small controller with the control `control_id` lit (`GamepadControlInfo.id`), for the rows of a game controller profile.
#[uniffi::export]
pub fn gamepad_locator_shapes(control_id: String) -> Vec<ThumbnailShape> {
    to_thumbnail_shapes(dm_client_core::gamepad_locator::shapes(&control_id))
}

/// The control a touch at (`x`, `y`) on the 160 × 100 grid of the plain controller picks (`GamepadControlInfo.id`), if any.
#[uniffi::export]
pub fn gamepad_locator_control_at(x: f64, y: f64) -> Option<String> {
    dm_client_core::gamepad_locator::control_at(x, y).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_with_its_shapes_and_an_unknown_name_with_none() {
        let shapes = settings_thumbnail_shapes("closeStopViewing".to_string());
        assert!(shapes.iter().any(|shape| shape.is_dashed) && shapes.iter().any(|shape| shape.fill.as_deref() == Some("macBar")));
        assert!(settings_thumbnail_shapes("nothing".to_string()).is_empty());
        assert_eq!((settings_thumbnail_width(), settings_thumbnail_height()), (160.0, 100.0));
    }

    #[test]
    fn a_control_of_a_profile_comes_with_its_picture() {
        assert!(gamepad_locator_shapes("leftStickUp".to_string()).iter().any(|shape| shape.fill.as_deref() == Some("accent")));
        assert!(gamepad_locator_shapes("nothing".to_string()).is_empty());
        assert_eq!(gamepad_locator_control_at(122.0, 53.0).as_deref(), Some("a"));
        assert_eq!(gamepad_locator_control_at(0.0, 0.0), None);
    }
}
