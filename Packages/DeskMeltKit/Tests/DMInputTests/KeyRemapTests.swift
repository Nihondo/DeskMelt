import Foundation
import Testing
@testable import DMInput

/// The cases of `Tests/Fixtures/key-remap/scenarios.json` are run by `dm-client-core/src/key_remap.rs` too: the same rules give
/// the same events on both sides.
@Suite struct KeyRemapTests {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Fixtures/key-remap/scenarios.json")

    private static let inputOnlyModifiers: [String: UInt64] = [
        "shift": ModifierKey.shiftMask, "control": ModifierKey.controlMask, "option": ModifierKey.optionMask,
        "command": ModifierKey.commandMask, "capsLock": ModifierKey.capsLockMask, "function": ModifierKey.functionMask,
        "numericPad": 0x0020_0000,
    ]

    private static func flags(_ names: Any?) -> UInt64 {
        ((names as? [String]) ?? []).reduce(0) { $0 | (inputOnlyModifiers[$1] ?? 0) }
    }

    private static func names(_ modifiers: UInt64) -> [String] {
        KeyRemap.modifierNames.filter { modifiers & $0.1 != 0 }.map(\.0)
    }

    /// The result in the fixture's words.
    private static func describe(_ result: KeyRemapped) -> [String: Any] {
        switch result {
        case .pass: return ["result": "pass"]
        case .suppress: return ["result": "suppress"]
        case .send(let events):
            let described: [[String: Any]] = events.map { event in
                guard case .key(let keyCode, let isDown, let isRepeat, let modifiers) = event else { return ["unexpected": true] }
                return ["key": Int(keyCode), "down": isDown, "repeat": isRepeat, "modifiers": names(modifiers)]
            }
            return ["result": "remap", "events": described]
        }
    }

    private static func canonical(_ value: [String: Any]) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    @Test func theScenariosSharedWithRustGiveTheSameResults() throws {
        let root = try #require(JSONSerialization.jsonObject(with: Data(contentsOf: Self.fixture)) as? [String: Any])
        let rulesData = try JSONSerialization.data(withJSONObject: try #require(root["rules"]))
        let set = KeyRemapSet(json: String(decoding: rulesData, as: UTF8.self))
        let cases = try #require(root["cases"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for scenario in cases {
            let name = try #require(scenario["name"] as? String)
            let platform: KeyRemapPlatform = (scenario["platform"] as? String) == "windows" ? .windowsServer : .macServer
            var remapper = KeyRemapper(rules: set.rules(for: platform))
            let steps = try #require(scenario["steps"] as? [[String: Any]])
            let expected = try #require(scenario["expected"] as? [[String: Any]])
            #expect(steps.count == expected.count, "\(name)")
            for (index, (step, want)) in zip(steps, expected).enumerated() {
                let got: [String: Any]
                if (step["releaseAll"] as? Bool) == true {
                    got = Self.describe(.send(remapper.releaseAll()))
                } else {
                    let result = remapper.apply(
                        identity: try #require(step["id"] as? Int),
                        keyCode: UInt16(try #require(step["key"] as? Int)),
                        kind: (step["tap"] as? Bool) == true ? .tap : .held,
                        isDown: try #require(step["down"] as? Bool),
                        isRepeat: (step["repeat"] as? Bool) ?? false,
                        modifiers: Self.flags(step["modifiers"]))
                    got = Self.describe(result)
                }
                #expect(Self.canonical(got) == Self.canonical(want), "\(name): step \(index)")
            }
        }
    }

    @Test func rulesThatCannotWorkAreDroppedOneByOne() {
        let set = KeyRemapSet(json: """
            {"macServer": [
              {"from": 55, "to": {"keyCode": 0, "modifiers": []}},
              {"from": 1, "to": {"keyCode": 57, "modifiers": []}},
              {"from": 2, "to": {"keyCode": 2, "modifiers": []}},
              {"from": 3, "to": {"keyCode": 4, "modifiers": ["command", "hyper"]}},
              {"from": 5},
              {"from": 6, "to": {"keyCode": 7, "modifiers": ["shift", "command"]}},
              {"from": 6, "to": {"keyCode": 8, "modifiers": []}}
            ]}
            """)
        #expect(set.macServer == [KeyRemapRule(from: 6, to: KeyChord(keyCode: 7, modifiers: ModifierKey.shiftMask | ModifierKey.commandMask))])
        #expect(set.windowsServer.isEmpty)
        #expect(KeyRemapSet(json: "not json") == KeyRemapSet())
    }

    @Test func theJSONThatIsWrittenIsReadBack() {
        let set = KeyRemapSet(
            macServer: [KeyRemapRule(from: 257, to: KeyChord(keyCode: 102))],
            windowsServer: [KeyRemapRule(from: 104, to: KeyChord(keyCode: 123, modifiers: ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask))])
        #expect(KeyRemapSet(json: set.json()) == set)
        #expect(set.json().contains("\"modifiers\":[\"control\",\"option\",\"command\"]"), "\(set.json())")
    }

    @Test func aChordKeepsOnlyTheModifiersARuleMayAdd() {
        #expect(KeyChord(keyCode: 1, modifiers: ModifierKey.capsLockMask | ModifierKey.functionMask | ModifierKey.shiftMask).modifiers == ModifierKey.shiftMask)
    }

    @Test func theKeyNamesAreThoseOfTheFixtureSharedWithRust() throws {
        let url = Self.fixture.deletingLastPathComponent().appending(path: "key-names.json")
        let root = try #require(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        for key in try #require(root["keys"] as? [[String: Any]]) {
            let code = UInt16(try #require(key["code"] as? Int))
            #expect(KeyRemap.keyName(code) == (key["name"] as? String), "code \(code)")
        }
        for chord in try #require(root["chords"] as? [[String: Any]]) {
            let modifiers = Self.flags(chord["modifiers"])
            let keyChord = KeyChord(keyCode: UInt16(try #require(chord["key"] as? Int)), modifiers: modifiers)
            #expect(KeyRemap.chordName(keyChord) == (chord["name"] as? String))
        }
    }

    @Test func aRuleIsAddedReplacedAndRemovedAndAnImpossibleOneIsRefused() {
        var set = KeyRemapSet()
        let added = set.add(KeyRemapRule(from: 104, to: KeyChord(keyCode: 256)), for: .windowsServer)
        let replaced = set.add(KeyRemapRule(from: 104, to: KeyChord(keyCode: 257, modifiers: ModifierKey.commandMask | ModifierKey.functionMask)), for: .windowsServer)
        #expect(added && replaced)
        #expect(set.windowsServer == [KeyRemapRule(from: 104, to: KeyChord(keyCode: 257, modifiers: ModifierKey.commandMask))])
        for refused in [KeyRemapRule(from: 55, to: KeyChord(keyCode: 1)), KeyRemapRule(from: 1, to: KeyChord(keyCode: 57)),
                        KeyRemapRule(from: 1, to: KeyChord(keyCode: 63)), KeyRemapRule(from: 3, to: KeyChord(keyCode: 3))] {
            let isAdded = set.add(refused, for: .macServer)
            #expect(!isAdded)
        }
        #expect(set.macServer.isEmpty)
        let removedFromMac = set.remove(from: 104, for: .macServer)
        let removedFromWindows = set.remove(from: 104, for: .windowsServer)
        #expect(!removedFromMac && removedFromWindows)
        #expect(set.windowsServer.isEmpty)
    }

    @Test func theTargetChoicesAreTheJISKeysAndF13ToF20() {
        #expect(KeyRemap.targetChoices.map { KeyRemap.keyName($0) }
                == ["英数", "かな", "変換", "無変換", "半角/全角", "カタカナひらがな", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20"])
    }
}
