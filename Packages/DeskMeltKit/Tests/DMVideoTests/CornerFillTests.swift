import CoreVideo
import Foundation
import Testing
@testable import DMVideo

/// M-08: a window's rounded corners as ScreenCaptureKit captures them (black outside the arcs) become square.
@Suite struct CornerFillTests {
    typealias Color = CornerMask.Color

    static let black = Color(y: 16, cb: 128, cr: 128)
    static let white = Color(y: 235, cb: 128, cr: 128)
    static let blue = Color(y: 60, cb: 200, cr: 110)

    /// A window of `width` × `height` pixels whose pixels are `content(x, y)` inside corner arcs of `radius` pixels and
    /// black outside them; a pixel the arc crosses is the two mixed by how much of it is inside (the antialiasing).
    static func window(width: Int = 240, height: Int = 160, radius: Int, content: (Int, Int) -> Color) -> CVPixelBuffer {
        frame(width: width, height: height) { x, y in
            let isLeft = x < radius, isRight = x >= width - radius, isTop = y < radius, isBottom = y >= height - radius
            guard (isLeft || isRight) && (isTop || isBottom) else { return content(x, y) }
            let cx = isLeft ? radius : width - radius
            let cy = isTop ? radius : height - radius
            let dx = Double(x) + 0.5 - Double(cx), dy = Double(y) + 0.5 - Double(cy)
            let inside = min(max(Double(radius) + 0.5 - (dx * dx + dy * dy).squareRoot(), 0), 1)
            return mix(black, content(x, y), inside)
        }
    }

    static func mix(_ a: Color, _ b: Color, _ amount: Double) -> Color {
        let blend = { (p: UInt8, q: UInt8) in UInt8((Double(p) * (1 - amount) + Double(q) * amount).rounded()) }
        return Color(y: blend(a.y, b.y), cb: blend(a.cb, b.cb), cr: blend(a.cr, b.cr))
    }

    /// No capture background is left, and nothing visibly darker than the contents next to it.
    static func isSquare(_ result: [[Color]], content: (Int, Int) -> Color) -> Bool {
        result.enumerated().allSatisfy { y, row in
            row.enumerated().allSatisfy { x, pixel in
                !CornerMask.isBackground(pixel) && Int(pixel.y) >= Int(content(x, y).y) - 24
            }
        }
    }

    static func frame(width: Int, height: Int, color: (Int, Int) -> Color) -> CVPixelBuffer {
        var buffer: CVPixelBuffer?
        CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, nil, &buffer)
        let frame = buffer!
        CVPixelBufferLockBaseAddress(frame, [])
        defer { CVPixelBufferUnlockBaseAddress(frame, []) }
        let luma = CVPixelBufferGetBaseAddressOfPlane(frame, 0)!, lumaRow = CVPixelBufferGetBytesPerRowOfPlane(frame, 0)
        let chroma = CVPixelBufferGetBaseAddressOfPlane(frame, 1)!, chromaRow = CVPixelBufferGetBytesPerRowOfPlane(frame, 1)
        for y in 0..<height {
            for x in 0..<width {
                let c = color(x, y)
                luma.storeBytes(of: c.y, toByteOffset: y * lumaRow + x, as: UInt8.self)
                if x % 2 == 0, y % 2 == 0 {
                    chroma.storeBytes(of: c.cb, toByteOffset: (y / 2) * chromaRow + x, as: UInt8.self)
                    chroma.storeBytes(of: c.cr, toByteOffset: (y / 2) * chromaRow + x + 1, as: UInt8.self)
                }
            }
        }
        return frame
    }

    static func pixels(_ buffer: CVPixelBuffer) -> [[Color]] {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0)!, lumaRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1)!, chromaRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        return (0..<CVPixelBufferGetHeight(buffer)).map { y in
            (0..<CVPixelBufferGetWidth(buffer)).map { x in
                Color(y: luma.load(fromByteOffset: y * lumaRow + x, as: UInt8.self),
                      cb: chroma.load(fromByteOffset: (y / 2) * chromaRow + (x & ~1), as: UInt8.self),
                      cr: chroma.load(fromByteOffset: (y / 2) * chromaRow + (x & ~1) + 1, as: UInt8.self))
            }
        }
    }

    /// Fills the frame the way the server does: a mask from the frame, then the frame filled with it.
    static func squaredOff(_ buffer: CVPixelBuffer, pixelsPerPoint: Double = 2) -> [[Color]] {
        if let mask = CornerMask(buffer, pixelsPerPoint: pixelsPerPoint), mask.matches(buffer) {
            mask.fill(buffer)
        }
        return pixels(buffer)
    }

    @Test(arguments: [32, 52])
    func cornersOfAWhiteWindowBecomeWhite(radius: Int) {
        let result = Self.squaredOff(Self.window(radius: radius) { _, _ in Self.white })
        #expect(Self.isSquare(result) { _, _ in Self.white })
    }

    /// A 1x screen (the Intel iMac): a macOS 26 window's 26 pt corners are 26 pixels.
    @Test func cornersOnAOneXScreenBecomeWhite() {
        let result = Self.squaredOff(Self.window(radius: 26) { _, _ in Self.white }, pixelsPerPoint: 1)
        #expect(Self.isSquare(result) { _, _ in Self.white })
    }

    @Test func eachCornerTakesTheColorJustInsideIt() {
        // A blue tool bar over the upper half, white contents under it.
        let content = { (_: Int, y: Int) in y < 80 ? Self.blue : Self.white }
        let frame = Self.window(radius: 32, content: content)
        let result = Self.squaredOff(frame)
        #expect(result[0][0] == Self.blue)
        #expect(result[0][239] == Self.blue)
        #expect(result[159][0] == Self.white)
        #expect(result[159][239] == Self.white)
        #expect(Self.isSquare(result, content: content))
    }

    @Test func aSquareWindowIsLeftAsItIs() {
        let frame = Self.window(radius: 0) { x, _ in x < 120 ? Self.blue : Self.white }
        let before = Self.pixels(frame)
        #expect(CornerMask(frame, pixelsPerPoint: 2) == nil)
        #expect(Self.squaredOff(frame) == before)
    }

    @Test func aBlackWindowStaysBlack() {
        // Terminal with a black background: the corner's background runs on into the contents.
        // The color inside the corners is black: nothing is filled.
        let frame = Self.window(radius: 32) { _, _ in Self.black }
        let before = Self.pixels(frame)
        #expect(Self.squaredOff(frame) == before)
    }

    @Test func blackInsideTheWindowIsNotFilled() {
        // A black square in the contents, apart from the corners.
        let frame = Self.window(radius: 32) { x, y in (100..<140).contains(x) && (60..<100).contains(y) ? Self.black : Self.white }
        let result = Self.squaredOff(frame)
        #expect(result[80][120] == Self.black)
        #expect(result[0][0] == Self.white)
    }

    @Test func aCornerThatIsNotAnArcIsLeftAndReadAgain() {
        // A window still being drawn: a black band down the left side, taller than a corner.
        let frame = Self.frame(width: 240, height: 160) { x, _ in x < 30 ? Self.black : Self.white }
        let mask = CornerMask(frame, pixelsPerPoint: 2)
        #expect(mask.map { !$0.matches(frame) } ?? true)
        let result = Self.squaredOff(frame)
        #expect(result[80][10] == Self.black)
    }

    @Test func aMaskIsForFramesOfItsOwnSize() throws {
        let mask = try #require(CornerMask(Self.window(radius: 32) { _, _ in Self.white }, pixelsPerPoint: 2))
        #expect(mask.matches(Self.window(radius: 32) { _, _ in Self.white }))
        #expect(!mask.matches(Self.window(width: 242, radius: 32) { _, _ in Self.white }))
    }

    @Test func isArcAcceptsAQuarterCircleOutsideOnly() {
        #expect(CornerMask.isArc([10, 7, 5, 4, 3, 2, 1, 1, 1, 1], reach: 80))
        // A macOS 26 window's bottom corner at 1x: 16 wide, 20 tall.
        #expect(CornerMask.isArc([16, 14, 12, 10, 9, 8, 7, 6, 5, 4, 4, 3, 3, 2, 2, 2, 1, 1, 1, 1], reach: 40))
        #expect(!CornerMask.isArc([10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10], reach: 80))
        #expect(!CornerMask.isArc([3, 5, 2], reach: 80))
        #expect(!CornerMask.isArc([80], reach: 80))
    }
}
