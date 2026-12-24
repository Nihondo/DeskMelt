import CoreGraphics

/// Converts between a point in the client's view and a point on the server's screen.
public enum CoordinateMapper {
    /// - Parameters:
    ///   - point: Location in the view's coordinate space.
    ///   - size: Size of the view showing the remote window.
    ///   - isFlipped: Whether the view's origin is at the top-left (AppKit views are bottom-left by default).
    public static func normalize(_ point: CGPoint, in size: CGSize, isFlipped: Bool) -> NormalizedPoint {
        guard size.width > 0, size.height > 0 else { return NormalizedPoint(x: 0, y: 0) }
        let x = point.x / size.width
        let y = isFlipped ? point.y / size.height : 1 - point.y / size.height
        return NormalizedPoint(x: clamp(x), y: clamp(y))
    }

    /// Global display coordinates (points, top-left origin, as used by `CGEvent`) for a point in a window.
    public static func globalPoint(_ point: NormalizedPoint, in windowFrame: CGRect) -> CGPoint {
        CGPoint(x: windowFrame.minX + point.x * windowFrame.width,
                y: windowFrame.minY + point.y * windowFrame.height)
    }

    private static func clamp(_ value: Double) -> Double {
        min(max(value, 0), 1)
    }
}
