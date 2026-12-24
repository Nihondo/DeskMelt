import CoreGraphics

/// Where to move a window that reaches past the edge of its screen (M-24). The capture shows the part beyond the edge
/// black and macOS delivers no click there, so the server brings such a window back onto the screen when its stream opens
/// and when a client presses on the part that is off the screen. Values only, in Accessibility's coordinates (the primary
/// screen's top-left corner is the origin).
enum OffscreenPlacement {
    struct Screen: Equatable {
        /// The whole screen.
        var frame: CGRect
        /// The part of it that the menu bar and the Dock leave free.
        var visible: CGRect
    }

    /// A window inside its screen but for this much is left where it is (frames read back through Accessibility are
    /// rounded).
    private static let tolerance: CGFloat = 1

    /// The origin that brings `frame` onto the screen holding most of it, or nil when the window is inside that screen
    /// (or there is no screen, or the move would be nothing). The window keeps its size: it goes as little as it must to be
    /// inside the screen's visible part, and a window larger than that part keeps its top-left corner in it.
    static func origin(for frame: CGRect, among screens: [Screen]) -> CGPoint? {
        guard let screen = screen(for: frame, among: screens),
              !screen.frame.insetBy(dx: -tolerance, dy: -tolerance).contains(frame) else { return nil }
        let visible = screen.visible
        let origin = CGPoint(x: clamp(frame.minX, from: visible.minX, to: visible.maxX - frame.width),
                             y: clamp(frame.minY, from: visible.minY, to: visible.maxY - frame.height))
        guard abs(origin.x - frame.minX) >= tolerance || abs(origin.y - frame.minY) >= tolerance else { return nil }
        return origin
    }

    /// The screen that holds the largest part of `frame`; the first one (the primary screen) when none holds any.
    static func screen(for frame: CGRect, among screens: [Screen]) -> Screen? {
        let overlaps = screens.map { screen -> CGFloat in
            let part = screen.frame.intersection(frame)
            return part.isNull ? 0 : part.width * part.height
        }
        guard let largest = overlaps.indices.max(by: { overlaps[$0] < overlaps[$1] }), overlaps[largest] > 0 else {
            return screens.first
        }
        return screens[largest]
    }

    /// `value` moved into `lower...upper`; `lower` wins when the range is empty (the window is larger than the area).
    private static func clamp(_ value: CGFloat, from lower: CGFloat, to upper: CGFloat) -> CGFloat {
        min(max(value, lower), max(lower, upper))
    }
}
