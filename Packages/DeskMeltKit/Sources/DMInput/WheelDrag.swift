import CoreGraphics

// parity: P-wheel-drag
/// A finger that turns the wheel drawn below the window: how many notches it has turned it. Down, toward the user, is negative
/// and scrolls down, as on a mouse. The Rust side is `dm_client_core::wheel_drag`; both walk `Tests/Fixtures/input/wheel-drag.json`.
public struct WheelDrag: Equatable, Sendable {
    /// How far the finger moves for one notch, in points.
    public static let notchLength: CGFloat = 12
    /// A finger that stayed within this distance tapped.
    private static let tapDistance: CGFloat = 6

    private let start: CGFloat
    private var farthest: CGFloat = 0
    /// Notches told so far.
    private var turned = 0

    public init(start: CGFloat = 0) { self.start = start }

    /// The finger is at `y` now; returns the notches since the last time.
    public mutating func moved(to y: CGFloat) -> Int {
        farthest = max(farthest, abs(y - start))
        let total = Int(((start - y) / Self.notchLength).rounded(.towardZero))
        defer { turned = total }
        return total - turned
    }

    public var isTap: Bool { farthest < Self.tapDistance }
}
