import DMProtocol
import Foundation

/// Writes the files of an accepted `FileOffer` into a folder the caller made for it. Not thread safe: use it from
/// one queue. Nothing the peer names can leave `directory` (see `SafeFileName`).
public final class FileTransferReceiver {
    /// Acknowledge about this many bytes at a time (and at the end). Never more than the sender's smallest window
    /// (`TransferWindow.minimumLimit`): a sender that has filled a shrunken window waits for an acknowledgement, and
    /// one that is not due until more has arrived would wait for ever.
    public static let acknowledgementInterval: UInt64 = 16 << 10

    public enum Failure: Error, Equatable {
        case unexpectedPacket
        case writeFailed(String)
    }

    public let offer: FileOffer
    public let directory: URL
    public private(set) var receivedBytes: UInt64 = 0
    public var isComplete: Bool { receivedBytes == offer.totalBytes }

    private let components: [[String]]
    private let fileManager: FileManager
    private let quarantine: Bool
    private let fileItems: [Int]
    private var fileCursor = 0
    private var offsetInFile: UInt64 = 0
    private var handle: FileHandle?
    private var lastAcknowledged: UInt64 = 0

    /// Validates `offer` and makes its folders, empty files and links under `directory`, which must exist.
    /// `quarantine` marks the top-level items as downloaded, so that Gatekeeper checks apps the user opens later.
    public init(offer: FileOffer, directory: URL, quarantine: Bool, fileManager: FileManager = .default) throws {
        self.offer = offer
        self.directory = directory
        self.quarantine = quarantine
        self.fileManager = fileManager
        components = try SafeFileName.validate(offer)
        fileItems = offer.items.indices.filter { offer.items[$0].isFile && offer.items[$0].size > 0 }
        // Links last: nothing is made or written below a link (`SafeFileName.validate` refuses such paths), and the
        // links cannot send an earlier step anywhere else.
        for (index, item) in offer.items.enumerated() {
            let url = Self.url(directory, components[index])
            switch item.kind {
            case .directory:
                try fileManager.createDirectory(at: url, withIntermediateDirectories: true)
            case .file:
                try fileManager.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                guard fileManager.createFile(atPath: url.path, contents: nil) else {
                    throw Failure.writeFailed(item.relativePath)
                }
                if item.size == 0 { applyAttributes(of: index, at: url) }
            case .symlink:
                break
            }
        }
        for (index, item) in offer.items.enumerated() {
            guard case .symlink(let target) = item.kind else { continue }
            let url = Self.url(directory, components[index])
            try fileManager.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try fileManager.createSymbolicLink(atPath: url.path, withDestinationPath: target)
        }
    }

    /// Whether the volume of `url` (or of its nearest existing parent) has room for `bytes` and a little more.
    public static func hasRoom(for bytes: UInt64, at url: URL) -> Bool {
        var url = url
        while !FileManager.default.fileExists(atPath: url.path), url.path != "/" { url.deleteLastPathComponent() }
        guard let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]),
              let free = values.volumeAvailableCapacityForImportantUsage else { return TransferRoom.hasRoom(for: bytes, free: nil) }
        return TransferRoom.hasRoom(for: bytes, free: UInt64(max(free, 0)))
    }

    /// Writes one packet. Returns true when the sender should be told how much has arrived.
    @discardableResult
    public func receive(_ packet: FilePacket) throws -> Bool {
        guard packet.transferID == offer.transferID, fileCursor < fileItems.count,
              packet.data.count <= FilePacket.maxChunkSize, !packet.data.isEmpty else { throw Failure.unexpectedPacket }
        let index = fileItems[fileCursor]
        let item = offer.items[index]
        let count = UInt64(packet.data.count)
        guard Int(packet.itemIndex) == index, packet.offset == offsetInFile,
              offsetInFile + count <= item.size else { throw Failure.unexpectedPacket }
        let url = Self.url(directory, components[index])
        do {
            if handle == nil { handle = try FileHandle(forWritingTo: url) }
            try handle?.write(contentsOf: packet.data)
        } catch {
            throw Failure.writeFailed(item.relativePath)
        }
        offsetInFile += count
        receivedBytes += count
        if offsetInFile == item.size {
            try? handle?.close()
            handle = nil
            offsetInFile = 0
            fileCursor += 1
            applyAttributes(of: index, at: url)
        }
        if isComplete || receivedBytes - lastAcknowledged >= Self.acknowledgementInterval {
            lastAcknowledged = receivedBytes
            return true
        }
        return false
    }

    /// Call once `isComplete`: dates the folders (writing into them changed their dates) and marks what came as
    /// downloaded. Returns the top-level items, in the order they were offered.
    public func finish() -> [URL] {
        for (index, item) in offer.items.enumerated().reversed() {
            guard case .directory = item.kind, let modifiedAt = item.modifiedAt else { continue }
            try? fileManager.setAttributes([.modificationDate: Date(timeIntervalSince1970: TimeInterval(modifiedAt))],
                                           ofItemAtPath: Self.url(directory, components[index]).path)
        }
        var seen = Set<String>()
        var tops: [URL] = []
        for parts in components where seen.insert(parts[0]).inserted {
            let url = directory.appending(path: parts[0])
            tops.append(url)
            if quarantine { Self.markDownloaded(url) }
        }
        return tops
    }

    /// Closes the open file and removes everything received.
    public func abort() {
        try? handle?.close()
        handle = nil
        try? fileManager.removeItem(at: directory)
    }

    private func applyAttributes(of index: Int, at url: URL) {
        let item = offer.items[index]
        var attributes: [FileAttributeKey: Any] = [.posixPermissions: item.isExecutable ? 0o755 : 0o644]
        if let modifiedAt = item.modifiedAt {
            attributes[.modificationDate] = Date(timeIntervalSince1970: TimeInterval(modifiedAt))
        }
        try? fileManager.setAttributes(attributes, ofItemAtPath: url.path)
    }

    private static func url(_ directory: URL, _ parts: [String]) -> URL {
        parts.reduce(directory) { $0.appending(path: $1, directoryHint: .inferFromPath) }
    }

    /// `com.apple.quarantine`, the flag browsers and AirDrop set; without it the files would not be checked.
    private static func markDownloaded(_ url: URL) {
        let value = "0081;\(String(Int(Date().timeIntervalSince1970), radix: 16));DeskMelt;"
        _ = value.withCString { pointer in
            setxattr(url.path, "com.apple.quarantine", pointer, strlen(pointer), 0, XATTR_NOFOLLOW)
        }
    }
}
