import AppKit
import DMLocalization
import DMTheme
import SwiftUI

/// The menu bar panel: the server's state at a glance, its pairing code, and the switches used most.
struct ServerPanelView: View {
    let controller: ServerController
    @Environment(\.openSettings) private var openSettings
    @Environment(\.openWindow) private var openWindow
    @State private var didCopy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            header
            if controller.sessionState.isScreenLocked || !controller.sessionState.isOnConsole {
                notice(icon: "lock.fill",
                       text: controller.sessionState.isScreenLocked
                           ? L10n.text("The screen is locked. Unlock it from DeskMelt on your device.")
                           : L10n.text("Another user is on the display; input does not reach your apps."))
            }
            if !controller.hasScreenRecordingAccess || !controller.hasAccessibilityAccess {
                permissions
            }
            pairingCode
            Toggle(L10n.text("Keep Screen Unlocked"), isOn: Binding(get: { controller.settings.keepsScreenUnlocked },
                                                         set: { controller.settings.keepsScreenUnlocked = $0 }))
                .toggleStyle(.switch)
                .controlSize(.small)
                .help(L10n.text("Keeps this Mac's screen awake and unlocked even while no client is connected"))
            Divider()
            HStack {
                Button(L10n.text("Settings…")) {
                    openSettings()
                    NSApp.activate()
                }
                Button(L10n.text("Setup Guide…")) {
                    openWindow(id: SetupView.windowID)
                    NSApp.activate()
                }
                .accessibilityIdentifier("SetupGuide")
                Spacer()
                Button(L10n.text("Quit")) { NSApplication.shared.terminate(nil) }
                    .keyboardShortcut("q")
            }
            .buttonStyle(.borderless)
        }
        .padding(16)
        .frame(width: 320)
        .onAppear(perform: controller.refreshPermissions)
    }

    private var header: some View {
        HStack(spacing: 12) {
            RoundedRectangle(cornerRadius: 9)
                .fill(DeskMeltTheme.brandGradient)
                .frame(width: 40, height: 40)
                .overlay {
                    Image(systemName: "rectangle.on.rectangle")
                        .font(.system(size: 18, weight: .semibold))
                        .foregroundStyle(Color.white)
                }
            VStack(alignment: .leading, spacing: 3) {
                Text(controller.settings.serverName).font(.headline).lineLimit(1)
                HStack(spacing: 6) {
                    StatusDot(controller.isListening ? DeskMeltTheme.success : DeskMeltTheme.danger)
                    Text(controller.statusText).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer()
            VStack(spacing: 0) {
                Text(L10n.text("\(controller.clientCount) clients connected"))
                    .font(.caption.weight(.semibold)).monospacedDigit()
            }
        }
    }

    private var pairingCode: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L10n.text("PAIRING CODE")).font(.caption2.weight(.bold)).foregroundStyle(.secondary)
            HStack {
                Text(controller.settings.pairingCode)
                    .font(.system(.body, design: .monospaced).weight(.medium))
                    .textSelection(.enabled)
                Spacer()
                Button {
                    controller.copyPairingCode()
                    didCopy = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { didCopy = false }
                } label: {
                    Image(systemName: didCopy ? "checkmark" : "doc.on.doc")
                }
                .buttonStyle(.borderless)
                .help(L10n.text("Copy Pairing Code"))
                PairingQRButton(controller: controller) { Image(systemName: "qrcode") }
                    .buttonStyle(.borderless)
                    .help(L10n.text("Show QR Code"))
                PairWithCodeButton { Image(systemName: "circle.grid.3x3") }
                    .buttonStyle(.borderless)
                    .help(L10n.text("Pair with Code…"))
                    .accessibilityIdentifier("PanelPairWithCode")
            }
            .padding(10)
            .background(DeskMeltTheme.brandLight, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
        }
    }

    private var permissions: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !controller.hasScreenRecordingAccess {
                permissionRow(L10n.text("Screen Recording is needed to show windows.")) { controller.requestScreenRecordingAccess() }
            }
            if !controller.hasAccessibilityAccess {
                permissionRow(controller.withAccessibilityGuidance(L10n.text("\(AccessibilityAccess.name) is needed for keyboard and mouse."))) {
                    controller.requestAccessibilityAccess()
                }
            }
        }
    }

    private func permissionRow(_ text: String, allow: @escaping () -> Void) -> some View {
        HStack {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(DeskMeltTheme.warning)
            Text(text).font(.caption).fixedSize(horizontal: false, vertical: true)
            Spacer()
            Button(L10n.text("Allow…"), action: allow)
                .buttonStyle(.brand)
                .controlSize(.small)
        }
    }

    private func notice(icon: String, text: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon).foregroundStyle(DeskMeltTheme.warning)
            Text(text).font(.caption)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(DeskMeltTheme.warning.opacity(0.12), in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
    }
}
