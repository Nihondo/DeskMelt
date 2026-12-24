@preconcurrency import ApplicationServices
import CoreGraphics
import XCTest

final class ElementTreeReaderTests: XCTestCase {
    func testNormalizeRoleMapsCoreControls() {
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXButtonRole, axSubrole: nil), "button")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXMenuButtonRole, axSubrole: nil), "button")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXPopUpButtonRole, axSubrole: nil), "comboBox")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXCheckBoxRole, axSubrole: "AXSwitch"), "checkBox")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXRadioButtonRole, axSubrole: "AXTabButton"), "tab")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXRadioButtonRole, axSubrole: nil), "radioButton")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXTextFieldRole, axSubrole: kAXSecureTextFieldSubrole), "textField")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXWindowRole, axSubrole: kAXDialogSubrole), "dialog")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXWindowRole, axSubrole: kAXSheetRole), "sheet")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: kAXRowRole, axSubrole: kAXOutlineRowSubrole), "treeItem")
        XCTAssertEqual(ElementTreeReader.normalizeRole(axRole: "AXCustomWidget", axSubrole: nil), "unknown")
    }

    /// The cases of `Tests/Fixtures/server/element-limits.json`, run by `dm-core/src/elements.rs` too (P-element-limits).
    func testTheLimitsSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Packages/DeskMeltKit/Tests/Fixtures/server/element-limits.json")
        let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let maxNodes = try XCTUnwrap(fixture["maxNodes"] as? [[String: Any]])
        XCTAssertEqual(maxNodes.count, 7)
        for item in maxNodes {
            let requested = (item["requested"] as? NSNumber).map { UInt32($0.uint64Value) }
            XCTAssertEqual(ElementTreeReader.effectiveMaxNodes(requested), item["expected"] as? Int, "\(item)")
        }
        let truncate = try XCTUnwrap(fixture["truncate"] as? [[String: Any]])
        XCTAssertEqual(truncate.count, 7)
        for item in truncate {
            let value = String(repeating: item["unit"] as? String ?? "", count: item["times"] as? Int ?? 0)
            let cut = ElementTreeReader.truncateValue(value)
            XCTAssertEqual(cut.unicodeScalars.count, item["expectedScalars"] as? Int, "\(item)")
            XCTAssertTrue(value.unicodeScalars.starts(with: cut.unicodeScalars), "\(item)")
        }
    }

    func testSnapshotStoreInvalidatesOnNewSnapshotAndWindowMove() {
        let store = ElementTreeReader.SnapshotStore()
        let app = AXUIElementCreateApplication(getpid())
        let frame = CGRect(x: 10, y: 20, width: 800, height: 600)
        let gen1 = store.store(streamID: 7, windowID: 100, isDisplay: false, windowFrame: frame, elements: [0: app])
        XCTAssertGreaterThan(gen1, 0)

        if case .failure = store.lookup(streamID: 7, generation: gen1, elementID: 0, windowID: 100, isDisplay: false, windowFrame: frame) {
            XCTFail("Expected lookup with current generation and unchanged frame to succeed")
        }

        // Moving the window invalidates the snapshot.
        let movedFrame = CGRect(x: 50, y: 20, width: 800, height: 600)
        switch store.lookup(streamID: 7, generation: gen1, elementID: 0, windowID: 100, isDisplay: false, windowFrame: movedFrame) {
        case .success:
            XCTFail("Expected moved frame to invalidate cached snapshot")
        case .failure(let error):
            XCTAssertEqual(error, .staleGeneration)
        }

        // Storing a second snapshot increments generation cleanly and rejects the old one.
        let gen2 = store.store(streamID: 7, windowID: 100, isDisplay: false, windowFrame: movedFrame, elements: [1: app])
        XCTAssertEqual(gen2, gen1 + 1)
        if case .success = store.lookup(streamID: 7, generation: gen1, elementID: 1, windowID: 100, isDisplay: false, windowFrame: movedFrame) {
            XCTFail("Expected stale generation to fail")
        }
        if case .failure(let error) = store.lookup(streamID: 7, generation: gen2, elementID: 99, windowID: 100, isDisplay: false, windowFrame: movedFrame) {
            XCTAssertEqual(error, .unknownElementID)
        } else {
            XCTFail("Expected missing element ID to fail")
        }
    }
}
