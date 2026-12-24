import DMInput
import Foundation

/// One entry of a transfer: a file, a directory or a symbolic link, named by its path inside the transferred tree.
public struct FileItem: Codable, Sendable, Equatable {
    public enum Kind: Codable, Sendable, Equatable {
        case file
        case directory
        /// A relative link that stays inside the transferred tree.
        case symlink(target: String)
    }

    /// `/`-separated, relative, without `.` or `..` components; the first component is the name the user dragged.
    public var relativePath: String
    public var kind: Kind
    /// Bytes of a file; 0 for the other kinds.
    public var size: UInt64
    /// Seconds since 1970, if known.
    public var modifiedAt: Int64?
    public var isExecutable: Bool

    public init(relativePath: String, kind: Kind, size: UInt64 = 0, modifiedAt: Int64? = nil, isExecutable: Bool = false) {
        self.relativePath = relativePath
        self.kind = kind
        self.size = size
        self.modifiedAt = modifiedAt
        self.isExecutable = isExecutable
    }

    public var isFile: Bool {
        if case .file = kind { true } else { false }
    }
}

/// What the receiver does with the files once they have arrived.
public enum FilePurpose: Codable, Sendable, Equatable {
    /// Drop them on the remote window at `position`; keep them in the save folder if the app takes none.
    case drop(streamID: UInt32, position: NormalizedPoint)
    /// Put them in the receiver's save folder.
    case save
    /// Files the user is dragging out of a remote window (server → client); see `ControlMessage.probeDragOut`.
    case dragOut(dragID: UInt32)
    /// The PNG the server took for `ControlMessage.requestScreenshot` (server → client).
    case screenshot(requestID: UInt32)
}

/// The announcement that starts a transfer (sender → receiver).
public struct FileOffer: Codable, Sendable, Equatable {
    /// Limits the receiver may rely on; a sender stays below them and a receiver refuses offers above them.
    public static let maxItems = 100_000
    public static let maxPathComponents = 64
    /// Transfer IDs the client and the server pick from, so that an ID is never in use in both directions.
    public static let clientIDs: ClosedRange<UInt32> = 1...0x7FFF_FFFF
    public static let serverIDs: ClosedRange<UInt32> = 0x8000_0000...UInt32.max

    public var transferID: UInt32
    public var items: [FileItem]
    /// The sum of the files' sizes.
    public var totalBytes: UInt64
    public var purpose: FilePurpose

    public init(transferID: UInt32, items: [FileItem], totalBytes: UInt64, purpose: FilePurpose) {
        self.transferID = transferID
        self.items = items
        self.totalBytes = totalBytes
        self.purpose = purpose
    }
}

/// How a transfer ended, reported by the receiver.
public enum FileTransferOutcome: Codable, Sendable, Equatable {
    /// The files were dropped on the remote app.
    case dropped
    /// The files are in the receiver's folder named `folderName` (the app took none, or the purpose was to save).
    case saved(folderName: String)
    /// The files arrived and wait for the user's drop (`FilePurpose.dragOut`).
    case received
    case failed(reason: String)
    case cancelled
}
