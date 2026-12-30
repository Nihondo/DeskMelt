import DMClientUI
import DMInput
import DMLocalization
import SwiftUI

/// The keys of the app's preset, side by side; shared by the text bar (`TextInputBar`) and the floating bar
/// (`FloatingKeyPalette`), which put them in a scroll view when they do not fit.
struct KeyPaletteKeys: View {
    let keyPalette: KeyPaletteController

    var body: some View {
        HStack(spacing: 6) {
            ForEach(keyPalette.preset.keys) { key in
                KeyCapButton(key: key, state: state(of: key), press: { keyPalette.press(key) },
                             doubleTap: { if case .modifier(let modifier) = key.kind { keyPalette.lock(modifier) } })
            }
        }
        .padding(.vertical, 1)
    }

    private func state(of key: KeyPaletteKey) -> ModifierLatch.State {
        guard case .modifier(let modifier) = key.kind else { return .off }
        return keyPalette.latch.state(of: modifier)
    }
}

/// The presets, the current one checked (choosing one remembers it for the remote app), whether the app's bar floats,
/// and the editor.
struct KeyPalettePresetMenu: View {
    let keyPalette: KeyPaletteController
    /// Not below the fold, where the palette has its place.
    var canFloat = true
    let setFloating: (Bool) -> Void
    let appSettings: () -> Void
    let editPresets: () -> Void

    var body: some View {
        Menu {
            Picker(selection: Binding(get: { keyPalette.preset.id }, set: { keyPalette.choose($0) })) {
                ForEach(keyPalette.presets) { preset in
                    Text(KeyPaletteText.name(of: preset)).tag(preset.id)
                }
            } label: {
                Text(L10n.text("Key Presets"))
            }
            .pickerStyle(.inline)
            Divider()
            if canFloat {
                Toggle(isOn: Binding(get: { keyPalette.isFloating }, set: setFloating)) {
                    Label(L10n.text("Float Key Palette"), systemImage: "rectangle.on.rectangle")
                }
            }
            Button(L10n.text("App Controls…"), systemImage: "slider.horizontal.3", action: appSettings)
            Button(L10n.text("Manage Presets…"), systemImage: "list.bullet.rectangle", action: editPresets)
        } label: {
            Image(systemName: "keyboard.badge.ellipsis")
                .font(.system(size: 15, weight: .semibold))
                .frame(width: 40, height: 36)
                .background(RoundedRectangle(cornerRadius: 8).fill(Color(.secondarySystemFill)))
        }
        .menuOrder(.fixed)
        .accessibilityLabel(L10n.text("Key Presets"))
        .accessibilityValue(KeyPaletteText.name(of: keyPalette.preset))
        .accessibilityIdentifier("KeyPresets")
    }
}

/// One key of the bar. A modifier shows whether it applies to the next key (filled) or is held down (filled, with a line).
struct KeyCapButton: View {
    let key: KeyPaletteKey
    let state: ModifierLatch.State
    let press: () -> Void
    /// A modifier double-tapped quickly is held down.
    let doubleTap: () -> Void

    var body: some View {
        Button(action: press) {
            KeyPaletteCapContent(key: key)
                .padding(.horizontal, 8)
                .frame(minWidth: 40, minHeight: 36)
                .foregroundStyle(state == .off ? Color.primary : Color.white)
                .background(RoundedRectangle(cornerRadius: 8).fill(fill))
                .overlay(alignment: .bottom) {
                    if state == .locked {
                        Capsule().fill(Color.white).frame(width: 16, height: 2).padding(.bottom, 4)
                    }
                }
        }
        .buttonStyle(.plain)
        .buttonRepeatBehavior(key.repeats ? .enabled : .disabled)
        // A simultaneous double tap can lock before the Button's last action, which immediately unlocks it.
        // Let the double tap take precedence over the Button's action.
        .highPriorityGesture(TapGesture(count: 2).onEnded(doubleTap), isEnabled: isModifier)
        .accessibilityLabel(KeyPaletteText.spokenLabel(of: key))
        .accessibilityValue(KeyPaletteText.stateDescription(state))
    }

    private var isModifier: Bool {
        if case .modifier = key.kind { return true }
        return false
    }

    private var fill: Color {
        switch state {
        case .off: Color(.tertiarySystemFill)
        case .once: Color.accentColor.opacity(0.6)
        case .locked: Color.accentColor
        }
    }
}
