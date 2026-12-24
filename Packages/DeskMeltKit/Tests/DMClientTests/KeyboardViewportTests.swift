import CoreGraphics
import Dispatch
import Testing
@testable import DMClient

@Suite struct KeyboardViewportTests {
    /// A fitted video filling a 1000 pt canvas, 400 pt of which the keyboard covers.
    private let video = CGRect(x: 0, y: 0, width: 800, height: 1000)
    private let visible: CGFloat = 600

    private func focus(atY y: CGFloat) -> CGRect {
        CGRect(x: 100, y: y - 10, width: 1, height: 20)
    }

    @MainActor @Test func returningToTheAppliedCoverageReplacesAnOlderQueuedKeyboardHeight() async {
        var applied: CGFloat = 100
        var updates: [CGFloat] = []
        let coverage = KeyboardViewport.CoverageUpdates { applied = $0; updates.append($0) }
        coverage.schedule(400)
        coverage.schedule(100)
        #expect(applied == 100, "changes stay outside the SwiftUI update")
        await drainMainQueue()
        #expect(applied == 100)
        #expect(updates == [100])
        #expect(KeyboardViewport.shift(current: 400, videoFrame: video,
                                       visibleHeight: video.height - applied, focus: nil) == 100)
    }

    @MainActor @Test func leavingTextModeCancelsPendingKeyboardCoverage() async {
        var applied: CGFloat = 0
        let coverage = KeyboardViewport.CoverageUpdates { applied = $0 }
        coverage.schedule(400)
        coverage.schedule(0)
        await drainMainQueue()
        #expect(applied == 0)
        #expect(KeyboardViewport.shift(current: 400, videoFrame: video,
                                       visibleHeight: video.height - applied, focus: nil) == 0)
        coverage.schedule(120)
        await drainMainQueue()
        #expect(applied == 120, "later layout changes still schedule another update")
    }

    @MainActor @Test func repeatedCoverageDoesNotPublishUnchangedLayout() async {
        var applied: [CGFloat] = []
        let coverage = KeyboardViewport.CoverageUpdates { applied.append($0) }
        coverage.schedule(100)
        await drainMainQueue()
        coverage.schedule(100)
        await drainMainQueue()
        coverage.schedule(400)
        coverage.schedule(100)
        await drainMainQueue()
        #expect(applied == [100], "an unchanged latest value cancels a queued older value without publishing")
    }

    @MainActor @Test func aLayoutChangeDuringApplySchedulesTheNextCoverage() async {
        var applied: [CGFloat] = []
        var coverage: KeyboardViewport.CoverageUpdates?
        coverage = KeyboardViewport.CoverageUpdates { height in
            applied.append(height)
            if height == 400 { coverage?.schedule(100) }
        }
        coverage?.schedule(400)
        await drainMainQueue()
        await drainMainQueue()
        #expect(applied == [400, 100])
        coverage = nil
    }

    @MainActor private func drainMainQueue() async {
        await withCheckedContinuation { continuation in
            DispatchQueue.main.async { continuation.resume() }
        }
    }

    @Test func theVideoMovesUpAtMostUntilItsBottomIsVisible() {
        #expect(KeyboardViewport.maximumShift(videoFrame: video, visibleHeight: visible) == 400)
        // A video that already ends above the keyboard does not move.
        let small = CGRect(x: 0, y: 200, width: 800, height: 300)
        #expect(KeyboardViewport.maximumShift(videoFrame: small, visibleHeight: visible) == 0)
        #expect(KeyboardViewport.shift(current: 0, videoFrame: small, visibleHeight: visible, focus: focus(atY: 450)) == 0)
    }

    @Test func aVisibleFocusKeepsTheShift() {
        #expect(KeyboardViewport.shift(current: 0, videoFrame: video, visibleHeight: visible, focus: focus(atY: 300)) == 0)
        // Moved by hand: stays while the focus is still visible.
        #expect(KeyboardViewport.shift(current: 150, videoFrame: video, visibleHeight: visible, focus: focus(atY: 400)) == 150)
    }

    @Test func aHiddenFocusMovesToTheMiddle() {
        #expect(KeyboardViewport.shift(current: 0, videoFrame: video, visibleHeight: visible, focus: focus(atY: 700)) == 400)
        #expect(KeyboardViewport.shift(current: 0, videoFrame: video, visibleHeight: visible, focus: focus(atY: 650)) == 350)
        // Above the visible area after a shift: back down, not below 0.
        #expect(KeyboardViewport.shift(current: 400, videoFrame: video, visibleHeight: visible, focus: focus(atY: 100)) == 0)
    }

    @Test func theShiftStaysInRange() {
        #expect(KeyboardViewport.shift(current: 0, videoFrame: video, visibleHeight: visible, focus: focus(atY: 990)) == 400)
        #expect(KeyboardViewport.shift(current: 900, videoFrame: video, visibleHeight: visible, focus: nil) == 400)
        // Without a keyboard nothing is hidden.
        #expect(KeyboardViewport.shift(current: 120, videoFrame: video, visibleHeight: 1000, focus: focus(atY: 990)) == 0)
    }
}
