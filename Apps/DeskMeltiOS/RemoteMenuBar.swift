import DMClient
import DMLocalization
import DMProtocol
import OSLog
import UIKit

/// Keeps the enabled state of the remote Edit menu close to the selection, so that Copy and Cut are right the first time
/// the menu bar is opened (I-41). The menu bar cannot be updated while it is open, and the state asked for when it opens
/// arrives after it is shown: so the state is asked for a moment after the user's last input, while the menu is closed
/// (the answer revalidates the menu bar, `IOSClientPlatform.updateMenus`). Servers that read menus only while they are open
/// are left alone (`RemoteMenuModel.opensOnDemand`).
@MainActor
final class RemoteMenuStateRefresher {
    /// Input that follows another within this time counts as one burst (typing, a drag selection).
    static let settleDelay: Duration = .milliseconds(300)

    private var task: Task<Void, Never>?

    /// The user touched, clicked or pressed a key while a remote window is shown.
    func noteInput(model: RemoteMenuModel) {
        guard !model.opensOnDemand else { return }
        task?.cancel()
        task = Task { @MainActor [weak model] in
            try? await Task.sleep(for: Self.settleDelay)
            guard !Task.isCancelled, let model, !model.opensOnDemand else { return }
            for path in RemoteMenuBar.clipboardMenuPaths(model: model) { model.refresh(path) }
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
    }
}

/// The iPad's menu bar (iPadOS 26 and later) while a remote window is shown: DeskMelt's app menu, then the remote
/// app's menus, the same as behind the Menus button, with their key equivalents. DeskMelt's File, Edit, Format and View
/// make way for them, as on the Mac; Window and Help stay (the system keeps them, with their items, whatever the builder
/// does).
///
/// A key equivalent is shown only where it is not taken: the menu bar dropped the whole remote app menu when its key
/// commands repeated the system's (⌘Q, ⌘H; DeskMelt's own menus hold only ⌘, and ⌘?). Items whose key equivalent is
/// in the menu bar already or reserved by the system come without one, and so does everything in the remote app menu,
/// where Quit, Hide and Settings live.
///
/// Items are commands whose property list holds their path (`AppDelegate.chooseRemoteMenuItem`). The menus are rebuilt
/// when another app's menus come or a menu's items change; when a menu is shown, `AppDelegate.validate(_:)` gives each
/// item its last known state and asks the server for the current one, which revalidates the menu when it arrives.
///
/// The menu bar cannot tell when a menu opens, only validate the commands in it, so a menu with no commands is never
/// asked for. A server that reads a menu only while it is open (Windows) sends the menus of WinUI and WPF apps empty:
/// each holds a deferred element (`loadingElement`), which UIKit asks for its items whenever the menu is shown and
/// fills in without rebuilding the menu bar; a rebuild closed the menu that was open. `AppDelegate`/`updateMenus` leave
/// the menu bar alone when the items of such a menu arrive.
@MainActor
enum RemoteMenuBar {
    static func build(_ builder: any UIMenuBuilder, model: RemoteMenuModel) {
        guard !model.menus.isEmpty else { return }
        for menu in [UIMenu.Identifier.file, .edit, .format, .view] { builder.remove(menu: menu) }
        let taken = KeyChords()
        for menu in [UIMenu.Identifier.application, .window, .help] {
            builder.menu(for: menu).map(taken.insertAll)
        }
        let menus = model.menus.enumerated().map { offset, menu in
            UIMenu(title: menu.title, identifier: UIMenu.Identifier("com.dmng.deskmelt.remote-menu.\(offset)"),
                   children: elements(at: menu.path(in: []), model: model,
                                      taken: offset == 0 && !model.opensOnDemand ? .all : taken))
        }
        // Each one after the app menu, last first, so that they keep their order.
        for menu in menus.reversed() { builder.insertSibling(menu, afterMenu: .application) }
    }

    /// The path a command carries in its property list (see `element(for:at:)`).
    static func path(from propertyList: Any?) -> [MenuPathElement]? {
        guard let steps = propertyList as? [[String: Any]] else { return nil }
        return steps.compactMap { step in
            guard let index = step["index"] as? Int, let title = step["title"] as? String else { return nil }
            return MenuPathElement(index: index, title: title)
        }
    }

    /// Stands in for the items of a menu the server has not read (UIKit shows a spinner meanwhile): shown, it asks the
    /// server for them (`RemoteMenuModel.load`) and gets them in place. Without key equivalents, since it is asked again each time
    /// the menu is shown. If the server does not answer within 3 s the menu stays empty until it is shown again.
    private static func loadingElement(for path: [MenuPathElement], model: RemoteMenuModel) -> UIMenuElement {
        UIDeferredMenuElement.uncached { completion in
            nonisolated(unsafe) let completion = completion
            Task { @MainActor in
                #if DEBUG
                menuLog.notice("menu bar asks for \(path.map(\.title).joined(separator: " > "), privacy: .public)")
                #endif
                model.load(path) {
                    completion(elements(at: path, model: model, taken: .all))
                }
            }
        }
    }

    /// A menu is asked for its state again only after this long, so that the commands validated together when it is shown
    /// send one request; shown again later (the remote app's state changed meanwhile) it asks again.
    static let refreshInterval: TimeInterval = 1

    /// Gives a command the state its item has now; asks the server for the state of the menu it is in, at most once per
    /// `refreshInterval`.
    static func validate(_ command: UICommand, model: RemoteMenuModel, refreshed: inout [[MenuPathElement]: Date],
                         now: Date = Date()) {
        guard let path = path(from: command.propertyList), let step = path.last else { return }
        let menuPath = Array(path.dropLast())
        guard let item = model.items(at: menuPath).first(where: { $0.index == step.index && $0.title == step.title }) else { return }
        command.attributes = item.isEnabled ? [] : .disabled
        command.state = item.isChecked ? .on : .off
        if let last = refreshed[menuPath], now.timeIntervalSince(last) < refreshInterval { return }
        refreshed[menuPath] = now
        model.refresh(menuPath)
    }

    /// The top-level menus whose items hold the clipboard shortcuts (⌘C): the state of Copy and Cut follows the selection,
    /// so it is what goes stale between two uses of the menu (`RemoteMenuStateRefresher`).
    static func clipboardMenuPaths(model: RemoteMenuModel) -> [[MenuPathElement]] {
        model.menus.compactMap { menu in
            let path = menu.path(in: [])
            // ⌘C itself (no ⇧, ⌥ or ⌃ in the item's modifiers): Copy and Cut, not ⌥⌘C items of Format or View.
            return model.items(at: path).contains { $0.keyEquivalent.lowercased() == "c" && $0.keyModifiers == 0 } ? path : nil
        }
    }

    /// Separators become inline groups.
    private static func elements(at path: [MenuPathElement], model: RemoteMenuModel, taken: KeyChords) -> [UIMenuElement] {
        if model.opensOnDemand, !path.isEmpty, model.items(at: path).isEmpty { return [loadingElement(for: path, model: model)] }
        var groups: [[UIMenuElement]] = [[]]
        for item in model.items(at: path) {
            if item.isSeparator {
                groups.append([])
            } else {
                groups[groups.count - 1].append(element(for: item, at: item.path(in: path), model: model, taken: taken))
            }
        }
        let nonEmpty = groups.filter { !$0.isEmpty }
        guard nonEmpty.count > 1 else { return nonEmpty.first ?? [] }
        return nonEmpty.map { UIMenu(options: .displayInline, children: $0) }
    }

    private static func element(for item: RemoteMenuItem, at path: [MenuPathElement], model: RemoteMenuModel,
                                taken: KeyChords) -> UIMenuElement {
        let attributes: UIMenuElement.Attributes = item.isEnabled ? [] : .disabled
        if item.children != nil {
            // A menu cannot be disabled; a disabled submenu is a disabled item without one.
            guard item.isEnabled else { return UIAction(title: item.title, attributes: .disabled) { _ in } }
            return UIMenu(title: item.title, children: elements(at: path, model: model, taken: taken))
        }
        let state: UIMenuElement.State = item.isChecked ? .on : .off
        let action = #selector(AppDelegate.chooseRemoteMenuItem(_:))
        let propertyList = path.map { ["index": $0.index, "title": $0.title] as [String: Any] }
        guard let (input, modifiers) = keyEquivalent(of: item), taken.insert(input: input, modifiers: modifiers) else {
            return UICommand(title: item.title, action: action, propertyList: propertyList, attributes: attributes, state: state)
        }
        return UIKeyCommand(title: item.title, action: action, input: input, modifierFlags: modifiers,
                            propertyList: propertyList, attributes: attributes, state: state)
    }

    /// The remote key equivalent (`keyModifiers`: shift 1, option 2, control 4, no command 8).
    private static func keyEquivalent(of item: RemoteMenuItem) -> (String, UIKeyModifierFlags)? {
        guard let character = item.keyEquivalent.first, item.keyEquivalent.count == 1,
              let input = keyInput(for: character) else { return nil }
        var modifiers: UIKeyModifierFlags = item.keyModifiers & 8 == 0 ? .command : []
        if item.keyModifiers & 1 != 0 { modifiers.insert(.shift) }
        if item.keyModifiers & 2 != 0 { modifiers.insert(.alternate) }
        if item.keyModifiers & 4 != 0 { modifiers.insert(.control) }
        return (input, modifiers)
    }

    private static func keyInput(for character: Character) -> String? {
        if character.unicodeScalars.count == 1, let scalar = character.unicodeScalars.first {
            switch scalar.value {
            case 0x001B: return UIKeyCommand.inputEscape
            case 0xF700: return UIKeyCommand.inputUpArrow
            case 0xF701: return UIKeyCommand.inputDownArrow
            case 0xF702: return UIKeyCommand.inputLeftArrow
            case 0xF703: return UIKeyCommand.inputRightArrow
            case 0xF704: return UIKeyCommand.f1
            case 0xF705: return UIKeyCommand.f2
            case 0xF706: return UIKeyCommand.f3
            case 0xF707: return UIKeyCommand.f4
            case 0xF708: return UIKeyCommand.f5
            case 0xF709: return UIKeyCommand.f6
            case 0xF70A: return UIKeyCommand.f7
            case 0xF70B: return UIKeyCommand.f8
            case 0xF70C: return UIKeyCommand.f9
            case 0xF70D: return UIKeyCommand.f10
            case 0xF70E: return UIKeyCommand.f11
            case 0xF70F: return UIKeyCommand.f12
            case 0xF728: return UIKeyCommand.inputDelete
            case 0xF729: return UIKeyCommand.inputHome
            case 0xF72B: return UIKeyCommand.inputEnd
            case 0xF72C: return UIKeyCommand.inputPageUp
            case 0xF72D: return UIKeyCommand.inputPageDown
            case 0xE000...0xF8FF: return nil
            default: break
            }
        }
        return String(character).lowercased()
    }
}

/// Key equivalents already in the menu bar.
@MainActor
private final class KeyChords {
    /// Taken by the system without a menu item: quit, hide, hide others, minimize, the app switcher, Spotlight,
    /// screenshots, lock screen, full screen.
    private static let reserved: [(String, UIKeyModifierFlags)] = [
        ("q", .command), ("h", .command), ("h", [.command, .alternate]), ("m", .command), ("\t", .command),
        (" ", .command), ("3", [.command, .shift]), ("4", [.command, .shift]), ("5", [.command, .shift]),
        ("q", [.command, .control]), ("f", [.command, .control]),
    ]
    /// Takes every chord: for menus that get no key equivalents at all.
    static let all = KeyChords(isFull: true)

    private var chords: Set<String> = []
    private let isFull: Bool

    init(isFull: Bool = false) {
        self.isFull = isFull
        for (input, modifiers) in Self.reserved { insert(input: input, modifiers: modifiers) }
    }

    func insertAll(from menu: UIMenu) {
        for element in menu.children {
            if let command = element as? UIKeyCommand, let input = command.input {
                insert(input: input, modifiers: command.modifierFlags)
            } else if let submenu = element as? UIMenu {
                insertAll(from: submenu)
            }
        }
    }

    /// False when the chord is taken already.
    @discardableResult
    func insert(input: String, modifiers: UIKeyModifierFlags) -> Bool {
        guard !isFull else { return false }
        return chords.insert("\(modifiers.rawValue)|\(input.lowercased())").inserted
    }
}

#if DEBUG
private let menuLog = Logger(subsystem: "com.dmng.deskmelt", category: "menus")
#endif
