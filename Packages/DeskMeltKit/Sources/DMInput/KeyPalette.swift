import Foundation

// The key palette of the iPad and iPhone: rows of keys the software keyboard lacks (modifiers, Escape, Tab, the arrows,
// function keys, combinations such as ⌃C, text, and mouse clicks and wheel notches), kept as presets that are
// remembered per remote app. It rides on text mode's bar, or floats over the window in either key mode without the
// software keyboard (remembered per app too). This file holds the model only; the bar and its editor are drawn by the
// app and DMClientUI, which also translate the names given here in English.

/// A modifier key of the bar: tapped once it applies to the next key, tapped twice quickly it stays down until tapped
/// again (`ModifierLatch`).
public enum KeyPaletteModifier: String, Codable, CaseIterable, Sendable {
    case control, option, shift, command

    /// The left key of the modifier (`kVK_Control` and the others).
    public var keyCode: UInt16 {
        switch self {
        case .control: 0x3B
        case .option: 0x3A
        case .shift: 0x38
        case .command: 0x37
        }
    }

    public var mask: UInt64 {
        switch self {
        case .control: ModifierKey.controlMask
        case .option: ModifierKey.optionMask
        case .shift: ModifierKey.shiftMask
        case .command: ModifierKey.commandMask
        }
    }

    public var symbol: String {
        switch self {
        case .control: "⌃"
        case .option: "⌥"
        case .shift: "⇧"
        case .command: "⌘"
        }
    }

    public var englishName: String {
        switch self {
        case .control: "Control"
        case .option: "Option"
        case .shift: "Shift"
        case .command: "Command"
        }
    }

    /// The modifiers in `flags`, in the order the Mac writes them (⌃⌥⇧⌘).
    public static func all(in flags: UInt64) -> [KeyPaletteModifier] {
        allCases.filter { flags & $0.mask != 0 }
    }
}

/// Keys that are not characters: the ones the software keyboard lacks or hides.
public enum KeyPaletteSpecialKey: String, Codable, CaseIterable, Sendable {
    case escape, tab, returnKey, delete, forwardDelete, space
    case leftArrow, rightArrow, upArrow, downArrow, home, end, pageUp, pageDown
    case f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11, f12

    /// The Mac virtual key code (`kVK_*`).
    public var keyCode: UInt16 {
        switch self {
        case .escape: 0x35
        case .tab: 0x30
        case .returnKey: 0x24
        case .delete: 0x33
        case .forwardDelete: 0x75
        case .space: 0x31
        case .leftArrow: 0x7B
        case .rightArrow: 0x7C
        case .downArrow: 0x7D
        case .upArrow: 0x7E
        case .home: 0x73
        case .end: 0x77
        case .pageUp: 0x74
        case .pageDown: 0x79
        case .f1: 0x7A
        case .f2: 0x78
        case .f3: 0x63
        case .f4: 0x76
        case .f5: 0x60
        case .f6: 0x61
        case .f7: 0x62
        case .f8: 0x64
        case .f9: 0x65
        case .f10: 0x6D
        case .f11: 0x67
        case .f12: 0x6F
        }
    }

    /// What its key cap shows.
    public var cap: String {
        switch self {
        case .escape: "esc"
        case .tab: "⇥"
        case .returnKey: "↩"
        case .delete: "⌫"
        case .forwardDelete: "⌦"
        case .space: "␣"
        case .leftArrow: "←"
        case .rightArrow: "→"
        case .upArrow: "↑"
        case .downArrow: "↓"
        case .home: "↖"
        case .end: "↘"
        case .pageUp: "⇞"
        case .pageDown: "⇟"
        default: englishName
        }
    }

    public var englishName: String {
        switch self {
        case .escape: "Escape"
        case .tab: "Tab"
        case .returnKey: "Return"
        case .delete: "Delete"
        case .forwardDelete: "Forward Delete"
        case .space: "Space"
        case .leftArrow: "Left Arrow"
        case .rightArrow: "Right Arrow"
        case .upArrow: "Up Arrow"
        case .downArrow: "Down Arrow"
        case .home: "Home"
        case .end: "End"
        case .pageUp: "Page Up"
        case .pageDown: "Page Down"
        default: rawValue.uppercased()
        }
    }

    /// Kept pressed, it repeats (moving and deleting); the others are sent once per tap.
    public var repeats: Bool {
        switch self {
        case .leftArrow, .rightArrow, .upArrow, .downArrow, .delete, .forwardDelete, .pageUp, .pageDown, .space: true
        default: false
        }
    }

    public init?(keyCode: UInt16) {
        guard let key = Self.allCases.first(where: { $0.keyCode == keyCode }) else { return nil }
        self = key
    }
}

/// Mouse actions of the bar, for what a finger on the video does not do well (scrolling a novel game's backlog one step
/// with the wheel, a right click without a long press). They act where the pointer last was in the window input goes to
/// (`KeyPaletteController`), or its middle.
public enum KeyPaletteMouseAction: String, Codable, CaseIterable, Sendable {
    case leftClick, rightClick, middleClick, wheelUp, wheelDown, wheelLeft, wheelRight

    public var englishName: String {
        switch self {
        case .leftClick: "Click"
        case .rightClick: "Right Click"
        case .middleClick: "Middle Click"
        case .wheelUp: "Scroll Up"
        case .wheelDown: "Scroll Down"
        case .wheelLeft: "Scroll Left"
        case .wheelRight: "Scroll Right"
        }
    }

    /// The SF Symbol its cap shows.
    public var systemImage: String {
        switch self {
        case .leftClick: "cursorarrow.click"
        case .rightClick: "contextualmenu.and.cursorarrow"
        case .middleClick: "computermouse"
        case .wheelUp: "chevron.up.circle"
        case .wheelDown: "chevron.down.circle"
        case .wheelLeft: "chevron.left.circle"
        case .wheelRight: "chevron.right.circle"
        }
    }

    /// Kept pressed, the wheel goes on turning; clicks are sent once per tap.
    public var repeats: Bool {
        switch self {
        case .wheelUp, .wheelDown, .wheelLeft, .wheelRight: true
        default: false
        }
    }

    /// What to send for it at `position`: a click (move, press, release) or one notch of a mouse wheel (lines, not
    /// pixels: both servers turn a line into one notch; up and left are positive, as on the Mac).
    public func events(at position: NormalizedPoint, modifiers: UInt64) -> [InputEvent] {
        func click(_ button: MouseButton) -> [InputEvent] {
            [.mouseMove(position: position, modifiers: modifiers),
             .mouseDown(button: button, position: position, clickCount: 1, modifiers: modifiers),
             .mouseUp(button: button, position: position, clickCount: 1, modifiers: modifiers)]
        }
        func wheel(dx: Int32, dy: Int32) -> [InputEvent] {
            [.scroll(Scroll(position: position, deltaX: dx, deltaY: dy, isContinuous: false,
                            scrollPhase: 0, momentumPhase: 0, modifiers: modifiers))]
        }
        switch self {
        case .leftClick: return click(.left)
        case .rightClick: return click(.right)
        case .middleClick: return click(.other)
        case .wheelUp: return wheel(dx: 0, dy: 1)
        case .wheelDown: return wheel(dx: 0, dy: -1)
        case .wheelLeft: return wheel(dx: 1, dy: 0)
        case .wheelRight: return wheel(dx: -1, dy: 0)
        }
    }
}

/// The keys of characters on a US (ANSI) keyboard: where a character is printed, and whether Shift gives it. Key codes
/// are positions, so the letters and digits arrive right on any server whatever its layout; used when a modifier of the
/// bar applies to a character typed on the software keyboard (⌃ then "c" is ⌃C).
public enum ANSIKeyCharacters {
    private static let unshifted: [Character: UInt16] = [
        "a": 0x00, "s": 0x01, "d": 0x02, "f": 0x03, "h": 0x04, "g": 0x05, "z": 0x06, "x": 0x07, "c": 0x08, "v": 0x09,
        "b": 0x0B, "q": 0x0C, "w": 0x0D, "e": 0x0E, "r": 0x0F, "y": 0x10, "t": 0x11, "1": 0x12, "2": 0x13, "3": 0x14,
        "4": 0x15, "6": 0x16, "5": 0x17, "=": 0x18, "9": 0x19, "7": 0x1A, "-": 0x1B, "8": 0x1C, "0": 0x1D, "]": 0x1E,
        "o": 0x1F, "u": 0x20, "[": 0x21, "i": 0x22, "p": 0x23, "l": 0x25, "j": 0x26, "'": 0x27, "k": 0x28, ";": 0x29,
        "\\": 0x2A, ",": 0x2B, "/": 0x2C, "n": 0x2D, "m": 0x2E, ".": 0x2F, "`": 0x32, " ": 0x31,
    ]
    private static let shifted: [Character: Character] = [
        "!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0",
        "_": "-", "+": "=", "{": "[", "}": "]", "|": "\\", ":": ";", "\"": "'", "<": ",", ">": ".", "?": "/", "~": "`",
    ]

    /// The key of `character` and whether it needs Shift, or nil for a character that has no key of its own.
    public static func key(for character: Character) -> (keyCode: UInt16, needsShift: Bool)? {
        if let code = unshifted[character] { return (code, false) }
        if let base = shifted[character], let code = unshifted[base] { return (code, true) }
        if character.isUppercase, let lower = character.lowercased().first, lower != character, let code = unshifted[lower] {
            return (code, true)
        }
        return nil
    }

    /// The character printed on a key (letters in capitals, as on a key cap), or nil.
    public static func cap(forKeyCode keyCode: UInt16) -> String? {
        guard let character = unshifted.first(where: { $0.value == keyCode })?.key else { return nil }
        return character == " " ? nil : String(character).uppercased()
    }

    /// The offered character whose key is `keyCode` (the reverse of `key(for:)`), or nil.
    public static func offeredCharacter(forKeyCode keyCode: UInt16) -> Character? {
        offeredCharacters.first { unshifted[$0] == keyCode }
    }

    /// The characters the editor offers for combinations: the letters, the digits and the unshifted symbols.
    public static let offeredCharacters: [Character] = Array("abcdefghijklmnopqrstuvwxyz0123456789-=[]\\;',./`")
}

/// One key of the bar.
public struct KeyPaletteKey: Codable, Hashable, Identifiable, Sendable {
    public enum Kind: Codable, Hashable, Sendable {
        /// A key, alone or with modifiers (Escape, ⌃C, ⌘⇧Z).
        case key(keyCode: UInt16, modifiers: UInt64)
        /// A modifier that applies to the next key or stays down (`ModifierLatch`).
        case modifier(KeyPaletteModifier)
        /// Text typed as it is (`|`, `~`).
        case text(String)
        /// A click or a notch of the wheel where the pointer last was.
        case mouse(KeyPaletteMouseAction)
    }

    public var id: UUID
    public var kind: Kind
    /// What the cap shows instead of the generated title, when set.
    public var title: String?

    public init(id: UUID = UUID(), kind: Kind, title: String? = nil) {
        self.id = id
        self.kind = kind
        self.title = title
    }

    public static func special(_ key: KeyPaletteSpecialKey, modifiers: UInt64 = 0) -> KeyPaletteKey {
        KeyPaletteKey(kind: .key(keyCode: key.keyCode, modifiers: modifiers))
    }

    public static func modifier(_ modifier: KeyPaletteModifier) -> KeyPaletteKey {
        KeyPaletteKey(kind: .modifier(modifier))
    }

    public static func text(_ text: String) -> KeyPaletteKey {
        KeyPaletteKey(kind: .text(text))
    }

    public static func mouse(_ action: KeyPaletteMouseAction) -> KeyPaletteKey {
        KeyPaletteKey(kind: .mouse(action))
    }

    /// The key of a character with modifiers (⌃ and "c" is ⌃C), or nil when the character has no key.
    public static func combination(_ modifiers: UInt64, _ character: Character) -> KeyPaletteKey? {
        guard let key = ANSIKeyCharacters.key(for: character) else { return nil }
        return KeyPaletteKey(kind: .key(keyCode: key.keyCode, modifiers: modifiers | (key.needsShift ? ModifierKey.shiftMask : 0)))
    }

    /// What the cap shows: the title when there is one, else the modifiers and the key (`⌃C`, `esc`, `⇧⇥`). A mouse
    /// action has its English name here (the app translates it) and draws `systemImage` on its cap instead.
    public var capTitle: String {
        if let title, !title.isEmpty { return title }
        switch kind {
        case .modifier(let modifier): return modifier.symbol
        case .text(let text): return text
        case .mouse(let action): return action.englishName
        case .key(let keyCode, let modifiers):
            return KeyPaletteModifier.all(in: modifiers).map(\.symbol).joined() + Self.cap(forKeyCode: keyCode)
        }
    }

    /// The symbol the cap draws when it has no title of its own (mouse actions), or nil to draw `capTitle`.
    public var systemImage: String? {
        guard title?.isEmpty ?? true, case .mouse(let action) = kind else { return nil }
        return action.systemImage
    }

    /// The words a screen reader says, in English, one per part (the app translates each): ["Control", "C"].
    public var spokenParts: [String] {
        switch kind {
        case .modifier(let modifier): return [modifier.englishName]
        case .text(let text): return [text]
        case .mouse(let action): return [action.englishName]
        case .key(let keyCode, let modifiers):
            let key = KeyPaletteSpecialKey(keyCode: keyCode)?.englishName ?? Self.cap(forKeyCode: keyCode)
            return KeyPaletteModifier.all(in: modifiers).map(\.englishName) + [key]
        }
    }

    /// Whether keeping it pressed repeats it.
    public var repeats: Bool {
        switch kind {
        case .key(let keyCode, _): KeyPaletteSpecialKey(keyCode: keyCode)?.repeats ?? false
        case .mouse(let action): action.repeats
        case .modifier, .text: false
        }
    }

    /// The same key under a new identity (a copy in another preset).
    public func copied() -> KeyPaletteKey {
        KeyPaletteKey(kind: kind, title: title)
    }

    private static func cap(forKeyCode keyCode: UInt16) -> String {
        KeyPaletteSpecialKey(keyCode: keyCode)?.cap ?? ANSIKeyCharacters.cap(forKeyCode: keyCode) ?? "#\(keyCode)"
    }
}

/// A named row of keys.
public struct KeyPalettePreset: Codable, Hashable, Identifiable, Sendable {
    public var id: UUID
    /// For a built-in preset, its English name, which the app translates.
    public var name: String
    public var keys: [KeyPaletteKey]
    public var isBuiltIn: Bool

    public init(id: UUID = UUID(), name: String, keys: [KeyPaletteKey], isBuiltIn: Bool = false) {
        self.id = id
        self.name = name
        self.keys = keys
        self.isBuiltIn = isBuiltIn
    }

    /// Puts `key` (with its title) where the key `id` is, keeping that place and identity. False when no key has `id`.
    @discardableResult
    public mutating func replaceKey(_ id: UUID, with key: KeyPaletteKey) -> Bool {
        guard let index = keys.firstIndex(where: { $0.id == id }) else { return false }
        var replacement = key
        replacement.id = id
        keys[index] = replacement
        return true
    }
}

extension KeyPalettePreset {
    // Fixed identities, so that what is assigned to an app survives updates of the built-in rows.
    public static let standardID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000001")!
    public static let terminalID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000002")!
    public static let novelGameID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000003")!
    public static let codeEditorID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000004")!

    private static let arrows: [KeyPaletteKey] = [.special(.leftArrow), .special(.upArrow), .special(.downArrow), .special(.rightArrow)]
    private static let control = ModifierKey.controlMask
    private static let command = ModifierKey.commandMask
    private static let shift = ModifierKey.shiftMask

    public static let standard = KeyPalettePreset(
        id: standardID, name: "Standard",
        keys: [.special(.escape), .special(.tab), .modifier(.control), .modifier(.option), .modifier(.command), .modifier(.shift)] + arrows,
        isBuiltIn: true)

    public static let terminal = KeyPalettePreset(
        id: terminalID, name: "Terminal",
        keys: [.special(.escape), .special(.tab), .modifier(.control), .modifier(.option), .modifier(.shift)]
            + "cdzlrae".compactMap { KeyPaletteKey.combination(control, $0) }
            + ["|", "~", "/", "-"].map(KeyPaletteKey.text)
            + arrows
            + [.special(.home), .special(.end), .special(.pageUp), .special(.pageDown)],
        isBuiltIn: true)

    public static let novelGame = KeyPalettePreset(
        id: novelGameID, name: "Novel Game",
        keys: [.special(.returnKey), .special(.space), .modifier(.control), .special(.escape)]
            // The wheel up opens the backlog, a right click the menu, in most of them.
            + [.mouse(.wheelUp), .mouse(.wheelDown), .mouse(.rightClick)] + arrows
            + [.special(.pageUp), .special(.pageDown), .special(.f1), .special(.f2), .special(.f3), .special(.f4), .special(.f5)],
        isBuiltIn: true)

    public static let codeEditor = KeyPalettePreset(
        id: codeEditorID, name: "Code Editor",
        keys: [.special(.escape), .special(.tab), .special(.tab, modifiers: shift)]
            + [KeyPaletteKey.combination(command, "s"), KeyPaletteKey.combination(command, "f"), KeyPaletteKey.combination(command, "z"),
               KeyPaletteKey.combination(command | shift, "z"), KeyPaletteKey.combination(command, "/")].compactMap { $0 }
            + [.modifier(.control), .modifier(.option), .modifier(.command), .modifier(.shift)]
            + arrows + [.special(.home), .special(.end)],
        isBuiltIn: true)

    // parity: P-built-in-presets
    public static let builtIns: [KeyPalettePreset] = [standard, terminal, novelGame, codeEditor]
}

/// Which preset an app uses, whether its bar floats over the window (`FloatingKeyPalettePlacement`) rather than riding on
/// the text bar, the game controller profile it uses and whether the on-screen pad is shown over it, and the app's name
/// to list it by.
public struct KeyPaletteAssignment: Codable, Hashable, Sendable {
    public var presetID: UUID
    public var appName: String
    public var isFloating: Bool
    /// The game controller profile of the app; nil uses the default one (`GamepadProfile.arrowKeys`).
    public var gamepadProfileID: UUID?
    /// Whether the on-screen game pad is shown over the app's windows (iPad, iPhone).
    public var showsVirtualGamepad: Bool
    /// Whether the app gets the pad as a game controller (the server's virtual one, G-45) instead of the profile's
    /// keys; used only with servers that have one.
    public var sendsControllerDirectly: Bool
    /// Nil follows the client default; otherwise remembered for this app.
    public var touchMode: TouchMode?

    public init(presetID: UUID, appName: String, isFloating: Bool = false, gamepadProfileID: UUID? = nil,
                showsVirtualGamepad: Bool = false, sendsControllerDirectly: Bool = false, touchMode: TouchMode? = nil) {
        self.presetID = presetID
        self.appName = appName
        self.isFloating = isFloating
        self.gamepadProfileID = gamepadProfileID
        self.showsVirtualGamepad = showsVirtualGamepad
        self.sendsControllerDirectly = sendsControllerDirectly
        self.touchMode = touchMode
    }

    private enum CodingKeys: String, CodingKey {
        case presetID, appName, isFloating, gamepadProfileID, showsVirtualGamepad, sendsControllerDirectly, touchMode
    }

    /// Whether the app remembers anything besides its preset.
    var remembersMoreThanPreset: Bool {
        isFloating || gamepadProfileID != nil || showsVirtualGamepad || sendsControllerDirectly || touchMode != nil
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        presetID = try container.decode(UUID.self, forKey: .presetID)
        appName = try container.decode(String.self, forKey: .appName)
        // Saved before the floating bar and the game controllers existed.
        isFloating = try container.decodeIfPresent(Bool.self, forKey: .isFloating) ?? false
        gamepadProfileID = try container.decodeIfPresent(UUID.self, forKey: .gamepadProfileID)
        showsVirtualGamepad = try container.decodeIfPresent(Bool.self, forKey: .showsVirtualGamepad) ?? false
        sendsControllerDirectly = try container.decodeIfPresent(Bool.self, forKey: .sendsControllerDirectly) ?? false
        touchMode = try container.decodeIfPresent(String.self, forKey: .touchMode).flatMap(TouchMode.init(storedValue:))
    }
}

/// The presets (built-in and the user's) and which one each remote app uses, and the same for game controller profiles.
/// An app is the same on every server: Mac apps by bundle ID, Windows apps by what the server gives as their identity,
/// the entire screen as one.
public struct KeyPaletteLibrary: Codable, Hashable, Sendable {
    public var custom: [KeyPalettePreset]
    public var assignments: [String: KeyPaletteAssignment]
    /// The user's game controller profiles.
    public var customGamepadProfiles: [GamepadProfile]

    public init(custom: [KeyPalettePreset] = [], assignments: [String: KeyPaletteAssignment] = [:],
                customGamepadProfiles: [GamepadProfile] = []) {
        self.custom = custom
        self.assignments = assignments
        self.customGamepadProfiles = customGamepadProfiles
    }

    private enum CodingKeys: String, CodingKey {
        case custom, assignments, customGamepadProfiles
    }

    // Written by hand so that a library saved before a field existed still reads (what cannot be read is lost whole).
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        custom = try container.decodeIfPresent([KeyPalettePreset].self, forKey: .custom) ?? []
        assignments = try container.decodeIfPresent([String: KeyPaletteAssignment].self, forKey: .assignments) ?? [:]
        customGamepadProfiles = try container.decodeIfPresent([GamepadProfile].self, forKey: .customGamepadProfiles) ?? []
    }

    public static let displayAppKey = "display"

    /// The key an app's preset is remembered by.
    public static func appKey(bundleID: String?, appName: String, isDisplay: Bool) -> String {
        if isDisplay { return displayAppKey }
        if let bundleID, !bundleID.isEmpty { return bundleID }
        return "name:" + appName
    }

    public var presets: [KeyPalettePreset] { KeyPalettePreset.builtIns + custom }

    public func preset(id: UUID) -> KeyPalettePreset? {
        presets.first { $0.id == id }
    }

    /// The preset of the app, or the standard one when none is assigned or the assigned one is gone.
    public func preset(forApp app: String) -> KeyPalettePreset {
        assignments[app].flatMap { preset(id: $0.presetID) } ?? .standard
    }

    public mutating func assign(_ presetID: UUID, toApp app: String, appName: String) {
        change(app, appName: appName) { $0.presetID = presetID }
    }

    /// Whether the app's bar floats over the window (none does until it is chosen).
    public func isFloating(forApp app: String) -> Bool {
        assignments[app]?.isFloating ?? false
    }

    /// Remembers whether the app's bar floats; an app with no preset of its own keeps the standard one.
    public mutating func setFloating(_ isFloating: Bool, forApp app: String, appName: String) {
        change(app, appName: appName) { $0.isFloating = isFloating }
    }

    /// The app's explicit touch mode, or the current client default.
    public func touchMode(forApp app: String, default defaultMode: TouchMode) -> TouchMode {
        assignments[app]?.touchMode ?? defaultMode
    }

    /// Nil removes only the touch override, preserving the app's other choices.
    public mutating func setTouchMode(_ mode: TouchMode?, forApp app: String, appName: String) {
        change(app, appName: appName) { $0.touchMode = mode }
    }

    public mutating func removeAssignment(app: String) {
        assignments[app] = nil
    }

    /// A copy of a preset, the user's to change, placed after the user's other presets.
    @discardableResult
    public mutating func duplicate(_ id: UUID, name: String) -> KeyPalettePreset? {
        guard let source = preset(id: id) else { return nil }
        let copy = KeyPalettePreset(name: name, keys: source.keys.map { $0.copied() })
        custom.append(copy)
        return copy
    }

    /// Replaces one of the user's presets; built-in presets do not change.
    public mutating func update(_ preset: KeyPalettePreset) {
        guard !preset.isBuiltIn, let index = custom.firstIndex(where: { $0.id == preset.id }) else { return }
        custom[index] = preset
    }

    /// Removes one of the user's presets and what was assigned to it: those apps use the standard row again, and an app
    /// that remembers nothing else is forgotten.
    public mutating func delete(_ id: UUID) {
        custom.removeAll { $0.id == id }
        for (app, assignment) in assignments where assignment.presetID == id {
            if assignment.remembersMoreThanPreset {
                assignments[app]?.presetID = KeyPalettePreset.standardID
            } else {
                assignments[app] = nil
            }
        }
    }

    // MARK: Game controllers

    public var gamepadProfiles: [GamepadProfile] { GamepadProfile.builtIns + customGamepadProfiles }

    public func gamepadProfile(id: UUID) -> GamepadProfile? {
        gamepadProfiles.first { $0.id == id }
    }

    /// The game controller profile of the app, or the default one when none is assigned or the assigned one is gone.
    public func gamepadProfile(forApp app: String) -> GamepadProfile {
        assignments[app]?.gamepadProfileID.flatMap { gamepadProfile(id: $0) } ?? .arrowKeys
    }

    public mutating func assignGamepadProfile(_ profileID: UUID, toApp app: String, appName: String) {
        change(app, appName: appName) { $0.gamepadProfileID = profileID == GamepadProfile.arrowKeysID ? nil : profileID }
    }

    /// Whether the on-screen game pad is shown over the app's windows (none until it is chosen).
    public func showsVirtualGamepad(forApp app: String) -> Bool {
        assignments[app]?.showsVirtualGamepad ?? false
    }

    public mutating func setShowsVirtualGamepad(_ isShown: Bool, forApp app: String, appName: String) {
        change(app, appName: appName) { $0.showsVirtualGamepad = isShown }
    }

    /// Whether the app gets the pad as a game controller instead of keys (never until it is chosen: games that read
    /// keys work with every server).
    public func sendsControllerDirectly(forApp app: String) -> Bool {
        assignments[app]?.sendsControllerDirectly ?? false
    }

    public mutating func setSendsControllerDirectly(_ isDirect: Bool, forApp app: String, appName: String) {
        change(app, appName: appName) { $0.sendsControllerDirectly = isDirect }
    }

    /// A copy of a profile, the user's to change.
    @discardableResult
    public mutating func duplicateGamepadProfile(_ id: UUID, name: String) -> GamepadProfile? {
        guard let source = gamepadProfile(id: id) else { return nil }
        let copy = GamepadProfile(name: name, bindings: source.bindings.mapValues { $0.copied() })
        customGamepadProfiles.append(copy)
        return copy
    }

    /// Replaces one of the user's profiles; built-in profiles do not change.
    public mutating func updateGamepadProfile(_ profile: GamepadProfile) {
        guard !profile.isBuiltIn, let index = customGamepadProfiles.firstIndex(where: { $0.id == profile.id }) else { return }
        customGamepadProfiles[index] = profile
    }

    /// Removes one of the user's profiles; the apps it was assigned to use the default one again.
    public mutating func deleteGamepadProfile(_ id: UUID) {
        customGamepadProfiles.removeAll { $0.id == id }
        for (app, assignment) in assignments where assignment.gamepadProfileID == id {
            change(app, appName: assignment.appName) { $0.gamepadProfileID = nil }
        }
    }

    /// Changes what the app remembers, starting from the standard preset when it remembers nothing, and keeping the rest
    /// of what it remembers.
    private mutating func change(_ app: String, appName: String, _ body: (inout KeyPaletteAssignment) -> Void) {
        var assignment = assignments[app] ?? KeyPaletteAssignment(presetID: KeyPalettePreset.standardID, appName: appName)
        assignment.appName = appName
        body(&assignment)
        assignments[app] = assignment
    }
}

/// The modifiers of the bar: a tap makes a modifier apply to the next key (`once`); a second tap within
/// `doubleTapInterval` keeps it down (`locked`) until it is tapped again. A locked modifier is held on the remote
/// machine (`flagsChanged`), so it also works for what reads the held key itself (holding Control to skip in a game,
/// Shift-clicking); every modifier that applies is also put on the keys sent, which is how both servers read them.
public struct ModifierLatch: Equatable, Sendable {
    public enum State: Equatable, Sendable {
        case off, once, locked
    }

    public static let doubleTapInterval: TimeInterval = 0.35

    private var states: [KeyPaletteModifier: State] = [:]
    private var lastTaps: [KeyPaletteModifier: TimeInterval] = [:]

    public init() {}

    public func state(of modifier: KeyPaletteModifier) -> State {
        states[modifier] ?? .off
    }

    /// The flags of the modifiers that are locked (held on the remote machine).
    public var lockedFlags: UInt64 {
        KeyPaletteModifier.allCases.filter { state(of: $0) == .locked }.reduce(0) { $0 | $1.mask }
    }

    /// The flags of every modifier that applies to the next key.
    public var activeFlags: UInt64 {
        KeyPaletteModifier.allCases.filter { state(of: $0) != .off }.reduce(0) { $0 | $1.mask }
    }

    /// Whether a modifier other than Shift applies, so that a typed character is a shortcut rather than text.
    public var makesShortcuts: Bool {
        activeFlags & (ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask) != 0
    }

    /// The modifier was tapped at `time` (seconds, any clock that only goes forward); returns what to send.
    public mutating func tap(_ modifier: KeyPaletteModifier, at time: TimeInterval) -> [InputEvent] {
        defer { lastTaps[modifier] = time }
        switch state(of: modifier) {
        case .off:
            states[modifier] = .once
            return []
        case .once:
            if let last = lastTaps[modifier], time - last <= Self.doubleTapInterval {
                states[modifier] = .locked
                return [.flagsChanged(keyCode: modifier.keyCode, modifiers: lockedFlags)]
            }
            states[modifier] = .off
            return []
        case .locked:
            states[modifier] = .off
            return [.flagsChanged(keyCode: modifier.keyCode, modifiers: lockedFlags)]
        }
    }

    /// Keeps the modifier down (a double tap the view recognized as one gesture rather than two taps); returns what to send.
    public mutating func lock(_ modifier: KeyPaletteModifier) -> [InputEvent] {
        lastTaps[modifier] = nil
        guard state(of: modifier) != .locked else { return [] }
        states[modifier] = .locked
        return [.flagsChanged(keyCode: modifier.keyCode, modifiers: lockedFlags)]
    }

    /// The modifiers of a key about to be sent, with every modifier that applies; the ones that applied once are spent.
    public mutating func apply(to modifiers: UInt64) -> UInt64 {
        let flags = modifiers | activeFlags
        for modifier in KeyPaletteModifier.allCases where state(of: modifier) == .once {
            states[modifier] = .off
        }
        return flags
    }

    /// Lets go of everything: the locked modifiers are released on the remote machine (returned), the others are cleared.
    public mutating func releaseAll() -> [InputEvent] {
        var events: [InputEvent] = []
        for modifier in KeyPaletteModifier.allCases {
            let wasLocked = state(of: modifier) == .locked
            states[modifier] = .off
            if wasLocked {
                events.append(.flagsChanged(keyCode: modifier.keyCode, modifiers: lockedFlags))
            }
        }
        lastTaps = [:]
        return events
    }
}

/// Where the floating key palette sits over the window: its center, kept as fractions of the area it floats in so that it
/// stays put when the area changes size (rotation, the toolbar hidden), and always wholly on screen and above what the
/// software keyboard and the text bar cover.
public enum FloatingKeyPalettePlacement {
    /// Space kept between the bar and the edges.
    public static let margin: CGFloat = 8
    /// Low in the middle, where a thumb reaches and novel games rarely draw anything that needs a tap.
    public static let defaultPosition = CGPoint(x: 0.5, y: 0.9)

    /// The center of a bar of `size` at `position` (fractions of `area`), inside the part of `area` that is not covered
    /// from the bottom up to `visibleHeight`.
    public static func center(for position: CGPoint, size: CGSize, in area: CGSize, visibleHeight: CGFloat) -> CGPoint {
        let height = min(max(visibleHeight, 0), area.height)
        return CGPoint(x: clamp(position.x * area.width, length: size.width, within: area.width),
                       y: clamp(position.y * area.height, length: size.height, within: height))
    }

    /// The position (fractions of `area`) of a bar centered at `center`.
    public static func position(for center: CGPoint, in area: CGSize) -> CGPoint {
        guard area.width > 0, area.height > 0 else { return defaultPosition }
        return CGPoint(x: min(max(center.x / area.width, 0), 1), y: min(max(center.y / area.height, 0), 1))
    }

    /// `value` moved so that a length centered on it stays inside `0...extent` with the margin; a length that does
    /// not fit starts at the margin.
    private static func clamp(_ value: CGFloat, length: CGFloat, within extent: CGFloat) -> CGFloat {
        let lower = margin + length / 2
        let upper = extent - margin - length / 2
        guard upper >= lower else { return lower }
        return min(max(value, lower), upper)
    }
}
