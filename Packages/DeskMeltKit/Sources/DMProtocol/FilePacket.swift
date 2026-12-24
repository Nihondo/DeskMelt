import Foundation

/// A piece of a file being transferred (protocol 16). Binary layout (big endian):
///
///     transferID u32 | itemIndex u32 | offset u64 | data
///
/// `transferID` is chosen by the sender; the receiver keeps transfers of each direction apart, so both sides may
/// use the same numbers. Chunks of one item arrive in order, items in the order of `FileOffer.items`.
public struct FilePacket: Sendable, Equatable {
    /// The largest `data` a sender puts in one packet; bigger chunks would hold up video behind them.
    public static let maxChunkSize = 64 << 10

    public var transferID: UInt32
    /// Index into `FileOffer.items`; always a regular file.
    public var itemIndex: UInt32
    /// Offset of `data` within the file.
    public var offset: UInt64
    public var data: Data

    public init(transferID: UInt32, itemIndex: UInt32, offset: UInt64, data: Data) {
        self.transferID = transferID
        self.itemIndex = itemIndex
        self.offset = offset
        self.data = data
    }

    func encoded() -> Data {
        var writer = ByteWriter()
        writer.write(transferID)
        writer.write(itemIndex)
        writer.write(offset)
        writer.write(data)
        return writer.data
    }

    init(decoding payload: Data) throws {
        var reader = ByteReader(payload)
        transferID = try reader.read(UInt32.self)
        itemIndex = try reader.read(UInt32.self)
        offset = try reader.read(UInt64.self)
        data = reader.readRemaining()
    }
}
