import CoreGraphics

/// A point inside a remote window, as a fraction of its width and height with a top-left origin.
/// Both sides map it onto their own window size, so Retina scale and capture scale do not matter.
public struct NormalizedPoint: Codable, Sendable, Equatable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }
}

public enum MouseButton: Int, Codable, Sendable {
    case left
    case right
    case other
}

/// Input forwarded from the client to the server. `modifiers` are `CGEventFlags` raw values;
/// `NSEvent.ModifierFlags` uses the same bits for the device-independent modifiers.
public enum InputEvent: Codable, Sendable, Equatable {
    case mouseMove(position: NormalizedPoint, modifiers: UInt64)
    case mouseDown(button: MouseButton, position: NormalizedPoint, clickCount: Int, modifiers: UInt64)
    case mouseUp(button: MouseButton, position: NormalizedPoint, clickCount: Int, modifiers: UInt64)
    case mouseDrag(button: MouseButton, position: NormalizedPoint, modifiers: UInt64)
    case scroll(Scroll)
    case key(keyCode: UInt16, isDown: Bool, isRepeat: Bool, modifiers: UInt64)
    case flagsChanged(keyCode: UInt16, modifiers: UInt64)
    /// Text composed with the client's input method (iPad, iPhone); the server types it as Unicode key events.
    case text(String)

    /// Where the event puts the pointer; nil for keys and text.
    public var pointerPosition: NormalizedPoint? {
        switch self {
        case .mouseMove(let position, _), .mouseDown(_, let position, _, _), .mouseUp(_, let position, _, _),
             .mouseDrag(_, let position, _): position
        case .scroll(let scroll): scroll.position
        case .key, .flagsChanged, .text: nil
        }
    }
}

/// Text typed as Unicode key events (`CGEvent.keyboardSetUnicodeString`), which carry at most 20 UTF-16 units each.
public enum UnicodeTyping {
    public static let maximumUnitsPerEvent = 20

    /// `CGEvent.eventSourceUserData` that a server puts on the Unicode key events it posts, so that a DeskMelt client
    /// running on the same Mac (a remote window of another Mac in front) can tell them from typed keys: their key
    /// code is meaningless (0), and forwarding only the key code would turn the whole text into an `a`.
    public static let eventUserData: Int64 = 0x444D_5554

    /// Splits text into pieces of whole characters (an emoji or a letter with combining marks is never cut), each at
    /// most `maximumUnits` UTF-16 units unless a single character is longer.
    public static func chunks(of text: String, maximumUnits: Int = maximumUnitsPerEvent) -> [String] {
        var chunks: [String] = []
        var current = ""
        for character in text {
            if !current.isEmpty, current.utf16.count + String(character).utf16.count > maximumUnits {
                chunks.append(current)
                current = ""
            }
            current.append(character)
        }
        if !current.isEmpty { chunks.append(current) }
        return chunks
    }
}

/// A scroll wheel or trackpad scroll, carrying the CGEvent fields needed to reproduce
/// gesture and momentum phases on the server.
public struct Scroll: Codable, Sendable, Equatable {
    public var position: NormalizedPoint
    /// Pixels when `isContinuous` (trackpad, Magic Mouse), otherwise lines.
    public var deltaX: Int32
    public var deltaY: Int32
    public var isContinuous: Bool
    /// `kCGScrollWheelEventScrollPhase` value (began 1, changed 2, ended 4, cancelled 8, may begin 128).
    public var scrollPhase: Int64
    /// `kCGScrollWheelEventMomentumPhase` value (none 0, begin 1, continue 2, end 3).
    public var momentumPhase: Int64
    public var modifiers: UInt64

    public init(position: NormalizedPoint, deltaX: Int32, deltaY: Int32, isContinuous: Bool,
                scrollPhase: Int64, momentumPhase: Int64, modifiers: UInt64) {
        self.position = position
        self.deltaX = deltaX
        self.deltaY = deltaY
        self.isContinuous = isContinuous
        self.scrollPhase = scrollPhase
        self.momentumPhase = momentumPhase
        self.modifiers = modifiers
    }
}
