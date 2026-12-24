import Foundation

// parity: P-key-remap
/// Key remapping (G-64 / I-44 / A-44 / W-87, the plan in `docs/plan/local-ime-key-remap-20261122.md`): the user turns a key of
/// the physical keyboard into another key, or a key with modifiers, for the servers of one platform (a Mac's かな key is 変換
/// for a Windows server, say).
///
/// A rule is `from → to`, in the wire's key codes (Mac virtual key codes, and DeskMelt's 0x100–0x103 for the JIS keys a Mac
/// has none for), which every client's own table produces from its physical keys: one rule means the same on all four
/// clients. This file and `dm-client-core/src/key_remap.rs` read the same JSON and run the same cases
/// (`Tests/Fixtures/key-remap/scenarios.json`).
///
/// The remapper stands right after a client has found a key's wire code and before it decides who gets the key (the local
/// input method, the system's shortcuts, DeskMelt's own). A press of a key with a rule is sent as the rule's `to`; the rule is
/// not applied to the result of another rule. What the press was sent as is remembered until its release, so that a change of
/// the rules, or of the modifiers, in between does not leave a key down. Several physical keys can have the same target, and a
/// key without a rule can be that target too: the target goes down with its first holder and up with its last.
///
/// Not remapped: the modifier keys, Caps Lock (a state, not a key: out of scope, user decision 2026-11-23) and the Globe key,
/// as a source or as a target. A rule that cannot work is dropped when the rules are read, one by one.
public enum KeyRemap {
    /// The modifiers a rule may add (`shift`, `control`, `option`, `command`); every other bit (Fn, the numeric pad, Caps Lock)
    /// is dropped.
    public static let ruleModifiers: UInt64 = ModifierKey.shiftMask | ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask

    static let modifierNames: [(String, UInt64)] = [
        ("shift", ModifierKey.shiftMask), ("control", ModifierKey.controlMask),
        ("option", ModifierKey.optionMask), ("command", ModifierKey.commandMask),
    ]

    /// The keys the key mapping screen offers as targets, for the keys a physical keyboard may not have: the JIS keys and
    /// F13…F20.
    public static let targetChoices: [UInt16] = [
        JISKeyCode.eisu, JISKeyCode.kana, JISKeyCode.henkan, JISKeyCode.muhenkan, JISKeyCode.inputMethodToggle,
        JISKeyCode.katakanaHiragana, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ]

    /// The modifier keys, Caps Lock and the Fn / Globe key: neither a source nor a target.
    public static func isUnremappable(_ keyCode: UInt16) -> Bool {
        ModifierKey.mask(forKeyCode: keyCode) != nil
    }
}

/// A key and the modifiers pressed with it.
public struct KeyChord: Equatable, Sendable {
    public var keyCode: UInt16
    /// Only the bits of `KeyRemap.ruleModifiers`.
    public var modifiers: UInt64

    public init(keyCode: UInt16, modifiers: UInt64 = 0) {
        self.keyCode = keyCode
        self.modifiers = modifiers & KeyRemap.ruleModifiers
    }
}

/// One rule: the key `from`, sent as `to`.
public struct KeyRemapRule: Equatable, Sendable {
    public var from: UInt16
    public var to: KeyChord

    public init(from: UInt16, to: KeyChord) {
        self.from = from
        self.to = to
    }
}

/// The platform of the servers a set of rules is for.
public enum KeyRemapPlatform: Sendable {
    case macServer
    case windowsServer
}

/// The rules of both kinds of servers.
public struct KeyRemapSet: Equatable, Sendable {
    public var macServer: [KeyRemapRule]
    public var windowsServer: [KeyRemapRule]

    public init(macServer: [KeyRemapRule] = [], windowsServer: [KeyRemapRule] = []) {
        self.macServer = macServer
        self.windowsServer = windowsServer
    }

    /// The rules for the servers of a platform.
    public func rules(for platform: KeyRemapPlatform) -> [KeyRemapRule] {
        platform == .macServer ? macServer : windowsServer
    }

    /// Adds a rule for the servers of a platform, replacing the one the key has. False (nothing changes) for a rule that cannot
    /// work: a modifier key, Caps Lock or the Fn key as the source or the target, or a key sent as itself.
    @discardableResult
    public mutating func add(_ rule: KeyRemapRule, for platform: KeyRemapPlatform) -> Bool {
        guard !KeyRemap.isUnremappable(rule.from), !KeyRemap.isUnremappable(rule.to.keyCode), rule.to.keyCode != rule.from else { return false }
        var rules = self.rules(for: platform)
        if let index = rules.firstIndex(where: { $0.from == rule.from }) { rules[index] = rule } else { rules.append(rule) }
        set(rules, for: platform)
        return true
    }

    /// Removes the rule of a key. False when it had none.
    @discardableResult
    public mutating func remove(from keyCode: UInt16, for platform: KeyRemapPlatform) -> Bool {
        var rules = self.rules(for: platform)
        let before = rules.count
        rules.removeAll { $0.from == keyCode }
        set(rules, for: platform)
        return rules.count != before
    }

    private mutating func set(_ rules: [KeyRemapRule], for platform: KeyRemapPlatform) {
        if platform == .macServer { macServer = rules } else { windowsServer = rules }
    }

    /// Reads the rules (`{"macServer": [...], "windowsServer": [...]}`; a rule is `{"from": 257, "to": {"keyCode": 102,
    /// "modifiers": ["command"]}}`). A rule that cannot work (an unremappable key, an unknown modifier name, a missing field, a
    /// second rule for a key) is dropped and the others are kept; text that is not JSON gives no rules.
    public init(json: String) {
        guard let data = json.data(using: .utf8), let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            self.init()
            return
        }
        self.init(macServer: Self.readRules(root["macServer"]), windowsServer: Self.readRules(root["windowsServer"]))
    }

    /// The JSON that `init(json:)` reads.
    public func json() -> String {
        func write(_ rules: [KeyRemapRule]) -> [[String: Any]] {
            rules.map { rule in
                let names = KeyRemap.modifierNames.filter { rule.to.modifiers & $0.1 != 0 }.map(\.0)
                return ["from": Int(rule.from), "to": ["keyCode": Int(rule.to.keyCode), "modifiers": names] as [String: Any]]
            }
        }
        let root: [String: Any] = ["macServer": write(macServer), "windowsServer": write(windowsServer)]
        let data = (try? JSONSerialization.data(withJSONObject: root, options: [.sortedKeys])) ?? Data("{}".utf8)
        return String(decoding: data, as: UTF8.self)
    }

    private static func readRules(_ value: Any?) -> [KeyRemapRule] {
        guard let items = value as? [Any] else { return [] }
        var rules: [KeyRemapRule] = []
        for item in items {
            guard let rule = readRule(item), !rules.contains(where: { $0.from == rule.from }) else { continue }
            rules.append(rule)
        }
        return rules
    }

    private static func readRule(_ item: Any) -> KeyRemapRule? {
        guard let object = item as? [String: Any], let from = object["from"] as? Int, let fromCode = UInt16(exactly: from),
              let to = object["to"] as? [String: Any], let key = to["keyCode"] as? Int, let keyCode = UInt16(exactly: key),
              !KeyRemap.isUnremappable(fromCode), !KeyRemap.isUnremappable(keyCode), keyCode != fromCode else { return nil }
        var modifiers: UInt64 = 0
        for name in (to["modifiers"] as? [Any]) ?? [] {
            guard let name = name as? String, let known = KeyRemap.modifierNames.first(where: { $0.0 == name }) else { return nil }
            modifiers |= known.1
        }
        return KeyRemapRule(from: fromCode, to: KeyChord(keyCode: keyCode, modifiers: modifiers))
    }
}

/// How the key of a source behaves: a key that is held, or one whose own events say only that it was pressed (半角/全角, and
/// the Windows keyboard's ひらがな and 英数, whose release Windows never reports): one press and release of the target each time
/// it is pressed, and its repeats and release are nothing.
public enum KeyRemapSourceKind: Sendable {
    case held
    case tap
}

/// What the client does with an event of a physical key after `KeyRemapper.apply`.
public enum KeyRemapped: Equatable, Sendable {
    /// The key has no rule: the client goes on as it would without remapping.
    case pass
    /// The key has no rule but its target is held by a rule: the client sends nothing for the key now.
    case suppress
    /// Send these events instead of the key's own (possibly none: the target is held by another key).
    case send([InputEvent])
}

/// Applies the rules of one platform to the keys, and remembers what is held. The client uses it on one queue or thread.
public struct KeyRemapper: Sendable {
    private var rules: [UInt16: KeyChord] = [:]
    /// The keys held as the target of a rule, by the physical key's identity; the modifiers are those of the press, which its
    /// repeats and release carry too.
    private var held: [Int: (target: UInt16, modifiers: UInt64)] = [:]
    /// The keys without a rule that are down, by identity: they count as holders of their own key.
    private var natural: [Int: UInt16] = [:]
    /// Who holds each key on the server: the identities of the physical keys.
    private var holders: [UInt16: Set<Int>] = [:]
    /// Who sent each held key down: the up is sent by the same side, or by this remapper when that one cannot.
    private var downBy: [UInt16: DownBy] = [:]

    /// Who sent a key down on the server.
    private enum DownBy {
        /// A rule's key did (this remapper), with the modifiers of the press.
        case remapper(UInt64)
        /// The client did, for the physical key with this identity (a key without a rule, passed on), with the modifiers of the press.
        case client(identity: Int, UInt64)

        var modifiers: UInt64 {
            switch self {
            case .remapper(let modifiers), .client(_, let modifiers): modifiers
            }
        }
    }

    public init(rules: [KeyRemapRule] = []) {
        setRules(rules)
    }

    /// Takes other rules (another server's platform, or the user's change). What is held stays as it was sent.
    public mutating func setRules(_ rules: [KeyRemapRule]) {
        self.rules = Dictionary(rules.map { ($0.from, $0.to) }, uniquingKeysWith: { first, _ in first })
    }

    /// Whether the key has a rule.
    public func hasRule(_ keyCode: UInt16) -> Bool { rules[keyCode] != nil }

    /// Whether the physical key is recorded as down (a client that cannot tell a repeat from a press asks).
    public func isTracking(identity: Int) -> Bool { held[identity] != nil || natural[identity] != nil }

    /// What to do with an event of a physical key. `identity` tells a key from another (a key code, or whatever the client
    /// tells keys apart by); `keyCode` is its wire code; `modifiers` the `CGEventFlags` held with it.
    public mutating func apply(identity: Int, keyCode: UInt16, kind: KeyRemapSourceKind = .held, isDown: Bool, isRepeat: Bool,
                               modifiers: UInt64) -> KeyRemapped {
        // A new press of a key that is recorded as down (its release was lost) starts afresh: what it held is let go.
        var staleRelease: [InputEvent] = []
        if isDown && !isRepeat {
            if let heldKey = held.removeValue(forKey: identity) {
                staleRelease = releaseHolder(identity: identity, target: heldKey.target)
            } else if let target = natural.removeValue(forKey: identity) {
                forgetNaturalHolder(identity: identity, target: target)
            }
        }
        let result = applyRecorded(identity: identity, keyCode: keyCode, kind: kind, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers)
        if staleRelease.isEmpty { return result }
        if case .send(let events) = result { return .send(staleRelease + events) }
        return .send(staleRelease)
    }

    /// A key without a rule is no longer down: it stops holding its key (the client keeps track of its own press).
    private mutating func forgetNaturalHolder(identity: Int, target: UInt16) {
        guard var keyHolders = holders[target] else { return }
        keyHolders.remove(identity)
        if keyHolders.isEmpty {
            holders[target] = nil
            if case .client(let sender, _)? = downBy[target], sender == identity { downBy[target] = nil }
        } else {
            holders[target] = keyHolders
        }
    }

    private mutating func applyRecorded(identity: Int, keyCode: UInt16, kind: KeyRemapSourceKind, isDown: Bool, isRepeat: Bool,
                                        modifiers: UInt64) -> KeyRemapped {
        // A key that went down as a rule's source keeps the rule it went down with.
        if let heldKey = held[identity] {
            if isDown {
                return .send(isRepeat ? [Self.keyEvent(heldKey.target, isDown: true, isRepeat: true, heldKey.modifiers)] : [])
            }
            held[identity] = nil
            return .send(releaseHolder(identity: identity, target: heldKey.target))
        }
        if let target = natural[identity] {
            return applyNatural(identity: identity, keyCode: target, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers)
        }
        // A tap source: the press is one press and release of the target; its repeats and its release are nothing.
        if kind == .tap, let chord = rules[keyCode] {
            if !isDown || isRepeat { return .send([]) }
            // The target goes down with its first holder and up with its last: another key that holds it keeps it down, and a
            // tap would let it go (R1 of the review of 2026-11-24).
            if !(holders[chord.keyCode]?.isEmpty ?? true) { return .send([]) }
            let flags = (modifiers & KeyRemap.ruleModifiers) | chord.modifiers
            return .send([Self.keyEvent(chord.keyCode, isDown: true, isRepeat: false, flags),
                          Self.keyEvent(chord.keyCode, isDown: false, isRepeat: false, flags)])
        }
        if !isDown { return .pass }
        // A tap source without a rule is no key that is held (its release may never come): the client goes on as before.
        if kind == .tap && rules[keyCode] == nil { return .pass }
        guard let chord = rules[keyCode] else {
            return applyNatural(identity: identity, keyCode: keyCode, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers)
        }
        if isRepeat { return .send([]) }
        let flags = (modifiers & KeyRemap.ruleModifiers) | chord.modifiers
        held[identity] = (chord.keyCode, flags)
        let wasUp = holders[chord.keyCode, default: []].isEmpty
        holders[chord.keyCode, default: []].insert(identity)
        guard wasUp else { return .send([]) }
        downBy[chord.keyCode] = .remapper(flags)
        return .send([Self.keyEvent(chord.keyCode, isDown: true, isRepeat: false, flags)])
    }

    /// A key without a rule: it joins the holders of its own key.
    private mutating func applyNatural(identity: Int, keyCode: UInt16, isDown: Bool, isRepeat: Bool, modifiers: UInt64) -> KeyRemapped {
        if isDown {
            if isRepeat { return (holders[keyCode]?.count ?? 0) > 1 ? .suppress : .pass }
            let heldByOthers = !(holders[keyCode]?.isEmpty ?? true)
            holders[keyCode, default: []].insert(identity)
            natural[identity] = keyCode
            if heldByOthers { return .suppress }
            downBy[keyCode] = .client(identity: identity, modifiers & KeyRemap.ruleModifiers)
            return .pass
        }
        natural[identity] = nil
        guard var keyHolders = holders[keyCode] else { return .pass }
        keyHolders.remove(identity)
        if !keyHolders.isEmpty {
            holders[keyCode] = keyHolders
            return .suppress
        }
        holders[keyCode] = nil
        switch downBy.removeValue(forKey: keyCode) {
        // The client sent it down for this very key: its release goes through the client.
        case .client(let sender, _)? where sender == identity: return .pass
        case let by?: return .send([Self.keyEvent(keyCode, isDown: false, isRepeat: false, by.modifiers)])
        case nil: return .pass
        }
    }

    /// A key of a rule is let go: the target goes up with its last holder.
    private mutating func releaseHolder(identity: Int, target: UInt16) -> [InputEvent] {
        guard var keyHolders = holders[target] else { return [] }
        keyHolders.remove(identity)
        if !keyHolders.isEmpty {
            holders[target] = keyHolders
            return []
        }
        holders[target] = nil
        // Whoever sent the target down, the client cannot send it up now (the key that did has been let go and held back):
        // this remapper does.
        guard let by = downBy.removeValue(forKey: target) else { return [] }
        return [Self.keyEvent(target, isDown: false, isRepeat: false, by.modifiers)]
    }

    /// Lets go of what the rules hold (the window stops getting keys), once, and forgets every key held.
    public mutating func releaseAll() -> [InputEvent] {
        // The client lets go of what it sent down itself (its own release of everything held).
        var remapperDowns: [(UInt16, UInt64)] = []
        for (keyCode, by) in downBy { if case .remapper(let modifiers) = by { remapperDowns.append((keyCode, modifiers)) } }
        let events = remapperDowns.sorted { $0.0 < $1.0 }.map { Self.keyEvent($0.0, isDown: false, isRepeat: false, $0.1) }
        downBy.removeAll()
        held.removeAll()
        natural.removeAll()
        holders.removeAll()
        return events
    }

    private static func keyEvent(_ keyCode: UInt16, isDown: Bool, isRepeat: Bool, _ modifiers: UInt64) -> InputEvent {
        .key(keyCode: keyCode, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers)
    }
}

extension KeyRemap {
    /// The name of a wire key code as the key remapping screen shows it: letters, digits, punctuation, the editing and cursor
    /// keys, F1…F20, the JIS keys (英数, かな, 変換, 無変換, 半角/全角, カタカナひらがな) and `#<code>` for any other. The same
    /// table is in Rust (`key_remap::key_name`) and both are tested against `Tests/Fixtures/key-remap/key-names.json`.
    public static func keyName(_ keyCode: UInt16) -> String {
        names[keyCode] ?? "#\(keyCode)"
    }

    /// A chord as the screen shows it: the modifiers in the Mac's order (⌃⌥⇧⌘), then the key.
    public static func chordName(_ chord: KeyChord) -> String {
        var name = ""
        for (symbol, mask) in [("⌃", ModifierKey.controlMask), ("⌥", ModifierKey.optionMask), ("⇧", ModifierKey.shiftMask), ("⌘", ModifierKey.commandMask)]
        where chord.modifiers & mask != 0 {
            name += symbol
        }
        return name + keyName(chord.keyCode)
    }

    private static let names: [UInt16: String] = {
        var table: [UInt16: String] = [:]
        let letters: [(UInt16, String)] = [
            (0x00, "A"), (0x0B, "B"), (0x08, "C"), (0x02, "D"), (0x0E, "E"), (0x03, "F"), (0x05, "G"), (0x04, "H"), (0x22, "I"),
            (0x26, "J"), (0x28, "K"), (0x25, "L"), (0x2E, "M"), (0x2D, "N"), (0x1F, "O"), (0x23, "P"), (0x0C, "Q"), (0x0F, "R"),
            (0x01, "S"), (0x11, "T"), (0x20, "U"), (0x09, "V"), (0x0D, "W"), (0x07, "X"), (0x10, "Y"), (0x06, "Z"),
            (0x12, "1"), (0x13, "2"), (0x14, "3"), (0x15, "4"), (0x17, "5"), (0x16, "6"), (0x1A, "7"), (0x1C, "8"), (0x19, "9"), (0x1D, "0"),
            (0x1B, "-"), (0x18, "="), (0x21, "["), (0x1E, "]"), (0x2A, "\\"), (0x29, ";"), (0x27, "'"), (0x32, "`"), (0x2B, ","), (0x2F, "."), (0x2C, "/"),
            (0x31, "Space"), (0x24, "Return"), (0x4C, "Enter"), (0x30, "Tab"), (0x33, "Delete"), (0x75, "Forward Delete"), (0x35, "Esc"),
            (0x7B, "←"), (0x7C, "→"), (0x7D, "↓"), (0x7E, "↑"), (0x73, "Home"), (0x77, "End"), (0x74, "Page Up"), (0x79, "Page Down"), (0x72, "Insert"),
            (0x7A, "F1"), (0x78, "F2"), (0x63, "F3"), (0x76, "F4"), (0x60, "F5"), (0x61, "F6"), (0x62, "F7"), (0x64, "F8"), (0x65, "F9"),
            (0x6D, "F10"), (0x67, "F11"), (0x6F, "F12"), (0x69, "F13"), (0x6B, "F14"), (0x71, "F15"), (0x6A, "F16"), (0x40, "F17"),
            (0x4F, "F18"), (0x50, "F19"), (0x5A, "F20"),
            (JISKeyCode.eisu, "英数"), (JISKeyCode.kana, "かな"), (JISKeyCode.henkan, "変換"), (JISKeyCode.muhenkan, "無変換"),
            (JISKeyCode.inputMethodToggle, "半角/全角"), (JISKeyCode.katakanaHiragana, "カタカナひらがな"),
            (JISKeyCode.yen, "¥"), (JISKeyCode.underscore, "ろ"), (JISKeyCode.keypadComma, "テンキーの,"),
        ]
        for (code, name) in letters { table[code] = name }
        return table
    }()
}

