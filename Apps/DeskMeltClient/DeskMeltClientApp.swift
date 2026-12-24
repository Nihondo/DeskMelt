import AppKit
import DMClient
import DMClientUI
import DMInput
import DMLocalization
import DMProtocol
import DMTransport
import SwiftUI
import UniformTypeIdentifiers

@main
struct DeskMeltClientApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var manager: ConnectionManager
    @State private var discovery = PeerDiscovery()

    init() {
        _ = AppUpdateController.shared  // Starts the scheduled update checks.
        let manager = ConnectionManager(platform: MacClientPlatform(), iconCache: AppIconCache())
        _manager = State(initialValue: manager)
        PairingLinkPrompt.shared.manager = manager
        DockProxyManager.shared.start(manager: manager)
        ClientMenuController.shared.start(manager: manager)
        // Notifications from the servers: the click on one comes back through the manager.
        RemoteNotificationPresenter.shared.install(manager: manager)
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { _ in
            Task { @MainActor in manager.reconnectNow() }
        }
    }

    var body: some Scene {
        Window("DeskMelt", id: "hosts") {
            MainView(manager: manager, peerProvider: discovery) {
                AccessibilityBanner()
            }
            .environment(\.allowsMainScreenHints, !RemoteWindowHint.isSuppressed && !OnboardingCenter.shared.isWelcomeShown)
            .environment(\.romanInputOnly, macRomanInputOnly)
            .frame(minWidth: 640, minHeight: 420)
            .background { ClientMenuActions(settings: manager.settings) }
        }
        .defaultSize(width: 920, height: 620)
        .commands {
            CommandGroup(after: .appInfo) { CheckForUpdatesButton() }
        }
        Window(L10n.text("Welcome to DeskMelt"), id: "welcome") {
            WelcomeWindowContent(settings: manager.settings)
        }
        .windowResizability(.contentSize)
        .defaultPosition(.center)
        // Opened by the launch rule or a command only: a window left open at quit must not come back by state restoration,
        // past "Don't show this again" and `-DMNoWelcome`.
        .restorationBehavior(.disabled)
        Window(L10n.text("Shortcuts"), id: "shortcuts") {
            ShortcutsWindowContent()
        }
        .windowResizability(.contentSize)
        .restorationBehavior(.disabled)
        Settings {
            ClientSettingsView(manager: manager, mcp: .appKit, tailscaleStatus: TailscaleCLI.probeStatus,
                               updates: AnyView(UpdateSettingsView())) {
                AccessibilitySettingsSection()
            }
            .environment(\.keyCapture, macKeyCaptureProvider)
            .environment(\.showWelcome, { DockProxyManager.shared.commands.showWelcome() })
        }
    }
}

/// A click on DeskMelt's icon in the Dock shows the servers. While remote apps have their own icons DeskMelt's is
/// hidden, but an icon kept in the Dock stays there; without this, the click only brought the front remote window
/// back (`DockProxyManager.syncProxy`).
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        _ = RemoteWindowOptions.shared
        // Game controllers are listened to from the start, so that one already connected is known.
        _ = GamepadForwarder.shared
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls {
            // A server's QR link (`deskmelt://pair?…`, the iPad's and Android's too): asks before connecting.
            if let link = PairingLink(url.absoluteString) {
                PairingLinkPrompt.shared.ask(link)
            } else {
                DockProxyManager.shared.openLauncher(url: url)
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        DockProxyManager.shared.commands.showServers()
        return false
    }
}

/// A `deskmelt://pair` link opened on this Mac (G-75 2-3): as on the iPad, the user is asked before DeskMelt connects,
/// because a link could come from anywhere. The texts are the iPad's.
///
/// Links wait in a queue and are asked about one at a time, on a later turn of the run loop and once the connection
/// manager exists: a link that launches DeskMelt arrives before the app has made it, and a modal alert inside
/// `application(_:open:)` would hold up the launch (review R6, 2026-11-30).
@MainActor
final class PairingLinkPrompt {
    static let shared = PairingLinkPrompt()
    weak var manager: ConnectionManager? {
        didSet { scheduleNext() }
    }
    private var pending: [PairingLink] = []
    private var isAsking = false

    func ask(_ link: PairingLink) {
        pending.append(link)
        scheduleNext()
    }

    private func scheduleNext() {
        DispatchQueue.main.async { [weak self] in self?.askNext() }
    }

    private func askNext() {
        guard !isAsking, let manager, !pending.isEmpty else { return }
        let link = pending.removeFirst()
        isAsking = true
        defer {
            isAsking = false
            if !pending.isEmpty { scheduleNext() }
        }
        DockProxyManager.shared.commands.showServers()
        let alert = NSAlert()
        alert.messageText = L10n.text("Add this server?")
        if let name = link.name, !name.isEmpty {
            alert.informativeText = L10n.text("A link asks DeskMelt to connect to \(name) at \(link.host) (port \(String(link.port))). Only continue if you made this link yourself, for example by scanning your own server's QR code.")
        } else {
            alert.informativeText = L10n.text("A link asks DeskMelt to connect to \(link.host) (port \(String(link.port))). Only continue if you made this link yourself, for example by scanning your own server's QR code.")
        }
        alert.addButton(withTitle: L10n.text("Connect"))
        alert.addButton(withTitle: L10n.text("Cancel")).keyEquivalent = "\u{1b}"
        NSApp.activate()
        if alert.runModal() == .alertFirstButtonReturn {
            _ = manager.connect(host: link.host, port: link.port, pairingCode: link.code)
        }
    }
}

/// Also hands SwiftUI's window and settings actions to `DockProxyManager`, for the DeskMelt menu of the Dock proxies.
private struct ClientMenuActions: View {
    let settings: ClientSettings
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    /// The tutorial opens by itself once per launch (G-76), not each time the main window comes back.
    @MainActor private static var hasOfferedWelcome = false

    var body: some View {
        Color.clear.frame(width: 0, height: 0)
            .onAppear {
                // A cold URL launch waits until the main window has appeared before it can present a remote app.
                DockProxyManager.shared.commands = DockProxyManager.Commands(
                    showServers: { openWindow(id: "hosts") },
                    showSettings: { openSettings() },
                    showWelcome: { openWindow(id: "welcome"); NSApp.activate() },
                    showShortcuts: { openWindow(id: "shortcuts"); NSApp.activate() })
                guard !Self.hasOfferedWelcome else { return }
                Self.hasOfferedWelcome = true
                let isSuppressed = ProcessInfo.processInfo.arguments.contains(OnboardingRule.suppressArgument)
                if OnboardingRule.showsWelcome(showsWelcomeOnLaunch: settings.showsWelcomeOnLaunch, isSuppressed: isSuppressed) {
                    openWindow(id: "welcome")
                }
            }
            .onDisappear { DockProxyManager.shared.mainViewDidDisappear() }
    }
}

/// The tutorial in a window of its own (the Mac's counterpart of the iPad's sheet).
private struct WelcomeWindowContent: View {
    let settings: ClientSettings
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        WelcomeView(style: .windows, showsAgainAtLaunch: settings.showsWelcomeOnLaunch) {
            openWindow(id: "hosts")
            OnboardingCenter.shared.requestAddServer()
        } onClose: { showsAgain in
            settings.showsWelcomeOnLaunch = showsAgain
            dismissWindow(id: "welcome")
        } onPreferenceChange: { showsAgain in
            // The window's close button does not go through `onClose`.
            settings.showsWelcomeOnLaunch = showsAgain
        }
        .onAppear { OnboardingCenter.shared.isWelcomeShown = true }
        .onDisappear { OnboardingCenter.shared.isWelcomeShown = false }
    }
}

/// The shortcut list in a window of its own; "Done" closes this window, not whichever one is key.
private struct ShortcutsWindowContent: View {
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        ShortcutSheetView(sections: ClientMenuController.shortcutSections()) {
            dismissWindow(id: "shortcuts")
        }
    }
}

extension MCPSettingsActions {
    /// The MCP settings page's file and clipboard actions. The configuration file is JSON, which the system may map to
    /// a browser or an IDE, so it opens in the editor for plain text; Finder shows it when there is none.
    @MainActor static var appKit: MCPSettingsActions {
        MCPSettingsActions(
            open: { url in
                let workspace = NSWorkspace.shared
                if let editor = workspace.urlForApplication(toOpen: .plainText) {
                    workspace.open([url], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
                } else {
                    workspace.activateFileViewerSelecting([url])
                }
            },
            reveal: { NSWorkspace.shared.activateFileViewerSelecting([$0]) },
            copy: { text in
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
            })
    }
}

/// Keeps the focused text field to Roman input sources while the six-digit boxes of Add Server have the focus (G-94):
/// with a Japanese input method on, a digit would otherwise wait as a full-width one for Return. The restriction is
/// applied when the field editor's input context is activated, hence the deactivate / activate; `nil` lifts it.
@MainActor let macRomanInputOnly: @MainActor (Bool) -> Void = { isOn in
    // The field editor becomes the first responder after SwiftUI's focus changes.
    DispatchQueue.main.async {
        if isOn {
            guard let editor = NSApp.keyWindow?.firstResponder as? NSTextView, let context = editor.inputContext else { return }
            RomanInputRestriction.restrict(context)
        } else {
            RomanInputRestriction.lift()
        }
    }
}

/// The input context `macRomanInputOnly` restricted (review R11, 2026-12-17). A window shares one field editor between its
/// text fields, so the restriction is lifted on exactly that context, whatever has the focus when the boxes lose it: by
/// then the first responder may be a button (nothing was lifted, and the host field stayed Roman-only) or another window's
/// field editor (which was changed for nothing when the sheet closed).
@MainActor private enum RomanInputRestriction {
    private static weak var restricted: NSTextInputContext?

    static func restrict(_ context: NSTextInputContext) {
        if restricted !== context { lift() }
        restricted = context
        context.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        context.deactivate()
        context.activate()
    }

    static func lift() {
        guard let context = restricted else { return }
        restricted = nil
        context.allowedInputSourceLocales = nil
        // An inactive context takes the change when it is activated next.
        if NSTextInputContext.current === context {
            context.deactivate()
            context.activate()
        }
    }
}
