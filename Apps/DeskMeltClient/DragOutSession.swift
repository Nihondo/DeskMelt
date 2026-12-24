import AppKit
import DMProtocol
import UniformTypeIdentifiers
import os

/// Files being pulled out of a remote window (protocol 16): the local drag that carries them, started when the server
/// has told what the remote drag holds. The files are promised, not copied: only when the user drops them somewhere
/// (the promise is asked to write) does the server send them, so that dragging over a window and back costs nothing.
///
/// The promise provider keeps its delegate weakly; the view keeps this object until the next drag out.
final class DragOutSession: NSObject, NSDraggingSource, NSFilePromiseProviderDelegate, @unchecked Sendable {
    struct Entry {
        var name: String
        var isDirectory: Bool
    }

    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "dragOut")
    /// How long a drop waits for the files to arrive.
    private static let arrivalTimeout: TimeInterval = 300

    let dragID: UInt32
    let entries: [Entry]
    /// Another remote window that the files were dropped on: the progress of their transfer shows there, where the
    /// user is looking, and not over the window they came from.
    @MainActor weak var destination: RemoteContentView?
    private let onRequest: @Sendable () -> Void
    private let onEnd: @Sendable () -> Void
    private let onFinished: @Sendable () -> Void
    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.qualityOfService = .userInitiated
        queue.maxConcurrentOperationCount = 4
        return queue
    }()
    private let arrival = DispatchGroup()
    private let lock = NSLock()
    private var staged: [String: URL] = [:]
    private var didRequest = false
    private var isArrivalOver = false

    /// `onRequest` runs (once) when the first file is wanted, `onEnd` when the drag ended without a drop, `onFinished`
    /// when the local drag ended in any way; all on the main queue.
    init(dragID: UInt32, items: [FileItem], onRequest: @escaping @Sendable () -> Void, onEnd: @escaping @Sendable () -> Void,
         onFinished: @escaping @Sendable () -> Void) {
        self.dragID = dragID
        entries = items.compactMap { item in
            // Names come from the server: only plain file names become promises.
            guard Self.isPlainName(item.relativePath) else { return nil }
            if case .directory = item.kind { return Entry(name: item.relativePath, isDirectory: true) }
            return Entry(name: item.relativePath, isDirectory: false)
        }
        self.onRequest = onRequest
        self.onEnd = onEnd
        self.onFinished = onFinished
        super.init()
        arrival.enter()
    }

    /// One promise per top-level item.
    @MainActor
    func providers() -> [NSFilePromiseProvider] {
        entries.map { entry in
            let provider = NSFilePromiseProvider(fileType: Self.type(of: entry).identifier, delegate: self)
            provider.userInfo = entry.name
            return provider
        }
    }

    @MainActor
    func icon(for entry: Entry) -> NSImage {
        NSWorkspace.shared.icon(for: Self.type(of: entry))
    }

    private static func type(of entry: Entry) -> UTType {
        let named = UTType(filenameExtension: (entry.name as NSString).pathExtension)
        if entry.isDirectory { return named?.conforms(to: .package) == true ? named! : .folder }
        return named ?? .data
    }

    /// The files have arrived (top-level items); the waiting promises write them.
    func arrived(urls: [URL]) {
        Self.logger.info("\(urls.count) item(s) arrived")
        lock.withLock {
            guard !isArrivalOver else { return }
            isArrivalOver = true
            for url in urls { staged[Self.key(url.lastPathComponent)] = url }
        }
        arrival.leave()
    }

    /// Nothing will arrive: the waiting promises fail.
    func failed() {
        lock.withLock {
            guard !isArrivalOver else { return }
            isArrivalOver = true
        }
        arrival.leave()
    }

    /// A single file name: no path, no `.`/`..`, no NUL, no control characters.
    static func isPlainName(_ name: String) -> Bool {
        guard !name.isEmpty, name != ".", name != "..", name.utf8.count <= 255,
              !name.contains("/"), !name.contains("\\") else { return false }
        return !name.unicodeScalars.contains { $0.value < 0x20 || $0.value == 0x7F }
    }

    private static func key(_ name: String) -> String { name.precomposedStringWithCanonicalMapping }

    // MARK: NSDraggingSource

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        .copy
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        // Dropped on something that takes files: the promises are asked next. Anything else cancels the remote drag.
        Self.logger.info("local drag ended, operation \(operation.rawValue)")
        DispatchQueue.main.async { [onEnd, onFinished] in
            onFinished()
            if operation.isEmpty { onEnd() }
        }
    }

    // MARK: NSFilePromiseProviderDelegate

    // The system calls these on its own queues (file coordination, the operation queue below), not the main actor the
    // protocol would give them: a mismatch is a crash in `_checkExpectedExecutor`.

    nonisolated func filePromiseProvider(_ filePromiseProvider: NSFilePromiseProvider, fileNameForType fileType: String) -> String {
        filePromiseProvider.userInfo as? String ?? "File"
    }

    nonisolated func filePromiseProvider(_ filePromiseProvider: NSFilePromiseProvider, writePromiseTo url: URL,
                             completionHandler: @escaping (Error?) -> Void) {
        let name = filePromiseProvider.userInfo as? String ?? ""
        Self.logger.info("promise asked to write \(name, privacy: .private) to \(url.path, privacy: .private)")
        let shouldRequest = lock.withLock {
            defer { didRequest = true }
            return !didRequest
        }
        if shouldRequest { DispatchQueue.main.async { [onRequest] in onRequest() } }
        guard arrival.wait(timeout: .now() + Self.arrivalTimeout) == .success,
              let source = lock.withLock({ staged[Self.key(name)] }) else {
            return completionHandler(CocoaError(.fileReadUnknown))
        }
        do {
            let manager = FileManager.default
            // The system picks a destination that is not there yet; an empty placeholder may be, nothing else is replaced.
            if manager.fileExists(atPath: url.path) {
                let attributes = try manager.attributesOfItem(atPath: url.path)
                guard attributes[.type] as? FileAttributeType == .typeRegular, (attributes[.size] as? NSNumber)?.intValue == 0 else {
                    return completionHandler(CocoaError(.fileWriteFileExists))
                }
                try manager.removeItem(at: url)
            }
            try manager.moveItem(at: source, to: url)
            completionHandler(nil)
        } catch {
            completionHandler(error)
        }
    }

    nonisolated func operationQueue(for filePromiseProvider: NSFilePromiseProvider) -> OperationQueue {
        queue
    }
}
