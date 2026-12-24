@preconcurrency import ApplicationServices
import Foundation

/// Where the caret of an app's focused text is, through Accessibility, so that a client whose software keyboard covers
/// part of the window can keep it in view. Apps that do not expose their text (Chrome and Electron apps unless
/// assistive technology is announced, which DeskMelt does not do) give nil; the client then uses where its pointer was.
/// Accessibility calls are synchronous: run on the input queue.
enum CaretLocator {
    private static let textRoles: Set<String> = [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole]

    /// Where the caret is and the size of the text there.
    struct Caret: Equatable {
        /// In points from the window's top-left corner.
        var rect: CGRect
        /// In points; nil when the app does not tell (an empty text, a field taken as a whole).
        var fontSize: Double?
    }

    /// The caret, or nil when the focused element is not text of this window or the app does not tell where its
    /// caret is.
    static func caret(windowID: CGWindowID, processID: pid_t, frameHint: CGRect) -> Caret? {
        guard let window = AXWindowController.element(windowID: windowID, processID: processID, frameHint: frameHint),
              let windowFrame = AXWindowController.frame(of: window),
              let element = value(AXUIElementCreateApplication(processID), kAXFocusedUIElementAttribute, as: AXUIElement.self)
        else { return nil }
        // Text in a sheet belongs to the window; text in another window does not.
        if let owner = value(element, kAXWindowAttribute, as: AXUIElement.self),
           let ownerID = AXWindowController.windowID(of: owner), ownerID != windowID { return nil }
        let text = caretBounds(of: element)
        guard let rect = text?.rect ?? fieldBounds(of: element, windowHeight: windowFrame.height),
              windowFrame.intersects(rect) else { return nil }
        return Caret(rect: rect.offsetBy(dx: -windowFrame.minX, dy: -windowFrame.minY), fontSize: text?.fontSize)
    }

    /// The bounds of the selection's start in global top-left coordinates. For an empty selection the characters
    /// around the caret tell where it is: NSTextView (TextEdit, CotEditor) answers an empty range with the line above
    /// (M-43, measured on 2026-11-04: TextEdit's empty range at y 165 while its character and the text area's top are
    /// at 178; CotEditor 82.8 against 114), though with the right x and line height. Line breaks come after the other
    /// characters because CotEditor gives the last one of the text two lines' height and a wrong x.
    /// The size of the text comes from the character after the caret, else the one before it.
    private static func caretBounds(of element: AXUIElement) -> (rect: CGRect, fontSize: Double?)? {
        guard let rangeValue = value(element, kAXSelectedTextRangeAttribute, as: AXValue.self) else { return nil }
        var range = CFRange()
        guard AXValueGetValue(rangeValue, .cfRange, &range) else { return nil }
        // Not named `fontSize`: a local with the name of the static method hides it (Xcode 26's Swift then reads the call as a recursion).
        let textSize = { fontSize(of: element, at: range.location) ?? fontSize(of: element, at: range.location - 1) }
        if range.length > 0 {
            guard let rect = bounds(of: element, range: range), rect.height > 0 else { return nil }
            return (CGRect(x: rect.minX, y: rect.minY, width: 1, height: rect.height), textSize())
        }
        let empty = bounds(of: element, range: CFRange(location: range.location, length: 0))
        let next = character(of: element, at: range.location)
        let previous = range.location > 0 ? character(of: element, at: range.location - 1) : nil
        let rect = caret(empty: empty, next: next, previous: previous,
                         lineStart: { character(of: element, at: 0)?.rect.minX },
                         textTop: AXWindowController.frame(of: element)?.minY)
        return rect.map { ($0, textSize()) }
    }

    /// A character next to an empty selection.
    struct CharacterBounds: Equatable {
        var rect: CGRect
        var isLineBreak: Bool
    }

    /// Where an empty selection's caret is, from the bounds the app gives for it (`empty`) and for the characters after
    /// and before it; `lineStart` is the x of the text's first character, asked only for the empty last line;
    /// `textTop` is the text element's top: the caret is inside its element, so an empty range above it is kept at
    /// the top (an empty text has nothing else; NSTextView gave 111.8 for a text area at 137).
    static func caret(empty: CGRect?, next: CharacterBounds?, previous: CharacterBounds?,
                      lineStart: () -> CGFloat?, textTop: CGFloat? = nil) -> CGRect? {
        let empty = empty.flatMap { $0.height > 0 ? $0 : nil }
        let lineHeight = { (rect: CGRect) in min(rect.height, empty?.height ?? rect.height) }
        if let next, !next.isLineBreak {
            return CGRect(x: next.rect.minX, y: next.rect.minY, width: 1, height: next.rect.height)
        }
        if let previous, !previous.isLineBreak {
            return CGRect(x: previous.rect.maxX, y: previous.rect.minY, width: 1, height: previous.rect.height)
        }
        if let next {  // An empty line.
            return CGRect(x: next.rect.minX, y: next.rect.minY, width: 1, height: lineHeight(next.rect))
        }
        if let previous {  // The empty last line, after a line break.
            let height = lineHeight(previous.rect)
            let x = empty?.minX ?? lineStart() ?? previous.rect.minX
            return CGRect(x: x, y: previous.rect.minY + height, width: 1, height: height)
        }
        guard let empty else { return nil }
        if let textTop, empty.minY < textTop { return CGRect(x: empty.minX, y: textTop, width: empty.width, height: empty.height) }
        return empty
    }

    /// The font size of one character (`AXFont` › `AXFontSize` of its attributed string).
    private static func fontSize(of element: AXUIElement, at location: Int) -> Double? {
        guard location >= 0 else { return nil }
        var range = CFRange(location: location, length: 1)
        guard let rangeValue = AXValueCreate(.cfRange, &range) else { return nil }
        var result: AnyObject?
        guard AXUIElementCopyParameterizedAttributeValue(element, kAXAttributedStringForRangeParameterizedAttribute as CFString,
                                                         rangeValue, &result) == .success,
              let text = result as? NSAttributedString, text.length > 0,
              let font = text.attribute(NSAttributedString.Key(kAXFontTextAttribute.takeUnretainedValue() as String), at: 0, effectiveRange: nil)
                as? [String: Any],
              let size = font[kAXFontSizeKey.takeUnretainedValue() as String] as? Double, size > 0 else { return nil }
        return size
    }

    /// One character's bounds and whether it breaks the line, or nil when the app tells no bounds for it.
    private static func character(of element: AXUIElement, at location: Int) -> CharacterBounds? {
        guard let rect = bounds(of: element, range: CFRange(location: location, length: 1)), rect.height > 0 else {
            return nil
        }
        var range = CFRange(location: location, length: 1)
        var result: AnyObject?
        let isLineBreak = AXValueCreate(.cfRange, &range).map { rangeValue in
            AXUIElementCopyParameterizedAttributeValue(element, kAXStringForRangeParameterizedAttribute as CFString,
                                                       rangeValue, &result) == .success
                && (result as? String)?.first?.isNewline == true
        } ?? false
        return CharacterBounds(rect: rect, isLineBreak: isLineBreak)
    }

    /// A small text field as a whole, for apps that tell where their fields are but not their caret.
    private static func fieldBounds(of element: AXUIElement, windowHeight: CGFloat) -> CGRect? {
        guard let role = value(element, kAXRoleAttribute, as: String.self), textRoles.contains(role),
              let frame = AXWindowController.frame(of: element), frame.height < windowHeight / 3 else { return nil }
        return frame
    }

    private static func bounds(of element: AXUIElement, range: CFRange) -> CGRect? {
        var range = range
        guard let rangeValue = AXValueCreate(.cfRange, &range) else { return nil }
        var result: AnyObject?
        guard AXUIElementCopyParameterizedAttributeValue(element, kAXBoundsForRangeParameterizedAttribute as CFString,
                                                         rangeValue, &result) == .success,
              let result, CFGetTypeID(result) == AXValueGetTypeID() else { return nil }
        var rect = CGRect.zero
        guard AXValueGetValue(result as! AXValue, .cgRect, &rect) else { return nil }
        return rect
    }

    private static func value<T>(_ element: AXUIElement, _ attribute: String, as type: T.Type) -> T? {
        var value: AnyObject?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? T
    }
}
