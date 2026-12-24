//! `Packages/DeskMeltKit/Tests/Fixtures/file-transfer/room.json` (P-transfer-room), shared with the Swift tests
//! `TransferRoomFixtureTests`.

use dm_core::transfer_room::{MARGIN, has_room};
use serde_json::Value;

fn bytes(value: &Value) -> Option<u64> {
    value.as_str().map(|text| text.parse().expect("a decimal byte count"))
}

#[test]
fn the_cases_shared_with_swift() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/file-transfer/room.json")).unwrap();
    assert_eq!(bytes(&fixture["marginBytes"]), Some(MARGIN));
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let offered = bytes(&case["bytes"]).expect("bytes");
        let free = bytes(&case["free"]);
        assert_eq!(has_room(offered, free), case["hasRoom"].as_bool().unwrap(), "{}", case["name"]);
    }
}
