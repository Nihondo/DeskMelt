// parity: P-menu-shape
/// Whether an open remote menu can take a menu read again in place: rebuilding a menu that is open breaks its tracking
/// (AppKit) or makes it blank and refill before the user's eyes (Windows), so a menu with the same items only takes their
/// states, and a changed one waits until it is closed. The same items means the same number, separators in the same places,
/// and every other item with the same title and with a submenu or not; enabled, checked, the key equivalent, the position
/// number and a submenu's own items may differ. The Windows client has the same rule (`dm-client-core/src/menu_shape.rs`);
/// both pass `Tests/Fixtures/client/menu-shape.json`.
public enum RemoteMenuShape {
    /// What is compared of an item that is shown.
    public struct Entry: Equatable, Sendable {
        public var isSeparator: Bool
        public var title: String
        public var hasSubmenu: Bool

        public init(isSeparator: Bool, title: String, hasSubmenu: Bool) {
            self.isSeparator = isSeparator
            self.title = title
            self.hasSubmenu = hasSubmenu
        }

        public init(_ item: RemoteMenuItem) {
            self.init(isSeparator: item.isSeparator, title: item.title, hasSubmenu: item.children != nil)
        }
    }

    /// Whether the menu showing `current` can take `items` in place.
    public static func matches(_ current: [Entry], _ items: [RemoteMenuItem]) -> Bool {
        guard current.count == items.count else { return false }
        for (entry, item) in zip(current, items) {
            if entry.isSeparator != item.isSeparator { return false }
            if !item.isSeparator, entry.title != item.title || entry.hasSubmenu != (item.children != nil) { return false }
        }
        return true
    }
}
