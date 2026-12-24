import CoreGraphics
import CoreVideo
import Darwin
import DMProtocol

/// Pixel comparison of two NV12 frames within a region. ScreenCaptureKit's dirty rectangles say where a frame may
/// have changed, but some apps (browsers redrawing an ad) mark the whole window and a still window can keep
/// reporting a small corner; comparing the pixels decides whether anything really changed.
enum FrameDiff {
    /// True when luma and chroma are identical inside `region` (pixels, top-left origin). Stops at the first difference.
    static func isEqual(_ a: CVPixelBuffer, _ b: CVPixelBuffer, in region: CGRect) -> Bool {
        let width = CVPixelBufferGetWidth(a)
        let height = CVPixelBufferGetHeight(a)
        guard width == CVPixelBufferGetWidth(b), height == CVPixelBufferGetHeight(b) else { return false }
        let area = region.integral.intersection(CGRect(x: 0, y: 0, width: width, height: height))
        guard !area.isNull, !area.isEmpty else { return true }

        CVPixelBufferLockBaseAddress(a, .readOnly)
        CVPixelBufferLockBaseAddress(b, .readOnly)
        defer {
            CVPixelBufferUnlockBaseAddress(a, .readOnly)
            CVPixelBufferUnlockBaseAddress(b, .readOnly)
        }
        let x = Int(area.minX), y = Int(area.minY), w = Int(area.width), h = Int(area.height)
        // Luma: full resolution. Chroma: interleaved CbCr at half resolution in both directions.
        return planesEqual(a, b, plane: 0, rows: y..<(y + h), byteRange: x..<(x + w))
            && planesEqual(a, b, plane: 1, rows: (y / 2)..<((y + h + 1) / 2), byteRange: (x & ~1)..<min(width, (x + w + 1) & ~1))
    }

    /// Whether `a` shows what `b` showed, going by the dirty rectangles ScreenCaptureKit reported (`region`, pixels). No
    /// rectangle at all means nothing is known about the change, not that nothing changed (a virtual machine's display
    /// delivered such frames for real changes: a selection that grew did not reach the client until the next change), so
    /// then the whole frame is compared.
    static func isUnchanged(_ a: CVPixelBuffer, _ b: CVPixelBuffer, reportedRegion region: CGRect) -> Bool {
        if region.isNull || region.isEmpty {
            return isEqual(a, b, in: CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(a), height: CVPixelBufferGetHeight(a)))
        }
        return isEqual(a, b, in: region)
    }

    private static func planesEqual(_ a: CVPixelBuffer, _ b: CVPixelBuffer, plane: Int, rows: Range<Int>, byteRange: Range<Int>) -> Bool {
        guard let baseA = CVPixelBufferGetBaseAddressOfPlane(a, plane), let baseB = CVPixelBufferGetBaseAddressOfPlane(b, plane),
              !byteRange.isEmpty else { return true }
        let strideA = CVPixelBufferGetBytesPerRowOfPlane(a, plane)
        let strideB = CVPixelBufferGetBytesPerRowOfPlane(b, plane)
        let planeRows = min(CVPixelBufferGetHeightOfPlane(a, plane), CVPixelBufferGetHeightOfPlane(b, plane))
        for row in rows where row < planeRows {
            if memcmp(baseA + row * strideA + byteRange.lowerBound, baseB + row * strideB + byteRange.lowerBound, byteRange.count) != 0 {
                return false
            }
        }
        return true
    }
}

/// One pixel of an NV12 frame as a color.
enum FrameColor {
    /// The color at `point` (pixels, top-left origin), or nil outside the frame.
    static func color(in buffer: CVPixelBuffer, at point: CGPoint) -> DMProtocol.RGBColor? {
        let x = Int(point.x), y = Int(point.y)
        guard x >= 0, y >= 0, x < CVPixelBufferGetWidth(buffer), y < CVPixelBufferGetHeight(buffer) else { return nil }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0),
              let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1) else { return nil }
        let lumaRow = luma.advanced(by: y * CVPixelBufferGetBytesPerRowOfPlane(buffer, 0))
        let chromaRow = chroma.advanced(by: (y / 2) * CVPixelBufferGetBytesPerRowOfPlane(buffer, 1))
        let yValue = lumaRow.load(fromByteOffset: x, as: UInt8.self)
        let cb = chromaRow.load(fromByteOffset: x & ~1, as: UInt8.self)
        let cr = chromaRow.load(fromByteOffset: (x & ~1) + 1, as: UInt8.self)
        return DMProtocol.RGBColor(videoRangeY: yValue, cb: cb, cr: cr)
    }
}

