import Foundation
import Testing
@testable import DMInput

/// The picture of the keyboard that the settings draw: every row is as wide as the others, no keys overlap, and each layout
/// has the keys that tell it apart (the ones "Identify Keyboard" asks for).
@Suite struct KeyboardDiagramTests {
    @Test(arguments: KeyboardDiagram.Layout.allCases)
    func everyRowEndsAtTheSameEdge(layout: KeyboardDiagram.Layout) {
        let diagram = KeyboardDiagram(layout)
        for row in 0..<KeyboardDiagram.rowCount {
            // The L-shaped Return reaches over two rows: only whole-row rectangles count for the row's own right edge.
            let rights = diagram.keys.flatMap(\.rects)
                .filter { $0.y == Double(row) || ($0.y < Double(row) && $0.y + $0.height > Double(row)) }
                .map { $0.x + $0.width }
            #expect(rights.max() == KeyboardDiagram.unitsWide, "\(layout) row \(row)")
        }
    }

    @Test(arguments: KeyboardDiagram.Layout.allCases)
    func keysDoNotOverlapAndFillEachRowWithoutGaps(layout: KeyboardDiagram.Layout) {
        let diagram = KeyboardDiagram(layout)
        #expect(diagram.hasNoOverlappingKeys, "\(layout)")
        for row in 0..<KeyboardDiagram.rowCount {
            // Covered width at a quarter of the row's height: the L-shaped Return's lower part starts half a row down, so it is
            // counted in the row it belongs to and not in the one above.
            let probe = Double(row) + 0.25
            let covered = diagram.keys.flatMap(\.rects)
                .filter { $0.y <= probe && $0.y + $0.height > probe }
                .reduce(0.0) { $0 + $1.width }
            #expect(abs(covered - KeyboardDiagram.unitsWide) < 1e-9, "\(layout) row \(row): \(covered)")
        }
    }

    @Test func eachLayoutHasTheKeysThatTellItApart() {
        func ids(_ layout: KeyboardDiagram.Layout) -> Set<KeyboardDiagram.ID> {
            Set(KeyboardDiagram(layout).keys.map(\.id))
        }
        #expect(ids(.iso).contains(.isoSection))
        #expect(!ids(.ansi).contains(.isoSection))
        #expect(!ids(.jis).contains(.isoSection))
        #expect(ids(.jis).isSuperset(of: [.ro, .eisu, .kana]))
        #expect(!ids(.ansi).contains(.ro))
        #expect(!ids(.iso).contains(.kana))
        // Return is one rectangle on an ANSI keyboard and two overlapping ones on ISO and JIS.
        for (layout, parts) in [(KeyboardDiagram.Layout.ansi, 1), (.iso, 2), (.jis, 2)] {
            let enter = KeyboardDiagram(layout).keys.first { $0.id == .enter }
            #expect(enter?.rects.count == parts, "\(layout)")
        }
    }

    @Test func theShiftKeysAreAsWideAsTheLayoutSays() {
        func width(_ layout: KeyboardDiagram.Layout, _ id: KeyboardDiagram.ID) -> Double? {
            KeyboardDiagram(layout).keys.first { $0.id == id }?.rects.first?.width
        }
        #expect(width(.iso, .shiftLeft) == 1.25)   // the extra key sits beside it
        #expect(width(.ansi, .shiftLeft) == 2.25)
        #expect(width(.jis, .shiftRight) == 1.75)  // ろ takes the width
        #expect(width(.ansi, .shiftRight) == 2.75)
    }

    @Test func distinguishingKeysExistAndAreFew() {
        for layout in KeyboardDiagram.Layout.allCases {
            let keys = KeyboardDiagram(layout).distinguishing
            #expect(!keys.isEmpty, "\(layout)")
            #expect(keys.count <= 4, "\(layout)")
        }
    }

    @Test func settingsMapToALayoutExceptAutomaticAndSkipped() {
        #expect(KeyboardDiagram.Layout(KeyboardLayout.automatic) == nil)
        #expect(KeyboardDiagram.Layout(KeyboardLayout.jis) == .jis)
        #expect(KeyboardDiagram.Layout(KeyboardIdentificationRecord.skipped) == nil)
        #expect(KeyboardDiagram.Layout(KeyboardIdentificationRecord.iso) == .iso)
    }

    /// The table the Rust side draws too (`dm-client-core/src/keyboard_diagram.rs`, used by Android and Windows): this writes
    /// `Tests/Fixtures/keyboard-diagram/layouts.json` with `DM_UPDATE_FIXTURES=1` and otherwise checks that it still matches.
    @Test func theTableSharedWithRustIsUnchanged() throws {
        var layouts: [String: Any] = [:]
        for layout in KeyboardDiagram.Layout.allCases {
            let diagram = KeyboardDiagram(layout)
            let keys: [[String: Any]] = diagram.keys.map { key in
                ["id": key.id.rawValue, "label": key.label,
                 "rects": key.rects.map { [$0.x, $0.y, $0.width, $0.height] }]
            }
            let distinguishing = diagram.keys.indices.filter { diagram.distinguishing.contains(diagram.keys[$0]) }
            layouts[layout.rawValue] = ["keys": keys, "distinguishing": distinguishing]
        }
        let data = try JSONSerialization.data(withJSONObject: ["unitsWide": KeyboardDiagram.unitsWide,
                                                               "rowCount": KeyboardDiagram.rowCount, "layouts": layouts],
                                              options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/keyboard-diagram/layouts.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try Data(contentsOf: url)
        let storedObject = try JSONSerialization.jsonObject(with: stored) as? NSDictionary
        let currentObject = try JSONSerialization.jsonObject(with: data) as? NSDictionary
        #expect(storedObject == currentObject, "run with DM_UPDATE_FIXTURES=1 after changing the table")
    }
}
