import DMFileTransfer
import Foundation
import UIKit
import UniformTypeIdentifiers

/// Turns UIKit drop sessions (`UIDropInteraction`) on a remote canvas into staged local files and folders ready for
/// `HostConnection.sendFiles(_:to:at:)`.
@MainActor
enum RemoteFileDrop {
    static func canHandle(_ session: any UIDropSession) -> Bool {
        session.items.contains { item in
            FileDropFilter.accepts(typeIdentifiers: item.itemProvider.registeredTypeIdentifiers,
                                   suggestedName: item.itemProvider.suggestedName)
        }
    }

    static func stage(_ items: [UIDragItem],
                      root: URL = OutgoingFileStaging.defaultRoot,
                      completion: @escaping @MainActor (Result<(batchFolder: URL, urls: [URL], failedCount: Int, firstError: Error?), Error>) -> Void) {
        let providers = items.map(\.itemProvider).filter {
            FileDropFilter.accepts(typeIdentifiers: $0.registeredTypeIdentifiers, suggestedName: $0.suggestedName)
        }
        guard !providers.isEmpty else {
            completion(.failure(CocoaError(.fileReadNoSuchFile)))
            return
        }
        DispatchQueue.global(qos: .utility).async { FileStaging.removeStale(in: root) }
        let batchFolder: URL
        do {
            batchFolder = try OutgoingFileStaging.makeBatchDirectory(in: root)
        } catch {
            completion(.failure(error))
            return
        }

        let collector = BatchCollector(expectedCount: providers.count) { staged, failedCount, firstError in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    if !staged.isEmpty {
                        completion(.success((batchFolder, staged, failedCount, firstError)))
                    } else {
                        try? FileManager.default.removeItem(at: batchFolder)
                        completion(.failure(firstError ?? CocoaError(.fileReadUnknown)))
                    }
                }
            }
        }

        for provider in providers {
            let preferredName = provider.suggestedName
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier),
               provider.canLoadObject(ofClass: URL.self) {
                _ = provider.loadObject(ofClass: URL.self) { @Sendable url, error in
                    if let url, url.isFileURL,
                       let copied = try? OutgoingFileStaging.copyItem(at: url, into: batchFolder, preferredName: preferredName) {
                        collector.finishOne(url: copied, error: nil)
                        return
                    }
                    Self.loadRepresentation(provider, preferredName: preferredName, batchFolder: batchFolder,
                                            priorError: error, collector: collector)
                }
            } else {
                Self.loadRepresentation(provider, preferredName: preferredName, batchFolder: batchFolder,
                                        priorError: nil, collector: collector)
            }
        }
    }

    private nonisolated static func loadRepresentation(_ provider: NSItemProvider, preferredName: String?,
                                                       batchFolder: URL, priorError: Error?, collector: BatchCollector) {
        let typeID = FileDropFilter.preferredRepresentationType(in: provider.registeredTypeIdentifiers)
            ?? UTType.item.identifier
        _ = provider.loadFileRepresentation(forTypeIdentifier: typeID) { @Sendable url, error in
            guard let url else {
                collector.finishOne(url: nil, error: error ?? priorError)
                return
            }
            do {
                let copied = try OutgoingFileStaging.copyItem(at: url, into: batchFolder, preferredName: preferredName)
                collector.finishOne(url: copied, error: nil)
            } catch {
                collector.finishOne(url: nil, error: error)
            }
        }
    }
}

private final class BatchCollector: @unchecked Sendable {
    private let lock = NSLock()
    private let expectedCount: Int
    private let onComplete: @Sendable ([URL], Int, Error?) -> Void
    private var completed = 0
    private var staged: [URL] = []
    private var failedCount = 0
    private var firstError: Error?

    init(expectedCount: Int, onComplete: @escaping @Sendable ([URL], Int, Error?) -> Void) {
        self.expectedCount = expectedCount
        self.onComplete = onComplete
    }

    func finishOne(url: URL?, error: Error?) {
        let done: ([URL], Int, Error?)? = lock.withLock {
            if let url {
                staged.append(url)
            } else {
                failedCount += 1
                if let error, firstError == nil { firstError = error }
            }
            completed += 1
            guard completed == expectedCount else { return nil }
            return (staged, failedCount, firstError)
        }
        if let done { onComplete(done.0, done.1, done.2) }
    }
}
