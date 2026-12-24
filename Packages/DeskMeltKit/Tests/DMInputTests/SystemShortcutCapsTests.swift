import Testing
@testable import DMInput

@Suite struct SystemShortcutCapsTests {
    @Test func everyShortcutHasKeyCapsThatEndWithAKeyAfterItsModifiers() {
        let modifiers: Set<String> = ["⌃", "⌥", "⇧", "⌘"]
        for shortcut in SystemShortcut.allCases {
            #expect(!shortcut.keyCaps.isEmpty, "\(shortcut)")
            for caps in shortcut.keyCaps {
                #expect(caps.count >= 2, "\(shortcut)")
                #expect(caps.dropLast().allSatisfy(modifiers.contains), "\(shortcut): modifiers first")
                #expect(!modifiers.contains(caps.last ?? ""), "\(shortcut): ends with a key")
            }
        }
    }
}
