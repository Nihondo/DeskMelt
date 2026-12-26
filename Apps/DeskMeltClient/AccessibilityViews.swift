import AppKit
import DMLocalization
import DMTheme
import SwiftUI

/// A banner above the main window's content while Accessibility is not allowed: Kana, Eisu and shortcuts need it to reach
/// remote windows (`KeyboardForwarder`).
struct AccessibilityBanner: View {
    @State private var scope: AccessibilityAccess.Scope

    init(scope: AccessibilityAccess.Scope = AccessibilityAccess.scope) {
        _scope = State(initialValue: scope)
    }

    var body: some View {
        if scope != .allApps {
            HStack(spacing: 12) {
                Image(systemName: "keyboard")
                    .font(.title3)
                    .foregroundStyle(DeskMeltTheme.brand)
                VStack(alignment: .leading, spacing: 2) {
                    Text(L10n.text("Allow \(AccessibilityAccess.name) so that Kana, Eisu and shortcuts reach remote windows."))
                        .font(.callout)
                    if let guidance = AccessibilityAccess.guidance(for: scope) {
                        Text(guidance)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Button(L10n.text("Allow…")) { AccessibilityAccess.request() }
                    .buttonStyle(.brand)
                    .controlSize(.small)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(DeskMeltTheme.brandLight)
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                scope = AccessibilityAccess.scope
            }
        }
    }
}

/// The Permissions tab of the client's settings.
struct AccessibilitySettingsSection: View {
    @State private var scope = AccessibilityAccess.scope

    private var isGranted: Bool { scope == .allApps }

    var body: some View {
        Section {
            LabeledContent(AccessibilityAccess.name) {
                HStack {
                    Label(isGranted ? L10n.text("Allowed") : L10n.text("Not Allowed"),
                          systemImage: isGranted ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                        .foregroundStyle(isGranted ? DeskMeltTheme.success : DeskMeltTheme.warning)
                    if !isGranted {
                        Button(L10n.text("Allow…")) { AccessibilityAccess.request() }
                    }
                }
            }
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                Text(L10n.text("Needed to send Kana, Eisu and shortcuts such as ⌘W to remote windows. Without it, other keys still work."))
                if let guidance = AccessibilityAccess.guidance(for: scope) { Text(guidance) }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            scope = AccessibilityAccess.scope
        }
    }
}
