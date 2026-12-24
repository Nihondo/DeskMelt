import Foundation

// parity: P-tcp-keepalive
/// The TCP keep-alive of every DeskMelt connection (W-109). All three values are written out: left unset, each OS fills in its
/// own (macOS 75 s and 8 probes, Windows through socket2 a 0 ms interval), and the two servers then cut a quiet client off at
/// different times. A peer that has gone is given up after about 10 minutes, so `ServerSilence` (30 s) and a client's own
/// 10 s come first. The Windows server and client's `dm_core::tcp_keepalive` has the same values; both pass
/// `Tests/Fixtures/transport/keepalive.json`.
public enum TCPKeepalive {
    /// Seconds without traffic before the first probe.
    public static let idleSeconds = 10
    /// Seconds between probes.
    public static let intervalSeconds = 75
    /// Probes without an answer before the connection is given up.
    public static let probes = 8
}
