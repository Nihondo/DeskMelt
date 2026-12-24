import DMInput
import DMLocalization
import SwiftUI

extension EnvironmentValues {
    /// Set by the app that can capture keys for "Identify Keyboard": like `keyCapture`, but the keys are given as they are, without
    /// telling the app what the keyboard is (pressing ろ on the screen proves nothing about the keyboard, and the screen starts
    /// the findings over). The screen offers the question only where it is set.
    @Entry public var keyboardIdentificationCapture: KeyCaptureProvider?
}

extension KeyboardIdentificationRecord {
    /// What the settings call the result: the layout, or that the keyboard was skipped.
    var displayName: String {
        switch self {
        case .jis: L10n.text("JIS (Japanese)")
        case .ansi: L10n.text("ANSI (US)")
        case .iso: L10n.text("ISO (International)")
        case .skipped: L10n.text("Skipped")
        }
    }
}

/// "Identify Keyboard" (G-69, I-47): like the Keyboard Setup Assistant of macOS, the key next to the left Shift key is asked
/// for, then the one next to the right Shift key, and the layout of the hardware keyboard follows (`KeyboardIdentification`).
/// It is a sheet that came up by itself for a keyboard that was never asked about (`.automatic`: closing it without a result
/// skips the keyboard) or a page of the settings (`.manual`: closing it changes nothing).
public struct KeyboardIdentificationView: View {
    public enum Trigger: Sendable {
        case automatic, manual
    }

    private let trigger: Trigger
    private let onFinish: (KeyboardIdentificationRecord?) -> Void
    @Environment(\.keyboardIdentificationCapture) private var capture
    @Environment(\.dismiss) private var dismiss
    @State private var identification = KeyboardIdentification()
    @State private var isWrongKeyShown = false
    @State private var isFinished = false

    /// `onFinish` is told once: the result the user accepted, or nil when the screen was closed without one.
    public init(trigger: Trigger, onFinish: @escaping (KeyboardIdentificationRecord?) -> Void) {
        self.trigger = trigger
        self.onFinish = onFinish
    }

    private var found: KeyboardIdentificationRecord? {
        if case .finished(let keyboardType) = identification.step { KeyboardIdentificationRecord(keyboardType: keyboardType) } else { nil }
    }

    public var body: some View {
        List {
            // A sheet that came up by itself says why (the keyboard was just attached; nobody asked).
            if trigger == .automatic {
                Section {
                    Text(L10n.text("DeskMelt would like to know what kind of keyboard this is, so that the remote machine types the keys printed on it. You can do this again from Settings."))
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("KeyboardIdentificationWhy")
                }
            }
            Section {
                KeyboardIdentificationFigure(step: identification.step)
                Text(prompt)
                    .accessibilityIdentifier("KeyboardIdentificationPrompt")
                if isWrongKeyShown, found == nil {
                    Text(L10n.text("That is not the key. Press it again."))
                        .foregroundStyle(.red)
                }
            }
            if found != nil {
                Section {
                    Button(L10n.text("Start Over")) {
                        identification.reset()
                        isWrongKeyShown = false
                    }
                }
            }
        }
        .navigationTitle(L10n.text("Identify Keyboard"))
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(trigger == .automatic ? L10n.text("Skip") : L10n.text("Cancel")) { finish(nil) }
            }
            if let found {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.text("Done")) { finish(found) }
                }
            }
        }
        // The keys go to the screen only while a key is asked for; the screen closing without a button (a swipe, the back
        // button) is "closed without a result".
        .background { capture?(found == nil && !isFinished) { key in handle(key) } }
        .onDisappear { finish(nil) }
    }

    private var prompt: String {
        switch identification.step {
        case .rightOfLeftShift:
            L10n.text("Press the key immediately to the right of the Shift key on the left side of the keyboard.")
        case .leftOfRightShift:
            L10n.text("Press the key immediately to the left of the Shift key on the right side of the keyboard.")
        case .finished:
            L10n.text("This keyboard is \(found?.displayName ?? "").")
        }
    }

    private func handle(_ key: CapturedKey) {
        switch identification.press(wireKeyCode: key.keyCode) {
        case .next, .identified: isWrongKeyShown = false
        case .wrongKey: isWrongKeyShown = true
        case .ignored: break
        }
    }

    /// Tells the caller once, then leaves a page that is pushed (a sheet is closed by its caller).
    private func finish(_ record: KeyboardIdentificationRecord?) {
        guard !isFinished else { return }
        isFinished = true
        onFinish(record)
        if trigger == .manual { dismiss() }
    }
}
