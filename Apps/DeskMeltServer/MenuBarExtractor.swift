@preconcurrency import ApplicationServices
import DMProtocol
import Foundation

/// Reads an app's menu bar through Accessibility and presses its items, so the client can show the remote
/// app's menus in its own menu bar (R5). Accessibility calls are synchronous; run them off the main thread.
enum MenuBarExtractor {
    /// Levels read when the menu bar is sent: top-level menus, their items and one level of submenus.
    /// Deeper submenus arrive when the client opens them (`refreshMenu`).
    private static let menuBarDepth = 3
    private static let refreshDepth = 2
    /// Dynamic menus such as History can be long; the rest is left out.
    private static let maxItemsPerMenu = 150

    /// Top-level menus without the Apple menu (index 0), with `menuBarDepth` levels of items.
    static func menuBar(processID: pid_t) -> [RemoteMenuItem] {
        guard let menuBar = value(AXUIElementCreateApplication(processID), kAXMenuBarAttribute, as: AXUIElement.self) else { return [] }
        let items = children(of: menuBar)
        return items.indices.dropFirst().prefix(maxItemsPerMenu).map { item(items[$0], index: $0, depth: menuBarDepth - 1) }
    }

    /// Current items of the menu at `path` (a top-level menu or a submenu).
    static func items(processID: pid_t, path: [MenuPathElement]) -> [RemoteMenuItem]? {
        guard let element = element(processID: processID, path: path) else { return nil }
        return item(element, index: path.last?.index ?? 0, depth: refreshDepth).children
    }

    @discardableResult
    static func press(processID: pid_t, path: [MenuPathElement]) -> Bool {
        guard let element = element(processID: processID, path: path) else { return false }
        return AXUIElementPerformAction(element, kAXPressAction as CFString) == .success
    }

    /// Follows the path from the menu bar, matching by index and falling back to the title if the menu changed; a title
    /// that two siblings share is refused then, so a changed menu never presses another command (`MenuPathMatcher`,
    /// the rule the Windows server shares).
    private static func element(processID: pid_t, path: [MenuPathElement]) -> AXUIElement? {
        guard var current = value(AXUIElementCreateApplication(processID), kAXMenuBarAttribute, as: AXUIElement.self) else { return nil }
        for (depth, step) in path.enumerated() {
            // The menu bar lists its items directly; a menu bar item or menu item holds one AXMenu with the items.
            let siblings = depth == 0 ? children(of: current) : children(of: children(of: current).first)
            // An item's index is its position here, so an exact match at that position is what the matcher would
            // pick; only a changed menu needs every sibling's title (one Accessibility call each).
            if siblings.indices.contains(step.index), title(of: siblings[step.index]) == step.title {
                current = siblings[step.index]
                continue
            }
            let items = siblings.indices.map { (index: $0, title: title(of: siblings[$0])) }
            guard let position = MenuPathMatcher.position(of: step, in: items) else { return nil }
            current = siblings[position]
        }
        return current
    }

    private static func item(_ element: AXUIElement, index: Int, depth: Int) -> RemoteMenuItem {
        let title = title(of: element)
        let menu = children(of: element).first
        var submenu: [RemoteMenuItem]?
        if let menu, depth > 0 {
            let items = children(of: menu)
            submenu = items.indices.prefix(maxItemsPerMenu).map { item(items[$0], index: $0, depth: depth - 1) }
        } else if menu != nil {
            submenu = []
        }
        return RemoteMenuItem(
            index: index, title: title,
            isEnabled: value(element, kAXEnabledAttribute, as: Bool.self) ?? true,
            isSeparator: title.isEmpty && menu == nil,
            isChecked: !(value(element, kAXMenuItemMarkCharAttribute, as: String.self) ?? "").isEmpty,
            keyEquivalent: value(element, kAXMenuItemCmdCharAttribute, as: String.self) ?? "",
            keyModifiers: value(element, kAXMenuItemCmdModifiersAttribute, as: Int.self) ?? 0,
            children: submenu)
    }

    private static func title(of element: AXUIElement) -> String {
        value(element, kAXTitleAttribute, as: String.self) ?? ""
    }

    private static func children(of element: AXUIElement?) -> [AXUIElement] {
        guard let element else { return [] }
        return value(element, kAXChildrenAttribute, as: [AXUIElement].self) ?? []
    }

    private static func value<T>(_ element: AXUIElement, _ attribute: String, as type: T.Type) -> T? {
        var value: AnyObject?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? T
    }
}
