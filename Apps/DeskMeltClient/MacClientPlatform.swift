import AppKit
import Carbon
import DMClient
import DMProtocol

/// The Mac side of the shared client: native windows, the menu bar and the general pasteboard.
@MainActor
final class MacClientPlatform: ClientPlatform {
    private let pasteboard = MacClipboard()
    private let menuModel = RemoteMenuModel()

    var deviceName: String { Host.current().localizedName ?? "Mac" }
    var keyboardType: UInt32? { UInt32(LMGetKbdType()) }
    var mainDisplayScale: Double { Double(NSScreen.main?.backingScaleFactor ?? 2) }
    var clipboard: (any ClipboardAccess)? { pasteboard }
    var acceptsVideoCanvas: Bool { true }
    var drawsRemotePointer: Bool { true }

    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String,
                    serverPlatform: ServerPlatform) -> any RemoteWindowSession {
        let controller = RemoteWindowController(started: started, hostName: hostName, hostKey: hostKey, serverPlatform: serverPlatform)
        // A display belongs to no remote app; it counts as one of DeskMelt's own windows.
        if !started.window.isDisplay {
            DockProxyManager.shared.register(controller, hostKey: hostKey, hostName: hostName)
        }
        return controller
    }

    func didPresentAppLaunch(_ session: any RemoteWindowSession) {
        guard let window = (session as? RemoteWindowController)?.window else { return }
        // The launch URL was delivered without activating the app/server list. Order the actual target first.
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    /// In the app's Dock proxy, which owns the menu bar while proxies run; otherwise in DeskMelt's menu bar.
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession,
                      send: @escaping (ControlMessage) -> Void) {
        let onDemand = (owner as? RemoteWindowController)?.serverPlatform == .windows
        menuModel.opensOnDemand = onDemand
        menuModel.install(menus, streamID: streamID, owner: owner, send: send)
        var installedInProxy = false
        if let controller = owner as? RemoteWindowController {
            installedInProxy = DockProxyManager.shared.installMenus(menus, streamID: streamID, owner: controller, send: send)
        }
        if !installedInProxy {
            RemoteMenuBuilder.shared.install(menus, streamID: streamID, owner: owner, opensOnDemand: onDemand, send: send)
        }
        menuModel.prefetchUnloadedSubmenus()
    }

    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {
        menuModel.update(streamID: streamID, path: path, items: items)
        if !DockProxyManager.shared.updateMenus(streamID: streamID, path: path, items: items) {
            RemoteMenuBuilder.shared.update(streamID: streamID, path: path, items: items)
        }
        menuModel.prefetchUnloadedSubmenus()
    }

    func appIconReceived(_ png: Data?, bundleID: String, hostKey: String) {
        DockProxyManager.shared.appIconReceived(png, bundleID: bundleID, hostKey: hostKey)
    }
}

@MainActor
private final class MacClipboard: ClipboardAccess {
    var changeCount: Int { PasteboardBridge.changeCount }
    func read() -> ClipboardContent? { PasteboardBridge.read() }
    func write(_ content: ClipboardContent) -> Int { PasteboardBridge.write(content) }
}
