import AppKit
import DMLocalization
import DMTheme
import SwiftUI

/// The server's first-run guide (G-77): the two permissions, the pairing code and its QR code, and starting at login, as one
/// list of steps with their state. It opens by itself at launch until "Done" (`ServerController.opensSetupAtLaunch`),
/// and from the menu bar panel's "Setup Guide…" at any time. The permissions are read again every two seconds:
/// System Settings grants them outside the app.
struct SetupView: View {
    let controller: ServerController
    @Environment(\.dismissWindow) private var dismissWindow

    static let windowID = "setup"

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 14) {
                RoundedRectangle(cornerRadius: 12)
                    .fill(DeskMeltTheme.brandGradient)
                    .frame(width: 52, height: 52)
                    .overlay {
                        Image(systemName: "rectangle.on.rectangle")
                            .font(.system(size: 24, weight: .semibold))
                            .foregroundStyle(Color.white)
                    }
                VStack(alignment: .leading, spacing: 4) {
                    Text(L10n.text("Set Up DeskMelt Server")).font(.title2.bold())
                    Text(L10n.text("Allow the two permissions, then add this Mac in DeskMelt on your other device."))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            step(number: 1, title: L10n.text("Screen Recording"),
                 text: L10n.text("Lets the server show this Mac's windows on your other devices."),
                 isDone: controller.hasScreenRecordingAccess) {
                Button(L10n.text("Allow…"), action: controller.requestScreenRecordingAccess)
                    .buttonStyle(.brand)
                    .accessibilityIdentifier("SetupAllowScreenRecording")
            }
            step(number: 2, title: AccessibilityAccess.name,
                 text: controller.withAccessibilityGuidance(L10n.text("Lets the keyboard and the mouse of your other devices reach this Mac's apps.")),
                 isDone: controller.hasAccessibilityAccess) {
                Button(L10n.text("Allow…"), action: controller.requestAccessibilityAccess)
                    .buttonStyle(.brand)
                    .accessibilityIdentifier("SetupAllowAccessibility")
            }
            Text(L10n.text("Quit and reopen DeskMelt Server after allowing."))
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(.leading, 36)
                .fixedSize(horizontal: false, vertical: true)
            step(number: 3, title: L10n.text("Add This Mac"),
                 text: L10n.text("In DeskMelt on your other device, choose Add Server and enter the six digits Pair with Code shows, or this pairing code, or scan the QR code. Both devices must be in the same tailnet."),
                 isDone: nil) {
                HStack {
                    PairWithCodeButton { Label(L10n.text("Pair with Code…"), systemImage: "circle.grid.3x3") }
                        .buttonStyle(.brand)
                        .accessibilityIdentifier("SetupPairWithCode")
                    PairingQRButton(controller: controller) { Label(L10n.text("Show QR Code"), systemImage: "qrcode") }
                        .accessibilityIdentifier("SetupShowQRCode")
                }
            }
            Text(controller.settings.pairingCode)
                .font(.system(.title3, design: .monospaced).weight(.medium))
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity)
                .background(DeskMeltTheme.brandLight, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
                .padding(.leading, 36)
                .accessibilityIdentifier("SetupPairingCode")
            step(number: 4, title: L10n.text("Launch at Login"),
                 text: L10n.text("Keeps the server running after this Mac restarts."),
                 isDone: nil) {
                Toggle(L10n.text("Launch at Login"), isOn: Binding(get: { controller.launchesAtLogin },
                                                               set: { controller.setLaunchesAtLogin($0) }))
                    .toggleStyle(.switch)
                    .labelsHidden()
                    .accessibilityIdentifier("SetupStartAtLogin")
            }
            Spacer(minLength: 0)
            HStack {
                Text(L10n.text("The pairing code and these permissions are also in the menu bar panel and Settings."))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Button(L10n.text("Done")) {
                    controller.completeSetup()
                    dismissWindow(id: Self.windowID)
                }
                .buttonStyle(.brand)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("SetupDone")
            }
        }
        .padding(24)
        .frame(width: 520)
        .fixedSize(horizontal: false, vertical: true)
        .task {
            // System Settings grants the permissions outside the app: read them again while the guide is open.
            while !Task.isCancelled {
                controller.refreshPermissions()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    /// A numbered step: its title and text, a check when it is done (`isDone` nil: a step with no state), else its control.
    private func step<Control: View>(number: Int, title: String, text: String, isDone: Bool?,
                                     @ViewBuilder control: () -> Control) -> some View {
        HStack(alignment: .top, spacing: 12) {
            ZStack {
                Circle().fill(isDone == true ? DeskMeltTheme.success : DeskMeltTheme.brand)
                if isDone == true {
                    Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).foregroundStyle(Color.white)
                } else {
                    Text(verbatim: "\(number)").font(.system(size: 13, weight: .bold)).foregroundStyle(Color.white)
                }
            }
            .frame(width: 24, height: 24)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline)
                Text(text)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 12)
            if isDone == true {
                Text(L10n.text("Allowed"))
                    .font(.callout.weight(.medium))
                    .foregroundStyle(DeskMeltTheme.success)
            } else {
                control()
            }
        }
    }
}
