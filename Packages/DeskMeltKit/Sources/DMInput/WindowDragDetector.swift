import CoreGraphics

/// Recognizes a remote app moving its window under a forwarded drag (a draggable area that is not the standard
/// title bar, such as Chrome's tab strip), so that the drag can move the client's window instead.
public enum WindowDragDetector {
    /// The window moved by more than a rounding error and kept its size; a resize from the left or top edge moves
    /// the origin too and is not a move.
    public static func isWindowMove(from start: CGRect, to current: CGRect) -> Bool {
        let moved = hypot(current.minX - start.minX, current.minY - start.minY) >= 2
        let isSameSize = abs(current.width - start.width) < 1 && abs(current.height - start.height) < 1
        return moved && isSameSize
    }
}
