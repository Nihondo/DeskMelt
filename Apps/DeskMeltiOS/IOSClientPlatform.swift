import DMClient
import DMProtocol
import UIKit

/// The iPad and iPhone side of the shared client: remote windows take turns on one stage.
@MainActor
final class IOSClientPlatform: ClientPlatform {
    private let stage: WindowStage
    private let settings: ClientSettings
    private let pasteboard = IOSClipboard()

    init(stage: WindowStage, settings: ClientSettings) {
        self.stage = stage
        self.settings = settings
    }

    var deviceName: String { UIDevice.current.name }
    /// The layout that applies now (the setting, what "Identify Keyboard" found, what the keys showed): the hello says it, and
    /// `HostConnection` tells a Mac server when it changes (protocol 26). Nil lets the server type with its own keyboard layout.
    var keyboardType: UInt32? { stage.screenKeyboard.keyboardType ?? stage.resolvedLayout.keyboardType }
    var mainDisplayScale: Double {
        let scale = UITraitCollection.current.displayScale
        return Double(scale > 0 ? scale : 2)
    }
    var clipboard: (any ClipboardAccess)? { pasteboard }
    var drawsRemotePointer: Bool { true }

    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String,
                    serverPlatform: ServerPlatform) -> any RemoteWindowSession {
        let surface = RemoteSurface(started: started, hostName: hostName, hostKey: hostKey, serverPlatform: serverPlatform,
                                    stage: stage, sizeMode: settings.windowSizeMode)
        surface.closeButtonAction = { [settings] in settings.closeButtonAction }
        return surface
    }

    /// Shown by the iPad's menu bar (iPadOS 26 and later) or by menus drawn on the stage.
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession,
                      send: @escaping (ControlMessage) -> Void) {
        stage.menus.opensOnDemand = (owner as? RemoteSurface)?.serverPlatform == .windows
        stage.menus.install(menus, streamID: streamID, owner: owner, send: send)
        // The iPad's menu bar cannot ask when a menu opens; submenus the server did not read come now.
        stage.menus.prefetchUnloadedSubmenus()
    }

    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {
        let before = stage.menus.items(at: path)
        let titles = before.map(\.title)
        stage.menus.update(streamID: streamID, path: path, items: items)
        // A server that opens menus on demand answers the deferred elements of the menu bar, which put the items in place:
        // rebuilding now would close the menu that is open. Revalidating is needed only when the state of an item
        // changed (checked/enabled while the remote app ran on), since the commands keep the state they were validated with.
        if stage.menus.opensOnDemand {
            if titles.isEmpty { return }
            if items.map(\.title) == titles {
                let states = { (list: [RemoteMenuItem]) in list.map { [$0.isEnabled, $0.isChecked] } }
                if states(before) != states(items) { UIMenuSystem.main.setNeedsRevalidate() }
                return
            }
        }
        // The menu bar's commands carry the state they were validated with; new or removed items need new commands.
        if items.map(\.title) == titles {
            UIMenuSystem.main.setNeedsRevalidate()
        } else {
            UIMenuSystem.main.setNeedsRebuild()
        }
        stage.menus.prefetchUnloadedSubmenus()
    }
}
