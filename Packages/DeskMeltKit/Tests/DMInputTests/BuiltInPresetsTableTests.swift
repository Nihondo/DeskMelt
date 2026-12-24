import DMInput
import Foundation
import Testing

/// The built-in key palette presets and game controller profiles as a table (P-built-in-presets), written to
/// `Tests/Fixtures/client/built-in-presets.json` with `DM_UPDATE_FIXTURES=1`. Rust (`dm-client-core/src/key_palette.rs`
/// `KeyPalettePreset::built_ins`, `gamepad_keys.rs` `GamepadProfile::built_ins`) must give the same table: change the
/// Swift presets, rewrite the file, then make Rust pass.
@Suite struct BuiltInPresetsTableTests {
    static func entry(_ key: KeyPaletteKey) -> [String: Any] {
        var entry: [String: Any]
        switch key.kind {
        case .key(let keyCode, let modifiers): entry = ["key": Int(keyCode), "modifiers": Int(modifiers)]
        case .modifier(let modifier): entry = ["modifier": modifier.rawValue]
        case .text(let text): entry = ["text": text]
        case .mouse(let action): entry = ["mouse": action.rawValue]
        }
        if let title = key.title { entry["title"] = title }
        return entry
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        let presets = KeyPalettePreset.builtIns.map { preset -> [String: Any] in
            ["id": preset.id.uuidString, "name": preset.name, "keys": preset.keys.map(Self.entry)]
        }
        let profiles = GamepadProfile.builtIns.map { profile -> [String: Any] in
            ["id": profile.id.uuidString, "name": profile.name,
             "bindings": Dictionary(uniqueKeysWithValues: profile.bindings.map { ($0.key.rawValue, Self.entry($0.value)) })]
        }
        let data = try JSONSerialization.data(withJSONObject: ["keyPalettePresets": presets, "gamepadProfiles": profiles],
                                              options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/built-in-presets.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        #expect(stored == (try JSONSerialization.jsonObject(with: data) as? NSDictionary), "run with DM_UPDATE_FIXTURES=1 after changing the presets")
    }
}
