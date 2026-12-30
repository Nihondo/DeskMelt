import CoreGraphics
import Foundation

/// The keyboard drawn below the fold: five rows of keys, `unitsWide` key widths wide, each with the HID usage that a
/// hardware keyboard would report, so that `HardwareKeyRouter` sends them like one. The layouts follow Apple's laptops (JIS: 英数
/// and かな beside the space bar, Control left of A). The first key of the last row, fn, turns the number row into F1 … F12.
public struct OnScreenKeyboardLayout: Equatable, Sendable {
    public struct Key: Equatable, Sendable, Identifiable {
        public enum Role: Equatable, Sendable {
            case character
            /// Return, Tab, the arrows and the like.
            case special
            case modifier(KeyPaletteModifier)
            /// fn, which stays on this device.
            case function
        }

        /// The HID usage, unique in a layout (0 for fn).
        public var usage: Int
        public var role: Role
        /// What the cap shows, and with Shift when that is another character.
        public var label: String
        public var shiftedLabel: String?
        /// The usage and the label while fn is on.
        public var functionUsage: Int?
        public var functionLabel: String?
        /// In key widths and rows; two overlapping ones for the Return key of a JIS keyboard.
        public var rects: [CGRect]

        public var id: Int { usage }
    }

    public enum Kind: String, Sendable, CaseIterable {
        case jis, ansi

        /// The Mac keyboard type that gives these positions their characters.
        public var keyboardType: UInt32 { self == .jis ? 42 : 40 }

        /// The one to draw: the keyboard layout setting, else what "Identify Keyboard" found, else by the device's language.
        public init(setting: KeyboardLayout, identified: UInt32?, isJapanese: Bool) {
            switch setting {
            case .jis: self = .jis
            case .ansi, .iso: self = .ansi
            case .automatic:
                if let identified { self = identified == 42 ? .jis : .ansi } else { self = isJapanese ? .jis : .ansi }
            }
        }
    }

    public static let unitsWide: CGFloat = 15
    public static let rowCount = 5
    public static let functionKeyUsage = 0

    public let kind: Kind
    public let keys: [Key]

    public init(_ kind: Kind) {
        self.kind = kind
        var keys: [Key] = []
        var x: CGFloat = 0
        var row: CGFloat = 0
        func add(_ usage: Int, _ label: String, _ shifted: String? = nil, width: CGFloat = 1, role: Key.Role = .character,
                 function: (usage: Int, label: String)? = nil, y: CGFloat = 0, height: CGFloat = 1) {
            keys.append(Key(usage: usage, role: role, label: label, shiftedLabel: shifted, functionUsage: function?.usage,
                            functionLabel: function?.label, rects: [CGRect(x: x, y: row + y, width: width, height: height)]))
            x += width
        }
        func newRow() {
            x = 0
            row += 1
        }
        /// Letters by their usages (a is 0x04).
        func letters(_ text: String) {
            for character in text { add(0x04 + Int(character.asciiValue! - 97), character.uppercased()) }
        }
        let isJIS = kind == .jis

        add(0x29, "esc", role: .special)
        if !isJIS { add(0x35, "`", "~") }
        let shiftedDigits: [String?] = isJIS ? ["!", "\"", "#", "$", "%", "&", "'", "(", ")", nil] : ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")"]
        for (index, shifted) in shiftedDigits.enumerated() {
            add(0x1E + index, "\((index + 1) % 10)", shifted, function: (0x3A + index, "F\(index + 1)"))
        }
        add(0x2D, "-", isJIS ? "=" : "_", function: (0x44, "F11"))
        add(0x2E, isJIS ? "^" : "=", isJIS ? "~" : "+", function: (0x45, "F12"))
        if isJIS { add(0x89, "¥", "|") }
        add(0x2A, "⌫", role: .special, function: (0x4C, "⌦"))

        newRow()
        add(0x2B, "⇥", width: 1.5, role: .special)
        letters("qwertyuiop")
        add(0x2F, isJIS ? "@" : "[", isJIS ? "`" : "{")
        add(0x30, isJIS ? "[" : "]", isJIS ? "{" : "}")
        if isJIS {
            // Return: 1.5 wide on this row, 1.25 on the next; the parts overlap, so that no seam shows.
            keys.append(Key(usage: 0x28, role: .special, label: "↩", rects: [
                CGRect(x: 13.5, y: 1, width: 1.5, height: 1), CGRect(x: 13.75, y: 1, width: 1.25, height: 2),
            ]))
        } else {
            add(0x31, "\\", "|", width: 1.5)
        }

        newRow()
        add(0xE0, "⌃", width: 1.75, role: .modifier(.control))
        letters("asdfghjkl")
        add(0x33, ";", isJIS ? "+" : ":")
        add(0x34, isJIS ? ":" : "'", isJIS ? "*" : "\"")
        if isJIS { add(0x31, "]", "}") } else { add(0x28, "↩", width: 2.25, role: .special) }

        newRow()
        add(0xE1, "⇧", width: 2.25, role: .modifier(.shift))
        letters("zxcvbnm")
        add(0x36, ",", "<")
        add(0x37, ".", ">")
        add(0x38, "/", "?")
        if isJIS { add(0x87, "ろ", "_") }
        add(0xE5, "⇧", width: isJIS ? 1.75 : 2.75, role: .modifier(.shift))

        newRow()
        add(Self.functionKeyUsage, "fn", role: .function)
        add(0xE2, "⌥", role: .modifier(.option))
        add(0xE3, "⌘", width: 1.25, role: .modifier(.command))
        if isJIS { add(0x91, "英数", width: 1.25, role: .special) }
        add(0x2C, "", width: isJIS ? 5 : 7.5, role: .special)
        if isJIS { add(0x90, "かな", width: 1.25, role: .special) }
        add(0xE7, "⌘", width: 1.25, role: .modifier(.command))
        add(0x50, "←", role: .special, function: (0x4A, "↖"))
        add(0x52, "↑", role: .special, function: (0x4B, "⇞"), height: 0.5)
        x -= 1
        add(0x51, "↓", role: .special, function: (0x4E, "⇟"), y: 0.5, height: 0.5)
        add(0x4F, "→", role: .special, function: (0x4D, "↘"))
        self.keys = keys
    }

    /// The key at a point (key widths and rows): the one under it, else the nearest, so that the gaps between the keys and the
    /// edges press something. Nil outside the keyboard by more than half a key.
    public func key(at point: CGPoint) -> Key? {
        func distance(_ key: Key) -> CGFloat {
            key.rects.map { hypot(max($0.minX - point.x, 0, point.x - $0.maxX), max($0.minY - point.y, 0, point.y - $0.maxY)) }.min() ?? .infinity
        }
        guard let nearest = keys.min(by: { distance($0) < distance($1) }), distance(nearest) <= 0.5 else { return nil }
        return nearest
    }
}
