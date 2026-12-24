import DMProtocol
import Foundation

/// Sends the files of a `FileManifest` as `FilePacket`s, no faster than the receiver's acknowledgements allow.
/// All state lives on one private queue; `send` is called there, so it should only hand the packet on.
public final class FileTransferSender: @unchecked Sendable {
    public struct Progress: Sendable, Equatable {
        public var sentBytes: UInt64
        public var acknowledgedBytes: UInt64
        public var totalBytes: UInt64
    }

    public let transferID: UInt32
    private let manifest: FileManifest
    private let queue = DispatchQueue(label: "com.dmng.deskmelt.file-sender", qos: .utility)
    private let send: @Sendable (FilePacket) -> Void
    private let onProgress: @Sendable (Progress) -> Void
    private let onFailure: @Sendable (String) -> Void
    private let clock: @Sendable () -> TimeInterval

    // Confined to `queue`.
    private var window: TransferWindow
    private var sourceIndex = 0
    private var handle: FileHandle?
    private var offsetInFile: UInt64 = 0
    private var sentBytes: UInt64 = 0
    private var acknowledgedBytes: UInt64 = 0
    private var sentLog: [(end: UInt64, time: TimeInterval)] = []
    private var isRunning = false
    private var isFinished = false

    public init(transferID: UInt32, manifest: FileManifest, window: TransferWindow = TransferWindow(),
                clock: @escaping @Sendable () -> TimeInterval = { Double(DispatchTime.now().uptimeNanoseconds) / 1e9 },
                send: @escaping @Sendable (FilePacket) -> Void,
                onProgress: @escaping @Sendable (Progress) -> Void,
                onFailure: @escaping @Sendable (String) -> Void) {
        self.transferID = transferID
        self.manifest = manifest
        self.window = window
        self.clock = clock
        self.send = send
        self.onProgress = onProgress
        self.onFailure = onFailure
    }

    /// The receiver accepted the offer: starts sending.
    public func start() {
        queue.async {
            guard !self.isRunning, !self.isFinished else { return }
            self.isRunning = true
            self.pump()
        }
    }

    /// The receiver has `receivedBytes` of the transfer.
    public func acknowledge(receivedBytes: UInt64) {
        queue.async {
            guard !self.isFinished, receivedBytes > self.acknowledgedBytes, receivedBytes <= self.sentBytes else { return }
            let now = self.clock()
            var newest: TimeInterval?
            while let first = self.sentLog.first, first.end <= receivedBytes {
                newest = first.time
                self.sentLog.removeFirst()
            }
            if let newest {
                self.window.acknowledged(bytes: Int(receivedBytes - self.acknowledgedBytes), roundTrip: now - newest, now: now)
            }
            self.acknowledgedBytes = receivedBytes
            self.reportProgress()
            self.pump()
        }
    }

    /// Stops sending; nothing more is reported.
    public func cancel() {
        queue.async { self.finish() }
    }

    // MARK: Queue

    private func pump() {
        while isRunning, !isFinished, window.allows(inFlight: Int(sentBytes - acknowledgedBytes)) {
            guard sourceIndex < manifest.sources.count else { return }
            do {
                try sendChunk()
            } catch {
                finish()
                onFailure(String(describing: error))
                return
            }
        }
    }

    private struct ShortFile: Error, CustomStringConvertible {
        var name: String
        var description: String { "\(name) changed while it was being sent" }
    }

    private func sendChunk() throws {
        let source = manifest.sources[sourceIndex]
        let item = manifest.items[source.itemIndex]
        if handle == nil {
            handle = try FileHandle(forReadingFrom: source.url)
            offsetInFile = 0
        }
        guard let handle else { return }
        let count = Int(min(UInt64(TransferWindow.chunkSize), item.size - offsetInFile))
        let data = try handle.read(upToCount: count) ?? Data()
        guard data.count == count else { throw ShortFile(name: item.relativePath) }
        send(FilePacket(transferID: transferID, itemIndex: UInt32(source.itemIndex), offset: offsetInFile, data: data))
        offsetInFile += UInt64(count)
        sentBytes += UInt64(count)
        sentLog.append((sentBytes, clock()))
        if offsetInFile >= item.size {
            try? handle.close()
            self.handle = nil
            sourceIndex += 1
        }
        reportProgress()
    }

    private func reportProgress() {
        onProgress(Progress(sentBytes: sentBytes, acknowledgedBytes: acknowledgedBytes, totalBytes: manifest.totalBytes))
    }

    private func finish() {
        isFinished = true
        isRunning = false
        try? handle?.close()
        handle = nil
    }
}
