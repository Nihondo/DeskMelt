import Foundation

/// One encoded video frame. Binary layout (big endian):
///
///     streamID u32 | frameSequence u32 | captureTime u64 | codec u8 | flags u8 |
///     nalUnitHeaderLength u8 | parameterSetCount u8 | (length u16, bytes)* | NAL units
///
/// Parameter sets (VPS/SPS/PPS or SPS/PPS) are only carried on key frames.
public struct VideoPacket: Sendable, Equatable {
    public var streamID: UInt32
    /// Increments by one for every frame the server sends on this stream.
    public var frameSequence: UInt32
    /// Capture time in nanoseconds on the server's `HostClock`.
    public var captureTime: UInt64
    public var codec: VideoCodec
    public var isKeyFrame: Bool
    public var nalUnitHeaderLength: UInt8
    public var parameterSets: [Data]
    /// NAL units, each prefixed with a big-endian length of `nalUnitHeaderLength` bytes.
    public var data: Data

    public init(streamID: UInt32, frameSequence: UInt32, captureTime: UInt64, codec: VideoCodec, isKeyFrame: Bool,
                nalUnitHeaderLength: UInt8, parameterSets: [Data], data: Data) {
        self.streamID = streamID
        self.frameSequence = frameSequence
        self.captureTime = captureTime
        self.codec = codec
        self.isKeyFrame = isKeyFrame
        self.nalUnitHeaderLength = nalUnitHeaderLength
        self.parameterSets = parameterSets
        self.data = data
    }

    private static let keyFrameFlag: UInt8 = 1

    func encoded() -> Data {
        var writer = ByteWriter()
        writer.write(streamID)
        writer.write(frameSequence)
        writer.write(captureTime)
        writer.write(codec.wireValue)
        writer.write(isKeyFrame ? Self.keyFrameFlag : 0)
        writer.write(nalUnitHeaderLength)
        writer.write(UInt8(parameterSets.count))
        for set in parameterSets {
            writer.write(UInt16(set.count))
            writer.write(set)
        }
        writer.write(data)
        return writer.data
    }

    init(decoding payload: Data) throws {
        var reader = ByteReader(payload)
        streamID = try reader.read(UInt32.self)
        frameSequence = try reader.read(UInt32.self)
        captureTime = try reader.read(UInt64.self)
        let codecValue = try reader.read(UInt8.self)
        guard let codec = VideoCodec(wireValue: codecValue) else { throw FrameCodecError.invalidCodec(codecValue) }
        self.codec = codec
        isKeyFrame = try reader.read(UInt8.self) & Self.keyFrameFlag != 0
        nalUnitHeaderLength = try reader.read(UInt8.self)
        let setCount = try reader.read(UInt8.self)
        parameterSets = try (0..<setCount).map { _ in try reader.read(count: Int(reader.read(UInt16.self))) }
        data = reader.readRemaining()
    }
}
