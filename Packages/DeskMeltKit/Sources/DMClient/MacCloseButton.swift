import CoreGraphics

/// The close button a client draws over a Mac window's (or dialog's) own, which macOS covers with its sharing indicator: a
/// press of a trackpad's cursor or a mouse there follows the Close Button setting instead of clicking the covered button
/// (I-60 / A-65). The touch on the drawn button itself is its view's. `dm-client-core` `mac_close_button` is the same rule;
/// both pass `Tests/Fixtures/client/mac-close-button.json`.
// parity: P-mac-close-button
public enum MacCloseButton {
    /// How far from the button's centre a press counts: about the button's share of the indicator.
    static let reach = CGSize(width: 11.5, height: 13)

    /// Whether `point`, in the window's points, is on the close button drawn at `origin` (`WindowInfo.closeButtonOrigin`).
    public static func contains(_ point: CGPoint, origin: CGPoint?) -> Bool {
        guard let origin else { return false }
        return abs(point.x - (origin.x + 8)) <= reach.width && abs(point.y - (origin.y + 8)) <= reach.height
    }
}
