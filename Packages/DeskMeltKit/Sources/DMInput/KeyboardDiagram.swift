// parity: P-keyboard-diagram
/// The picture of a keyboard that the settings draw (graphical settings, 2026-11-29): the alphabet block (four rows, `rowCount`)
/// of an ANSI, ISO or JIS keyboard as rectangles in key units, `unitsWide` wide. Only what tells the layouts apart is exact
/// (the shape of Return, the keys beside the Shift keys, 英数 / かな around the space bar); the number row and the function row
/// are left out. The views (`DMClientUI`) only draw it, so that Mac and iPad show the same picture and the rules stay testable
/// here. The Windows and Android clients draw the same table (`docs/ref/graphical-settings.md`).
public struct KeyboardDiagram: Equatable, Sendable {
    /// One key. `rects` has one rectangle, or two overlapping ones for the L-shaped Return of ISO and JIS keyboards.
    public struct Key: Equatable, Sendable {
        public struct Rect: Equatable, Sendable {
            public var x: Double
            public var y: Double
            public var width: Double
            public var height: Double

            public init(x: Double, y: Double, width: Double, height: Double) {
                self.x = x
                self.y = y
                self.width = width
                self.height = height
            }

            fileprivate func overlaps(_ other: Rect) -> Bool {
                x < other.x + other.width - 1e-9 && other.x < x + width - 1e-9
                    && y < other.y + other.height - 1e-9 && other.y < y + height - 1e-9
            }
        }

        public var id: ID
        public var label: String
        public var rects: [Rect]
    }

    /// What a key is, so that the pictures can pick keys out (`distinguishing`, the keys "Identify Keyboard" asks for).
    public enum ID: String, Sendable, CaseIterable {
        case letter, shiftLeft, shiftRight, enter, isoSection, hashKey, ro, slash, space, eisu, kana, modifier, other
    }

    public static let unitsWide: Double = 15
    public static let rowCount = 4

    public let layout: Layout
    public let keys: [Key]

    public enum Layout: String, Sendable, CaseIterable {
        case ansi, iso, jis

        /// The layout a `KeyboardLayout` setting draws; Automatic has no picture of its own.
        public init?(_ setting: KeyboardLayout) {
            switch setting {
            case .automatic: return nil
            case .ansi: self = .ansi
            case .iso: self = .iso
            case .jis: self = .jis
            }
        }

        public init?(_ record: KeyboardIdentificationRecord) {
            switch record {
            case .skipped: return nil
            case .ansi: self = .ansi
            case .iso: self = .iso
            case .jis: self = .jis
            }
        }
    }

    /// The keys that set this layout apart from the other two: drawn in the accent colour.
    public var distinguishing: [Key] {
        keys.filter { Self.distinguishingIDs[layout, default: []].contains($0.id) }
    }

    private static let distinguishingIDs: [Layout: Set<ID>] = [
        .ansi: [.enter],
        .iso: [.isoSection, .enter],
        .jis: [.ro, .eisu, .kana, .enter],
    ]

    public init(_ layout: Layout) {
        self.layout = layout
        var keys: [Key] = []
        func add(_ id: ID, _ label: String, x: Double, y: Double, width: Double, height: Double = 1) {
            keys.append(Key(id: id, label: label, rects: [.init(x: x, y: y, width: width, height: height)]))
        }
        /// A row of letter keys starting at `x`; returns where it ends.
        func letters(_ labels: [String], x: Double, y: Double) -> Double {
            var cursor = x
            for label in labels {
                add(.letter, label, x: cursor, y: y, width: 1)
                cursor += 1
            }
            return cursor
        }

        // Row 0: Tab, QWERTY…, then Return's top (ISO, JIS) or the backslash key (ANSI).
        add(.other, "⇥", x: 0, y: 0, width: 1.5)
        switch layout {
        case .ansi:
            let end = letters(["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"], x: 1.5, y: 0)
            add(.other, "\\", x: end, y: 0, width: Self.unitsWide - end)
        case .iso, .jis:
            _ = letters(["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", layout == .jis ? "@" : "[", layout == .jis ? "[" : "]"], x: 1.5, y: 0)
        }

        // Row 1: Caps Lock, ASDF…, Return.
        add(.other, "⇪", x: 0, y: 1, width: 1.75)
        switch layout {
        case .ansi:
            let end = letters(["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"], x: 1.75, y: 1)
            add(.enter, "↩", x: end, y: 1, width: Self.unitsWide - end)
        case .iso:
            let end = letters(["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"], x: 1.75, y: 1)
            add(.hashKey, "#", x: end, y: 1, width: 1)
            keys.append(Self.lShapedEnter())
        case .jis:
            _ = letters(["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", ":", "]"], x: 1.75, y: 1)
            keys.append(Self.lShapedEnter())
        }

        // Row 2: Shift, ZXCV…, Shift.
        switch layout {
        case .ansi:
            add(.shiftLeft, "⇧", x: 0, y: 2, width: 2.25)
            let end = letters(["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"], x: 2.25, y: 2)
            add(.shiftRight, "⇧", x: end, y: 2, width: Self.unitsWide - end)
        case .iso:
            add(.shiftLeft, "⇧", x: 0, y: 2, width: 1.25)
            add(.isoSection, "<", x: 1.25, y: 2, width: 1)
            let end = letters(["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"], x: 2.25, y: 2)
            add(.shiftRight, "⇧", x: end, y: 2, width: Self.unitsWide - end)
        case .jis:
            add(.shiftLeft, "⇧", x: 0, y: 2, width: 2.25)
            var end = letters(["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"], x: 2.25, y: 2)
            add(.ro, "ろ", x: end, y: 2, width: 1)
            end += 1
            add(.shiftRight, "⇧", x: end, y: 2, width: Self.unitsWide - end)
        }

        // Row 3: modifiers and the space bar (a JIS keyboard has 英数 and かな beside it).
        switch layout {
        case .ansi, .iso:
            var x = 0.0
            for (label, width) in [("⌃", 1.25), ("⌥", 1.25), ("⌘", 1.5)] {
                add(.modifier, label, x: x, y: 3, width: width)
                x += width
            }
            add(.space, "", x: x, y: 3, width: 7)
            x += 7
            for (label, width) in [("⌘", 1.5), ("⌥", 1.25), ("⌃", 1.25)] {
                add(.modifier, label, x: x, y: 3, width: width)
                x += width
            }
        case .jis:
            var x = 0.0
            for (label, width) in [("⌃", 1.0), ("⌥", 1.0), ("⌘", 1.25)] {
                add(.modifier, label, x: x, y: 3, width: width)
                x += width
            }
            add(.eisu, "英数", x: x, y: 3, width: 1.5)
            x += 1.5
            add(.space, "", x: x, y: 3, width: 5.5)
            x += 5.5
            add(.kana, "かな", x: x, y: 3, width: 1.5)
            x += 1.5
            for (label, width) in [("⌘", 1.25), ("⌥", 1.0), ("⌃", 1.0)] {
                add(.modifier, label, x: x, y: 3, width: width)
                x += width
            }
        }
        self.keys = keys
    }

    /// Return of an ISO or JIS keyboard: the top part is 1.5 wide on row 0, the bottom part 1.25 wide on row 1. The parts overlap
    /// by half a row so that no seam shows between them.
    private static func lShapedEnter() -> Key {
        Key(id: .enter, label: "↩", rects: [
            .init(x: 13.5, y: 0, width: 1.5, height: 1),
            .init(x: 13.75, y: 0.5, width: 1.25, height: 1.5),
        ])
    }

    /// `true` when no two keys overlap (the parts of one key may), for the tests.
    var hasNoOverlappingKeys: Bool {
        for (index, key) in keys.enumerated() {
            for other in keys[(index + 1)...] {
                for rect in key.rects where other.rects.contains(where: { rect.overlaps($0) }) { return false }
            }
        }
        return true
    }
}
