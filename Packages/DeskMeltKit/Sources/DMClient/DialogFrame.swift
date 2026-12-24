import CoreGraphics

/// Where a dialog is drawn over its parent's picture on the stage (A-35, the iPad's `StageView`): the dialog's place on the
/// remote machine relative to its parent window, scaled by the scale the parent's picture is shown at, kept on the stage
/// (scaled down, never up, when it does not fit there). The Rust side is `dm_client_core::dialog_frame` (Android).
// parity: P-dialog-frame
public enum DialogFrame {
    /// - Parameters:
    ///   - parentWidth: The parent window's width on the remote machine, in points.
    ///   - offsetX: The dialog's left, relative to the parent's left, in the remote's points.
    ///   - offsetY: The dialog's top, relative to the parent's top.
    ///   - size: The dialog's size in the remote's points.
    ///   - shown: Where the parent's picture is on the stage; only its width sets the scale.
    ///   - space: The room on the stage.
    /// - Returns: The dialog's frame on the stage, nil when the parent, the dialog, the picture or the room has no size.
    public static func place(parentWidth: Double, offsetX: Double, offsetY: Double, size: CGSize, shown: CGRect, space: CGSize) -> CGRect? {
        let width = Double(size.width), height = Double(size.height)
        let shownWidth = Double(shown.width), spaceWidth = Double(space.width), spaceHeight = Double(space.height)
        let shownLeft = Double(shown.minX), shownTop = Double(shown.minY)
        guard parentWidth > 0, width > 0, height > 0, shownWidth > 0, spaceWidth > 0, spaceHeight > 0,
              [parentWidth, offsetX, offsetY, width, height, shownLeft, shownTop, shownWidth, spaceWidth, spaceHeight]
                .allSatisfy(\.isFinite) else { return nil }
        let scale = shownWidth / parentWidth
        var scaledWidth = width * scale
        var scaledHeight = height * scale
        var x = shownLeft + offsetX * scale
        var y = shownTop + offsetY * scale
        let fit = min(spaceWidth / scaledWidth, spaceHeight / scaledHeight, 1)
        scaledWidth *= fit
        scaledHeight *= fit
        x = min(max(x, 0), max(spaceWidth - scaledWidth, 0))
        y = min(max(y, 0), max(spaceHeight - scaledHeight, 0))
        return CGRect(x: x, y: y, width: scaledWidth, height: scaledHeight)
    }
}
