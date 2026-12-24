import Foundation

// Game controllers (G-44, I-34). The system recognizes a controller (GameController framework, in DMGamepad) and the
// on-screen pad of the iPad and iPhone draws its own; both are read into a `GamepadState`. Until servers can show a
// virtual controller to their apps, the state is sent as keys and mouse buttons: each control of the pad is bound to a
// key of the key palette's kinds (`KeyPaletteKey`) by a `GamepadProfile`, remembered per remote app like the palette's
// presets, and `GamepadKeyMapper` turns changes of the state into key presses and releases.

/// The digital buttons of a pad, in the Xbox layout (A at the bottom, Y at the top). The triggers are analog and are
/// not here (`GamepadState.leftTrigger`).
public struct GamepadButtons: OptionSet, Hashable, Codable, Sendable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let a = GamepadButtons(rawValue: 1 << 0)
    public static let b = GamepadButtons(rawValue: 1 << 1)
    public static let x = GamepadButtons(rawValue: 1 << 2)
    public static let y = GamepadButtons(rawValue: 1 << 3)
    public static let leftShoulder = GamepadButtons(rawValue: 1 << 4)
    public static let rightShoulder = GamepadButtons(rawValue: 1 << 5)
    /// View / Share / Select.
    public static let back = GamepadButtons(rawValue: 1 << 6)
    /// Menu / Options / Start.
    public static let start = GamepadButtons(rawValue: 1 << 7)
    /// Xbox / PS / Home: the system keeps it, so no profile binds it.
    public static let guide = GamepadButtons(rawValue: 1 << 8)
    public static let leftStickButton = GamepadButtons(rawValue: 1 << 9)
    public static let rightStickButton = GamepadButtons(rawValue: 1 << 10)
    public static let dpadUp = GamepadButtons(rawValue: 1 << 11)
    public static let dpadDown = GamepadButtons(rawValue: 1 << 12)
    public static let dpadLeft = GamepadButtons(rawValue: 1 << 13)
    public static let dpadRight = GamepadButtons(rawValue: 1 << 14)
}

/// A thumbstick, each axis from -1 to 1, up and right positive.
public struct GamepadStick: Hashable, Codable, Sendable {
    public var x: Float
    public var y: Float

    public init(x: Float = 0, y: Float = 0) {
        self.x = x
        self.y = y
    }

    public static let center = GamepadStick()
}

/// What a pad holds at one moment.
public struct GamepadState: Hashable, Codable, Sendable {
    public var buttons: GamepadButtons
    /// 0 (released) to 1 (pulled all the way).
    public var leftTrigger: Float
    public var rightTrigger: Float
    public var leftStick: GamepadStick
    public var rightStick: GamepadStick

    public init(buttons: GamepadButtons = [], leftTrigger: Float = 0, rightTrigger: Float = 0,
                leftStick: GamepadStick = .center, rightStick: GamepadStick = .center) {
        self.buttons = buttons
        self.leftTrigger = leftTrigger
        self.rightTrigger = rightTrigger
        self.leftStick = leftStick
        self.rightStick = rightStick
    }

    public static let neutral = GamepadState()

    // `merged(with:)`: GamepadMerge.swift.
}

/// Where a pad goes as a pad: to a server that reproduces it with a virtual controller (`GamepadOutput` in DMClient,
/// G-45). Called from the queue the pad changed on, not only the main one. Two outputs that are equal reach the same
/// window over the same connection.
public protocol GamepadDirectOutput: Sendable, Equatable {
    /// The pad holds `state` now.
    func send(_ state: GamepadState)
    /// The pad is no longer sent here: the server lets go of everything.
    func detach()
}

/// A control a profile can bind: a button, a trigger, or one direction of a stick.
public enum GamepadControl: String, Codable, CodingKeyRepresentable, CaseIterable, Hashable, Identifiable, Sendable {
    case a, b, x, y
    case leftShoulder, rightShoulder, leftTrigger, rightTrigger
    case back, start, leftStickButton, rightStickButton
    case dpadUp, dpadDown, dpadLeft, dpadRight
    case leftStickUp, leftStickDown, leftStickLeft, leftStickRight
    case rightStickUp, rightStickDown, rightStickLeft, rightStickRight

    /// An analog control counts as pressed beyond this, and as released again below `releaseThreshold`, so that a stick
    /// held near the edge does not chatter.
    public static let pressThreshold: Float = 0.5
    public static let releaseThreshold: Float = 0.35

    public var id: String { rawValue }

    /// The English name, which the app translates.
    public var englishName: String {
        switch self {
        case .a: "A"
        case .b: "B"
        case .x: "X"
        case .y: "Y"
        case .leftShoulder: "Left Shoulder"
        case .rightShoulder: "Right Shoulder"
        case .leftTrigger: "Left Trigger"
        case .rightTrigger: "Right Trigger"
        case .back: "View"
        case .start: "Menu"
        case .leftStickButton: "Left Stick Press"
        case .rightStickButton: "Right Stick Press"
        case .dpadUp: "D-pad Up"
        case .dpadDown: "D-pad Down"
        case .dpadLeft: "D-pad Left"
        case .dpadRight: "D-pad Right"
        case .leftStickUp: "Left Stick Up"
        case .leftStickDown: "Left Stick Down"
        case .leftStickLeft: "Left Stick Left"
        case .leftStickRight: "Left Stick Right"
        case .rightStickUp: "Right Stick Up"
        case .rightStickDown: "Right Stick Down"
        case .rightStickLeft: "Right Stick Left"
        case .rightStickRight: "Right Stick Right"
        }
    }

    /// The button behind a digital control, nil for the analog ones.
    public var button: GamepadButtons? {
        switch self {
        case .a: .a
        case .b: .b
        case .x: .x
        case .y: .y
        case .leftShoulder: .leftShoulder
        case .rightShoulder: .rightShoulder
        case .back: .back
        case .start: .start
        case .leftStickButton: .leftStickButton
        case .rightStickButton: .rightStickButton
        case .dpadUp: .dpadUp
        case .dpadDown: .dpadDown
        case .dpadLeft: .dpadLeft
        case .dpadRight: .dpadRight
        default: nil
        }
    }

    /// How far an analog control is pushed in its direction (0...1), nil for a button.
    public func amount(in state: GamepadState) -> Float? {
        switch self {
        case .leftTrigger: state.leftTrigger
        case .rightTrigger: state.rightTrigger
        case .leftStickUp: max(state.leftStick.y, 0)
        case .leftStickDown: max(-state.leftStick.y, 0)
        case .leftStickLeft: max(-state.leftStick.x, 0)
        case .leftStickRight: max(state.leftStick.x, 0)
        case .rightStickUp: max(state.rightStick.y, 0)
        case .rightStickDown: max(-state.rightStick.y, 0)
        case .rightStickLeft: max(-state.rightStick.x, 0)
        case .rightStickRight: max(state.rightStick.x, 0)
        default: nil
        }
    }

    /// Whether the control is pressed in `state`; an analog one keeps being pressed down to `releaseThreshold`.
    public func isPressed(in state: GamepadState, wasPressed: Bool) -> Bool {
        if let button { return state.buttons.contains(button) }
        let amount = amount(in: state) ?? 0
        return amount >= (wasPressed ? Self.releaseThreshold : Self.pressThreshold)
    }
}

/// Which key, modifier, text or mouse action each control stands for. A control held down holds its key, modifier or
/// mouse button down on the remote machine until it is let go; text is typed and a wheel notch turned once per press.
public struct GamepadProfile: Codable, Hashable, Identifiable, Sendable {
    public var id: UUID
    /// For a built-in profile, its English name, which the app translates.
    public var name: String
    public var bindings: [GamepadControl: KeyPaletteKey]
    public var isBuiltIn: Bool

    public init(id: UUID = UUID(), name: String, bindings: [GamepadControl: KeyPaletteKey], isBuiltIn: Bool = false) {
        self.id = id
        self.name = name
        self.bindings = bindings
        self.isBuiltIn = isBuiltIn
    }
}

extension GamepadProfile {
    // Fixed identities, so that what is assigned to an app survives updates of the built-in profiles.
    public static let arrowKeysID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000101")!
    public static let wasdID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000102")!
    public static let novelGameID = UUID(uuidString: "6D9C8A1E-0000-4000-8000-000000000103")!

    private static func key(_ character: Character) -> KeyPaletteKey {
        KeyPaletteKey.combination(0, character) ?? .text(String(character))
    }

    private static let arrows: [GamepadControl: KeyPaletteKey] = [
        .dpadUp: .special(.upArrow), .dpadDown: .special(.downArrow), .dpadLeft: .special(.leftArrow), .dpadRight: .special(.rightArrow),
        .leftStickUp: .special(.upArrow), .leftStickDown: .special(.downArrow),
        .leftStickLeft: .special(.leftArrow), .leftStickRight: .special(.rightArrow),
    ]

    /// Arrows with Z to confirm and X to cancel, as many PC games made in Japan and emulators expect.
    public static let arrowKeys = GamepadProfile(
        id: arrowKeysID, name: "Arrow Keys and Z/X",
        bindings: arrows.merging([
            .a: key("z"), .b: key("x"), .x: key("c"), .y: key("v"),
            .leftShoulder: .modifier(.shift), .rightShoulder: .modifier(.control),
            .start: .special(.escape), .back: .special(.tab),
            .leftTrigger: .special(.pageUp), .rightTrigger: .special(.pageDown),
        ]) { $1 },
        isBuiltIn: true)

    /// Moving with WASD, the mouse buttons on the triggers.
    public static let wasd = GamepadProfile(
        id: wasdID, name: "WASD",
        bindings: [
            .leftStickUp: key("w"), .leftStickDown: key("s"), .leftStickLeft: key("a"), .leftStickRight: key("d"),
            .dpadUp: key("1"), .dpadRight: key("2"), .dpadDown: key("3"), .dpadLeft: key("4"),
            .a: .special(.space), .b: key("c"), .x: key("r"), .y: key("f"),
            .leftShoulder: key("q"), .rightShoulder: key("e"),
            .leftTrigger: .mouse(.rightClick), .rightTrigger: .mouse(.leftClick),
            .leftStickButton: .modifier(.shift),
            .start: .special(.escape), .back: .special(.tab),
        ],
        isBuiltIn: true)

    /// Return to read on, the wheel for the backlog, a right click for the menu, Control held to skip.
    public static let novelGame = GamepadProfile(
        id: novelGameID, name: "Novel Game",
        bindings: [
            .a: .special(.returnKey), .b: .mouse(.rightClick), .x: .special(.space), .y: .special(.escape),
            .dpadUp: .mouse(.wheelUp), .dpadDown: .mouse(.wheelDown),
            .dpadLeft: .special(.leftArrow), .dpadRight: .special(.rightArrow),
            .leftStickUp: .special(.upArrow), .leftStickDown: .special(.downArrow),
            .leftStickLeft: .special(.leftArrow), .leftStickRight: .special(.rightArrow),
            .leftShoulder: .mouse(.wheelUp), .rightShoulder: .modifier(.control), .rightTrigger: .modifier(.control),
            .start: .special(.escape),
        ],
        isBuiltIn: true)

    // parity: P-built-in-presets
    public static let builtIns: [GamepadProfile] = [arrowKeys, wasd, novelGame]
}

/// Turns a pad's states into what to send. Only changes are sent: a control pressed sends its press, a control let go
/// its release. Two controls bound to the same key (the D-pad and the stick both on ↑) share it: the key goes down with
/// the first and up with the last. A held modifier (a shoulder bound to ⌃) is held on the remote machine with
/// `flagsChanged` and put on every key and click sent meanwhile, which is how both servers read modifiers.
public struct GamepadKeyMapper: Sendable {
    /// What a pressed control was bound to when it went down, so that it is let go as it was pressed even when the
    /// profile changed meanwhile.
    private var held: [GamepadControl: KeyPaletteKey] = [:]
    private var keyCounts: [UInt16: Int] = [:]
    private var modifierCounts: [KeyPaletteModifier: Int] = [:]
    private var buttonCounts: [MouseButton: Int] = [:]
    /// Controls that are pressed but bound to nothing, so that their analog threshold keeps its memory.
    private var unbound: Set<GamepadControl> = []

    public init() {}

    /// Whether nothing is held on the remote machine.
    public var isIdle: Bool { held.isEmpty }

    /// The flags of the modifiers the pad holds down.
    public var heldModifiers: UInt64 {
        modifierCounts.filter { $0.value > 0 }.keys.reduce(0) { $0 | $1.mask }
    }

    /// What to send for `state`. `pointer` is where clicks and wheel notches act; `baseModifiers` are modifiers held by
    /// other means (the key palette's locked ones), put on what is sent too.
    public mutating func update(_ state: GamepadState, profile: GamepadProfile, pointer: NormalizedPoint,
                                baseModifiers: UInt64 = 0) -> [InputEvent] {
        var events: [InputEvent] = []
        var pressed: [GamepadControl] = []
        for control in GamepadControl.allCases {
            let wasPressed = held[control] != nil || unbound.contains(control)
            let isPressed = control.isPressed(in: state, wasPressed: wasPressed)
            if wasPressed, !isPressed {
                unbound.remove(control)
                if let key = held.removeValue(forKey: control) {
                    events += release(key, pointer: pointer, baseModifiers: baseModifiers)
                }
            } else if !wasPressed, isPressed {
                pressed.append(control)
            }
        }
        // Releases first, then modifiers before the keys they apply to.
        pressed.sort { (profile.bindings[$0]?.isModifier ?? false) && !(profile.bindings[$1]?.isModifier ?? false) }
        for control in pressed {
            guard let key = profile.bindings[control] else {
                unbound.insert(control)
                continue
            }
            held[control] = key
            events += press(key, pointer: pointer, baseModifiers: baseModifiers)
        }
        return events
    }

    /// Lets go of everything the pad holds on the remote machine.
    public mutating func releaseAll(pointer: NormalizedPoint, baseModifiers: UInt64 = 0) -> [InputEvent] {
        var events: [InputEvent] = []
        // Keys and buttons before the modifiers that apply to them.
        let order = held.sorted { !$0.value.isModifier && $1.value.isModifier }
        for (control, key) in order {
            held[control] = nil
            events += release(key, pointer: pointer, baseModifiers: baseModifiers)
        }
        unbound = []
        return events
    }

    private mutating func press(_ key: KeyPaletteKey, pointer: NormalizedPoint, baseModifiers: UInt64) -> [InputEvent] {
        let flags = heldModifiers | baseModifiers
        switch key.kind {
        case .key(let keyCode, let modifiers):
            keyCounts[keyCode, default: 0] += 1
            guard keyCounts[keyCode] == 1 else { return [] }
            return [.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: modifiers | flags)]
        case .modifier(let modifier):
            modifierCounts[modifier, default: 0] += 1
            guard modifierCounts[modifier] == 1 else { return [] }
            return [.flagsChanged(keyCode: modifier.keyCode, modifiers: heldModifiers | baseModifiers)]
        case .text(let text):
            return [.text(text)]
        case .mouse(let action):
            guard let button = action.button else { return action.events(at: pointer, modifiers: flags) }
            buttonCounts[button, default: 0] += 1
            guard buttonCounts[button] == 1 else { return [] }
            return [.mouseMove(position: pointer, modifiers: flags),
                    .mouseDown(button: button, position: pointer, clickCount: 1, modifiers: flags)]
        }
    }

    private mutating func release(_ key: KeyPaletteKey, pointer: NormalizedPoint, baseModifiers: UInt64) -> [InputEvent] {
        switch key.kind {
        case .key(let keyCode, let modifiers):
            keyCounts[keyCode, default: 1] -= 1
            guard keyCounts[keyCode] == 0 else { return [] }
            keyCounts[keyCode] = nil
            return [.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers | heldModifiers | baseModifiers)]
        case .modifier(let modifier):
            modifierCounts[modifier, default: 1] -= 1
            guard modifierCounts[modifier] == 0 else { return [] }
            modifierCounts[modifier] = nil
            return [.flagsChanged(keyCode: modifier.keyCode, modifiers: heldModifiers | baseModifiers)]
        case .text:
            return []
        case .mouse(let action):
            guard let button = action.button else { return [] }
            buttonCounts[button, default: 1] -= 1
            guard buttonCounts[button] == 0 else { return [] }
            buttonCounts[button] = nil
            return [.mouseUp(button: button, position: pointer, clickCount: 1, modifiers: heldModifiers | baseModifiers)]
        }
    }
}

extension KeyPaletteMouseAction {
    /// The button a click presses, nil for the wheel.
    public var button: MouseButton? {
        switch self {
        case .leftClick: .left
        case .rightClick: .right
        case .middleClick: .other
        case .wheelUp, .wheelDown, .wheelLeft, .wheelRight: nil
        }
    }
}

extension KeyPaletteKey {
    var isModifier: Bool {
        if case .modifier = kind { return true }
        return false
    }
}
