import AppKit
import DMProtocol

/// Sends the shape of this Mac's cursor to clients when it changes, so that the local cursor over a remote
/// window becomes an I-beam over text, a hand over links, and so on. The video never includes the cursor.
@MainActor
final class CursorMonitor {
    static let shared = CursorMonitor()
    private static let pollInterval: TimeInterval = 0.1
    /// Small enough to compare cheaply every poll; the full image is only encoded when this changes.
    private static let fingerprintSize = 32

    private var lastFingerprint: Data?
    private var timer: Timer?

    func start(hasClients: @escaping @MainActor () -> Bool, send: @escaping @MainActor (CursorImage) -> Void) {
        timer = Timer.scheduledTimer(withTimeInterval: Self.pollInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                guard hasClients() else {
                    // Send the current shape again to the next client that connects.
                    self.lastFingerprint = nil
                    return
                }
                // The system-wide cursor; NSCursor.current only reflects this app's own cursor.
                guard let cursor = NSCursor.currentSystem, let fingerprint = Self.fingerprint(of: cursor),
                      fingerprint != self.lastFingerprint else { return }
                self.lastFingerprint = fingerprint
                if let image = Self.cursorImage(cursor) { send(image) }
            }
        }
    }

    /// A client was added: the current shape goes out again on the next poll, so the new client gets it at once (the others
    /// get the same shape again). Without this, a second client saw the server's cursor only after it changed; the
    /// Windows server sends it after every `helloAck` (G-75 L2).
    func resendCurrent() {
        lastFingerprint = nil
    }

    private static func fingerprint(of cursor: NSCursor) -> Data? {
        guard var data = render(cursor.image, pixelsWide: fingerprintSize, pixelsHigh: fingerprintSize)?.bitmapData
            .map({ Data(bytes: $0, count: fingerprintSize * fingerprintSize * 4) }) else { return nil }
        withUnsafeBytes(of: (cursor.hotSpot.x, cursor.hotSpot.y, cursor.image.size.width, cursor.image.size.height)) {
            data.append(contentsOf: $0)
        }
        return data
    }

    private static func cursorImage(_ cursor: NSCursor) -> CursorImage? {
        let size = cursor.image.size
        guard size.width > 0, size.height > 0,
              let bitmap = render(cursor.image, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2)),
              let png = bitmap.representation(using: .png, properties: [:]) else { return nil }
        return CursorImage(png: png, size: size, hotSpot: cursor.hotSpot)
    }

    private static func render(_ image: NSImage, pixelsWide: Int, pixelsHigh: Int) -> NSBitmapImageRep? {
        guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixelsWide, pixelsHigh: pixelsHigh,
                                            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                            colorSpaceName: .deviceRGB, bytesPerRow: pixelsWide * 4, bitsPerPixel: 32),
              let context = NSGraphicsContext(bitmapImageRep: bitmap) else { return nil }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = context
        image.draw(in: NSRect(x: 0, y: 0, width: pixelsWide, height: pixelsHigh))
        NSGraphicsContext.restoreGraphicsState()
        return bitmap
    }
}
