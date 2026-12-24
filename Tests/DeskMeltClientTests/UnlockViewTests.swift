import AppKit
import DMClientUI
import SwiftUI
import XCTest

@MainActor
final class UnlockViewTests: XCTestCase {
    func testMacPasswordFieldRestrictsInputSources() throws {
        var submitted: [String] = []
        var closeCount = 0
        let host = NSHostingView(rootView: UnlockView(serverName: "Test", unlock: { submitted.append($0) },
                                                    close: { closeCount += 1 }))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 420, height: 300),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        func secureField(in view: NSView) -> NSSecureTextField? {
            if let field = view as? NSSecureTextField { return field }
            return view.subviews.lazy.compactMap { secureField(in: $0) }.first
        }
        let field = try XCTUnwrap(secureField(in: host))
        let cell = try XCTUnwrap(field.cell as? NSTextFieldCell)
        XCTAssertEqual(cell.allowedInputSourceLocales, [NSAllRomanInputSourcesLocaleIdentifier])
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        XCTAssertEqual(editor.allowedInputSourceLocales, [NSAllRomanInputSourcesLocaleIdentifier])
        // A pasted password is passed through exactly; restricting the input source must not normalize it.
        let sample = "Test Ａé!"
        editor.insertText(sample, replacementRange: NSRange(location: 0, length: 0))
        XCTAssertEqual(field.stringValue, sample)
        let action = try XCTUnwrap(field.action)
        XCTAssertTrue(field.sendAction(action, to: field.target))
        XCTAssertEqual(submitted, [sample])
        XCTAssertEqual(closeCount, 1)
    }
}
