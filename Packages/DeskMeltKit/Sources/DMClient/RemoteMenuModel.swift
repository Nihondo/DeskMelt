import DMProtocol
import Foundation
import Observation

/// The menus of the remote app whose window is key, for platforms that show them themselves (the iPad's system menu
/// bar, menus drawn by the app). The Mac builds `NSMenu`s from the same messages instead.
@MainActor @Observable
public final class RemoteMenuModel {
    /// Top-level menus, the app's own menu first (the server leaves out the Apple menu).
    public private(set) var menus: [RemoteMenuItem] = []
    /// Called when other menus are installed or removed (not when their items are refreshed).
    @ObservationIgnored public var onMenusChanged: (() -> Void)?

    @ObservationIgnored private var streamID: UInt32?
    @ObservationIgnored private var owner: ObjectIdentifier?
    @ObservationIgnored private var send: ((ControlMessage) -> Void)?
    /// Waiting for the server's answer to `refresh`, by path.
    @ObservationIgnored private var pendingRefreshes: [[MenuPathElement]: [([RemoteMenuItem]) -> Void]] = [:]
    @ObservationIgnored private var prefetchedPaths: Set<[MenuPathElement]> = []
    @ObservationIgnored private var hasOpenedMenu = false

    /// Set for a server that reads a menu only while the user has it open (Windows): submenus are never prefetched,
    /// and closing a menu is reported so that the server closes the one it opened.
    public var opensOnDemand = false

    public init() {}

    public func install(_ menus: [RemoteMenuItem], streamID: UInt32, owner: AnyObject,
                        send: @escaping (ControlMessage) -> Void) {
        self.menus = menus
        self.streamID = streamID
        self.owner = ObjectIdentifier(owner)
        self.send = send
        pendingRefreshes.removeAll()
        prefetchedPaths.removeAll()
        hasOpenedMenu = false
        runningLoad = nil
        waitingLoad = nil
        onMenusChanged?()
    }

    /// Removes the menus if `owner` installed them (its window is no longer key, or closed).
    public func uninstall(owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        if opensOnDemand, hasOpenedMenu, let streamID {
            hasOpenedMenu = false
            send?(.refreshMenu(streamID: streamID, path: []))
        }
        menus = []
        streamID = nil
        self.owner = nil
        send = nil
        pendingRefreshes.removeAll()
        prefetchedPaths.removeAll()
        hasOpenedMenu = false
        runningLoad = nil
        waitingLoad = nil
        onMenusChanged?()
    }

    /// The server's current items of the menu at `path`.
    public func update(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {
        guard streamID == self.streamID else { return }
        menus = Self.replacingChildren(in: menus, at: path[...], with: items)
        pendingRefreshes.removeValue(forKey: path)?.forEach { $0(items) }
    }

    /// Asks the server for the current state of the menu at `path` (enabled and checked items change with the remote
    /// app's state). `completion` gets the items when they arrive; it is not called if they never do.
    public func refresh(_ path: [MenuPathElement], completion: (([RemoteMenuItem]) -> Void)? = nil) {
        guard !path.isEmpty, let streamID, let send else { return }
        if opensOnDemand { hasOpenedMenu = true }
        if let completion { pendingRefreshes[path, default: []].append(completion) }
        send(.refreshMenu(streamID: streamID, path: path))
    }

    private struct Load {
        let path: [MenuPathElement]
        let complete: () -> Void
    }

    @ObservationIgnored private var runningLoad: Int?
    @ObservationIgnored private var waitingLoad: Load?
    @ObservationIgnored private var lastLoad = 0

    /// Shows the menu at `path`: asks the server for it, one menu at a time (it holds a single open menu, so requests sent
    /// together would leave another menu open than the one shown). A request that comes while another is running
    /// replaces the one waiting. `complete` is called when the items are here, after 3 s without an answer, or at once
    /// when it is replaced; the menu the server opened is closed when nothing else waits.
    public func load(_ path: [MenuPathElement], complete: @escaping () -> Void) {
        guard runningLoad != nil else {
            startLoad(Load(path: path, complete: complete))
            return
        }
        waitingLoad?.complete()
        waitingLoad = Load(path: path, complete: complete)
    }

    private func startLoad(_ load: Load) {
        lastLoad += 1
        let token = lastLoad
        runningLoad = token
        refresh(load.path) { [weak self] _ in self?.finishLoad(token, load) }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            self?.finishLoad(token, load)
        }
    }

    private func finishLoad(_ token: Int, _ load: Load) {
        guard runningLoad == token else { return }
        runningLoad = nil
        load.complete()
        if let next = waitingLoad {
            waitingLoad = nil
            startLoad(next)
        } else {
            closeOpened()
        }
    }

    /// The user closed a top-level menu: an empty-path refresh, which a server that opens menus on demand reads as
    /// "collapse what you opened" and does not answer.
    public func closeOpened() {
        guard opensOnDemand, hasOpenedMenu, let streamID else { return }
        hasOpenedMenu = false
        send?(.refreshMenu(streamID: streamID, path: []))
    }

    public func press(_ path: [MenuPathElement]) {
        guard let streamID else { return }
        hasOpenedMenu = false
        send?(.pressMenuItem(streamID: streamID, path: path))
    }

    /// The items of the menu at `path` as last known; the top-level menus for an empty path.
    public func items(at path: [MenuPathElement]) -> [RemoteMenuItem] {
        var items = menus
        for step in path {
            guard let item = Self.item(matching: step, in: items) else { return [] }
            items = item.children ?? []
        }
        return items
    }

    /// Submenus the server has not read yet (it reads a few levels at once): menus that cannot ask when they open
    /// (SwiftUI commands) refresh them in advance.
    public func unloadedSubmenuPaths() -> [[MenuPathElement]] {
        func paths(in items: [RemoteMenuItem], at parent: [MenuPathElement]) -> [[MenuPathElement]] {
            items.flatMap { item -> [[MenuPathElement]] in
                guard let children = item.children else { return [] }
                let path = item.path(in: parent)
                return children.isEmpty ? [path] : paths(in: children, at: path)
            }
        }
        return paths(in: menus, at: [])
    }

    /// Keep discovering lazy submenus after each reply on platforms whose menu bar cannot request them on opening.
    /// An empty reply is final for this installation, so genuinely empty menus never cause a request loop.
    public func prefetchUnloadedSubmenus() {
        guard !opensOnDemand else { return }
        for path in unloadedSubmenuPaths() where path.count <= 12 {
            guard let step = path.last,
                  Self.item(matching: step, in: items(at: Array(path.dropLast())))?.isEnabled == true,
                  prefetchedPaths.insert(path).inserted else { continue }
            refresh(path)
        }
    }

    /// The same item as the server finds it: by position and title, or by title when the menu changed.
    static func item(matching step: MenuPathElement, in items: [RemoteMenuItem]) -> RemoteMenuItem? {
        items.first { $0.index == step.index && $0.title == step.title } ?? items.first { $0.title == step.title }
    }

    /// Replaces a submenu in a stored tree, also used for a Dock proxy that has not connected yet.
    public static func replacingChildren(in items: [RemoteMenuItem], at path: ArraySlice<MenuPathElement>,
                                  with children: [RemoteMenuItem]) -> [RemoteMenuItem] {
        guard let step = path.first, let target = item(matching: step, in: items) else { return items }
        return items.map { item in
            guard item.index == target.index, item.title == target.title else { return item }
            var item = item
            item.children = path.count == 1 ? children
                : replacingChildren(in: item.children ?? [], at: path.dropFirst(), with: children)
            return item
        }
    }
}

extension RemoteMenuItem {
    // parity: P-menu-shortcut-text
    /// The key equivalent as a menu shows it, e.g. "⌥⌘S"; nil when there is none. Android shows a Mac's menus the same
    /// way (`dm_client_core::menu::mac_shortcut_text`); both pass `Tests/Fixtures/client/menu-shortcut-text.json`.
    public var shortcutDescription: String? {
        guard let character = keyEquivalent.first, keyEquivalent.count == 1,
              let key = Self.keyDisplay(for: character) else { return nil }
        var text = ""
        if keyModifiers & 4 != 0 { text += "⌃" }
        if keyModifiers & 2 != 0 { text += "⌥" }
        if keyModifiers & 1 != 0 { text += "⇧" }
        if keyModifiers & 8 == 0 { text += "⌘" }
        return text + key
    }

    private static func keyDisplay(for character: Character) -> String? {
        if character.unicodeScalars.count == 1, let scalar = character.unicodeScalars.first {
            switch scalar.value {
            case 0x0003, 0x000D: return "↩"
            case 0x0008, 0x007F: return "⌫"
            case 0x0009: return "⇥"
            case 0x001B: return "⎋"
            case 0x0020: return "Space"
            case 0xF700: return "↑"
            case 0xF701: return "↓"
            case 0xF702: return "←"
            case 0xF703: return "→"
            case 0xF704...0xF717: return "F\(scalar.value - 0xF704 + 1)"
            case 0xF727: return "Ins"
            case 0xF728: return "⌦"
            case 0xF729: return "↖"
            case 0xF72B: return "↘"
            case 0xF72C: return "⇞"
            case 0xF72D: return "⇟"
            case 0x0000...0x001F, 0xE000...0xF8FF: return nil
            default: break
            }
        }
        return String(character).uppercased()
    }

    /// The path of this item inside the menu at `parent`.
    public func path(in parent: [MenuPathElement]) -> [MenuPathElement] {
        parent + [MenuPathElement(index: index, title: title)]
    }
}
