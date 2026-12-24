import AppKit
import DMInput
import DMProtocol

/// Typing with this Mac's input method (live conversion, user dictionary, dictation) instead of the remote machine's:
/// the view takes the typing keys while the mode is on, lets the input method compose, shows the text being composed in
/// a small box at the remote caret and sends what is committed as `InputEvent.text` (protocol 7, as the iPad's text
/// mode does). Keys that do not type (Return, Delete, arrows, Tab, Escape, function keys) and ⌘ / ⌃ combinations still go
/// to the remote window as keys, except while there is text being composed, when the input method gets them all.
extension RemoteContentView {
    /// Whether a pressed key belongs to the local input method (and so is neither forwarded nor swallowed by the key taps):
    /// the rule the iPad, Android and the Windows client share in its Mac variant (`LocalIMEKeyRule.mac`, G-75 2-4).
    func takesKeyForLocalInput(keyCode: UInt16, modifiers: UInt64) -> Bool {
        guard isLocalInputEnabled else { return false }
        return LocalIMEKeyOwner.ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: hasMarkedText(), rule: .mac) == .ime
    }
}

/// The text being composed, drawn over the video as one line of the remote window: as tall as the remote caret, with the
/// text starting where the remote text would, so that it does not jump when it is committed.
final class MarkedTextView: NSView {
    var text = NSAttributedString() {
        didSet {
            invalidateIntrinsicContentSize()
            needsDisplay = true
        }
    }
    /// The height of the remote line, in this view's points; the box is never shorter.
    var lineHeight: CGFloat = 18 {
        didSet { invalidateIntrinsicContentSize() }
    }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    private static let horizontalPadding: CGFloat = 2

    override var intrinsicContentSize: NSSize {
        let size = text.size()
        return NSSize(width: max(ceil(size.width), 8) + 2 * Self.horizontalPadding, height: max(ceil(size.height) + 2, lineHeight))
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.textBackgroundColor.setFill()
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.25, dy: 0.25), xRadius: 3, yRadius: 3)
        box.fill()
        NSColor.separatorColor.setStroke()
        box.lineWidth = 0.5
        box.stroke()
        text.draw(at: NSPoint(x: Self.horizontalPadding, y: (bounds.height - text.size().height) / 2))
    }
}

extension RemoteContentView {
    /// The composed text as drawn: in the size of the remote line, underlined as composed text is.
    func styledMarkedText(_ text: NSAttributedString, fontSize: CGFloat) -> NSAttributedString {
        let styled = NSMutableAttributedString(attributedString: text)
        let whole = NSRange(location: 0, length: styled.length)
        styled.addAttribute(.font, value: NSFont.systemFont(ofSize: fontSize), range: whole)
        styled.addAttribute(.foregroundColor, value: NSColor.textColor, range: whole)
        // The input method underlines the clauses itself; plain text still needs to look composed.
        if !styled.attributes(at: 0, effectiveRange: nil).keys.contains(.underlineStyle) {
            styled.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: whole)
        }
        return styled
    }
}

extension RemoteContentView: @preconcurrency NSTextInputClient {
    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        clearMarkedText()
        guard !text.isEmpty else { return }
        onInput?(.text(text))
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let text = (string as? NSAttributedString) ?? NSAttributedString(string: (string as? String) ?? "")
        guard text.length > 0 else { return clearMarkedText() }
        markedText = text
        let location = selectedRange.location == NSNotFound ? text.length : min(selectedRange.location, text.length)
        markedSelection = NSRange(location: location, length: min(selectedRange.length, text.length - location))
        positionMarkedText()
    }

    /// Commits the text as it is (the input method gave up composing, e.g. the window lost the focus).
    func unmarkText() {
        if isLocalInputEnabled, let text = markedText?.string, !text.isEmpty { onInput?(.text(text)) }
        clearMarkedText()
    }

    func selectedRange() -> NSRange {
        markedSelection
    }

    func markedRange() -> NSRange {
        guard let markedText else { return NSRange(location: NSNotFound, length: 0) }
        return NSRange(location: 0, length: markedText.length)
    }

    func hasMarkedText() -> Bool { markedText != nil }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let markedText, NSMaxRange(range) <= markedText.length else { return nil }
        actualRange?.pointee = range
        return markedText.attributedSubstring(from: range)
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] {
        [.underlineStyle, .underlineColor, .backgroundColor, .foregroundColor, .markedClauseSegment]
    }

    /// Where the input method puts its candidate window: under the text being composed.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window else { return .zero }
        return window.convertToScreen(convert(markedTextView.frame, to: nil))
    }

    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    /// Commands the input method hands back (it handles its own); the remote window gets keys, not commands.
    override func doCommand(by selector: Selector) {}
}
