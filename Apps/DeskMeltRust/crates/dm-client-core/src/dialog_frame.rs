//! Where a dialog is drawn over its parent's picture on the stage (A-35; the iPad's `StageView`,
//! `DMClient/DialogFrame.swift`): the dialog's place on the remote machine relative to its parent window, scaled by the scale
//! the parent's picture is shown at, kept on the stage (scaled down, never up, when it does not fit there).

use crate::viewport::Frame;

// parity: P-dialog-frame
/// The dialog's frame on the stage.
///
/// - `parent_width`: the parent window's width on the remote machine, in points.
/// - `offset_x`, `offset_y`: the dialog's left and top relative to the parent's, in the remote's points.
/// - `width`, `height`: the dialog's size in the remote's points.
/// - `shown`: where the parent's picture is on the stage; only its left, top and width are used (the width sets the scale).
/// - `space_width`, `space_height`: the room on the stage.
///
/// `None` when the parent, the dialog, the picture or the room has no size.
#[allow(clippy::too_many_arguments)]
pub fn place(
    parent_width: f64,
    offset_x: f64,
    offset_y: f64,
    width: f64,
    height: f64,
    shown: Frame,
    space_width: f64,
    space_height: f64,
) -> Option<Frame> {
    let sizes = [parent_width, offset_x, offset_y, width, height, shown.left, shown.top, shown.width, space_width, space_height];
    if !sizes.iter().all(|value| value.is_finite()) {
        return None;
    }
    if parent_width <= 0.0 || width <= 0.0 || height <= 0.0 || shown.width <= 0.0 || space_width <= 0.0 || space_height <= 0.0 {
        return None;
    }
    let scale = shown.width / parent_width;
    let mut scaled_width = width * scale;
    let mut scaled_height = height * scale;
    let left = shown.left + offset_x * scale;
    let top = shown.top + offset_y * scale;
    let fit = (space_width / scaled_width).min(space_height / scaled_height).min(1.0);
    scaled_width *= fit;
    scaled_height *= fit;
    Some(Frame::new(
        left.max(0.0).min((space_width - scaled_width).max(0.0)),
        top.max(0.0).min((space_height - scaled_height).max(0.0)),
        scaled_width,
        scaled_height,
    ))
}
