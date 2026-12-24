import CoreGraphics
import Testing
@testable import DMVideo

@Suite struct VideoSizeLimitTests {
    private let limit = VideoSizeLimit(width: 1920, height: 1088)!

    /// The picture size `WindowCaptureSession.geometry(factor:)` makes from a factor: points times factor, rounded down to even.
    private func picture(_ size: CGSize, factor: CGFloat) -> (width: Int, height: Int) {
        let limited = limit.limitedFactor(factor, forPointSize: size)
        return (max(2, Int((size.width * limited).rounded(.down)) & ~1), max(2, Int((size.height * limited).rounded(.down)) & ~1))
    }

    @Test func needsBothValuesAndAtLeastTwo() {
        #expect(VideoSizeLimit(width: nil, height: nil) == nil)
        #expect(VideoSizeLimit(width: 1920, height: nil) == nil)
        #expect(VideoSizeLimit(width: nil, height: 1088) == nil)
        #expect(VideoSizeLimit(width: 1, height: 1088) == nil)
        #expect(VideoSizeLimit(width: 1920, height: 0) == nil)
        #expect(VideoSizeLimit(width: 1920, height: 1088) != nil)
    }

    @Test func leavesAPictureWithinTheLimitAlone() {
        #expect(limit.limitedFactor(1.5, forPointSize: CGSize(width: 1170, height: 635)) == 1.5)
        #expect(limit.limitedFactor(2, forPointSize: CGSize(width: 960, height: 540)) == 2)
        #expect(limit.limitedFactor(1, forPointSize: CGSize(width: 1920, height: 1088)) == 1)
    }

    @Test func shrinksAPictureAboveTheLimitIntoIt() {
        // Apple Virtual at 1.5x was 1920x1200 and stayed black on the SM6225 decoder (A-39).
        let appleVirtual = picture(CGSize(width: 1280, height: 800), factor: 1.5)
        #expect(appleVirtual.width == 1740 && appleVirtual.height == 1088)
        // A wide display is limited by its width, below 1x.
        let wide = picture(CGSize(width: 2560, height: 1440), factor: 1)
        #expect(wide.width == 1920 && wide.height == 1080)
        // 2x of a 1280x720 display (2560x1440) comes down to Full HD.
        let retina = picture(CGSize(width: 1280, height: 720), factor: 2)
        #expect(retina.width == 1920 && retina.height == 1080)
    }

    @Test func keepsTheShapeAndStaysEven() {
        for size in [CGSize(width: 1649, height: 1001), CGSize(width: 3000, height: 900), CGSize(width: 700, height: 2000),
                     CGSize(width: 5120, height: 2880)] {
            let result = picture(size, factor: 2)
            #expect(result.width <= 1920 && result.height <= 1088)
            #expect(result.width % 2 == 0 && result.height % 2 == 0)
            // One of the two sides reaches its limit (within the even rounding).
            #expect(result.width >= 1918 || result.height >= 1086)
        }
    }

    @Test func ignoresAnEmptyWindow() {
        #expect(limit.limitedFactor(2, forPointSize: .zero) == 2)
    }
}
