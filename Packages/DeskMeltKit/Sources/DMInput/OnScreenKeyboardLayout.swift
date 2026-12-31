import CoreGraphics
import Foundation

// parity: P-on-screen-keyboard-layout
/// The keyboard drawn below the window: five rows of keys, `unitsWide` key widths wide, each with the HID usage that a
/// hardware keyboard would report, so that `HardwareKeyRouter` sends them like one. The layouts follow Apple's laptops (JIS: 英数
/// and かな beside the space bar, Control left of A) or a PC's (`Style`). fn turns the number row into F1 … F12.
/// The tests write the table to `Tests/Fixtures/input/on-screen-keyboard-layout.json`, which the Rust side
/// (`dm_client_core::on_screen_keyboard_layout`) reads.
public struct OnScreenKeyboardLayout: Equatable, Sendable {
    public struct Key: Equatable, Sendable, Identifiable {
        public enum Role: Equatable, Sendable {
            case character
            /// Return, Tab, the arrows and the like.
            case special
            case modifier(KeyPaletteModifier)
            /// The Windows key of a Windows server, which is a key of its own there: tapped, it opens the Start menu.
            case windowsKey
            /// Changes its state with each press.
            case capsLock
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
        /// In key widths and rows; two overlapping ones for the Return key of a JIS or ISO keyboard.
        public var rects: [CGRect]

        public var id: Int { usage }
    }

    public enum Kind: String, Sendable, CaseIterable {
        case jis, ansi, iso

        /// The Mac keyboard type that gives these positions their characters.
        public var keyboardType: UInt32 {
            switch self {
            case .ansi: 40
            case .iso: 41
            case .jis: 42
            }
        }

        /// The one to draw: the keyboard layout setting, else what "Identify Keyboard" found, else by the device's language.
        public init(setting: KeyboardLayout, identified: UInt32?, isJapanese: Bool) {
            switch setting {
            case .jis: self = .jis
            case .ansi: self = .ansi
            case .iso: self = .iso
            case .automatic:
                self = Self.allCases.first { $0.keyboardType == identified } ?? (isJapanese ? .jis : .ansi)
            }
        }
    }

    /// Whose keyboard it is: which keys there are beside the space bar, left of A and left of 1, and what is printed on them. The
    /// characters are those of `Kind`.
    public enum Style: String, Sendable, CaseIterable {
        case mac, windows
    }

    public static let unitsWide: CGFloat = 15
    public static let rowCount = 5
    public static let functionKeyUsage = 0

    public let kind: Kind
    public let style: Style
    public let keys: [Key]

    /// The labels are the US ones, except on a JIS keyboard. `isWindowsServer` says what types there: the key that only an ISO
    /// keyboard has is § on a Mac and \ on Windows, and the Windows key is ⌘ on a Mac.
    public init(_ kind: Kind, style: Style = .mac, isWindowsServer: Bool = false) {
        self.kind = kind
        self.style = style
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
        let isPC = style == .windows
        func graveAccent() { add(0x35, "`", "~") }
        func isoKey() { if isWindowsServer { add(0x64, "\\", "|") } else { add(0x64, "§", "±") } }
        // Apple has § left of 1 and the grave accent beside Shift, a PC the other way round. Windows types \ for the ISO key
        // wherever it is, so there the grave accent stays left of 1.
        let hasISOKeyLeftOf1 = kind == .iso && !isPC && !isWindowsServer
        // esc is on this row for want of one of its own; a Japanese PC's has a key more, so its keys are a little narrower.
        let digitWidth: CGFloat = isJIS && isPC ? Self.unitsWide / 16 : 1

        add(0x29, isPC ? "Esc" : "esc", width: digitWidth, role: .special)
        if isJIS {
            if isPC { add(0x35, "半/全", width: digitWidth, role: .special) }
        } else if hasISOKeyLeftOf1 {
            isoKey()
        } else {
            graveAccent()
        }
        let shiftedDigits: [String?] = isJIS ? ["!", "\"", "#", "$", "%", "&", "'", "(", ")", nil] : ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")"]
        for (index, shifted) in shiftedDigits.enumerated() {
            add(0x1E + index, "\((index + 1) % 10)", shifted, width: digitWidth, function: (0x3A + index, "F\(index + 1)"))
        }
        add(0x2D, "-", isJIS ? "=" : "_", width: digitWidth, function: (0x44, "F11"))
        add(0x2E, isJIS ? "^" : "=", isJIS ? "~" : "+", width: digitWidth, function: (0x45, "F12"))
        if isJIS { add(0x89, "¥", "|", width: digitWidth) }
        add(0x2A, "⌫", width: digitWidth, role: .special, function: (0x4C, "⌦"))

        newRow()
        add(0x2B, isPC ? "Tab" : "⇥", width: 1.5, role: .special)
        letters("qwertyuiop")
        add(0x2F, isJIS ? "@" : "[", isJIS ? "`" : "{")
        add(0x30, isJIS ? "[" : "]", isJIS ? "{" : "}")
        let enter = isPC ? "Enter" : "↩"
        if kind != .ansi {
            // Return: 1.5 wide on this row, 1.25 on the next; the parts overlap, so that no seam shows.
            keys.append(Key(usage: 0x28, role: .special, label: enter, rects: [
                CGRect(x: 13.5, y: 1, width: 1.5, height: 1), CGRect(x: 13.75, y: 1, width: 1.25, height: 2),
            ]))
        } else {
            add(0x31, "\\", "|", width: 1.5)
        }

        newRow()
        if isPC { add(0x39, "Caps", width: 1.75, role: .capsLock) } else { add(0xE0, "⌃", width: 1.75, role: .modifier(.control)) }
        letters("asdfghjkl")
        add(0x33, ";", isJIS ? "+" : ":")
        add(0x34, isJIS ? ":" : "'", isJIS ? "*" : "\"")
        switch kind {
        case .jis: add(0x31, "]", "}")
        case .iso: add(0x31, "\\", "|")
        case .ansi: add(0x28, enter, width: 2.25, role: .special)
        }

        newRow()
        let shift = isPC ? "Shift" : "⇧"
        add(0xE1, shift, width: kind == .iso ? 1.25 : 2.25, role: .modifier(.shift))
        if kind == .iso { if hasISOKeyLeftOf1 { graveAccent() } else { isoKey() } }
        letters("zxcvbnm")
        add(0x36, ",", "<")
        add(0x37, ".", ">")
        add(0x38, "/", "?")
        if isJIS { add(0x87, "ろ", "_") }
        add(0xE5, shift, width: isJIS ? 1.75 : 2.75, role: .modifier(.shift))

        newRow()
        if isPC {
            add(0xE0, "Ctrl", width: 1.25, role: .modifier(.control))
            add(Self.functionKeyUsage, "Fn", role: .function)
            // The right ⌘ is the Windows key to a Windows server (`Hello.rightCommandIsWindowsKey`).
            if isWindowsServer { add(0xE7, "Win", role: .windowsKey) } else { add(0xE3, "Win", role: .modifier(.command)) }
            add(0xE2, "Alt", role: .modifier(.option))
            if isJIS { add(0x8B, "無変換", width: 1.25, role: .special) }
            add(0x2C, "", width: isJIS ? 3 : 5.25, role: .special)
            if isJIS {
                add(0x8A, "変換", width: 1.25, role: .special)
                add(0x88, "かな", width: 1.25, role: .special)
            } else {
                add(0xE6, "Alt", width: 1.25, role: .modifier(.option))
            }
            add(0xE4, "Ctrl", width: isJIS ? 1 : 1.25, role: .modifier(.control))
        } else {
            add(Self.functionKeyUsage, "fn", role: .function)
            add(0xE2, "⌥", role: .modifier(.option))
            add(0xE3, "⌘", width: 1.25, role: .modifier(.command))
            if isJIS { add(0x91, "英数", width: 1.25, role: .special) }
            add(0x2C, "", width: isJIS ? 5 : 7.5, role: .special)
            if isJIS { add(0x90, "かな", width: 1.25, role: .special) }
            add(0xE7, "⌘", width: 1.25, role: .modifier(.command))
        }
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
