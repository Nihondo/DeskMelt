import Foundation

/// Tracks temporary outgoing batch directories handed off to `HostConnection.sendFiles` and retains each batch until
/// its manifest/transfer explicitly finishes, fails, cancels, or its owning surface closes.
@MainActor
public final class OutgoingStagingStore {
    public struct Batch: Equatable {
        public let id: UUID
        public let folder: URL
        public let urls: Set<URL>

        public init(id: UUID = UUID(), folder: URL, urls: [URL] = []) {
            self.id = id
            self.folder = folder.standardizedFileURL
            self.urls = Set(urls.map(\.standardizedFileURL))
        }

        func matches(_ candidateURLs: [URL]) -> Bool {
            let folderPath = folder.path.hasSuffix("/") ? folder.path : folder.path + "/"
            for candidate in candidateURLs.map(\.standardizedFileURL) {
                if urls.contains(candidate) || candidate == folder
                    || candidate.deletingLastPathComponent() == folder
                    || candidate.path.hasPrefix(folderPath) {
                    return true
                }
            }
            return false
        }
    }

    public private(set) var batches: [Batch] = []

    public init() {}

    @discardableResult
    public func register(folder: URL, urls: [URL] = []) -> UUID {
        let batch = Batch(folder: folder, urls: urls)
        batches.append(batch)
        return batch.id
    }

    @discardableResult
    public func finish(id: UUID, removeFolder: (URL) -> Void = { try? FileManager.default.removeItem(at: $0) }) -> URL? {
        guard let index = batches.firstIndex(where: { $0.id == id }) else { return nil }
        let batch = batches.remove(at: index)
        removeFolder(batch.folder)
        return batch.folder
    }

    @discardableResult
    public func finishBatch(containing urls: [URL],
                            removeFolder: (URL) -> Void = { try? FileManager.default.removeItem(at: $0) }) -> [URL] {
        guard !batches.isEmpty, !urls.isEmpty else { return [] }
        var removed: [URL] = []
        batches.removeAll { batch in
            guard batch.matches(urls) else { return false }
            removeFolder(batch.folder)
            removed.append(batch.folder)
            return true
        }
        return removed
    }

    @discardableResult
    public func removeAll(removeFolder: (URL) -> Void = { try? FileManager.default.removeItem(at: $0) }) -> [URL] {
        guard !batches.isEmpty else { return [] }
        let folders = batches.map(\.folder)
        batches.removeAll()
        folders.forEach(removeFolder)
        return folders
    }
}
