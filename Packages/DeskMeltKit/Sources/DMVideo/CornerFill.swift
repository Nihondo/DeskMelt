import CoreVideo
import Foundation

/// Squares off a Mac window's rounded corners in a captured NV12 frame (video range), M-08: ScreenCaptureKit leaves its
/// background (black) outside the corner arcs, which a client whose own windows have a smaller radius (a macOS 26 server
/// shown on macOS 27, an iPad) shows as black triangles. The background in each corner, and the arc's soft edge, become
/// the color just inside that corner, so that the client's own rounded window is all that is seen.
///
/// The corners' shape stays the same while the frame's size does, so it is found once (`init`) and reused (`matches`); only
/// the color is read for each frame (`fill`). A corner is left as it is when it has no background (a square or maximized
/// window), and when what is there does not look like a rounded corner (a window still being drawn, black contents up
/// to the corner): the mask is then incomplete and is made again from the next frame.
public struct CornerMask: Sendable, Equatable {
    /// One rounded corner.
    struct Corner: Sendable, Equatable {
        let isRight: Bool
        let isBottom: Bool
        /// Pixels to fill in each row, counted from the corner's side, the corner's own row first.
        let widths: [Int]
        /// Where the color is read: this many pixels along the diagonal from the corner.
        let sampleDistance: Int
    }

    let width: Int
    let height: Int
    let corners: [Corner]
    /// False when a corner could not be read (see the type's description): `matches` is then false.
    let isComplete: Bool

    /// The corners of a frame, or nil when no corner is to be filled (and every corner was read).
    /// - Parameter pixelsPerPoint: the frame's pixels per point of the window.
    public init?(_ buffer: CVPixelBuffer, pixelsPerPoint: Double) {
        guard CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
              pixelsPerPoint > 0 else { return nil }
        let width = CVPixelBufferGetWidth(buffer), height = CVPixelBufferGetHeight(buffer)
        guard CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let planes = Planes(buffer) else { return nil }
        let reach = min(Int(40 * pixelsPerPoint), width / 2, height / 2)
        // The arc's soft edge and the window's light outline along it: two pixels on a 1x screen, one point on a 2x one.
        let edge = max(2, Int(pixelsPerPoint.rounded()))
        let inset = max(1, Int((2 * pixelsPerPoint).rounded()))
        var corners: [Corner] = []
        var isComplete = true
        for (isRight, isBottom) in [(false, false), (true, false), (false, true), (true, true)] {
            switch Self.read(planes, isRight: isRight, isBottom: isBottom, reach: reach, edge: edge, inset: inset) {
            case .square: break
            case .rounded(let corner): corners.append(corner)
            case .unreadable: isComplete = false
            }
        }
        guard !corners.isEmpty || !isComplete else { return nil }
        self.width = width
        self.height = height
        self.corners = corners
        self.isComplete = isComplete
    }

    /// Whether the mask can be used for this frame: one of the same size, and every corner was read.
    public func matches(_ buffer: CVPixelBuffer) -> Bool {
        isComplete && CVPixelBufferGetWidth(buffer) == width && CVPixelBufferGetHeight(buffer) == height
    }

    /// Fills each corner of the frame with the color just inside it. The frame must be one the mask matches.
    public func fill(_ buffer: CVPixelBuffer) {
        // A mask of corners that could not be read has nothing to fill: the frame is not locked for writing.
        guard !corners.isEmpty, CVPixelBufferGetWidth(buffer) == width, CVPixelBufferGetHeight(buffer) == height,
              CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess else { return }
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard let planes = Planes(buffer) else { return }
        for corner in corners {
            let at = { (x: Int, y: Int) in Point(x: corner.isRight ? planes.width - 1 - x : x,
                                                  y: corner.isBottom ? planes.height - 1 - y : y) }
            let sample = at(corner.sampleDistance, corner.sampleDistance)
            let color = planes.color(at: sample)
            if Self.isBackground(color) { continue }
            for (row, count) in corner.widths.enumerated() where count > 0 {
                let start = at(0, row), end = at(count - 1, row)
                planes.fill(row: start.y, from: min(start.x, end.x), to: max(start.x, end.x), with: color)
            }
        }
    }

    // MARK: Reading a corner

    private enum Reading {
        case square
        case rounded(Corner)
        case unreadable
    }

    /// The capture background: video-range black.
    static func isBackground(_ color: Color) -> Bool {
        color.y <= 20 && abs(Int(color.cb) - 128) <= 3 && abs(Int(color.cr) - 128) <= 3
    }

    private static func read(_ planes: Planes, isRight: Bool, isBottom: Bool, reach: Int, edge: Int, inset: Int) -> Reading {
        let isBackgroundAt = { (x: Int, y: Int) in
            isBackground(planes.color(at: Point(x: isRight ? planes.width - 1 - x : x,
                                                y: isBottom ? planes.height - 1 - y : y)))
        }
        guard reach > 0, isBackgroundAt(0, 0) else { return .square }
        var depth = 0
        while depth < reach, isBackgroundAt(depth, depth) { depth += 1 }
        guard depth < reach else { return .unreadable }
        // Background run of each row from the corner's side, until a row has none.
        var runs: [Int] = []
        while runs.count < reach {
            var run = 0
            while run < reach, isBackgroundAt(run, runs.count) { run += 1 }
            if run == 0 { break }
            runs.append(run)
        }
        guard let first = runs.first, Self.isArc(runs, reach: reach) else { return .unreadable }
        // The arc's soft edge too: the background grown by `edge` pixels each way, and along the window's outermost row
        // and column, where the arc meets the edge, as far as a circle's soft edge runs there (about √(2r) pixels).
        let tangent = Int((2 * Double(first)).squareRoot().rounded(.up))
        var widths = (0..<min(runs.count + max(edge, tangent), reach)).map { row in
            let nearby = runs[min(max(0, row - edge), runs.count)..<min(runs.count, row + edge + 1)].max() ?? 0
            return nearby > 0 ? min(nearby + edge, first + edge, reach) : 1
        }
        widths[0] = min(first + tangent, reach)
        let sampleDistance = min(depth + edge + inset, min(planes.width, planes.height) - 1)
        return .rounded(Corner(isRight: isRight, isBottom: isBottom, widths: widths, sampleDistance: sampleDistance))
    }

    /// A rounded corner's background: narrower in each row, and about as tall as it is wide (a quarter circle's outside;
    /// a macOS 26 window's bottom corners measured 16 wide and 19–20 tall at 1x).
    static func isArc(_ runs: [Int], reach: Int) -> Bool {
        guard let first = runs.first, first < reach, runs.count < reach else { return false }
        guard zip(runs, runs.dropFirst()).allSatisfy({ $0 >= $1 }) else { return false }
        return abs(runs.count - first) <= max(3, first / 4)
    }

    // MARK: NV12 access

    struct Color: Equatable {
        let y: UInt8, cb: UInt8, cr: UInt8
    }

    struct Point {
        let x: Int, y: Int
    }

    /// The two planes of a locked NV12 buffer.
    private struct Planes {
        let width: Int, height: Int
        let luma: UnsafeMutableRawPointer, lumaRow: Int
        let chroma: UnsafeMutableRawPointer, chromaRow: Int

        init?(_ buffer: CVPixelBuffer) {
            guard CVPixelBufferGetPlaneCount(buffer) == 2,
                  let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0),
                  let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1) else { return nil }
            width = CVPixelBufferGetWidth(buffer)
            height = CVPixelBufferGetHeight(buffer)
            self.luma = luma
            lumaRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
            self.chroma = chroma
            chromaRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        }

        func color(at point: Point) -> Color {
            let chromaOffset = (point.y / 2) * chromaRow + (point.x & ~1)
            return Color(y: luma.load(fromByteOffset: point.y * lumaRow + point.x, as: UInt8.self),
                         cb: chroma.load(fromByteOffset: chromaOffset, as: UInt8.self),
                         cr: chroma.load(fromByteOffset: chromaOffset + 1, as: UInt8.self))
        }

        /// Pixels `from...to` of a row, and the chroma of every 2×2 block they touch.
        func fill(row y: Int, from: Int, to: Int, with color: Color) {
            let lumaStart = luma.advanced(by: y * lumaRow + from)
            lumaStart.initializeMemory(as: UInt8.self, repeating: color.y, count: to - from + 1)
            let chromaLine = chroma.advanced(by: (y / 2) * chromaRow)
            for block in stride(from: from & ~1, through: to & ~1, by: 2) {
                chromaLine.storeBytes(of: color.cb, toByteOffset: block, as: UInt8.self)
                chromaLine.storeBytes(of: color.cr, toByteOffset: block + 1, as: UInt8.self)
            }
        }
    }
}
