import Foundation
import DMInput

/// What a game controller holds, sent as it is for the server to reproduce with a virtual controller (protocol 19,
/// frame kind `gamepad`; only to servers that advertise `ServerCapability.virtualGamepad`). Binary and of a fixed
/// length, since it is sent up to 250 times a second:
/// `kind u8 | padIndex u8 | flags u16 | streamID u32 | sequence u32 | sentAt u64 | buttons u32 | leftTrigger u16 |
/// rightTrigger u16 | leftStickX i16 | leftStickY i16 | rightStickX i16 | rightStickY i16` (36 bytes, big endian).
/// A receiver ignores bytes after these and packets of a kind it does not know, so that both can be added later.
public struct GamepadPacket: Sendable, Equatable {
    /// What the packet says. Kept as its raw value: an unknown kind must not fail decoding (it would close the
    /// connection).
    public struct Kind: RawRepresentable, Hashable, Sendable {
        public let rawValue: UInt8
        public init(rawValue: UInt8) { self.rawValue = rawValue }

        /// The pad holds `values` now.
        public static let state = Kind(rawValue: 0)
        /// The pad is no longer sent (its window lost the input, or the user turned it off): the server lets go of
        /// everything and may remove the virtual controller. `values` are neutral.
        public static let detach = Kind(rawValue: 1)
        /// Reserved for vibration, from the server to the client. Not sent yet.
        public static let rumble = Kind(rawValue: 2)
    }

    /// A pad's state in the integers of the wire: buttons as `GamepadButtons.rawValue`, triggers 0…65535, sticks
    /// -32767…32767 with up and right positive (as XInput has them).
    public struct Values: Hashable, Sendable {
        public var buttons: UInt32
        public var leftTrigger: UInt16
        public var rightTrigger: UInt16
        public var leftStickX: Int16
        public var leftStickY: Int16
        public var rightStickX: Int16
        public var rightStickY: Int16

        public init(buttons: UInt32 = 0, leftTrigger: UInt16 = 0, rightTrigger: UInt16 = 0,
                    leftStickX: Int16 = 0, leftStickY: Int16 = 0, rightStickX: Int16 = 0, rightStickY: Int16 = 0) {
            self.buttons = buttons
            self.leftTrigger = leftTrigger
            self.rightTrigger = rightTrigger
            self.leftStickX = leftStickX
            self.leftStickY = leftStickY
            self.rightStickX = rightStickX
            self.rightStickY = rightStickY
        }

        public static let neutral = Values()

        public init(_ state: GamepadState) {
            self.init(buttons: state.buttons.rawValue,
                      leftTrigger: Self.trigger(state.leftTrigger), rightTrigger: Self.trigger(state.rightTrigger),
                      leftStickX: Self.axis(state.leftStick.x), leftStickY: Self.axis(state.leftStick.y),
                      rightStickX: Self.axis(state.rightStick.x), rightStickY: Self.axis(state.rightStick.y))
        }

        public var state: GamepadState {
            GamepadState(buttons: GamepadButtons(rawValue: buttons),
                         leftTrigger: Float(leftTrigger) / 65535, rightTrigger: Float(rightTrigger) / 65535,
                         leftStick: GamepadStick(x: Float(leftStickX) / 32767, y: Float(leftStickY) / 32767),
                         rightStick: GamepadStick(x: Float(rightStickX) / 32767, y: Float(rightStickY) / 32767))
        }

        private static func trigger(_ value: Float) -> UInt16 {
            value.isNaN ? 0 : UInt16((min(max(value, 0), 1) * 65535).rounded())
        }

        private static func axis(_ value: Float) -> Int16 {
            value.isNaN ? 0 : Int16((min(max(value, -1), 1) * 32767).rounded())
        }
    }

    public static let encodedSize = 36

    public var kind: Kind
    /// Which of the client's pads; always 0 for now (the client merges its pads into one).
    public var padIndex: UInt8
    /// Reserved, 0.
    public var flags: UInt16
    /// The stream whose window has the input.
    public var streamID: UInt32
    /// Counts up per connection, so that the server can tell a lost or late packet in its log.
    public var sequence: UInt32
    /// When the client sent it, in the server's clock as the client estimates it (`HostClock` nanoseconds), or 0
    /// before the first pong. Only for measuring the delay.
    public var sentAt: UInt64
    public var values: Values

    public init(kind: Kind = .state, padIndex: UInt8 = 0, flags: UInt16 = 0, streamID: UInt32, sequence: UInt32,
                sentAt: UInt64, values: Values) {
        self.kind = kind
        self.padIndex = padIndex
        self.flags = flags
        self.streamID = streamID
        self.sequence = sequence
        self.sentAt = sentAt
        self.values = values
    }

    func encoded() -> Data {
        var writer = ByteWriter()
        writer.write(kind.rawValue)
        writer.write(padIndex)
        writer.write(flags)
        writer.write(streamID)
        writer.write(sequence)
        writer.write(sentAt)
        writer.write(values.buttons)
        writer.write(values.leftTrigger)
        writer.write(values.rightTrigger)
        writer.write(UInt16(bitPattern: values.leftStickX))
        writer.write(UInt16(bitPattern: values.leftStickY))
        writer.write(UInt16(bitPattern: values.rightStickX))
        writer.write(UInt16(bitPattern: values.rightStickY))
        return writer.data
    }

    init(decoding payload: Data) throws {
        var reader = ByteReader(payload)
        kind = Kind(rawValue: try reader.read(UInt8.self))
        padIndex = try reader.read(UInt8.self)
        flags = try reader.read(UInt16.self)
        streamID = try reader.read(UInt32.self)
        sequence = try reader.read(UInt32.self)
        sentAt = try reader.read(UInt64.self)
        values = Values(
            buttons: try reader.read(UInt32.self),
            leftTrigger: try reader.read(UInt16.self), rightTrigger: try reader.read(UInt16.self),
            leftStickX: Int16(bitPattern: try reader.read(UInt16.self)),
            leftStickY: Int16(bitPattern: try reader.read(UInt16.self)),
            rightStickX: Int16(bitPattern: try reader.read(UInt16.self)),
            rightStickY: Int16(bitPattern: try reader.read(UInt16.self)))
    }
}
