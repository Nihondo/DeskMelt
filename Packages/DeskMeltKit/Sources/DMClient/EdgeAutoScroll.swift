import CoreGraphics

/// How fast the visible part of a zoomed-in video moves while the trackpad cursor is near the edge of the visible area
/// (I-35). Pure geometry in canvas points, so that it needs no UIKit.
// parity: P-viewport
public enum EdgeAutoScroll {
    /// Width of the band along each side in which the cursor makes the view scroll (canvas points).
    public static let defaultEdge: CGFloat = 44
    /// The speed with the cursor on the very edge (canvas points per second).
    public static let maximumSpeed: CGFloat = 1200
    /// The band is never wider than this share of the shorter side, so a small stage keeps room in its middle.
    static let largestEdgeShare: CGFloat = 0.15
    /// The video counts as reaching the visible area's side when it is no more than this far beyond it (points).
    static let tolerance: CGFloat = 0.5

    /// The speed at which the visible area should move: positive shows what lies further right / down.
    ///
    /// An axis is zero while the cursor is outside the band, and where the video already reaches the visible
    /// area's side, since there is nothing more to show.
    /// - Parameters:
    ///   - cursor: where the cursor is, in canvas coordinates.
    ///   - visibleArea: the part of the canvas that is not covered (by the keyboard and the text bar).
    ///   - videoFrame: where the video is in canvas coordinates (it may reach beyond the canvas).
    public static func velocity(cursor: CGPoint, visibleArea: CGRect, videoFrame: CGRect,
                                edge: CGFloat = defaultEdge, maximumSpeed: CGFloat = maximumSpeed) -> CGVector {
        guard visibleArea.width > 0, visibleArea.height > 0, videoFrame.width > 0, videoFrame.height > 0 else { return .zero }
        let edge = min(edge, largestEdgeShare * min(visibleArea.width, visibleArea.height))
        guard edge > 0 else { return .zero }
        return CGVector(
            dx: speed(cursor: cursor.x, visible: visibleArea.minX...visibleArea.maxX,
                      video: videoFrame.minX...videoFrame.maxX, edge: edge, maximumSpeed: maximumSpeed),
            dy: speed(cursor: cursor.y, visible: visibleArea.minY...visibleArea.maxY,
                      video: videoFrame.minY...videoFrame.maxY, edge: edge, maximumSpeed: maximumSpeed))
    }

    private static func speed(cursor: CGFloat, visible: ClosedRange<CGFloat>, video: ClosedRange<CGFloat>,
                              edge: CGFloat, maximumSpeed: CGFloat) -> CGFloat {
        // How far into each band the cursor is, 0 outside it and 1 on or beyond the side; squared, so that the speed
        // rises gently and a cursor that merely passes the band does not make the view jump.
        let before = min(max((visible.lowerBound + edge - cursor) / edge, 0), 1)
        let after = min(max((cursor - (visible.upperBound - edge)) / edge, 0), 1)
        if before > 0, video.lowerBound < visible.lowerBound - tolerance { return -maximumSpeed * before * before }
        if after > 0, video.upperBound > visible.upperBound + tolerance { return maximumSpeed * after * after }
        return 0
    }
}
