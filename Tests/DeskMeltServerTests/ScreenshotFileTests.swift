import CoreGraphics
import Foundation
import ImageIO
import XCTest

final class ScreenshotFileTests: XCTestCase {
    func testIdenticalRequestIDsKeepIndependentPictures() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 2, height: 2, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(red: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
        let image = try XCTUnwrap(context.makeImage())
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let first = try ScreenshotFile.write(image, requestID: 42, root: root)
        defer { ScreenshotFile.remove(first) }
        let second = try ScreenshotFile.write(image, requestID: 42, root: root)
        defer { ScreenshotFile.remove(second) }
        XCTAssertNotEqual(first, second)
        ScreenshotFile.remove(first)
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: second.path))
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(second as CFURL, nil))
        let decoded = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(decoded.width, 2)
        XCTAssertEqual(decoded.height, 2)
    }
}
