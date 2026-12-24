import DMInput
import DMLocalization
import SwiftUI

/// The words of the key palette in the user's language: the names of the built-in presets and what a screen reader says for
/// a key. `DMInput` keeps them in English; each part is translated here.
public enum KeyPaletteText {
    public static func name(of preset: KeyPalettePreset) -> String {
        preset.isBuiltIn ? L10n.text(String.LocalizationValue(preset.name)) : preset.name
    }

    public static func name(of profile: GamepadProfile) -> String {
        profile.isBuiltIn ? L10n.text(String.LocalizationValue(profile.name)) : profile.name
    }

    /// The name of a control of a game pad (A, Left Shoulder, D-pad Up).
    public static func name(of control: GamepadControl) -> String {
        L10n.text(String.LocalizationValue(control.englishName))
    }

    public static func spokenLabel(of key: KeyPaletteKey) -> String {
        if let title = key.title, !title.isEmpty { return title }
        return key.spokenParts.map { L10n.text(String.LocalizationValue($0)) }.joined(separator: " ")
    }

    /// What a key is called where it is written out rather than drawn (a preset's summary): its cap, with a mouse
    /// action's name translated.
    public static func capTitle(of key: KeyPaletteKey) -> String {
        key.systemImage == nil ? key.capTitle : L10n.text(String.LocalizationValue(key.capTitle))
    }

    /// What a screen reader says about the state of a modifier.
    public static func stateDescription(_ state: ModifierLatch.State) -> String {
        switch state {
        case .off: ""
        case .once: L10n.text("On for the Next Key")
        case .locked: L10n.text("Held Down")
        }
    }
}

/// What a key's cap shows: its symbol (mouse actions) or its title.
public struct KeyPaletteCapContent: View {
    let key: KeyPaletteKey

    public init(key: KeyPaletteKey) {
        self.key = key
    }

    public var body: some View {
        if let systemImage = key.systemImage {
            Image(systemName: systemImage)
                .font(.system(size: 16, weight: .semibold))
        } else {
            Text(verbatim: key.capTitle)
                .font(.system(size: 14, weight: .semibold))
                .lineLimit(1)
        }
    }
}
