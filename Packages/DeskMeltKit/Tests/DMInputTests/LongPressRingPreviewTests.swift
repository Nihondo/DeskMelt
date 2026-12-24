import Foundation
import Testing
@testable import DMInput

@Suite struct LongPressRingPreviewTests {
    @Test func theRingClosesOverTheDurationStaysFullAndStartsAgain() {
        #expect(LongPressRingPreview.progress(elapsed: 0, duration: 0.5) == 0)
        #expect(abs(LongPressRingPreview.progress(elapsed: 0.25, duration: 0.5) - 0.5) < 1e-9)
        #expect(LongPressRingPreview.progress(elapsed: 0.5, duration: 0.5) == 1)
        // The pause: full until `duration + pause`, then empty again.
        #expect(LongPressRingPreview.progress(elapsed: 0.5 + LongPressRingPreview.pause - 0.01, duration: 0.5) == 1)
        #expect(LongPressRingPreview.progress(elapsed: 0.5 + LongPressRingPreview.pause, duration: 0.5) == 0)
        #expect(abs(LongPressRingPreview.progress(elapsed: 1.2 + 0.25, duration: 0.5) - 0.5) < 1e-9)
    }

    /// `Tests/Fixtures/input/long-press-ring-preview.json` (P-long-press-ring-preview), which
    /// `dm-client-core/src/long_press_ring_preview.rs` passes too.
    @Test func theSharedFixture() throws {
        var cases: [[String: Any]] = []
        for duration in [0.0, 0.3, 0.5, 1.2] {
            for elapsed in [-1.0, 0, 0.1, 0.25, 0.3, 0.5, 0.75, 1.0, 1.2, 1.45, 1.9, 2.5, 4.0] {
                cases.append(["elapsed": elapsed, "duration": duration,
                              "progress": LongPressRingPreview.progress(elapsed: elapsed, duration: duration)])
            }
        }
        try VirtualGamepadFixture.check(["pause": LongPressRingPreview.pause, "cases": cases], file: "long-press-ring-preview.json")
    }

    @Test func aNonsenseDurationOrTimeGivesAnEmptyRing() {
        #expect(LongPressRingPreview.progress(elapsed: 1, duration: 0) == 0)
        #expect(LongPressRingPreview.progress(elapsed: -1, duration: 0.5) == 0)
    }
}
