import DMClient
import DMLocalization
import DMTheme
import SwiftUI

extension EnvironmentValues {
    /// Whether the main screen may show its hint now (G-80): the app sets it, false while a sheet or the stage covers the
    /// screen and in UI tests (`-DMNoWelcome`), so that a hint is not marked seen where nobody can read it.
    @Entry public var allowsMainScreenHints = false
}

extension OnboardingHint {
    /// The hint's heading.
    public var title: String {
        switch self {
        case .stageFirstOpen: L10n.text("Using the Stage")
        case .windowFirstOpen: L10n.text("A Remote Window")
        case .keyPaletteFirstShow: L10n.text("The Key Palette")
        case .serverFirstShow: L10n.text("The Server Screen")
        }
    }

    /// What the hint says.
    public var message: String {
        switch self {
        case .stageFirstOpen:
            L10n.text("Tap to click, drag one finger to scroll, and touch and hold to right-click. Gestures & Buttons lists what each toolbar button does.")
        case .windowFirstOpen:
            L10n.text("This is a window of the remote computer. Its menus and DeskMelt's commands are in the menu bar; the DeskMelt menu at its end also lists the shortcuts.")
        case .keyPaletteFirstShow:
            L10n.text("Its keys go to the remote window, and a modifier is sent with the next key you tap. The button left of the keys switches presets. Drag a floating palette by its handle, and tap ⌄ to fold it.")
        case .serverFirstShow:
            #if os(macOS)
            L10n.text("Click a window to open it, or an app's icon to launch the app on the remote computer. Right-click a window or an icon for more, such as Close on Remote Machine and Quit.")
            #else
            L10n.text("Tap a window to show it on the stage, or an app's icon to launch the app on the remote computer. Touch and hold a window or an icon for more, such as Close on Remote Machine and Quit.")
            #endif
        }
    }
}

/// A hint shown once (G-76): a small card with a heading, a sentence or two, "Shortcuts" (the shortcut sheet; "Gestures &
/// Buttons" on an iPad or iPhone, whose sheet lists those) and "OK".
/// The app shows it where the hint belongs (over the stage, over a new remote window) and marks it seen as it appears.
public struct HintCallout: View {
    private let hint: OnboardingHint
    private let onShowShortcuts: (() -> Void)?
    private let onDismiss: () -> Void

    public init(hint: OnboardingHint, onShowShortcuts: (() -> Void)?, onDismiss: @escaping () -> Void) {
        self.hint = hint
        self.onShowShortcuts = onShowShortcuts
        self.onDismiss = onDismiss
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(hint.title, systemImage: "lightbulb")
                .font(.headline)
                .foregroundStyle(DeskMeltTheme.brand)
            Text(hint.message)
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                if let onShowShortcuts {
                    Button(ShortcutSheetView.title, action: onShowShortcuts)
                        .accessibilityIdentifier("HintShortcuts")
                }
                Button(L10n.text("OK"), action: onDismiss)
                    .buttonStyle(.brand)
                    .accessibilityIdentifier("HintOK")
            }
        }
        .padding(16)
        .frame(maxWidth: 380)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.card, style: .continuous))
        .shadow(color: DeskMeltTheme.shadow.opacity(0.18), radius: 12, y: 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("HintCallout")
    }
}
