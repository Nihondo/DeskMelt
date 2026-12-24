import CoreGraphics

// parity: P-video-limit
/// The largest picture, in pixels, that a client's decoder takes (`Hello.maxVideoWidth` / `maxVideoHeight`, G-59). A
/// decoder refuses or fails on a stream above its limit (a Qualcomm SM6225 takes up to 1920x1088), so the server fits
/// the video into it where it decides the output size: the capture factor (pixels per point) comes down, which keeps
/// the window's shape, and it follows the window when it is resized. Unlike the capture scale's steps (2x, 1.5x, 1x) it
/// is any factor, also below 1.
public struct VideoSizeLimit: Sendable, Equatable {
    public let width: Int
    public let height: Int

    /// Nil unless both values are given and at least 2 (the smallest even picture): a client that has no limit leaves them out.
    public init?(width: Int?, height: Int?) {
        guard let width, let height, width >= 2, height >= 2 else { return nil }
        self.width = width
        self.height = height
    }

    /// `factor`, or the largest factor that keeps `size` (the window's points) within the limit if `factor` would exceed
    /// it. The caller rounds the picture down to even sizes; the extra half pixel makes that rounding land on the limit
    /// itself instead of one step below it when the division has a rounding error.
    public func limitedFactor(_ factor: CGFloat, forPointSize size: CGSize) -> CGFloat {
        guard size.width > 0, size.height > 0 else { return factor }
        return min(factor, (CGFloat(width) + 0.5) / size.width, (CGFloat(height) + 0.5) / size.height)
    }
}
