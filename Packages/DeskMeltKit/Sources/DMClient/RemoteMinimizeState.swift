/// Synchronizes a remote window's minimized state without echoing reports that predate a local request.
public struct RemoteMinimizeState {
    private var reported = false
    private var pending: (value: Bool, since: Double)?
    /// The M-45 echo suppression interval: the server may still be reporting the state before our request.
    public static let echoWindow: Double = 1.5

    public init() {}

    /// The latest server state may be applied only when no local request is awaiting its acknowledgement.
    public var remoteTarget: Bool? { pending == nil ? reported : nil }

    public mutating func receive(_ value: Bool, at time: Double) {
        reported = value
        if let pending, value == pending.value || time - pending.since >= Self.echoWindow {
            self.pending = nil
        }
    }

    /// Returns whether a user action needs sending. A stale report must not replace the outstanding request as the
    /// comparison value, or a user's restore can be mistaken for a duplicate and lost.
    public mutating func request(_ value: Bool, at time: Double) -> Bool {
        guard value != (pending?.value ?? reported) else { return false }
        pending = (value, time)
        return true
    }
}
