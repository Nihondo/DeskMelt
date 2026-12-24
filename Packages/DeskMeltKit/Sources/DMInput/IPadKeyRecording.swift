import Foundation

/// The iPad's hardware keys recorded on a device and replayed into `HardwareKeyRouter` (G-89 Phase 4,
/// `docs/plan/key-record-replay-20261212.md`): the same recording format as the Windows and Android clients'
/// (`dm_client_core::key_recording`), with the iPad's inputs (`HardwareKeyInput`) and what the router did with each (`Did`).
/// The recordings are `Tests/Fixtures/input/key-recordings/ipad/*.json`; the app's Debug build writes `Line`s while a test's
/// trigger file asks for it (`KeyRecordingTrigger`).
public enum IPadKeyRecording {
    /// The recording format this code reads.
    public static let format = 1

    /// What decides what the router does: the settings and what the keys had shown when the line was written.
    public struct Context: Codable, Equatable, Sendable {
        /// The server's platform (`ServerPlatform`'s raw value: `macOS` or `windows`).
        public var server: String
        /// The keyboard layout setting (`KeyboardLayout`'s raw value).
        public var keyboardLayout: String
        /// What "Identify Keyboard" found, as a keyboard type.
        public var identified: UInt32?
        /// What the keys had shown; the keys after the line add to it, in the replay too.
        public var evidence: Evidence
        /// The keyboard type the layout gives (what the stage tells a Mac server).
        public var keyboardType: UInt32?
        /// The modifiers the key palette holds locked, as event flags.
        public var lockedModifiers: UInt64
        /// The user's key remapping rules for this server's platform, as `key_remap.json` writes one platform's.
        public var remapRules: [Rule]

        public init(server: String, keyboardLayout: KeyboardLayout, identified: UInt32?, evidence: KeyboardEvidence,
                    keyboardType: UInt32?, lockedModifiers: UInt64, remapRules: [KeyRemapRule]) {
            self.server = server
            self.keyboardLayout = keyboardLayout.rawValue
            self.identified = identified
            self.evidence = Evidence(evidence)
            self.keyboardType = keyboardType
            self.lockedModifiers = lockedModifiers
            self.remapRules = remapRules.map(Rule.init)
        }

        private enum CodingKeys: String, CodingKey {
            case server, keyboardLayout, identified, evidence, keyboardType, lockedModifiers, remapRules
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            server = try container.decode(String.self, forKey: .server)
            keyboardLayout = try container.decode(String.self, forKey: .keyboardLayout)
            identified = try container.decodeIfPresent(UInt32.self, forKey: .identified)
            evidence = try container.decodeIfPresent(Evidence.self, forKey: .evidence) ?? Evidence(KeyboardEvidence())
            keyboardType = try container.decodeIfPresent(UInt32.self, forKey: .keyboardType)
            lockedModifiers = try container.decodeIfPresent(UInt64.self, forKey: .lockedModifiers) ?? 0
            remapRules = try container.decodeIfPresent([Rule].self, forKey: .remapRules) ?? []
        }

        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(server, forKey: .server)
            try container.encode(keyboardLayout, forKey: .keyboardLayout)
            try container.encodeIfPresent(identified, forKey: .identified)
            try container.encode(evidence, forKey: .evidence)
            try container.encodeIfPresent(keyboardType, forKey: .keyboardType)
            if lockedModifiers != 0 { try container.encode(lockedModifiers, forKey: .lockedModifiers) }
            if !remapRules.isEmpty { try container.encode(remapRules, forKey: .remapRules) }
        }

        /// The layout setting; an unknown name is refused.
        public func layout() throws -> KeyboardLayout {
            guard let layout = KeyboardLayout(rawValue: keyboardLayout) else { throw RecordingError("unknown keyboard layout \(keyboardLayout)") }
            return layout
        }

        /// The rules; one that cannot be read is refused.
        public func rules() throws -> [KeyRemapRule] {
            try remapRules.map { try $0.rule() }
        }
    }

    /// `KeyboardEvidence` as a recording writes it.
    public struct Evidence: Codable, Equatable, Sendable {
        public var japaneseKeySeen: Bool
        public var inferredType: UInt32?

        public init(_ evidence: KeyboardEvidence) {
            japaneseKeySeen = evidence.japaneseKeySeen
            inferredType = evidence.inferredType
        }

        public var keyboardEvidence: KeyboardEvidence {
            KeyboardEvidence(japaneseKeySeen: japaneseKeySeen, inferredType: inferredType)
        }
    }

    /// One rule as `key_remap.json` writes it: `{"from": 257, "to": {"keyCode": 102, "modifiers": ["command"]}}`.
    public struct Rule: Codable, Equatable, Sendable {
        public struct Target: Codable, Equatable, Sendable {
            public var keyCode: UInt16
            public var modifiers: [String]
        }

        public var from: UInt16
        public var to: Target

        init(_ rule: KeyRemapRule) {
            from = rule.from
            to = Target(keyCode: rule.to.keyCode, modifiers: KeyRemap.modifierNames.filter { rule.to.modifiers & $0.1 != 0 }.map(\.0))
        }

        func rule() throws -> KeyRemapRule {
            var modifiers: UInt64 = 0
            for name in to.modifiers {
                guard let known = KeyRemap.modifierNames.first(where: { $0.0 == name }) else { throw RecordingError("unknown modifier \(name)") }
                modifiers |= known.1
            }
            return KeyRemapRule(from: from, to: KeyChord(keyCode: to.keyCode, modifiers: modifiers))
        }
    }

    /// What the router did with one input: whether it took the key, and what it sent.
    public struct Did: Codable, Equatable, Sendable {
        public var handled: Bool
        public var out: [InputEvent]

        public init(handled: Bool, out: [InputEvent]) {
            self.handled = handled
            self.out = out
        }

        public init(_ outcome: HardwareKeyRouter.Outcome) {
            self.init(handled: outcome.handled, out: outcome.events)
        }
    }

    /// One line of the recorder (`key-record.jsonl`). `time` is ms of the uptime clock (`UIPress.timestamp`). A context line comes
    /// before the first input of a recording and before any input whose context changed.
    public enum Line: Equatable, Sendable {
        case context(time: Int64, Context)
        case event(time: Int64, HardwareKeyInput, Did)

        /// The line as the recorder writes it (no line break).
        public func text() -> String {
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
            let data: Data?
            switch self {
            case .context(let time, let context):
                data = try? encoder.encode(ContextLine(kind: "context", time: time, context: context))
            case .event(let time, let input, let did):
                data = try? encoder.encode(EventLine(kind: "event", time: time, input: input, did: did))
            }
            return data.map { String(decoding: $0, as: UTF8.self) } ?? ""
        }

        private struct ContextLine: Encodable {
            var kind: String
            var time: Int64
            var context: Context
        }

        private struct EventLine: Encodable {
            var kind: String
            var time: Int64
            var input: HardwareKeyInput
            var did: Did

            enum CodingKeys: String, CodingKey {
                case kind, time, input = "in", did
            }
        }
    }

    /// One recorded row.
    public struct Recording: Decodable, Sendable {
        public var format: Int
        public var client: String
        public var row: String
        public var knownDefect: String?
        public var context: Context
        public var events: [Event]
        public var observed: Observed?
    }

    /// One input, `t` seconds after the recording's first.
    public struct Event: Decodable, Sendable {
        public var t: Double
        public var input: HardwareKeyInput
        public var did: Did?

        enum CodingKeys: String, CodingKey {
            case t, input = "in", did
        }
    }

    /// What the server's Key Probe saw of the whole recording (`dm_client_core::key_recording::Observed`).
    public struct Observed: Decodable, Sendable {
        public struct Press: Decodable, Equatable, Sendable {
            public var keyCode: Int
            public var mods: [String]
        }

        public var by: String
        public var presses: [String: Int]
        public var repeats: [String: Int]?
        public var sequence: [Press]?
        public var serverTranslates: [String: Int]?
    }

    public struct RecordingError: Error, CustomStringConvertible {
        public var description: String
        init(_ description: String) { self.description = description }
    }

    /// Reads a recording, refusing another format or client and events out of time order.
    public static func read(_ data: Data) throws -> Recording {
        let recording = try JSONDecoder().decode(Recording.self, from: data)
        guard recording.format == format else { throw RecordingError("format \(recording.format) is not \(format)") }
        guard recording.client == "ipad" else { throw RecordingError("client \(recording.client) is not ipad") }
        guard zip(recording.events, recording.events.dropFirst()).allSatisfy({ $0.t <= $1.t }) else {
            throw RecordingError("the events are not in time order")
        }
        return recording
    }

    /// Feeds the recording's inputs to a router made from its context, as `HardwareKeyboard` does: what it did with each.
    @MainActor
    public static func replay(_ recording: Recording) throws -> [Did] {
        let context = recording.context
        let layout = try context.layout()
        let rules = try context.rules()
        let router = HardwareKeyRouter()
        router.layoutDetector = KeyboardLayoutDetector(evidence: context.evidence.keyboardEvidence)
        router.keyboardLayout = { layout }
        router.keyboardIdentified = { context.identified }
        router.remapRules = { rules }
        router.paletteModifiersForPress = { context.lockedModifiers }
        router.heldPaletteModifiers = { context.lockedModifiers }
        return recording.events.map { Did(router.handle($0.input)) }
    }

    /// Every difference between the replay and the device (`did` of each input, and for a Mac server what its Key Probe saw), or
    /// nothing when the replay gives what the device gave.
    @MainActor
    public static func check(_ recording: Recording) throws -> [String] {
        let replayed = try replay(recording)
        var differences: [String] = []
        for (index, (event, replay)) in zip(recording.events, replayed).enumerated() {
            if let did = event.did, did != replay {
                differences.append("event \(index) (t=\(event.t), \(event.input)): the device did \(did), the replay \(replay)")
            }
        }
        if let observed = recording.observed {
            differences += observedDifferences(server: recording.context.server, observed: observed, sent: replayed.flatMap(\.out))
        }
        return differences
    }

    /// How what the replay sends differs from what a Mac server's Key Probe saw (a Windows server types by scan code, so its probe's
    /// virtual keys come from the Windows layout: such a recording is compared with the server itself, `key_replay_server.py`).
    public static func observedDifferences(server: String, observed: Observed, sent: [InputEvent]) -> [String] {
        guard server == "macOS" else { return [] }
        let translates = observed.serverTranslates ?? [:]
        var presses: [String: Int] = [:]
        var repeats: [String: Int] = [:]
        var sequence: [Observed.Press] = []
        for event in sent {
            guard case .key(let keyCode, true, let isRepeat, let modifiers) = event else { continue }
            let code = translates[String(keyCode)] ?? Int(keyCode)
            if isRepeat {
                repeats[String(code), default: 0] += 1
            } else {
                presses[String(code), default: 0] += 1
                sequence.append(Observed.Press(keyCode: code, mods: modifierNames(modifiers)))
            }
        }
        var differences: [String] = []
        if presses != observed.presses || repeats != (observed.repeats ?? [:]) {
            differences.append("\(observed.by) saw presses \(observed.presses) and repeats \(observed.repeats ?? [:]); "
                               + "the replay sends presses \(presses) and repeats \(repeats)")
        }
        if let seen = observed.sequence, seen != sequence {
            differences.append("\(observed.by) saw the presses \(seen); the replay sends \(sequence)")
        }
        return differences
    }

    /// The modifiers among shift, ctrl, alt and meta (⌘), in that order, as the Key Probe names them (fn is not compared: a Mac adds
    /// it to arrows and function keys itself).
    static func modifierNames(_ modifiers: UInt64) -> [String] {
        [(ModifierKey.shiftMask, "shift"), (ModifierKey.controlMask, "ctrl"), (ModifierKey.optionMask, "alt"), (ModifierKey.commandMask, "meta")]
            .filter { modifiers & $0.0 != 0 }.map(\.1)
    }
}
