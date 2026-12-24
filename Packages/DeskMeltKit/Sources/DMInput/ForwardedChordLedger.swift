import Foundation

/// The key chords that a hardware keyboard has just sent to the remote machine (I-41).
///
/// On the iPad the remote app's menu items sit in the menu bar as key commands, shown with their shortcuts. The keys
/// themselves are sent by the window before UIKit looks at its key commands, so a key command that UIKit still performs for
/// the same press must not press the menu item as well: the chord would act twice (a paste twice). The key command's action
/// asks this ledger whether the chord of the command was sent a moment ago, and does nothing if it was. A menu item chosen
/// by tapping it has no chord behind it, so it still acts.
public struct ForwardedChordLedger: Sendable {
    /// How long a sent chord counts as the one a key command is acting on, in seconds.
    public static let defaultWindow: TimeInterval = 0.3

    private struct Entry: Sendable {
        let character: String
        let modifiers: UInt64
        let time: TimeInterval
    }

    private static let capacity = 8
    private static let relevantModifiers = ModifierKey.shiftMask | ModifierKey.controlMask | ModifierKey.optionMask
        | ModifierKey.commandMask

    private var entries: [Entry] = []
    private let window: TimeInterval

    public init(window: TimeInterval = ForwardedChordLedger.defaultWindow) {
        self.window = window
    }

    /// A chord was sent. `character` is the key without its modifiers (`UIKey.charactersIgnoringModifiers`), `modifiers`
    /// the Mac modifier flags, `time` any clock that runs forward (the system uptime).
    public mutating func record(character: String, modifiers: UInt64, at time: TimeInterval) {
        entries.removeAll { time - $0.time > window }
        entries.append(Entry(character: Self.normalized(character), modifiers: modifiers & Self.relevantModifiers, time: time))
        if entries.count > Self.capacity { entries.removeFirst(entries.count - Self.capacity) }
    }

    /// Whether this chord was sent within the window before `time`. Letters match whatever their case; only Shift, Control,
    /// Option and Command count (the device-dependent bits and Caps Lock do not).
    public func wasForwarded(character: String, modifiers: UInt64, at time: TimeInterval) -> Bool {
        let character = Self.normalized(character)
        let modifiers = modifiers & Self.relevantModifiers
        return entries.contains { entry in
            let age = time - entry.time
            return entry.character == character && entry.modifiers == modifiers && age >= 0 && age <= window
        }
    }

    private static func normalized(_ character: String) -> String {
        character.lowercased()
    }
}
