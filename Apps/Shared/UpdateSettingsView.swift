import DMLocalization
import SwiftUI

/// The Updates page of the Mac client's and the Mac server's Settings windows.
struct UpdateSettingsView: View {
    var body: some View {
        @Bindable var updates = AppUpdateController.shared
        Form {
            Section {
                LabeledContent(L10n.text("Current Version"), value: Self.version)
                LabeledContent(L10n.text("Last Checked"),
                               value: updates.lastUpdateCheckDate?.formatted(date: .abbreviated, time: .shortened) ?? L10n.text("Never"))
                Button(L10n.text("Check for Updates…"), action: updates.checkForUpdates)
                    .disabled(!updates.canCheckForUpdates)
                    .accessibilityIdentifier("CheckForUpdates")
            }
            Section {
                Toggle(L10n.text("Check for Updates Automatically"), isOn: $updates.checksAutomatically)
            } footer: {
                Text(L10n.text("Clients and servers of different versions may be unable to connect. Update DeskMelt on all your devices together."))
            }
        }
        .formStyle(.grouped)
    }

    private static var version: String {
        let info = Bundle.main.infoDictionary
        return "\(info?["CFBundleShortVersionString"] as? String ?? "?") (\(info?["CFBundleVersion"] as? String ?? "?"))"
    }
}

/// "Check for Updates…" of the client's application menu.
struct CheckForUpdatesButton: View {
    var body: some View {
        let updates = AppUpdateController.shared
        Button(L10n.text("Check for Updates…"), action: updates.checkForUpdates)
            .disabled(!updates.canCheckForUpdates)
    }
}
