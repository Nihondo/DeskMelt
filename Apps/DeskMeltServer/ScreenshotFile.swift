import DMFileTransfer
import DMLocalization
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The PNG of a window picture on its way to a client, in a folder of its own until the transfer ends.
enum ScreenshotFile {
    enum Failure: LocalizedError {
        case notShared
        case encoding

        var errorDescription: String? {
            switch self {
            case .notShared: L10n.text("The window is no longer shared.")
            case .encoding: L10n.text("The picture could not be saved on the server.")
            }
        }
    }

    static let name = "Screenshot.png"

    private static var root: URL {
        FileManager.default.temporaryDirectory.appending(path: "DeskMelt-Screenshots", directoryHint: .isDirectory)
    }

    /// Writes `image` to `<root>/<requestID>-<uuid>/Screenshot.png`.
    static func write(_ image: CGImage, requestID: UInt32, root: URL = root) throws -> URL {
        // Left behind by a connection that ended mid-transfer.
        FileStaging.removeStale(in: root, olderThan: 600)
        let folder = try FileStaging.makeDirectory(in: root, name: "\(requestID)-\(UUID().uuidString)")
        var didWrite = false
        defer { if !didWrite { try? FileManager.default.removeItem(at: folder) } }
        let url = folder.appending(path: name)
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
            throw Failure.encoding
        }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else { throw Failure.encoding }
        didWrite = true
        return url
    }

    /// Removes only the folder of this picture; request IDs are reused by other connections.
    static func remove(_ url: URL) {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
}
