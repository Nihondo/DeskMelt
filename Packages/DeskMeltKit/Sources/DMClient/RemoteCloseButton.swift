import CoreGraphics
import DMProtocol

// parity: P-close-button
/// The close button of a remote window that a client takes over: a click or tap on it follows the Close Button setting
/// (stop viewing or close on the remote machine; touch and hold always closes there) instead of reaching the remote
/// window. Only top-level windows of a Windows server have one, whose title bar is in the video; a Mac window's buttons
/// are drawn by the client (`closeButtonOrigin`). The Windows client has the same rule (`window_controls::remote_close_target`);
/// both pass `Tests/Fixtures/client/close-button.json`.
public enum RemoteCloseButton {
    /// Bounds may reach this far beyond the window (pixel-to-point rounding); they are clipped to it.
    static let tolerance: CGFloat = 0.5

    /// The button's rectangle in the window's points, or nil when the window has none to take over.
    public static func target(bounds: CGRect?, windowSize: CGSize, serverPlatform: ServerPlatform, isDisplay: Bool,
                              isChild: Bool) -> CGRect? {
        guard serverPlatform == .windows, !isDisplay, !isChild, let bounds else { return nil }
        guard [bounds.origin.x, bounds.origin.y, bounds.width, bounds.height, windowSize.width, windowSize.height].allSatisfy(\.isFinite),
              windowSize.width > 0, windowSize.height > 0, bounds.origin.x >= 0, bounds.origin.y >= 0,
              bounds.width > 0, bounds.height > 0,
              bounds.origin.x + bounds.width <= windowSize.width + tolerance,
              bounds.origin.y + bounds.height <= windowSize.height + tolerance else { return nil }
        let width = min(bounds.origin.x + bounds.width, windowSize.width) - bounds.origin.x
        let height = min(bounds.origin.y + bounds.height, windowSize.height) - bounds.origin.y
        guard width > 0, height > 0 else { return nil }
        return CGRect(x: bounds.origin.x, y: bounds.origin.y, width: width, height: height)
    }
}
