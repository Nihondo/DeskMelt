import Foundation

// parity: P-server-silence
/// When a server closes a connection that has gone quiet (G-81). A client that leaves without a FIN (a device that went to sleep,
/// a network that changed, an app that stopped while its system still answers TCP keep-alive) would otherwise keep its session
/// and the capture of every window it had open. Clients ping every second and close a connection themselves after 10 seconds of
/// silence, so a live client never comes near the limit. The Windows server's `dm_core::server_silence` has the same rule; both
/// pass `Tests/Fixtures/server/silence.json`.
public enum ServerSilence {
    /// Seconds without any message from the client after which the server closes the connection.
    public static let limit: TimeInterval = 30
    /// How often the Mac server looks (seconds).
    public static let checkInterval: TimeInterval = 5

    /// Whether a connection silent for `seconds` is closed.
    public static func isTooLong(silentFor seconds: TimeInterval) -> Bool {
        seconds > limit
    }
}
