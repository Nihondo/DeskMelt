import DMFileTransfer
import DMProtocol
import Foundation

/// What the server does with files a client sent: where they are kept, and the staging folder of a connection.
enum FileDelivery {
    /// The folder received files are saved in when no app takes them: the one chosen in the settings, else Downloads.
    static func saveFolder() -> URL {
        let chosen = ServerSettings.current.withLock { $0.fileSaveFolder }.trimmingCharacters(in: .whitespaces)
        if !chosen.isEmpty {
            return URL(fileURLWithPath: (chosen as NSString).expandingTildeInPath, isDirectory: true)
        }
        return FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appending(path: "Downloads", directoryHint: .isDirectory)
    }

    /// Where the files of this instance's transfers wait (outside Dropbox and the app bundle).
    static func stagingRoot(for config: ServerInstanceConfig) -> URL {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        return caches.appending(path: "DeskMelt/\(config.instanceName ?? "default")/Incoming", directoryHint: .isDirectory)
    }

    /// Moves the staged top-level items into the save folder and says where they went.
    static func save(_ urls: [URL]) -> FileTransferOutcome {
        let folder = saveFolder()
        do {
            _ = try FileStaging.move(urls, into: folder)
            return .saved(folderName: FileManager.default.displayName(atPath: folder.path))
        } catch {
            return .failed(reason: (error as NSError).localizedDescription)
        }
    }
}

/// The session's endpoint, readable from the endpoint's own callbacks (made before it exists) and the connection queue.
final class FileEndpointBox: @unchecked Sendable {
    private let lock = NSLock()
    private var endpoint: FileTransferEndpoint?

    var value: FileTransferEndpoint? {
        get { lock.withLock { endpoint } }
        set { lock.withLock { endpoint = newValue } }
    }
}
