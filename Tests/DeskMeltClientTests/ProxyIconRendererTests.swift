import AppKit
import ImageIO
import XCTest

@MainActor
final class ProxyIconRendererTests: XCTestCase {
    func testInvalidIconFallsBackToAUsablePNG() throws {
        let png = try XCTUnwrap(ProxyIconRenderer.badgedPNG(appIconPNG: Data([0, 1, 2])))
        let source = try XCTUnwrap(CGImageSourceCreateWithData(png as CFData, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(image.width, 512)
        XCTAssertEqual(image.height, 512)
    }
}
