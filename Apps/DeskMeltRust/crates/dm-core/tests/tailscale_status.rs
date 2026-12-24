//! The cases of `Packages/DeskMeltKit/Tests/Fixtures/transport/tailscale-status.json` (P-tailscale-status), run by the
//! Swift `TailscaleStatusFixtureTests` too: both servers read the own user, the own address and a peer's user alike.

use dm_core::tailnet::{self_address, self_user_id, whois_user};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/transport/tailscale-status.json")).unwrap()
}

#[test]
fn status() {
    for case in fixture()["status"].as_array().unwrap() {
        let json = serde_json::to_vec(&case["json"]).unwrap();
        assert_eq!(self_user_id(&json).unwrap(), case["userID"].as_i64(), "{}", case["name"]);
        assert_eq!(self_address(&json).unwrap().as_deref(), case["address"].as_str(), "{}", case["name"]);
    }
}

#[test]
fn whois() {
    for case in fixture()["whois"].as_array().unwrap() {
        let user = whois_user(&serde_json::to_vec(&case["json"]).unwrap()).unwrap();
        assert_eq!(user.id, case["id"].as_i64().unwrap(), "{}", case["name"]);
        assert_eq!(user.login_name, case["loginName"].as_str().unwrap(), "{}", case["name"]);
    }
}
