import AppKit
import DMProtocol
import XCTest

/// M-22: SwiftUI rebuilds the main menu and drops what `RemoteMenuBuilder` inserted; the remote menus must come back.
@MainActor
final class RemoteMenuBuilderTests: XCTestCase {
    private final class Owner {}

    private var savedMenu: NSMenu?

    override func setUp() {
        savedMenu = NSApplication.shared.mainMenu
    }

    override func tearDown() {
        NSApplication.shared.mainMenu = savedMenu
    }

    private func makeMainMenu() -> NSMenu {
        let menu = NSMenu()
        for title in ["DeskMelt", "File", "Edit"] {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            item.submenu = NSMenu(title: title)
            menu.addItem(item)
        }
        let client = NSMenuItem(title: "DeskMelt Controls", action: nil, keyEquivalent: "")
        client.identifier = ClientMenuShortcuts.menuIdentifier
        client.submenu = NSMenu()
        menu.addItem(client)
        return menu
    }

    /// The restore runs on the next main-queue turn.
    private func pump() async {
        try? await Task.sleep(nanoseconds: 100_000_000)
    }

    private func visibleTitles(_ menu: NSMenu) -> [String] {
        menu.items.filter { !$0.isHidden }.map(\.title)
    }

    func testRemoteMenusComeBackAfterTheMainMenuLosesThem() async {
        let mainMenu = makeMainMenu()
        NSApplication.shared.mainMenu = mainMenu
        let owner = Owner()
        RemoteMenuBuilder.shared.install([RemoteMenuItem(index: 0, title: "Remote File", children: [])], streamID: 1,
                                         owner: owner) { _ in }
        XCTAssertEqual(visibleTitles(mainMenu), ["DeskMelt", "Remote File", "DeskMelt Controls"])

        // What a SwiftUI rebuild does: the inserted item vanishes and the hidden menus show again.
        let inserted = mainMenu.items[1]
        mainMenu.removeItem(inserted)
        mainMenu.items.forEach { $0.isHidden = false }
        await pump()
        XCTAssertEqual(visibleTitles(mainMenu), ["DeskMelt", "Remote File", "DeskMelt Controls"])
        XCTAssertTrue(mainMenu.items[1] === inserted)

        RemoteMenuBuilder.shared.uninstall(owner: owner)
        XCTAssertEqual(visibleTitles(mainMenu), ["DeskMelt", "File", "Edit", "DeskMelt Controls"])
    }

    func testRemoteMenusSurviveAReplacedMainMenu() async {
        NSApplication.shared.mainMenu = makeMainMenu()
        let owner = Owner()
        RemoteMenuBuilder.shared.install([RemoteMenuItem(index: 0, title: "Remote File", children: [])], streamID: 1,
                                         owner: owner) { _ in }
        let replacement = makeMainMenu()
        NSApplication.shared.mainMenu = replacement
        await pump()
        XCTAssertEqual(visibleTitles(replacement), ["DeskMelt", "Remote File", "DeskMelt Controls"])

        RemoteMenuBuilder.shared.uninstall(owner: owner)
        XCTAssertEqual(visibleTitles(replacement), ["DeskMelt", "File", "Edit", "DeskMelt Controls"])
    }
}
