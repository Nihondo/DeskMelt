import CoreGraphics
import Dispatch

/// How far a remote window's video moves up while the software keyboard covers the bottom of its canvas, so that what
/// is being typed into stays above the keyboard. The canvas keeps its size (a fitted remote window is not resized);
/// only the video moves, at most until its bottom reaches the top of the keyboard.
// parity: P-viewport
public enum KeyboardViewport {
    /// Applies the latest keyboard/text-bar coverage after SwiftUI finishes updating a canvas.
    /// Every request replaces the pending value, even when it equals the value currently applied:
    /// an older queued value may still be waiting to change that value.
    @MainActor public final class CoverageUpdates {
        private var pending: CGFloat?
        private var applied: CGFloat?
        private let apply: @MainActor (CGFloat) -> Void

        public init(apply: @escaping @MainActor (CGFloat) -> Void) {
            self.apply = apply
        }

        public func schedule(_ height: CGFloat) {
            guard pending != nil || applied != height else { return }
            let needsCallback = pending == nil
            pending = height
            guard needsCallback else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self, let height = self.pending else { return }
                self.pending = nil
                guard self.applied != height else { return }
                self.applied = height
                self.apply(height)
            }
        }
    }

    /// The most the video can move up: until its bottom reaches the bottom of the visible area.
    public static func maximumShift(videoFrame: CGRect, visibleHeight: CGFloat) -> CGFloat {
        max(0, videoFrame.maxY - visibleHeight)
    }

    /// The shift that keeps `focus` visible. `videoFrame` and `focus` are in canvas coordinates without the shift,
    /// whose visible part reaches from 0 to `visibleHeight`. The current shift stays while the focus is at least `margin`
    /// inside the visible area (or as far inside as the area allows), so that the video does not move under the fingers;
    /// otherwise the focus moves to the middle of the visible area.
    public static func shift(current: CGFloat, videoFrame: CGRect, visibleHeight: CGFloat, focus: CGRect?,
                             margin: CGFloat = 44) -> CGFloat {
        let maximum = maximumShift(videoFrame: videoFrame, visibleHeight: visibleHeight)
        let current = min(max(current, 0), maximum)
        guard let focus, visibleHeight > 0 else { return current }
        let margin = min(margin, visibleHeight / 4)
        let top = focus.minY - current
        let bottom = focus.maxY - current
        if top >= margin, bottom <= visibleHeight - margin { return current }
        return min(max(focus.midY - visibleHeight / 2, 0), maximum)
    }
}
