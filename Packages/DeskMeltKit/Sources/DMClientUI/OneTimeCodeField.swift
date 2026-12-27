import DMLocalization
import DMTheme
import SwiftUI

extension EnvironmentValues {
    /// Set by an app that can keep a text field to Roman input sources (the Mac): called with true when the six boxes
    /// get the focus and false when they lose it, so that a Japanese input method does not turn the digits into
    /// full-width ones waiting for Return.
    @Entry public var romanInputOnly: (@MainActor (Bool) -> Void)?
}

/// Six rounded boxes for the six digits "Pair with Code" shows on a server (G-94), one digit each, digits only. A field
/// the boxes cover takes the typing, so pasting six digits, Backspace and the iPhone's code suggestion work as in any
/// text field; each digit typed moves on to the next box.
struct OneTimeCodeField: View {
    @Binding var digits: String
    /// Puts the focus in the first box when the boxes appear (a host is already filled in, or the user switched to them).
    var focusesOnAppear = false
    var onFocusChange: (Bool) -> Void = { _ in }
    @FocusState private var isFocused: Bool
    /// What the covered field holds, put back to `digits` after each change: a letter typed would otherwise stay in the
    /// field, unseen, and take the next Backspace (review R19, 2026-12-17).
    @State private var text = ""
    @Environment(\.romanInputOnly) private var romanInputOnly

    static let length = 6

    var body: some View {
        ZStack {
            TextField("", text: $text)
                .textFieldStyle(.plain)
                .focused($isFocused)
                .foregroundStyle(.clear)
                .tint(.clear)
                .opacity(0.02)
                .accessibilityLabel(L10n.text("Six-digit code"))
                .accessibilityIdentifier("OneTimeCodeField")
                #if os(iOS)
                // ASCII digits even when a Japanese keyboard is the current one.
                .keyboardType(.asciiCapableNumberPad)
                .textContentType(.oneTimeCode)
                #endif
            HStack(spacing: 8) {
                ForEach(0..<Self.length, id: \.self) { index in box(at: index) }
            }
            .contentShape(Rectangle())
            .onTapGesture { isFocused = true }
            .accessibilityHidden(true)
        }
        .frame(height: Self.boxHeight)
        .onAppear {
            // After the sheet's own first field took the focus.
            if focusesOnAppear { DispatchQueue.main.async { isFocused = true } }
        }
        .onChange(of: text) { _, text in
            let typed = Self.digits(in: text, replacing: digits)
            if digits != typed { digits = typed }
            if text != typed { self.text = typed }
        }
        .onChange(of: digits, initial: true) { _, digits in
            if text != digits { text = digits }
        }
        .onChange(of: isFocused) { _, isFocused in
            romanInputOnly?(isFocused)
            onFocusChange(isFocused)
        }
        .onDisappear {
            romanInputOnly?(false)
            onFocusChange(false)
        }
    }

    private static let boxWidth: CGFloat = 40
    private static let boxHeight: CGFloat = 48

    private func box(at index: Int) -> some View {
        let characters = Array(digits)
        let isCurrent = isFocused && index == min(characters.count, Self.length - 1)
        return Text(index < characters.count ? String(characters[index]) : "")
            .font(.title2.weight(.semibold).monospacedDigit())
            .frame(width: Self.boxWidth, height: Self.boxHeight)
            .background(Color.secondary.opacity(0.1), in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
            .overlay {
                RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium)
                    .strokeBorder(isCurrent ? DeskMeltTheme.brand : Color.secondary.opacity(0.3), lineWidth: isCurrent ? 2 : 1)
            }
    }

    /// The digits of what was typed or pasted, full-width ones too, at most six (`dm_client_core::main_view::six_digits`),
    /// read against the digits the field held (`old`): six digits or more pasted at once take every box, as the Windows
    /// client's boxes do (`code_boxes.rs` `paste`); fewer are added to what is there, up to six.
    static func digits(in text: String, replacing old: String = "") -> String {
        let all = allDigits(in: text)
        guard all.count >= old.count + length else { return String(all.prefix(length)) }
        if all.hasPrefix(old) { return String(all.dropFirst(old.count).prefix(length)) }
        if all.hasSuffix(old) { return String(all.dropLast(old.count).prefix(length)) }
        return String(all.prefix(length))
    }

    private static func allDigits(in text: String) -> String {
        String(text.unicodeScalars.compactMap { scalar -> Character? in
            switch scalar.value {
            case 0x30...0x39: Character(scalar)
            case 0xFF10...0xFF19: UnicodeScalar(scalar.value - 0xFF10 + 0x30).map(Character.init)
            default: nil
            }
        })
    }
}
