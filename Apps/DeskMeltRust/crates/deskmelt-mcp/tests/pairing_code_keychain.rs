//! `Packages/DeskMeltKit/Tests/Fixtures/client/pairing-code-keychain.json` (P-pairing-code-keychain), shared with the Swift
//! tests `PairingCodeKeychainFixtureTests`: the MCP helper reads a pairing code where the Mac client wrote it.

use deskmelt_mcp::config::{keychain_account, KEYCHAIN_SERVICE};
use serde_json::Value;

#[test]
fn the_service_and_accounts_shared_with_swift() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/pairing-code-keychain.json"
    ))
    .unwrap();
    assert_eq!(KEYCHAIN_SERVICE, fixture["service"].as_str().unwrap());
    let accounts = fixture["accounts"].as_array().unwrap();
    assert!(!accounts.is_empty());
    for entry in accounts {
        let port = u16::try_from(entry["port"].as_u64().unwrap()).unwrap();
        assert_eq!(keychain_account(entry["host"].as_str().unwrap(), port), entry["account"].as_str().unwrap());
    }
}
