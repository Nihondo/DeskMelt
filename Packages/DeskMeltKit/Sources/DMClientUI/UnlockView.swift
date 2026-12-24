import DMLocalization
import DMTheme
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Asks for the login password of a locked remote Mac; DeskMelt types it into the lock screen and keeps nothing.
public struct UnlockView: View {
    let serverName: String
    let unlock: (String) -> Void
    /// Closes the view when it is not presented by SwiftUI (an AppKit sheet); SwiftUI's dismiss otherwise.
    let close: (() -> Void)?
    @Environment(\.dismiss) private var dismiss
    @State private var password = ""

    public init(serverName: String, unlock: @escaping (String) -> Void, close: (() -> Void)? = nil) {
        self.serverName = serverName
        self.unlock = unlock
        self.close = close
    }

    public var body: some View {
        VStack(spacing: 18) {
            Image(systemName: "lock.fill")
                .font(.system(size: 26, weight: .semibold))
                .foregroundStyle(Color.white)
                .frame(width: 56, height: 56)
                .background(DeskMeltTheme.brandGradient, in: RoundedRectangle(cornerRadius: 14))
            VStack(spacing: 6) {
                Text(L10n.text("Unlock \(serverName)")).font(.title3.weight(.semibold))
                Text(L10n.text("Your login password for the remote machine is typed into its lock screen. It is not saved."))
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            #if os(macOS)
            MacUnlockPasswordField(password: $password, submit: submit)
            #else
            SecureField(L10n.text("Password"), text: $password)
                .textFieldStyle(.roundedBorder)
                .onSubmit(submit)
            #endif
            HStack {
                Button(L10n.text("Cancel"), role: .cancel, action: finish)
                    .keyboardShortcut(.cancelAction)
                Spacer()
                Button(L10n.text("Unlock"), action: submit)
                    .buttonStyle(.brand)
                    .keyboardShortcut(.defaultAction)
                    .disabled(password.isEmpty)
            }
        }
        .padding(24)
        .frame(width: 360)
    }

    private func submit() {
        guard !password.isEmpty else { return }
        unlock(password)
        password = ""
        finish()
    }

    private func finish() {
        if let close { close() } else { dismiss() }
    }
}

#if os(macOS)
/// Restricts input sources while editing, without changing the password's characters (including pasted text).
private struct MacUnlockPasswordField: NSViewRepresentable {
    @Binding var password: String
    let submit: () -> Void

    func makeNSView(context: Context) -> NSSecureTextField {
        let field = NSSecureTextField()
        field.placeholderString = L10n.text("Password")
        field.setAccessibilityLabel(L10n.text("Password"))
        field.bezelStyle = .roundedBezel
        (field.cell as? NSTextFieldCell)?.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.delegate = context.coordinator
        field.target = context.coordinator
        field.action = #selector(Coordinator.submitPassword(_:))
        return field
    }

    func updateNSView(_ field: NSSecureTextField, context: Context) {
        context.coordinator.parent = self
        if field.stringValue != password { field.stringValue = password }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSSecureTextField, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? nsView.intrinsicContentSize.width, height: nsView.intrinsicContentSize.height)
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: MacUnlockPasswordField

        init(parent: MacUnlockPasswordField) { self.parent = parent }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSSecureTextField else { return }
            parent.password = field.stringValue
        }

        @objc func submitPassword(_ sender: NSSecureTextField) {
            parent.password = sender.stringValue
            parent.submit()
        }
    }
}
#endif
