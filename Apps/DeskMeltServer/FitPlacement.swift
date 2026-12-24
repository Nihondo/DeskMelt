import CoreGraphics

/// Where a window goes when a client asks for it to be a given size (`resizeWindow`, the clients' Fit mode).
///
/// Setting only the size leaves the window where it is, and macOS then cuts the width and the height separately at the
/// edge of the screen: a window near the right or bottom edge came out with another aspect ratio than the one asked for,
/// and the client showed black bars (I-39). So the size is reduced as a whole when the screen cannot hold it, and the
/// window is moved into the visible area. Where it was is remembered (`home`) and used again, so that asking for the
/// window's own size back (leaving Fit) also puts it back in place.
///
/// All coordinates are Accessibility's: the primary screen's top-left corner is the origin and y grows downwards.
enum FitPlacement {
    struct Result: Equatable {
        /// The frame to give the window.
        var frame: CGRect
        /// The place to bring the window back to, when this had to move it from there; nil when it is where it was.
        var home: CGPoint?
    }

    /// The smallest window asked for, in points: a stage that was only briefly small (a rotation, the app coming back)
    /// must not leave an app that cannot be reached. The same as the Windows server's `MINIMUM_RESIZE_POINTS`.
    static let minimumSize = CGSize(width: 320, height: 240)

    /// `requested`, but not smaller than `minimumSize`: for a window whose screen is unknown.
    static func atLeastMinimum(_ requested: CGSize) -> CGSize {
        CGSize(width: max(requested.width, minimumSize.width), height: max(requested.height, minimumSize.height))
    }

    // parity: P-fit-placement
    static func place(requested: CGSize, frame: CGRect, visible: CGRect, home: CGPoint?) -> Result {
        guard visible.width >= 1, visible.height >= 1 else {
            return Result(frame: CGRect(origin: frame.origin, size: atLeastMinimum(requested)), home: home)
        }
        // One scale for both sides keeps the aspect ratio; floor, so that rounding never makes it too large (with a
        // little slack, so that 679.9999… from the division is still 680).
        let scale = requested.width > 0 && requested.height > 0
            ? min(1, visible.width / requested.width, visible.height / requested.height) : 1
        func limit(_ value: CGFloat, minimum: CGFloat, area: CGFloat) -> CGFloat {
            let fitted = scale < 1 ? (value * scale + 1e-6).rounded(.down) : value.rounded()
            return min(max(fitted, min(minimum, area)), max(area, 1))
        }
        let size = CGSize(width: limit(requested.width, minimum: minimumSize.width, area: visible.width),
                          height: limit(requested.height, minimum: minimumSize.height, area: visible.height))
        let preferred = home ?? frame.origin
        let origin = CGPoint(
            x: min(max(preferred.x, visible.minX), max(visible.minX, visible.maxX - size.width)),
            y: min(max(preferred.y, visible.minY), max(visible.minY, visible.maxY - size.height)))
        // At the preferred place nothing needs remembering any more; elsewhere, the place it came from.
        let isMoved = abs(origin.x - preferred.x) >= 1 || abs(origin.y - preferred.y) >= 1
        return Result(frame: CGRect(origin: origin, size: size), home: isMoved ? (home ?? frame.origin) : nil)
    }

    /// The visible area of the screen that holds most of `frame` (the first one when it is on none of them).
    static func visibleArea(for frame: CGRect, among areas: [CGRect]) -> CGRect? {
        func overlap(_ area: CGRect) -> CGFloat {
            let common = area.intersection(frame)
            return common.isNull ? 0 : common.width * common.height
        }
        return areas.max { overlap($0) < overlap($1) }
    }
}
