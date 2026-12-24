import AppKit
import DMProtocol
import OSLog

/// A Dock proxy (Phase 10): DeskMelt copies this app once per remote app (name, badged icon, ad-hoc signature) and
/// launches it while that app's windows are open, so that the remote app has an icon of its own in the Dock and
/// the app switcher. It has no windows. When it becomes active (Dock click, ⌘Tab), it hands activation to DeskMelt,
/// which brings the app's windows to the front. Its menu bar shows what DeskMelt sends (`ProxyMenuBar`).
///
/// Launched as `DeskMeltProxy --parent-pid <DeskMelt's pid> --socket <path> --key <bundle key> --handoff-delay <seconds>`.
@MainActor
final class ProxyAppDelegate: NSObject, NSApplicationDelegate {
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "DockProxy")
    private let parent: NSRunningApplication
    private let channel: ProxyChannel
    private let key: String
    private let menuBar = ProxyMenuBar()
    private let shortcuts = ClientMenuShortcuts()
    private var parentExit: DispatchSourceProcess?
    private let handoffDelay: TimeInterval
    private var handoff: DispatchWorkItem?
    /// The hand-over came while a menu was open (clicking the menu bar activates the proxy); it waits for the menu.
    private var isHandoffPending = false
    /// DeskMelt wants the proxy to stay active while the pointer is over the menu bar (`holdActivation`).
    private var isHeld = false

    init(parent: NSRunningApplication, socketPath: String, key: String, handoffDelay: TimeInterval) {
        self.parent = parent
        channel = ProxyChannel(socketPath: socketPath)
        self.key = key
        self.handoffDelay = handoffDelay
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        menuBar.install(remote: [], deskMelt: [])
        shortcuts.start { [channel] command in
            channel.send(.choose(source: .deskMelt, path: [MenuPathElement(index: command, title: "")]))
        }
        menuBar.onRefresh = { [channel] source, path, id in channel.send(.refreshMenu(source: source, path: path, clientMenuID: id)) }
        menuBar.onChoose = { [channel] source, path, id in channel.send(.choose(source: source, path: path, clientMenuID: id)) }
        menuBar.onReleaseClientMenus = { [channel] ids in channel.send(.releaseClientMenus(ids)) }
        menuBar.onEndTracking = { [weak self] in
            guard let self, self.isHandoffPending, NSApp.isActive else { return }
            self.isHandoffPending = false
            self.handOver()
        }
        channel.start { [weak self] event in self?.handle(event) }

        let source = DispatchSource.makeProcessSource(identifier: parent.processIdentifier, eventMask: .exit, queue: .main)
        source.setEventHandler { NSApp.terminate(nil) }
        source.resume()
        parentExit = source
        if parent.isTerminated { NSApp.terminate(nil) }
    }

    private func handle(_ event: ProxyChannel.Event) {
        switch event {
        case .ready:
            channel.send(.hello(key: key))
        case .message(.setMenus(let remote, let deskMelt, let hasApplicationMenu, let loadingTitle, let applicationMenu, let id)):
            menuBar.install(remote: remote, deskMelt: deskMelt, hasApplicationMenu: hasApplicationMenu ?? true,
                            loadingTitle: loadingTitle ?? "Loading…", applicationMenu: applicationMenu ?? [], clientMenuID: id)
        case .message(.updateMenu(let source, let path, let items, let id, let previousID)):
            menuBar.update(source: source, path: path, items: items, clientMenuID: id, replacesClientMenuID: previousID)
        case .message(.holdActivation(let isHeld)):
            self.isHeld = isHeld
            guard !isHeld, NSApp.isActive, handoff == nil else { return }
            if menuBar.isTracking {
                isHandoffPending = true
            } else {
                handOver()
            }
        case .message(.setIcon(let png)):
            if let image = NSImage(data: png) { NSApp.applicationIconImage = image }
        case .message(.requestAttention):
            // The Dock bounces only while this proxy is not the active app; a request while active returns 0.
            let request = NSApp.requestUserAttention(.informationalRequest)
            Self.logger.notice("proxy \(self.key, privacy: .public) asked the Dock to bounce: request \(request), active \(NSApp.isActive)")
        case .message:
            break
        case .closed:
            // DeskMelt quit or no longer shows this app.
            NSApp.terminate(nil)
        }
    }

    /// DeskMelt cannot take activation on its own (cooperative activation): the active app hands it over.
    /// Not at once: the menu bar on screen only switches to this proxy's menus if it stays active a moment; handed
    /// over at once, the previous app's menus stay on screen although this proxy owns the menu bar (Phase 10).
    func applicationDidBecomeActive(_ notification: Notification) {
        // Handed over when DeskMelt releases it (the pointer left the menu bar).
        guard !isHeld else { return }
        let handoff = DispatchWorkItem { [weak self] in
            guard let self else { return }
            if self.menuBar.isTracking {
                self.isHandoffPending = true
            } else {
                self.handOver()
            }
        }
        self.handoff = handoff
        DispatchQueue.main.asyncAfter(deadline: .now() + handoffDelay, execute: handoff)
    }

    private func handOver() {
        handoff = nil
        parent.activate(from: .current, options: [])
    }

    /// The user went on to another app (⌘Tab through the proxy) before the hand-over.
    func applicationDidResignActive(_ notification: Notification) {
        handoff?.cancel()
        handoff = nil
        isHandoffPending = false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        channel.send(.launchApp)
        return false
    }
}

let arguments = CommandLine.arguments

func argument(_ name: String) -> String? {
    guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else { return nil }
    return arguments[index + 1]
}

/// A pinned bundle has no runtime arguments. Deliver its opaque key, then let the real client
/// start a separate menu proxy after opening the remote window.
@MainActor
final class BootstrapDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        guard let request = ProxyLaunchRequest(info: Bundle.main.infoDictionary ?? [:]) else {
            finish(error: CocoaError(.fileReadCorruptFile))
            return
        }
        request.forward { [weak self] error in self?.finish(error: error) }
    }

    private func finish(error: Error?) {
        if error != nil {
            let alert = NSAlert()
            let japanese = Locale.preferredLanguages.first?.hasPrefix("ja") == true
            alert.messageText = japanese ? "アプリを開けませんでした" : "Could Not Open App"
            alert.informativeText = japanese
                ? "DeskMeltを開き、対象アプリを固定し直してください。"
                : "Open DeskMelt, then open the remote app and pin it again."
            NSApp.activate()
            alert.runModal()
        }
        NSApp.terminate(nil)
    }
}

let app = NSApplication.shared
let delegate: any NSApplicationDelegate
if let parentID = argument("--parent-pid").flatMap(pid_t.init),
   let parent = NSRunningApplication(processIdentifier: parentID),
   let socketPath = argument("--socket"), let key = argument("--key") {
    delegate = ProxyAppDelegate(parent: parent, socketPath: socketPath, key: key,
                                handoffDelay: argument("--handoff-delay").flatMap(TimeInterval.init) ?? 0.15)
} else if arguments.contains("--parent-pid") || arguments.contains("--socket") || arguments.contains("--key") {
    // A damaged/stale internal invocation is not a user launch.
    exit(1)
} else {
    delegate = BootstrapDelegate()
}
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
