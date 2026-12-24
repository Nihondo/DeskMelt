import CoreGraphics
import Foundation

/// The glide after a finger lets go of a scroll, as the Mac's trackpad makes it: the speed of the lift-off dies away
/// exponentially. The iPad and iPhone client sends it as momentum events (`Scroll.momentumPhase`), since the server
/// only replays what it is given.
// parity: P-touch-pointer
public struct ScrollMomentum: Sendable, Equatable {
    /// Lift-off speeds below this (points per second) stop at once.
    public static let minimumStartSpeed: Double = 150
    /// The glide ends when it has slowed to this (points per second).
    public static let endSpeed: Double = 10
    /// Fraction of the speed left after one millisecond (`UIScrollView.DecelerationRate.normal`).
    public static let decelerationPerMillisecond: Double = 0.998

    public private(set) var velocity: CGVector

    /// - Parameter velocity: The lift-off speed in points per second.
    public init?(velocity: CGVector) {
        guard hypot(velocity.dx, velocity.dy) >= Self.minimumStartSpeed else { return nil }
        self.velocity = velocity
    }

    public var isFinished: Bool {
        hypot(velocity.dx, velocity.dy) < Self.endSpeed
    }

    /// Moves on by `elapsed` seconds and returns how far the content went meanwhile, in points.
    public mutating func step(elapsed: TimeInterval) -> CGVector {
        guard elapsed > 0 else { return .zero }
        // Speed v(t) = v0 * k^(1000 t); the distance is its integral over the step.
        let rate = log(Self.decelerationPerMillisecond) * 1000
        let decay = exp(rate * elapsed)
        let factor = (decay - 1) / rate
        let distance = CGVector(dx: velocity.dx * factor, dy: velocity.dy * factor)
        velocity = CGVector(dx: velocity.dx * decay, dy: velocity.dy * decay)
        return distance
    }
}

/// Finger movement on the canvas, turned into movement of the remote window's content.
public enum ScrollScale {
    /// How many points of the remote window one point of the video shown on the canvas is. 1 when either size is
    /// not known yet. A video shown at 0.5x has 2: the content then follows the finger instead of lagging behind it.
    public static func remotePointsPerViewPoint(remoteWidth: Double, displayedWidth: Double) -> Double {
        guard remoteWidth >= 1, displayedWidth >= 1 else { return 1 }
        return remoteWidth / displayedWidth
    }
}
