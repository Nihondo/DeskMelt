import CoreGraphics

/// A small map of a remote window's video and the part of it that is visible, shown while some of the video is outside
/// the visible area (zoomed in, or behind the software keyboard). Dragging on it moves the visible area, so the
/// two-finger pan can always scroll the remote window.
// parity: P-viewport
public struct ViewportNavigator: Equatable, Sendable {
    /// Size of the map; it has the video's aspect ratio unless a side would be shorter than the minimum.
    public let size: CGSize
    /// The visible part of the video, in the map's coordinates.
    public let visibleFrame: CGRect
    /// Map points per canvas point, horizontally and vertically.
    public let scale: CGSize

    /// - Parameters:
    ///   - videoFrame: where the video is in canvas coordinates (it may reach beyond the canvas).
    ///   - visibleArea: the part of the canvas that is not covered (by the keyboard and the text bar).
    ///   - maximumSide: the longer side of the map.
    ///   - minimumSide: the shorter side of the map at least, so that a very wide or tall video can still be grabbed.
    /// - Returns: nil while all of the video is visible, or when there is nothing to show.
    public init?(videoFrame: CGRect, visibleArea: CGRect, maximumSide: CGFloat, minimumSide: CGFloat = 24) {
        guard videoFrame.width > 0, videoFrame.height > 0, maximumSide > 0,
              !visibleArea.insetBy(dx: -Self.tolerance, dy: -Self.tolerance).contains(videoFrame) else { return nil }
        let visible = visibleArea.intersection(videoFrame)
        guard !visible.isNull, visible.width > 0, visible.height > 0 else { return nil }
        let uniform = maximumSide / max(videoFrame.width, videoFrame.height)
        let size = CGSize(width: max(videoFrame.width * uniform, min(minimumSide, maximumSide)),
                          height: max(videoFrame.height * uniform, min(minimumSide, maximumSide)))
        let scale = CGSize(width: size.width / videoFrame.width, height: size.height / videoFrame.height)
        self.size = size
        self.scale = scale
        visibleFrame = CGRect(x: (visible.minX - videoFrame.minX) * scale.width,
                              y: (visible.minY - videoFrame.minY) * scale.height,
                              width: visible.width * scale.width, height: visible.height * scale.height)
    }

    /// How far to move the visible area, in canvas points, for a drag of `translation` on the map. The video does not
    /// move with the finger: the frame does, so dragging down shows what is further down.
    public func canvasTranslation(_ translation: CGSize) -> CGPoint {
        CGPoint(x: translation.width / scale.width, y: translation.height / scale.height)
    }

    /// How far to move the visible area, in canvas points, to center it on `point` of the map.
    public func translationCentering(_ point: CGPoint) -> CGPoint {
        canvasTranslation(CGSize(width: point.x - visibleFrame.midX, height: point.y - visibleFrame.midY))
    }

    /// The video counts as visible when it is no more than this far outside the visible area (points).
    private static let tolerance: CGFloat = 0.5
}
