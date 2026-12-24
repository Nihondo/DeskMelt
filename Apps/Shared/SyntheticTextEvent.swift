import CoreGraphics
import DMInput

/// Unicode key events that a DeskMelt server posts to type text (`InputEvent.text`), marked so that a DeskMelt client
/// in front on the same Mac forwards their text instead of their meaningless key code.
enum SyntheticTextEvent {
    static func mark(_ event: CGEvent) {
        event.setIntegerValueField(.eventSourceUserData, value: UnicodeTyping.eventUserData)
    }

    /// The text of a marked event, nil for any other event. Empty for a marked event without text.
    static func text(in event: CGEvent) -> String? {
        guard event.getIntegerValueField(.eventSourceUserData) == UnicodeTyping.eventUserData else { return nil }
        var units = [UniChar](repeating: 0, count: 64)
        var length = 0
        event.keyboardGetUnicodeString(maxStringLength: units.count, actualStringLength: &length, unicodeString: &units)
        return String(utf16CodeUnits: units, count: min(length, units.count))
    }
}
