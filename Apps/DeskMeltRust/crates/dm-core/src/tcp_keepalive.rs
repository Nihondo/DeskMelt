//! The TCP keep-alive of every DeskMelt connection (W-109). All three values are written out: left unset, each OS fills in its
//! own (macOS 75 s and 8 probes; on Windows socket2 passes a 0 ms interval, and the Windows server cut a client that only
//! stopped reading off after 10 s instead of the 30 s of `server_silence`). A peer that has gone is given up after about 10
//! minutes, so the 30 s silence rule and a client's own 10 s come first. The Mac's `TCPKeepalive` (DMTransport) has the same
//! values; both pass `Packages/DeskMeltKit/Tests/Fixtures/transport/keepalive.json`.

use std::time::Duration;

// parity: P-tcp-keepalive
/// Time without traffic before the first probe.
pub const IDLE: Duration = Duration::from_secs(10);
/// Time between probes.
pub const INTERVAL: Duration = Duration::from_secs(75);
/// Probes without an answer before the connection is given up.
pub const PROBES: u32 = 8;
