import CoreVideo
import XCTest

final class FrameDiffTests: XCTestCase {
    private func buffer() throws -> CVPixelBuffer {
        var result: CVPixelBuffer?
        XCTAssertEqual(CVPixelBufferCreate(kCFAllocatorDefault, 8, 8, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                                           nil, &result), kCVReturnSuccess)
        let buffer = try XCTUnwrap(result)
        CVPixelBufferLockBaseAddress(buffer, [])
        for plane in 0..<CVPixelBufferGetPlaneCount(buffer) {
            let base = try XCTUnwrap(CVPixelBufferGetBaseAddressOfPlane(buffer, plane))
            memset(base, 0, CVPixelBufferGetBytesPerRowOfPlane(buffer, plane) * CVPixelBufferGetHeightOfPlane(buffer, plane))
        }
        CVPixelBufferUnlockBaseAddress(buffer, [])
        return buffer
    }

    func testComparisonRespectsRegionAndChroma() throws {
        let a = try buffer(), b = try buffer()
        XCTAssertTrue(FrameDiff.isEqual(a, b, in: CGRect(x: 0, y: 0, width: 8, height: 8)))
        CVPixelBufferLockBaseAddress(b, [])
        let chroma = try XCTUnwrap(CVPixelBufferGetBaseAddressOfPlane(b, 1))
        chroma.storeBytes(of: UInt8(12), toByteOffset: 2 * CVPixelBufferGetBytesPerRowOfPlane(b, 1) + 4, as: UInt8.self)
        CVPixelBufferUnlockBaseAddress(b, [])
        XCTAssertTrue(FrameDiff.isEqual(a, b, in: CGRect(x: 0, y: 0, width: 2, height: 2)))
        XCTAssertFalse(FrameDiff.isEqual(a, b, in: CGRect(x: 4, y: 4, width: 1, height: 1)))
    }

    func testNoReportedRegionComparesTheWholeFrame() throws {
        let a = try buffer(), b = try buffer()
        // Nothing reported and nothing different: unchanged.
        XCTAssertTrue(FrameDiff.isUnchanged(a, b, reportedRegion: .null))
        XCTAssertTrue(FrameDiff.isUnchanged(a, b, reportedRegion: .zero))
        CVPixelBufferLockBaseAddress(b, [])
        let luma = try XCTUnwrap(CVPixelBufferGetBaseAddressOfPlane(b, 0))
        luma.storeBytes(of: UInt8(200), toByteOffset: 5 * CVPixelBufferGetBytesPerRowOfPlane(b, 0) + 6, as: UInt8.self)
        CVPixelBufferUnlockBaseAddress(b, [])
        // Nothing reported but a pixel differs: not unchanged (it used to be dropped).
        XCTAssertFalse(FrameDiff.isUnchanged(a, b, reportedRegion: .null))
        XCTAssertFalse(FrameDiff.isUnchanged(a, b, reportedRegion: .zero))
        // A reported region is still trusted (the settle check covers what it leaves out).
        XCTAssertTrue(FrameDiff.isUnchanged(a, b, reportedRegion: CGRect(x: 0, y: 0, width: 2, height: 2)))
        XCTAssertFalse(FrameDiff.isUnchanged(a, b, reportedRegion: CGRect(x: 6, y: 5, width: 1, height: 1)))
    }
}
