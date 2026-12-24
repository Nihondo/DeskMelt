// parity: P-reconnect
/// When a client tries to connect to a server again, without the connection itself: `HostConnection` does what the steps
/// say. The Windows and Android clients have the same rules (`dm-client-core/src/reconnect.rs`); both pass
/// `Tests/Fixtures/client/reconnect.json`.
public enum ReconnectPolicy {
    /// The delays (seconds) before attempt 1, 2, 3, …; the last one repeats.
    public static let delays: [Double] = [1, 2, 4, 8, 15]
    public static let maxAttempts = 30
    /// An attempt not answered by then is given up, and the next one scheduled (seconds).
    public static let attemptTimeout: Double = 10
    /// Windows not reattached this long after reconnecting are gone on the server (seconds).
    public static let reattachTimeout: Double = 5

    public enum Step: Equatable, Sendable {
        /// The user disconnected: closed, and the windows close.
        case close
        /// The connection never came up: failed with its reason (closed without one), and the windows close.
        case fail
        /// Try again: attempt `attempt` after `delay` seconds.
        case retry(attempt: Int, delay: Double)
        /// Too many attempts: failed ("Could not reconnect."), and the windows close.
        case giveUp
    }

    /// Attempt `attempt` (from 1), after its usual delay or after `delay`.
    public static func schedule(attempt: Int, delay: Double? = nil) -> Step {
        guard attempt <= maxAttempts else { return .giveUp }
        return .retry(attempt: attempt, delay: delay ?? delays[min(max(attempt - 1, 0), delays.count - 1)])
    }

    /// The connection ended. `attempt` is the reconnect attempt that was running, nil when the client was connected.
    public static func afterClose(isDisconnecting: Bool, hasConnected: Bool, attempt: Int?) -> Step {
        if isDisconnecting { return .close }
        guard hasConnected else { return .fail }
        return schedule(attempt: attempt.map { $0 + 1 } ?? 1)
    }

    /// The app came back (wake, foreground): while reconnecting, the same attempt at once; nil otherwise.
    public static func reconnectNow(attempt: Int?) -> Step? {
        attempt.map { schedule(attempt: $0, delay: 0) }
    }
}
