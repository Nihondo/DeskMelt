import ApplicationServices
import DMLocalization
import DMTheme
import SwiftUI

/// The Mac needs Accessibility so that Kana, Eisu and shortcuts reach remote windows (`KeyboardForwarder`).
@MainActor
enum AccessibilityAccess {
    static var isGranted: Bool { AXIsProcessTrusted() }

    /// Shows the system prompt (or opens System Settings) and returns the current state.
    @discardableResult
    static func request() -> Bool {
        AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt": true] as CFDictionary)
    }
}

/// A banner above the main window's content while Accessibility is not allowed.
struct AccessibilityBanner: View {
    @State private var isGranted = AccessibilityAccess.isGranted

    var body: some View {
        if !isGranted {
            HStack(spacing: 12) {
                Image(systemName: "keyboard")
                    .font(.title3)
                    .foregroundStyle(DeskMeltTheme.brand)
                Text(L10n.text("Allow Accessibility so that Kana, Eisu and shortcuts reach remote windows."))
                    .font(.callout)
                Spacer()
                Button(L10n.text("Allow…")) { isGranted = AccessibilityAccess.request() }
                    .buttonStyle(.brand)
                    .controlSize(.small)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(DeskMeltTheme.brandLight)
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                isGranted = AccessibilityAccess.isGranted
            }
        }
    }
}

/// The Permissions tab of the client's settings.
struct AccessibilitySettingsSection: View {
    @State private var isGranted = AccessibilityAccess.isGranted

    var body: some View {
        Section {
            LabeledContent(L10n.text("Accessibility")) {
                HStack {
                    Label(isGranted ? L10n.text("Allowed") : L10n.text("Not Allowed"),
                          systemImage: isGranted ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                        .foregroundStyle(isGranted ? DeskMeltTheme.success : DeskMeltTheme.warning)
                    if !isGranted {
                        Button(L10n.text("Allow…")) { isGranted = AccessibilityAccess.request() }
                    }
                }
            }
        } footer: {
            Text(L10n.text("Needed to send Kana, Eisu and shortcuts such as ⌘W to remote windows. Without it, other keys still work."))
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            isGranted = AccessibilityAccess.isGranted
        }
    }
}
