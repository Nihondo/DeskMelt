import AppKit
import DMProtocol

extension NSMenuItem {
    /// Shows a remote item's state: enabled, checked and its key equivalent.
    func applyState(of remote: RemoteMenuItem) {
        isEnabled = remote.isEnabled
        state = remote.isChecked ? .on : .off
        applyKeyEquivalent(of: remote)
    }

    /// Shows a remote item's key equivalent. `kAXMenuItemCmdModifiersAttribute`: shift 1, option 2, control 4, no command 8.
    func applyKeyEquivalent(of remote: RemoteMenuItem) {
        guard let character = remote.keyEquivalent.first, remote.keyEquivalent.count == 1 else {
            keyEquivalent = ""
            keyEquivalentModifierMask = []
            return
        }
        var modifiers: NSEvent.ModifierFlags = remote.keyModifiers & 8 == 0 ? [.command] : []
        if remote.keyModifiers & 1 != 0 { modifiers.insert(.shift) }
        if remote.keyModifiers & 2 != 0 { modifiers.insert(.option) }
        if remote.keyModifiers & 4 != 0 { modifiers.insert(.control) }
        // Accessibility reports letters in uppercase; NSMenuItem expects lowercase plus .shift in the modifier mask
        // so non-cased keys (function keys, Tab, digits, symbols) keep Shift as well.
        keyEquivalent = String(character).lowercased()
        keyEquivalentModifierMask = modifiers
    }
}

extension NSMenu {
    /// Updates the items' states when the menu has the same items as `items` (titles, separators and submenus in the same
    /// places, `RemoteMenuShape`); false, and nothing changed, when it does not: the caller fills it again. The remote menus
    /// of the client's windows (`RemoteMenuBuilder`) and of the Dock proxies (`ProxyMenuBar`) use it alike.
    func applyStatesInPlace(from items: [RemoteMenuItem]) -> Bool {
        let shown = self.items.map {
            RemoteMenuShape.Entry(isSeparator: $0.isSeparatorItem, title: $0.title, hasSubmenu: $0.submenu != nil)
        }
        guard RemoteMenuShape.matches(shown, items) else { return false }
        for (menuItem, remote) in zip(self.items, items) where !remote.isSeparator {
            menuItem.applyState(of: remote)
        }
        return true
    }
}
