//! `Packages/DeskMeltKit/Tests/Fixtures/transport/keepalive.json` (P-tcp-keepalive), shared with the Swift tests
//! `TCPKeepaliveFixtureTests`.

use dm_core::tcp_keepalive::{IDLE, INTERVAL, PROBES};
use serde_json::Value;

#[test]
fn the_values_shared_with_swift() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/transport/keepalive.json")).unwrap();
    assert_eq!(IDLE.as_secs(), fixture["idleSeconds"].as_u64().unwrap());
    assert_eq!(INTERVAL.as_secs(), fixture["intervalSeconds"].as_u64().unwrap());
    assert_eq!(u64::from(PROBES), fixture["probes"].as_u64().unwrap());
}
