import AppKit
import CoreGraphics
import DMLocalization
import DMProtocol
import Observation
import ServiceManagement
import SwiftUI

@main
struct DeskMeltServerApp: App {
    @State private var controller = ServerController()

    init() {
        // Starts the scheduled update checks.
        if ServerInstanceConfig.fromCommandLine().updatesItself { _ = AppUpdateController.shared }
    }

    var body: some Scene {
        MenuBarExtra {
            ServerPanelView(controller: controller)
        } label: {
            HStack {
                // A filled screen while a client is connected (the screen lock is shown in the panel).
                Image(systemName: controller.clientCount > 0 ? "inset.filled.tv" : "tv")
                if let instanceName = controller.config.instanceName {
                    Text(instanceName)
                }
            }
        }
        .menuBarExtraStyle(.window)
        Settings {
            ServerSettingsView(controller: controller)
        }
        // The first-run guide (G-77): presented at launch only while it is due.
        Window(L10n.text("Set Up DeskMelt Server"), id: SetupView.windowID) {
            SetupView(controller: controller)
                .onAppear { NSApp.activate() }
        }
        .windowResizability(.contentSize)
        .restorationBehavior(.disabled)
        .defaultLaunchBehavior(controller.opensSetupAtLaunch ? .presented : .suppressed)
        // Six digits a client can enter instead of the pairing code (G-94): a floating window, so it stays while the
        // menu bar panel closes and the code is typed on the other device.
        Window(L10n.text("Pair with Code"), id: OneTimePairingView.windowID) {
            OneTimePairingView(display: controller.oneTimePairing)
        }
        .windowResizability(.contentSize)
        .windowLevel(.floating)
        .restorationBehavior(.disabled)
        .defaultLaunchBehavior(.suppressed)
    }
}

@MainActor @Observable
final class ServerController {
    let config = ServerInstanceConfig.fromCommandLine()
    let settings: ServerSettings
    /// The "Pair with Code" window's six digits (G-94).
    let oneTimePairing = OneTimePairingDisplay()
    private(set) var listenerState: ServerListener.State = .starting
    private(set) var clientCount = 0
    private(set) var hasScreenRecordingAccess = CGPreflightScreenCaptureAccess()
    private(set) var accessibilityScope = AccessibilityAccess.scope
    private(set) var launchesAtLogin = SMAppService.mainApp.status == .enabled
    private(set) var sessionState = SessionMonitor.current()
    @ObservationIgnored private var listener: ServerListener?
    @ObservationIgnored private let sleepPreventer = SleepPreventer()

    init() {
        settings = ServerSettings(config: config)
        let listener = ServerListener(
            config: config,
            onStateChange: { [weak self] state in Task { @MainActor in self?.listenerState = state } },
            onClientCountChange: { [weak self] count in
                Task { @MainActor in
                    guard let self else { return }
                    if count > self.clientCount { CursorMonitor.shared.resendCurrent() }
                    self.clientCount = count
                    self.updateSleepPrevention()
                }
            })
        listener.start()
        self.listener = listener
        settings.onChange = { [weak self] in self?.updateSleepPrevention() }
        ServerClipboard.shared.start(hasClients: { [weak self] in (self?.clientCount ?? 0) > 0 },
                                     send: { content in listener.broadcast(.clipboard(content)) })
        CursorMonitor.shared.start(hasClients: { [weak self] in (self?.clientCount ?? 0) > 0 },
                                   send: { image in listener.broadcast(.cursor(image)) })
        NotificationWatcher.shared.start(
            isWanted: { ServerSettings.current.withLock { $0.forwardsNotifications } && listener.wantsNotifications },
            send: { notification in listener.broadcastNotification(notification) })
        SessionMonitor.shared.start(hasClients: { [weak self] in (self?.clientCount ?? 0) > 0 },
                                    send: { state in listener.broadcast(.sessionState(state)) },
                                    onChange: { [weak self] state in self?.sessionState = state })
        updateSleepPrevention()
    }

    var statusText: String {
        switch listenerState {
        case .starting: L10n.text("Starting…")
        case .listening: L10n.text("Listening on port \(String(config.port))")
        case .failed(let message): L10n.text("Not listening: \(message)")
        }
    }

    var isListening: Bool {
        if case .listening = listenerState { true } else { false }
    }

    private func updateSleepPrevention() {
        sleepPreventer.update(hasClients: clientCount > 0, keepsUnlocked: settings.keepsScreenUnlocked)
    }

    func refreshPermissions() {
        hasScreenRecordingAccess = CGPreflightScreenCaptureAccess()
        accessibilityScope = AccessibilityAccess.scope
        launchesAtLogin = SMAppService.mainApp.status == .enabled
    }

    func requestScreenRecordingAccess() {
        hasScreenRecordingAccess = CGRequestScreenCaptureAccess()
    }

    var hasAccessibilityAccess: Bool { accessibilityScope == .allApps }

    /// `text` followed by what to do in System Settings, while something is left to do there.
    func withAccessibilityGuidance(_ text: String) -> String {
        [text, AccessibilityAccess.guidance(for: accessibilityScope)].compactMap(\.self).joined(separator: "\n")
    }

    func requestAccessibilityAccess() {
        AccessibilityAccess.request()
    }

    func setLaunchesAtLogin(_ isOn: Bool) {
        do {
            if isOn { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
        } catch {
            NSLog("DeskMelt Server: launch at login: \(error.localizedDescription)")
        }
        launchesAtLogin = SMAppService.mainApp.status == .enabled
    }

    /// Whether the setup guide opens by itself at launch (G-77): on first launch until its "Done" is clicked.
    /// Named test instances and `-DMNoWelcome` skip it.
    var opensSetupAtLaunch: Bool {
        !config.defaults.bool(forKey: Self.hasCompletedSetupKey) && config.instanceName == nil
            && !ProcessInfo.processInfo.arguments.contains("-DMNoWelcome")
    }

    /// The setup guide's "Done".
    func completeSetup() {
        config.defaults.set(true, forKey: Self.hasCompletedSetupKey)
    }

    private static let hasCompletedSetupKey = "hasCompletedSetup"

    func copyPairingCode() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(settings.pairingCode, forType: .string)
    }
}
