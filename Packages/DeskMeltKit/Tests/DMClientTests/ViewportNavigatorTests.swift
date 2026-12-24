import CoreGraphics
import Testing
@testable import DMClient

@Suite struct ViewportNavigatorTests {
    private let canvas = CGRect(x: 0, y: 0, width: 1000, height: 800)

    /// Scaling by a fraction is not exact in floating point.
    private func isClose(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) < 0.001 && abs(a.minY - b.minY) < 0.001
            && abs(a.width - b.width) < 0.001 && abs(a.height - b.height) < 0.001
    }

    @Test func nothingToShowWhileAllOfTheVideoIsVisible() {
        let video = CGRect(x: 100, y: 0, width: 800, height: 800)
        #expect(ViewportNavigator(videoFrame: video, visibleArea: canvas, maximumSide: 120) == nil)
        // A little rounding outside does not count.
        let almost = CGRect(x: 0, y: -0.3, width: 1000, height: 800.4)
        #expect(ViewportNavigator(videoFrame: almost, visibleArea: canvas, maximumSide: 120) == nil)
    }

    @Test func aZoomedInVideoShowsTheVisiblePart() throws {
        // The video is 2000 × 1600; the canvas shows its middle: from (500, 400) to (1500, 1200).
        let video = CGRect(x: -500, y: -400, width: 2000, height: 1600)
        let navigator = try #require(ViewportNavigator(videoFrame: video, visibleArea: canvas, maximumSide: 120))
        #expect(navigator.size == CGSize(width: 120, height: 96))
        #expect(isClose(navigator.visibleFrame, CGRect(x: 30, y: 24, width: 60, height: 48)))
    }

    @Test func theKeyboardHidesTheBottom() throws {
        // A fitted video fills the canvas; the keyboard covers its lower 300 points.
        let visible = CGRect(x: 0, y: 0, width: 1000, height: 500)
        let navigator = try #require(ViewportNavigator(videoFrame: canvas, visibleArea: visible, maximumSide: 100))
        #expect(navigator.size == CGSize(width: 100, height: 80))
        #expect(isClose(navigator.visibleFrame, CGRect(x: 0, y: 0, width: 100, height: 50)))
        // Moved up by the keyboard shift: the part above the canvas is hidden too.
        let shifted = canvas.offsetBy(dx: 0, dy: -300)
        let upper = try #require(ViewportNavigator(videoFrame: shifted, visibleArea: visible, maximumSide: 100))
        #expect(isClose(upper.visibleFrame, CGRect(x: 0, y: 30, width: 100, height: 50)))
    }

    @Test func aThinVideoKeepsAGrabbableShortSide() throws {
        let video = CGRect(x: -2000, y: 0, width: 6000, height: 100)
        let navigator = try #require(ViewportNavigator(videoFrame: video, visibleArea: canvas, maximumSide: 120))
        #expect(navigator.size == CGSize(width: 120, height: 24))
    }

    @Test func draggingTheMapMovesTheVisibleAreaByTheCanvasDistance() throws {
        let video = CGRect(x: -500, y: -400, width: 2000, height: 1600)
        let navigator = try #require(ViewportNavigator(videoFrame: video, visibleArea: canvas, maximumSide: 120))
        // The map is 16.67 times smaller than the video's points: 6 map points are 100 canvas points.
        let moved = navigator.canvasTranslation(CGSize(width: 6, height: -3))
        #expect(abs(moved.x - 100) < 0.001)
        #expect(abs(moved.y + 50) < 0.001)
        // The visible frame's middle is (60, 48): a tap at the map's top-left corner moves the area up and to the left.
        let centering = navigator.translationCentering(.zero)
        #expect(abs(centering.x + 1000) < 0.001)
        #expect(abs(centering.y + 800) < 0.001)
        let stay = navigator.translationCentering(CGPoint(x: 60, y: 48))
        #expect(abs(stay.x) < 0.001 && abs(stay.y) < 0.001)
    }
}
