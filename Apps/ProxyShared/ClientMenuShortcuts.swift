import AppKit

/// Commands that stay local even when their setting lives outside the menu.
@MainActor
final class ClientMenuShortcuts {
    static let menuIdentifier = NSUserInterfaceItemIdentifier("com.dmng.deskmelt.client-menu")
    private var monitor: Any?

    func start(perform: @escaping @MainActor (Int) -> Void) {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard let character = event.charactersIgnoringModifiers,
                  let command = Self.command(character: character, modifiers: event.modifierFlags) else { return event }
            if !event.isARepeat { perform(command) }
            return nil
        }
    }

    static func command(character: String, modifiers: NSEvent.ModifierFlags) -> Int? {
        guard modifiers.intersection([.command, .control, .option, .shift]) == [.command, .control, .option] else { return nil }
        return ["w": 3, "c": 12, "s": 13, "t": 9, "j": 11, "i": 4, "g": 22][character.lowercased()]
    }

    static func isStatisticsShortcut(character: String, modifiers: NSEvent.ModifierFlags) -> Bool {
        command(character: character, modifiers: modifiers) == 4
    }
}
