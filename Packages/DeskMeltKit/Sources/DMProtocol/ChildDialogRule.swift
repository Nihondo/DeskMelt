import CoreGraphics

// parity: P-child-dialog
/// The part of "a dialog the parent's stream cannot show" both servers share (the Windows server uses
/// `dm_core::child_dialog`): a window of at least 100 x 60 points that reaches outside its owner by more than 2. Both pass
/// the cases of `Tests/Fixtures/server/child-dialog.json`. What else makes a window a child (layer, subrole, minimize
/// button on the Mac; extended styles and classes on Windows) is each OS's own.
public enum ChildDialogRule {
    /// Smaller windows are indicators, not dialogs.
    public static let minimumSize = CGSize(width: 100, height: 60)
    /// How far a window may reach beyond its owner and still count as inside it (shadows, rounding).
    public static let tolerance: CGFloat = 2

    public static func isLargeEnough(_ size: CGSize) -> Bool {
        size.width >= minimumSize.width && size.height >= minimumSize.height
    }

    public static func reachesOutside(_ child: CGRect, owner: CGRect) -> Bool {
        !owner.insetBy(dx: -tolerance, dy: -tolerance).contains(child)
    }
}
