//! The cases of `Packages/DeskMeltKit/Tests/Fixtures/transport/pairing.json` (P-pairing-link, P-pairing-code,
//! P-remote-address), run by the Swift `PairingFixtureTests` too: both stacks read the same QR link, compare codes alike
//! and accept the same addresses.

use std::net::IpAddr;

use dm_core::address::{is_allowed, is_loopback};
use dm_core::pairing::matches;
use dm_core::pairing_link::PairingLink;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/transport/pairing.json")).unwrap()
}

#[test]
fn links() {
    for case in fixture()["links"].as_array().unwrap() {
        let parsed = PairingLink::parse(case["text"].as_str().unwrap());
        let expected = &case["link"];
        match parsed {
            None => assert!(expected.is_null(), "{}: not parsed", case["name"]),
            Some(link) => {
                assert!(!expected.is_null(), "{}: parsed {link:?}", case["name"]);
                assert_eq!(link.host, expected["host"].as_str().unwrap(), "{}", case["name"]);
                assert_eq!(u64::from(link.port), expected["port"].as_u64().unwrap(), "{}", case["name"]);
                assert_eq!(link.code, expected["code"].as_str().unwrap(), "{}", case["name"]);
                assert_eq!(link.name.as_deref(), expected["name"].as_str(), "{}", case["name"]);
                // What a server writes reads back as itself.
                assert_eq!(PairingLink::parse(&link.url()), Some(link.clone()), "{}: round trip", case["name"]);
            }
        }
    }
}

#[test]
fn codes() {
    for case in fixture()["codes"].as_array().unwrap() {
        let result = matches(case["candidate"].as_str().unwrap(), case["expected"].as_str().unwrap());
        assert_eq!(result, case["matches"].as_bool().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn addresses() {
    for case in fixture()["addresses"].as_array().unwrap() {
        let address: IpAddr = case["address"].as_str().unwrap().parse().unwrap();
        assert_eq!(is_allowed(address), case["allowed"].as_bool().unwrap(), "{address} allowed");
        assert_eq!(is_loopback(address), case["loopback"].as_bool().unwrap(), "{address} loopback");
    }
}
