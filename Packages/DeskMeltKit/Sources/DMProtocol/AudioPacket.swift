import Foundation

/// One encoded audio packet. Binary layout (big endian):
///
///     sequence u32 | captureTime u64 | sendTime u64 | codec u8 | frameCount u16 | data
///
/// Opus data is one Opus packet; PCM data is interleaved signed 16-bit samples.
public struct AudioPacket: Sendable, Equatable {
    /// Increments by one for every packet the server sends on this connection.
    public var sequence: UInt32
    /// Capture time of the first sample in nanoseconds on the server's `HostClock`.
    public var captureTime: UInt64
    /// When the server handed the encoded packet to the connection, on the same clock. The client tells from it how
    /// long the packet took on the server (capture, packetizing, encoding) and on the way (the connection's queue
    /// behind video, the network).
    public var sendTime: UInt64
    public var codec: AudioCodecKind
    /// Samples per channel.
    public var frameCount: UInt16
    public var data: Data

    public init(sequence: UInt32, captureTime: UInt64, sendTime: UInt64, codec: AudioCodecKind, frameCount: UInt16, data: Data) {
        self.sequence = sequence
        self.captureTime = captureTime
        self.sendTime = sendTime
        self.codec = codec
        self.frameCount = frameCount
        self.data = data
    }

    func encoded() -> Data {
        var writer = ByteWriter()
        writer.write(sequence)
        writer.write(captureTime)
        writer.write(sendTime)
        writer.write(codec.wireValue)
        writer.write(frameCount)
        writer.write(data)
        return writer.data
    }

    init(decoding payload: Data) throws {
        var reader = ByteReader(payload)
        sequence = try reader.read(UInt32.self)
        captureTime = try reader.read(UInt64.self)
        sendTime = try reader.read(UInt64.self)
        let codecValue = try reader.read(UInt8.self)
        guard let codec = AudioCodecKind(wireValue: codecValue) else { throw FrameCodecError.invalidCodec(codecValue) }
        self.codec = codec
        frameCount = try reader.read(UInt16.self)
        data = reader.readRemaining()
    }
}
