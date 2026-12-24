/// How a finger points at a remote window (iPad, iPhone): where it is, or with a cursor.
public enum TouchMode: String, Codable, Sendable, CaseIterable {
    /// The finger points where it touches ("Touch", as in an iOS app): a tap clicks there, one finger scrolls, and a long
    /// press then a move drags (lifting without moving right-clicks). Two fingers move the zoomed-in view. The raw value
    /// predates the name.
    case oneFingerScroll
    /// The screen is a trackpad that moves a cursor; two fingers scroll.
    case trackpad

    /// A mode saved by an earlier version. The removed "direct" mode (one finger dragged at once, two fingers scrolled)
    /// is now the touch mode.
    public init?(storedValue raw: String) {
        self.init(rawValue: raw == "direct" ? Self.oneFingerScroll.rawValue : raw)
    }
}
