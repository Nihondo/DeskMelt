import CoreGraphics
import Testing
@testable import DMClient

@Suite struct EdgeAutoScrollTests {
    private let visible = CGRect(x: 0, y: 0, width: 1000, height: 800)
    /// A zoomed-in video reaching beyond the visible area on every side.
    private let zoomed = CGRect(x: -500, y: -400, width: 2000, height: 1600)

    private func velocity(_ x: CGFloat, _ y: CGFloat, video: CGRect? = nil, area: CGRect? = nil) -> CGVector {
        EdgeAutoScroll.velocity(cursor: CGPoint(x: x, y: y), visibleArea: area ?? visible, videoFrame: video ?? zoomed)
    }

    @Test func theMiddleDoesNotScroll() {
        #expect(velocity(500, 400) == .zero)
        // Just outside the band.
        #expect(velocity(EdgeAutoScroll.defaultEdge + 1, 400) == .zero)
        #expect(velocity(1000 - EdgeAutoScroll.defaultEdge - 1, 400) == .zero)
    }

    @Test func eachSideScrollsTowardsItsHiddenPart() {
        #expect(velocity(0, 400).dx < 0)
        #expect(velocity(1000, 400).dx > 0)
        #expect(velocity(500, 0).dy < 0)
        #expect(velocity(500, 800).dy > 0)
        // On the side itself, the full speed; the other axis is untouched.
        #expect(velocity(1000, 400) == CGVector(dx: EdgeAutoScroll.maximumSpeed, dy: 0))
        #expect(velocity(0, 400) == CGVector(dx: -EdgeAutoScroll.maximumSpeed, dy: 0))
    }

    @Test func aCornerScrollsBothWays() {
        let corner = velocity(1000, 800)
        #expect(corner.dx > 0 && corner.dy > 0)
    }

    @Test func deeperIntoTheBandIsFaster() {
        let shallow = velocity(1000 - 30, 400).dx
        let deep = velocity(1000 - 10, 400).dx
        #expect(shallow > 0)
        #expect(deep > shallow)
        // Beyond the side counts as on it.
        #expect(velocity(1200, 400).dx == EdgeAutoScroll.maximumSpeed)
    }

    @Test func nothingMovesWhereTheVideoAlreadyReachesTheSide() {
        // The video's left side is on the visible area's: nothing to the left to show; the right is still hidden.
        let video = CGRect(x: 0, y: 0, width: 2000, height: 800)
        #expect(velocity(0, 400, video: video).dx == 0)
        #expect(velocity(1000, 400, video: video).dx > 0)
        // A little rounding outside does not count as hidden.
        let almost = CGRect(x: -0.3, y: 0, width: 1000.4, height: 800)
        #expect(velocity(0, 400, video: almost) == .zero)
        #expect(velocity(1000, 400, video: almost) == .zero)
    }

    @Test func aVideoThatFitsNeverScrolls() {
        let video = CGRect(x: 100, y: 0, width: 800, height: 800)
        #expect(velocity(1000, 800, video: video) == .zero)
        #expect(velocity(0, 0, video: video) == .zero)
    }

    @Test func theBandShrinksOnASmallStage() {
        let small = CGRect(x: 0, y: 0, width: 200, height: 100)
        // 15% of 100 is 15 points: 30 points in is outside the band although the default band is 44.
        #expect(velocity(170, 50, area: small).dx == 0)
        #expect(velocity(190, 50, area: small).dx > 0)
    }

    @Test func theKeyboardMovesTheBottomSide() {
        // The keyboard covers the bottom 300 points: the visible area ends at 500, and so does the band.
        let above = CGRect(x: 0, y: 0, width: 1000, height: 500)
        #expect(velocity(500, 500, area: above).dy > 0)
        #expect(velocity(500, 700, area: above).dy > 0)
        #expect(velocity(500, 300, area: above).dy == 0)
    }

    @Test func emptyAreasGiveNothing() {
        #expect(EdgeAutoScroll.velocity(cursor: .zero, visibleArea: .zero, videoFrame: zoomed) == .zero)
        #expect(EdgeAutoScroll.velocity(cursor: .zero, visibleArea: visible, videoFrame: .zero) == .zero)
    }
}
