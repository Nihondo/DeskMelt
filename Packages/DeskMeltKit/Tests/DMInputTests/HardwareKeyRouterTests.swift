import DMInput
import Foundation
import Testing

/// G-89 Phase 4: the iPad's hardware key decisions as values (`HardwareKeyRouter`), their recordings and the trigger rule shared
/// with Rust (P-key-recording-trigger).
@MainActor
@Suite struct HardwareKeyRouterTests {
    private static let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Fixtures/input")

    // MARK: The trigger (shared with Rust)

    private static func triggerFixture() throws -> [String: Any] {
        let data = try Data(contentsOf: fixtures.appending(path: "key-recording-trigger.json"))
        return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func theTriggerEndsSharedWithRust() throws {
        let fixture = try Self.triggerFixture()
        #expect((fixture["longestSeconds"] as? NSNumber)?.doubleValue == KeyRecordingTrigger.longest)
        let cases = try #require(fixture["until"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for entry in cases {
            let now = try #require((entry["now"] as? NSNumber)?.doubleValue)
            let expected = (entry["expected"] as? NSNumber)?.doubleValue
            let trigger = try #require(entry["trigger"] as? String)
            #expect(KeyRecordingTrigger.recordingUntil(trigger: trigger, now: now) == expected, "\(entry["name"] ?? "")")
        }
    }

    @Test func theTriggerReadingsSharedWithRust() throws {
        let cases = try #require(try Self.triggerFixture()["readings"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for entry in cases {
            var state = KeyRecordingTrigger.State()
            let steps = try #require(entry["steps"] as? [[String: Any]])
            for (index, step) in steps.enumerated() {
                let now = try #require((step["now"] as? NSNumber)?.doubleValue)
                let expected: KeyRecordingTrigger.Change = switch step["change"] as? String {
                case "started": .started
                case "stopped": .stopped
                default: .same
                }
                let name = "\(entry["name"] ?? "") step \(index)"
                #expect(state.read(step["trigger"] as? String, now: now) == expected, "\(name)")
                #expect(state.isRecording(now: now) == (step["recording"] as? Bool), "\(name)")
            }
        }
    }

    // MARK: The router

    private static let command = 1 << 20
    private static let control = 1 << 18
    private static let option = 1 << 19

    private func router(layout: KeyboardLayout = .automatic, rules: [KeyRemapRule] = []) -> HardwareKeyRouter {
        let router = HardwareKeyRouter()
        router.layoutDetector = KeyboardLayoutDetector()
        router.keyboardLayout = { layout }
        router.remapRules = { rules }
        return router
    }

    @Test func aLetterIsSentAndRepeatsUntilItGoesUp() {
        let router = router()
        let down = router.began(usage: 0x04, characters: "a", modifierFlags: Self.command)
        #expect(down == .init(handled: true, events: [.key(keyCode: 0x00, isDown: true, isRepeat: false, modifiers: UInt64(Self.command))],
                              chord: UInt64(Self.command), repeatChange: .start))
        #expect(router.repeatTick() == .key(keyCode: 0x00, isDown: true, isRepeat: true, modifiers: UInt64(Self.command)))
        let up = router.ended(usage: 0x04, modifierFlags: 0)
        #expect(up == .init(handled: true, events: [.key(keyCode: 0x00, isDown: false, isRepeat: false, modifiers: 0)], repeatChange: .stop))
        #expect(router.repeatTick() == nil)
        #expect(router.ended(usage: 0x04, modifierFlags: 0) == .unhandled, "a key that is not down is not released twice")
    }

    @Test func aModifierKeyIsAFlagsChangeAndCapsLockReportsItsState() {
        let router = router()
        let shift = 1 << 17
        #expect(router.began(usage: 0xE1, characters: nil, modifierFlags: 0).events == [.flagsChanged(keyCode: 0x38, modifiers: UInt64(shift))])
        #expect(router.ended(usage: 0xE1, modifierFlags: shift).events == [.flagsChanged(keyCode: 0x38, modifiers: 0)])
        #expect(router.began(usage: 0x39, characters: nil, modifierFlags: 1 << 16).events == [.flagsChanged(keyCode: 0x39, modifiers: 1 << 16)])
        #expect(router.ended(usage: 0x39, modifierFlags: 1 << 16) == .init(handled: true), "Caps Lock's release sends nothing")
    }

    @Test func aControlOptionCommandChordStaysOnTheDeviceAndAKeyWithoutACodeToo() {
        let router = router()
        #expect(router.began(usage: 0x04, characters: "a", modifierFlags: Self.control | Self.option | Self.command) == .unhandled)
        #expect(!router.canForward(usage: 0x04, characters: "a", modifierFlags: Self.control | Self.option | Self.command))
        #expect(router.began(usage: 0xFF, characters: nil, modifierFlags: 0) == .unhandled)
    }

    @Test func theGraveAccentIsHankakuZenkakuOnceAJapaneseKeyWasSeenAndIsReleasedAsPressed() {
        let router = router()
        _ = router.began(usage: 0x35, characters: "`", modifierFlags: 0)
        _ = router.began(usage: 0x8A, characters: nil, modifierFlags: 0)       // 変換: a Japanese keyboard
        #expect(router.ended(usage: 0x35, modifierFlags: 0).events == [.key(keyCode: 0x32, isDown: false, isRepeat: false, modifiers: 0)],
                "released as the grave accent it was pressed as")
        let toggle = router.began(usage: 0x35, characters: nil, modifierFlags: 0)
        #expect(toggle.events == [.key(keyCode: JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false, modifiers: 0)])
        #expect(toggle.repeatChange == .none, "半角/全角 does not repeat")
    }

    @Test func aRuleSendsItsTargetAndRepeatsAsIt() {
        let router = router(rules: [KeyRemapRule(from: 0x00, to: KeyChord(keyCode: 0x0B))])
        let down = router.began(usage: 0x04, characters: "a", modifierFlags: 0)
        #expect(down.events == [.key(keyCode: 0x0B, isDown: true, isRepeat: false, modifiers: 0)])
        #expect(down.repeatChange == .start)
        #expect(router.repeatTick() == .key(keyCode: 0x0B, isDown: true, isRepeat: true, modifiers: 0))
        let up = router.ended(usage: 0x04, modifierFlags: 0)
        #expect(up.events == [.key(keyCode: 0x0B, isDown: false, isRepeat: false, modifiers: 0)])
        #expect(up.repeatChange == .stop)
    }

    @Test func releaseAllLetsGoOfEveryKeyInKeyCodeOrder() {
        let router = router()
        _ = router.began(usage: 0x05, characters: "b", modifierFlags: 0)     // 0x0B
        _ = router.began(usage: 0x04, characters: "a", modifierFlags: 0)     // 0x00
        #expect(router.releaseAll() == [.key(keyCode: 0x00, isDown: false, isRepeat: false, modifiers: 0),
                                        .key(keyCode: 0x0B, isDown: false, isRepeat: false, modifiers: 0)])
        #expect(router.repeatTick() == nil)
    }

    @Test func theKeyPalettesModifiersGoOnThePressAndItsRepeats() {
        let router = router()
        router.paletteModifiersForPress = { UInt64(1 << 17) }
        router.heldPaletteModifiers = { 0 }
        #expect(router.began(usage: 0x04, characters: "a", modifierFlags: 0).events
                == [.key(keyCode: 0x00, isDown: true, isRepeat: false, modifiers: 1 << 17)])
        #expect(router.repeatTick() == .key(keyCode: 0x00, isDown: true, isRepeat: true, modifiers: 1 << 17))
        #expect(router.ended(usage: 0x04, modifierFlags: 0).events == [.key(keyCode: 0x00, isDown: false, isRepeat: false, modifiers: 0)])
    }

    // MARK: Recordings

    @Test func recorderLinesAreOneLineOfJSONEach() throws {
        let context = IPadKeyRecording.Context(
            server: "macOS", keyboardLayout: .automatic, identified: nil, evidence: KeyboardEvidence(japaneseKeySeen: true),
            keyboardType: 42, lockedModifiers: 0, remapRules: [KeyRemapRule(from: 0x101, to: KeyChord(keyCode: 0x66, modifiers: 1 << 20))])
        let contextLine = IPadKeyRecording.Line.context(time: 7, context).text()
        #expect(contextLine == #"{"context":{"evidence":{"japaneseKeySeen":true},"keyboardLayout":"automatic","keyboardType":42,"#
                + #""remapRules":[{"from":257,"to":{"keyCode":102,"modifiers":["command"]}}],"server":"macOS"},"kind":"context","time":7}"#)
        let event = IPadKeyRecording.Line.event(
            time: 9, HardwareKeyInput(phase: .began, usage: 0x04, characters: "a", modifierFlags: 0),
            IPadKeyRecording.Did(handled: true, out: [.key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0)])).text()
        #expect(event == #"{"did":{"handled":true,"out":[{"key":{"isDown":true,"isRepeat":false,"keyCode":0,"modifiers":0}}]},"#
                + #""in":{"characters":"a","modifierFlags":0,"phase":"began","usage":4},"kind":"event","time":9}"#)
        #expect(!contextLine.contains("\n") && !event.contains("\n"))
        let decoded = try JSONDecoder().decode(IPadKeyRecording.Context.self, from: Data(#"{"server":"macOS","keyboardLayout":"jis"}"#.utf8))
        #expect(try decoded.layout() == .jis && decoded.lockedModifiers == 0 && decoded.remapRules.isEmpty)
    }

    private static func recording(_ events: String, observed: String = "") -> Data {
        Data(("""
        {"format": 1, "client": "ipad", "row": "test", "machine": "test", "os": "test", "keyboard": "test", "recordedAt": "2026-12-12",
         "source": "test", "context": {"server": "macOS", "keyboardLayout": "automatic"}, "events": [\(events)]\(observed)}
        """).utf8)
    }

    @Test func aReplayThatDiffersFromTheDeviceIsCaught() throws {
        let press = #"{"t": 0, "in": {"phase": "began", "usage": 4, "characters": "a", "modifierFlags": 0}, "#
        let sent = #"{"key": {"keyCode": 0, "isDown": true, "isRepeat": false, "modifiers": 0}}"#
        let same = try IPadKeyRecording.read(Self.recording(press + #""did": {"handled": true, "out": [\#(sent)]}}"#,
                                                            observed: #", "observed": {"by": "test", "presses": {"0": 1}}"#))
        #expect(try IPadKeyRecording.check(same).isEmpty)
        let other = try IPadKeyRecording.read(Self.recording(press + #""did": {"handled": false, "out": []}}"#,
                                                             observed: #", "observed": {"by": "test", "presses": {"11": 1}}"#))
        #expect(try IPadKeyRecording.check(other).count == 2)
        #expect(throws: IPadKeyRecording.RecordingError.self) {
            try IPadKeyRecording.read(Data(String(decoding: Self.recording(""), as: UTF8.self).replacing(#""ipad""#, with: #""android""#).utf8))
        }
    }

    /// Every recording made on an iPad (`Fixtures/input/key-recordings/ipad`) replays as the device did.
    @Test func everyIPadRecordingReplaysAsTheDeviceDid() throws {
        let directory = Self.fixtures.appending(path: "key-recordings/ipad")
        let files = ((try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? [])
            .filter { $0.pathExtension == "json" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
        #expect(!files.isEmpty, "no recording to replay")
        var failures: [String] = []
        for file in files {
            let recording = try IPadKeyRecording.read(Data(contentsOf: file))
            #expect(recording.observed != nil || recording.events.contains { $0.did != nil }, "\(file.lastPathComponent): nothing to compare")
            let differences = try IPadKeyRecording.check(recording)
            if !differences.isEmpty {
                failures.append("\(file.lastPathComponent):\n  " + differences.joined(separator: "\n  "))
            }
        }
        #expect(failures.isEmpty, "\(failures.count) of \(files.count) recordings differ:\n\(failures.joined(separator: "\n"))")
    }
}
