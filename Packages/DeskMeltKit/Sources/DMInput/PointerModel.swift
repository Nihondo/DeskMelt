import CoreGraphics
import Foundation

/// Counts clicks the way macOS does: a click soon after the previous one, close to it, continues the sequence
/// (double click, triple click). Taps on iPad and iPhone come one at a time, so the count is made here.
// parity: P-touch-pointer
public struct ClickSequence: Sendable {
    public static let interval: TimeInterval = 0.4
    /// In points of the view the taps happen in.
    public static let distance: CGFloat = 10

    private var last: (point: CGPoint, time: TimeInterval, count: Int)?

    public init() {}

    /// The click count of a click at `point` at `time` (seconds, any monotonic clock).
    public mutating func click(at point: CGPoint, time: TimeInterval) -> Int {
        var count = 1
        if let last, time - last.time <= Self.interval,
           hypot(point.x - last.point.x, point.y - last.point.y) <= Self.distance {
            count = last.count + 1
        }
        last = (point, time, count)
        return count
    }
}

/// The cursor of the trackpad touch mode: the screen is a trackpad, finger movement moves the cursor relative to
/// where it is, faster movement goes further.
// parity: P-touch-pointer
public struct VirtualCursor: Sendable, Equatable {
    public private(set) var position: NormalizedPoint
    /// Where else the cursor may go: the dialogs over the window, in shares of its video (so possibly outside 0…1), which
    /// can reach outside the window (I-63).
    public private(set) var areas: [CGRect] = []

    public init(position: NormalizedPoint = NormalizedPoint(x: 0.5, y: 0.5)) {
        self.position = position
    }

    /// Moves by a finger movement of `dx`, `dy` points over a video of `size` points, staying on the video or a dialog.
    public mutating func move(dx: Double, dy: Double, in size: CGSize) {
        guard size.width > 0, size.height > 0 else { return }
        let gain = Self.gain(forDistance: hypot(dx, dy))
        position = kept(NormalizedPoint(x: position.x + dx * gain / size.width, y: position.y + dy * gain / size.height), from: position)
    }

    /// Moves by a share of the video without the speed-up (the view scrolled under the cursor), staying on the video or a
    /// dialog.
    public mutating func translate(dx: Double, dy: Double) {
        position = kept(NormalizedPoint(x: position.x + dx, y: position.y + dy), from: position)
    }

    /// The dialogs the cursor may go over besides the video (empty ones are left out); a cursor over one that went is
    /// brought back to the nearest place it may be.
    public mutating func setAreas(_ areas: [CGRect]) {
        self.areas = areas
        position = kept(position, from: position)
    }

    /// `point`, reached from `previous`, where it may be: as it is on the video or a dialog; otherwise held at the edge of
    /// the place it was on, like a mouse at the edge of a screen (the nearest point of such places, the video first when
    /// two are as near), or, when it was on none (a dialog went), at the nearest point of all of them.
    private func kept(_ point: NormalizedPoint, from previous: NormalizedPoint) -> NormalizedPoint {
        let places = [CGRect(x: 0, y: 0, width: 1, height: 1)] + areas.filter { $0.width > 0 && $0.height > 0 }
        func contains(_ place: CGRect, _ point: NormalizedPoint) -> Bool {
            point.x >= place.minX && point.x <= place.maxX && point.y >= place.minY && point.y <= place.maxY
        }
        if places.contains(where: { contains($0, point) }) { return point }
        let wasOn = places.filter { contains($0, previous) }
        var nearest = point
        var nearestDistance = Double.infinity
        for place in wasOn.isEmpty ? places : wasOn {
            let held = NormalizedPoint(x: min(max(point.x, place.minX), place.maxX), y: min(max(point.y, place.minY), place.maxY))
            let distance = (held.x - point.x) * (held.x - point.x) + (held.y - point.y) * (held.y - point.y)
            if distance < nearestDistance {
                nearest = held
                nearestDistance = distance
            }
        }
        return nearest
    }

    /// Slow movements are 1:1 for precision; fast ones up to 2.5 times as far.
    static func gain(forDistance distance: Double) -> Double {
        1 + min(distance / 20, 1.5)
    }
}
