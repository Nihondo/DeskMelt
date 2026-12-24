import DMProtocol
import Testing
@testable import DMVideo

@Suite struct CaptureScaleControllerTests {
    private func feed(_ controller: inout CaptureScaleController, encode: Double, times: Int, frames: Int = 50) -> [Double] {
        (0..<times).map { _ in
            _ = controller.update(averageEncodeMilliseconds: encode, encodedFrames: frames)
            return controller.scale
        }
    }

    @Test func startsAtTheHighestStepWithinTheLimit() {
        #expect(CaptureScaleController(limit: 2, priority: .smoothness, frameRate: 60).scale == 2)
        #expect(CaptureScaleController(limit: 1.75, priority: .smoothness, frameRate: 60).scale == 1.5)
        #expect(CaptureScaleController(limit: 1, priority: .smoothness, frameRate: 60).scale == 1)
        #expect(CaptureScaleController(limit: 0.5, priority: .smoothness, frameRate: 60).scale == 1)
    }

    @Test func stepsDownAfterTwoOverloadedSecondsThenSettles() {
        // 8.7 megapixels on M4: about 30 ms per frame including the wait for the previous frame.
        var controller = CaptureScaleController(limit: 2, priority: .smoothness, frameRate: 60)
        let scales1 = feed(&controller, encode: 30, times: 2)
        #expect(scales1 == [2, 1.5])
        // Two settling seconds are ignored even if still slow.
        let scales2 = feed(&controller, encode: 30, times: 2)
        #expect(scales2 == [1.5, 1.5])
        let scales3 = feed(&controller, encode: 30, times: 2)
        #expect(scales3 == [1.5, 1])
        let scales4 = feed(&controller, encode: 30, times: 6)
        #expect(scales4 == Array(repeating: 1, count: 6))
    }

    @Test func stepsUpOnlyWithEnoughHeadroom() {
        var controller = CaptureScaleController(limit: 2, priority: .smoothness, frameRate: 60)
        _ = feed(&controller, encode: 30, times: 2)
        _ = feed(&controller, encode: 30, times: 4)  // settles at 1x
        #expect(controller.scale == 1)
        // 1x at 5 ms predicts 11.25 ms at 1.5x (< 12.5 ms): up after five seconds (two settling seconds first).
        let scales5 = feed(&controller, encode: 5, times: 7)
        #expect(scales5 == [1, 1, 1, 1, 1, 1, 1.5])
        // 1.5x at 12 ms predicts 21 ms at 2x: stays.
        let scales6 = feed(&controller, encode: 12, times: 10)
        #expect(scales6.allSatisfy { $0 == 1.5 })
    }

    @Test func ignoresIdleIntervals() {
        var controller = CaptureScaleController(limit: 2, priority: .smoothness, frameRate: 60)
        let scales7 = feed(&controller, encode: 40, times: 5, frames: 3)
        #expect(scales7 == Array(repeating: 2, count: 5))
    }

    @Test func sharpnessKeepsTheLimit() {
        var controller = CaptureScaleController(limit: 2, priority: .sharpness, frameRate: 60)
        let scales8 = feed(&controller, encode: 40, times: 5)
        #expect(scales8 == Array(repeating: 2, count: 5))
        // Switching to smoothness keeps the scale until measurements say otherwise.
        let changedToSmoothness = controller.setLimit(2, priority: .smoothness)
        #expect(!changedToSmoothness)
        let scales9 = feed(&controller, encode: 40, times: 2)
        #expect(scales9 == [2, 1.5])
        // Back to sharpness returns to the limit.
        let changedToSharpness = controller.setLimit(2, priority: .sharpness)
        #expect(changedToSharpness)
        #expect(controller.scale == 2)
    }

    @Test func lowQualityStaysAt1x() {
        var controller = CaptureScaleController(limit: 2, priority: .lowQuality, frameRate: 60)
        #expect(controller.scale == 1)
        let scales = feed(&controller, encode: 1, times: 10)
        #expect(scales.allSatisfy { $0 == 1 })
        // Leaving low quality starts again from the limit.
        let changedToSmoothness = controller.setLimit(2, priority: .smoothness)
        #expect(changedToSmoothness)
        #expect(controller.scale == 2)
        let changedToLowQuality = controller.setLimit(2, priority: .lowQuality)
        #expect(changedToLowQuality)
        #expect(controller.scale == 1)
        let changedToSharpness = controller.setLimit(2, priority: .sharpness)
        #expect(changedToSharpness)
        #expect(controller.scale == 2)
    }

    @Test func followsTheClientDisplay() {
        var controller = CaptureScaleController(limit: 2, priority: .smoothness, frameRate: 60)
        // The client window moves to a 1x display.
        let movedToStandard = controller.setLimit(1, priority: .smoothness)
        #expect(movedToStandard)
        #expect(controller.scale == 1)
        let scales10 = feed(&controller, encode: 2, times: 10)
        #expect(scales10.allSatisfy { $0 == 1 })
        // And back to a Retina display: start again from the top.
        let movedToRetina = controller.setLimit(2, priority: .smoothness)
        #expect(movedToRetina)
        #expect(controller.scale == 2)
    }
}
