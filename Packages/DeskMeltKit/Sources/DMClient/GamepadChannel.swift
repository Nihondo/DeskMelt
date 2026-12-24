import DMInput
import DMProtocol
import DMTransport
import Foundation

/// Sends a pad's states to a server that reproduces them with a virtual controller (protocol 19, `GamepadPacket`).
/// The states come from the queue the controllers report on and go straight to the connection, without the main
/// actor, so that a busy main thread delays nothing.
///
/// Packets are sent only between `activate` (the server's `helloAck` said it has a virtual controller) and
/// `deactivate` (the connection is gone), and only for the connection they were meant for (`generation`). A change of
/// the buttons is sent at once; while only sticks and triggers move, at most one packet per `analogInterval` is sent,
/// with the latest values.
public final class GamepadChannel: @unchecked Sendable {
    /// The shortest time between two packets that differ only in sticks and triggers (250 a second).
    public static let analogInterval: UInt64 = 4_000_000

    private let lock = NSLock()
    private let now: @Sendable () -> UInt64
    private let schedule: @Sendable (UInt64, @escaping @Sendable () -> Void) -> Void
    private var transport: (@Sendable (GamepadPacket) -> Void)?
    private var generation = 0
    private var clockOffset: Int64?
    private var sequence: UInt32 = 0
    /// What the server knows: the stream and the values of the last packet (nil: no pad is being sent).
    private var lastSent: (streamID: UInt32, values: GamepadPacket.Values)?
    private var lastSendTime: UInt64 = 0
    /// Values held back by `analogInterval`.
    private var pending: (streamID: UInt32, values: GamepadPacket.Values)?
    private var isFlushScheduled = false

    /// - Parameters:
    ///   - now: The clock (`HostClock` nanoseconds).
    ///   - schedule: Runs a block after so many nanoseconds.
    public init(now: @escaping @Sendable () -> UInt64 = { HostClock.now() },
                schedule: (@Sendable (UInt64, @escaping @Sendable () -> Void) -> Void)? = nil) {
        self.now = now
        self.schedule = schedule ?? { delay, block in
            Self.timerQueue.asyncAfter(deadline: .now() + .nanoseconds(Int(delay)), execute: block)
        }
    }

    private static let timerQueue = DispatchQueue(label: "com.dmng.deskmelt.gamepad-channel", qos: .userInteractive)

    /// The connection of `generation` is up and its server has a virtual controller: `transport` sends to it.
    public func activate(generation: Int, transport: @escaping @Sendable (GamepadPacket) -> Void) {
        lock.withLock {
            self.transport = transport
            self.generation = generation
            sequence = 0
            lastSent = nil
            pending = nil
        }
    }

    /// The connection is gone, or its server has no virtual controller. The server lets go of everything by itself.
    public func deactivate() {
        lock.withLock {
            transport = nil
            lastSent = nil
            pending = nil
        }
    }

    /// The server's clock minus this device's, for `GamepadPacket.sentAt`.
    public func setClockOffset(_ offset: Int64?) {
        lock.withLock { clockOffset = offset }
    }

    /// The pad holds `state`, for the window of `streamID` on the connection of `generation`.
    public func send(_ state: GamepadState, streamID: UInt32, generation: Int) {
        let values = GamepadPacket.Values(state)
        lock.withLock {
            guard transport != nil, generation == self.generation else { return }
            if let lastSent, lastSent.streamID == streamID {
                if lastSent.values == values {
                    pending = nil
                    return
                }
                let time = now()
                let due = lastSendTime &+ Self.analogInterval
                if lastSent.values.buttons == values.buttons, time < due {
                    pending = (streamID, values)
                    if !isFlushScheduled {
                        isFlushScheduled = true
                        schedule(due - time) { [weak self] in self?.flush() }
                    }
                    return
                }
            }
            emit(.state, streamID: streamID, values: values)
        }
    }

    /// The pad no longer goes to the window of `streamID`. Nothing is sent if the server was not told of a pad there.
    public func detach(streamID: UInt32, generation: Int) {
        lock.withLock {
            guard transport != nil, generation == self.generation, lastSent?.streamID == streamID else { return }
            emit(.detach, streamID: streamID, values: .neutral)
            lastSent = nil
        }
    }

    private func flush() {
        lock.withLock {
            isFlushScheduled = false
            guard transport != nil, let pending else { return }
            // A button or a new window may have sent since this timer was scheduled.
            let time = now()
            let due = lastSendTime &+ Self.analogInterval
            if time < due {
                isFlushScheduled = true
                schedule(due - time) { [weak self] in self?.flush() }
                return
            }
            emit(.state, streamID: pending.streamID, values: pending.values)
        }
    }

    /// Inside the lock, so that packets leave in the order of their sequence numbers.
    private func emit(_ kind: GamepadPacket.Kind, streamID: UInt32, values: GamepadPacket.Values) {
        let time = now()
        pending = nil
        lastSent = (streamID, values)
        lastSendTime = time
        let sentAt = clockOffset.map { UInt64(max(0, Int64(clamping: time) &+ $0)) } ?? 0
        transport?(GamepadPacket(kind: kind, streamID: streamID, sequence: sequence, sentAt: sentAt, values: values))
        sequence &+= 1
    }
}

/// A window's way to send a pad as a pad: `GamepadChannel` with the window's stream and the connection it was bound
/// on. After a reconnect the window gets a new one; the old one sends nothing any more.
public struct GamepadOutput: GamepadDirectOutput {
    private let channel: GamepadChannel
    public let streamID: UInt32
    private let generation: Int

    public init(channel: GamepadChannel, streamID: UInt32, generation: Int) {
        self.channel = channel
        self.streamID = streamID
        self.generation = generation
    }

    public func send(_ state: GamepadState) {
        channel.send(state, streamID: streamID, generation: generation)
    }

    public func detach() {
        channel.detach(streamID: streamID, generation: generation)
    }

    public static func == (lhs: GamepadOutput, rhs: GamepadOutput) -> Bool {
        lhs.channel === rhs.channel && lhs.streamID == rhs.streamID && lhs.generation == rhs.generation
    }
}
