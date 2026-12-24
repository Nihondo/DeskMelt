import DMClient
import DMInput
import DMLocalization
import SwiftUI

/// A key the user pressed while the key mapping screen was asking for one: its wire code (a Mac key code, or DeskMelt's
/// 0x100–0x103) and the modifiers held with it (`CGEventFlags`).
public struct CapturedKey: Equatable, Sendable {
    public var keyCode: UInt16
    public var modifiers: UInt64

    public init(keyCode: UInt16, modifiers: UInt64) {
        self.keyCode = keyCode
        self.modifiers = modifiers
    }
}

/// What a platform gives the key mapping screen so that it can ask for the next key the user presses: a view to put in the
/// hierarchy. While `isActive` it takes the keys of the keyboard (the Mac's local event monitor, the iPad's first
/// responder), tells `onKey` the key and keeps it from anything else. DMClientUI has no AppKit or UIKit, so the apps make it.
public typealias KeyCaptureProvider = @MainActor (_ isActive: Bool, _ onKey: @escaping (CapturedKey) -> Void) -> AnyView

extension EnvironmentValues {
    /// Set by the app that can capture keys; the key mapping screen offers pressing a key only then.
    @Entry public var keyCapture: KeyCaptureProvider?
}

/// Settings › Keyboard › Key Mapping (G-64 / I-44): which keys of the keyboard attached to this device are sent as other keys
/// (or a key with modifiers), one set for the servers that are Macs and one for those that are Windows PCs. The rules are
/// `ClientSettings.keyRemap`.
struct KeyRemapSettingsView: View {
    let settings: ClientSettings
    @State private var platform: KeyRemapPlatform = .macServer
    @State private var isAdding = false

    var body: some View {
        Form {
            Section {
                Picker(L10n.text("Key Mapping"), selection: $platform) {
                    Text(L10n.text("Mac Servers")).tag(KeyRemapPlatform.macServer)
                    Text(L10n.text("Windows Servers")).tag(KeyRemapPlatform.windowsServer)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            } footer: {
                Text(L10n.text("Send a key of this device's keyboard as another key, for the servers of each kind. Caps Lock and the modifier keys cannot be mapped. While a window types with this device's input method, the keys that type are left to it."))
            }
            Section {
                let rules = settings.keyRemap.rules(for: platform)
                if rules.isEmpty {
                    Text(L10n.text("No keys are mapped.")).foregroundStyle(.secondary)
                }
                // A button on every row (the Mac has no swipe), as on Android.
                ForEach(rules, id: \.from) { rule in
                    HStack {
                        // The key and what it sends as key caps; a screen reader hears the same words as before.
                        HStack(spacing: 8) {
                            KeyCapView(title: KeyRemap.keyName(rule.from), width: nil)
                            Image(systemName: "arrow.right").foregroundStyle(.secondary)
                            ChordCapsView(chord: rule.to)
                        }
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("\(KeyRemap.keyName(rule.from)) → \(KeyRemap.chordName(rule.to))")
                        Spacer()
                        Button(role: .destructive) {
                            settings.keyRemap.remove(from: rule.from, for: platform)
                        } label: {
                            Image(systemName: "trash")
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(L10n.text("Delete Mapping"))
                    }
                }
            }
            Section {
                Button(L10n.text("Add Mapping…")) { isAdding = true }
            }
        }
        .formStyle(.grouped)
        .navigationTitle(L10n.text("Key Mapping"))
        .sheet(isPresented: $isAdding) {
            KeyRemapAddSheet(settings: settings, platform: platform, isPresented: $isAdding)
        }
    }
}

/// The two steps of adding a rule: the key to map (pressed), then the key to send (pressed with its modifiers, or chosen from
/// the keys a keyboard may not have).
private struct KeyRemapAddSheet: View {
    let settings: ClientSettings
    let platform: KeyRemapPlatform
    @Binding var isPresented: Bool
    @Environment(\.keyCapture) private var keyCapture
    @State private var fromCode: UInt16?
    @State private var message: String?
    /// The modifiers switched on in the sheet, sent with the key: the system keeps some chords (the Mac's ⌘Space, an
    /// assistant's key), so they can be switched on instead of pressed.
    @State private var switchedOn: UInt64 = 0

    private static let modifierToggles: [(symbol: String, mask: UInt64)] = [
        ("⌃", ModifierKey.controlMask), ("⌥", ModifierKey.optionMask), ("⇧", ModifierKey.shiftMask), ("⌘", ModifierKey.commandMask),
    ]

    var body: some View {
        NavigationStack {
            Form {
                if let fromCode {
                    Section {
                        Text(L10n.format("%@ is sent as:", KeyRemap.keyName(fromCode)))
                        Text(L10n.text("Press the key to send (with its modifiers), or choose one:"))
                            .foregroundStyle(.secondary)
                    }
                    Section {
                        HStack(spacing: 12) {
                            ForEach(Self.modifierToggles, id: \.mask) { toggle in
                                Toggle(isOn: Binding(get: { switchedOn & toggle.mask != 0 }, set: { switchedOn = $0 ? switchedOn | toggle.mask : switchedOn & ~toggle.mask })) {
                                    Text(toggle.symbol)
                                }
                                .toggleStyle(.button)
                            }
                        }
                    }
                    Section {
                        ForEach(KeyRemap.targetChoices, id: \.self) { code in
                            Button(KeyRemap.keyName(code)) { add(from: fromCode, to: CapturedKey(keyCode: code, modifiers: 0)) }
                        }
                    }
                } else {
                    Section { Text(L10n.text("Press the key to map.")) }
                }
                if let message {
                    Section { Text(message).foregroundStyle(.red) }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(L10n.text("Add Mapping…"))
            #if os(macOS)
            .frame(minWidth: 420, minHeight: 460)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L10n.text("Cancel")) { isPresented = false } }
            }
            .background { keyCapture?(true) { key in captured(key) } }
        }
    }

    private func captured(_ key: CapturedKey) {
        message = nil
        guard let fromCode else {
            if KeyRemap.isUnremappable(key.keyCode) {
                message = L10n.text("This key cannot be mapped (modifier keys and Caps Lock).")
            } else {
                fromCode = key.keyCode
            }
            return
        }
        // A modifier key alone prepares the key that comes with it (the toggles do the same): it is not the key to send.
        if ModifierKey.mask(forKeyCode: key.keyCode) != nil { return }
        add(from: fromCode, to: key)
    }

    private func add(from fromCode: UInt16, to key: CapturedKey) {
        let rule = KeyRemapRule(from: fromCode, to: KeyChord(keyCode: key.keyCode, modifiers: key.modifiers | switchedOn))
        var keyRemap = settings.keyRemap
        if keyRemap.add(rule, for: platform) {
            settings.keyRemap = keyRemap
            isPresented = false
        } else {
            message = KeyRemap.isUnremappable(key.keyCode)
                ? L10n.text("This key cannot be mapped (modifier keys and Caps Lock).")
                : L10n.text("A key cannot be sent as itself.")
        }
    }
}
