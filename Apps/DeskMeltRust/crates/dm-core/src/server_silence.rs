//! When a server closes a connection that has gone quiet (G-81). A client that leaves without a FIN (a device that went to
//! sleep, a network that changed, an app that stopped while its system still answers TCP keep-alive) would otherwise keep its
//! session and the capture of every window it had open. Clients ping every second and close a connection themselves after 10
//! seconds of silence, so a live client never comes near the limit. The Mac server's `ServerSilence` (DMProtocol) has the same
//! rule; both pass `Packages/DeskMeltKit/Tests/Fixtures/server/silence.json`.

use std::time::Duration;

// parity: P-server-silence
/// Time without any message from the client after which the server closes the connection. The Windows server uses it as the
/// read timeout of the connection's socket.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(30);

/// Whether a connection silent for `silent` is closed.
pub fn is_too_long(silent: Duration) -> bool {
    silent > SILENCE_LIMIT
}
