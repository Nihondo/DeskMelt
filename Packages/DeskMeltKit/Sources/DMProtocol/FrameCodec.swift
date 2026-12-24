import Foundation

/// Everything that travels over a DeskMelt connection.
public enum WireMessage: Sendable, Equatable {
    case control(ControlMessage)
    case video(VideoPacket)
    case audio(AudioPacket)
    case file(FilePacket)
    /// A game controller's state (protocol 19).
    case gamepad(GamepadPacket)
}

public enum FrameCodecError: Error, Equatable {
    case unknownKind(UInt8)
    case payloadTooLarge(Int)
    case truncated
    case invalidCodec(UInt8)
}

/// Length-prefixed framing: payload length (UInt32, big endian), message kind (UInt8), payload.
public enum FrameCodec {
    public static let headerSize = 5
    public static let maxPayloadSize = 32 << 20

    enum Kind: UInt8 {
        case control = 1
        case video = 2
        case audio = 3
        case file = 4
        case gamepad = 5
    }

    public static func encode(_ message: WireMessage) throws -> Data {
        let kind: Kind
        let payload: Data
        switch message {
        case .control(let control):
            kind = .control
            payload = try JSONEncoder().encode(control)
        case .video(let packet):
            kind = .video
            payload = packet.encoded()
        case .audio(let packet):
            kind = .audio
            payload = packet.encoded()
        case .file(let packet):
            kind = .file
            payload = packet.encoded()
        case .gamepad(let packet):
            kind = .gamepad
            payload = packet.encoded()
        }
        guard payload.count <= maxPayloadSize else { throw FrameCodecError.payloadTooLarge(payload.count) }
        var writer = ByteWriter()
        writer.write(UInt32(payload.count))
        writer.write(kind.rawValue)
        writer.write(payload)
        return writer.data
    }

    /// Parses the fixed-size header that precedes every payload.
    public static func parseHeader(_ header: Data) throws -> (kind: UInt8, length: Int) {
        var reader = ByteReader(header)
        let length = Int(try reader.read(UInt32.self))
        let kind = try reader.read(UInt8.self)
        guard Kind(rawValue: kind) != nil else { throw FrameCodecError.unknownKind(kind) }
        guard length <= maxPayloadSize else { throw FrameCodecError.payloadTooLarge(length) }
        return (kind, length)
    }

    public static func decode(kind: UInt8, payload: Data) throws -> WireMessage {
        switch Kind(rawValue: kind) {
        case .control: .control(try JSONDecoder().decode(ControlMessage.self, from: payload))
        case .video: .video(try VideoPacket(decoding: payload))
        case .audio: .audio(try AudioPacket(decoding: payload))
        case .file: .file(try FilePacket(decoding: payload))
        case .gamepad: .gamepad(try GamepadPacket(decoding: payload))
        case nil: throw FrameCodecError.unknownKind(kind)
        }
    }
}

struct ByteWriter {
    private(set) var data = Data()

    mutating func write<T: FixedWidthInteger>(_ value: T) {
        withUnsafeBytes(of: value.bigEndian) { data.append(contentsOf: $0) }
    }

    mutating func write(_ bytes: Data) {
        data.append(bytes)
    }
}

struct ByteReader {
    private let data: Data
    private var offset: Int

    init(_ data: Data) {
        self.data = data
        offset = data.startIndex
    }

    var remaining: Int { data.endIndex - offset }

    mutating func read<T: FixedWidthInteger>(_ type: T.Type) throws -> T {
        let size = MemoryLayout<T>.size
        guard remaining >= size else { throw FrameCodecError.truncated }
        let value = data[offset..<(offset + size)].reduce(T.zero) { $0 << 8 | T($1) }
        offset += size
        return value
    }

    mutating func read(count: Int) throws -> Data {
        guard remaining >= count else { throw FrameCodecError.truncated }
        defer { offset += count }
        return Data(data[offset..<(offset + count)])
    }

    mutating func readRemaining() -> Data {
        defer { offset = data.endIndex }
        return Data(data[offset...])
    }
}
