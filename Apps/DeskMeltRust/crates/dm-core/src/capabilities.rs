//! What a server lists in its `helloAck` (`ServerCapability.offered(by:allowsFileTransfer:hasVirtualGamepad:)` in
//! DMProtocol is the same rule). Both pass `Packages/DeskMeltKit/Tests/Fixtures/server/capabilities.json`.

use dm_protocol::{ServerCapability, ServerPlatform};

// parity: P-capabilities
/// An explicit list in declaration order, so that a new capability is never offered by default. Screen unlock exists
/// only on the Mac (the Windows secure desktop refuses injected keys), a virtual game controller only on Windows with
/// ViGEmBus (`has_virtual_gamepad`, ignored on the Mac), file drop and drag-out only when file transfer is allowed.
/// Notifications are always listed: the setting is read when one is sent.
pub fn offered(platform: ServerPlatform, allows_file_transfer: bool, has_virtual_gamepad: bool) -> Vec<ServerCapability> {
    use ServerCapability::*;
    let mut list = vec![RemoteMenus, AppLaunch];
    if platform == ServerPlatform::MacOs {
        list.push(ScreenUnlock);
    }
    list.extend([TextCaret, Audio, Clipboard, Cursor, Displays]);
    if allows_file_transfer {
        list.extend([FileDrop, FileDragOut]);
    }
    list.extend([Screenshot, Notifications]);
    if platform == ServerPlatform::Windows && has_virtual_gamepad {
        list.push(VirtualGamepad);
    }
    list.extend([UiElements, ServerLogs, StreamActivity]);
    // Desktop widgets exist only on the Mac (Windows 11 keeps its widgets inside the Widgets board).
    if platform == ServerPlatform::MacOs {
        list.push(Widgets);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/capabilities.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 8);
        for case in cases {
            let platform: ServerPlatform = serde_json::from_value(case["platform"].clone()).unwrap();
            let list = offered(
                platform,
                case["allowsFileTransfer"].as_bool().unwrap(),
                case["hasVirtualGamepad"].as_bool().unwrap(),
            );
            let expected: Vec<ServerCapability> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(list, expected, "{case}");
        }
    }
}
