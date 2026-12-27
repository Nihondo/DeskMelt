import XCTest

final class AddServerUITests: XCTestCase {
    /// The Simulator has no camera: DEBUG builds read `-DMQRPayload` instead (`QRScanner.forThisDevice`).
    @MainActor
    func testScanningAServerCodeAddsTheServerAtOnce() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMNoWelcome", "-DMQRPayload", "deskmelt://pair?host=127.0.0.1&port=9&code=AAAA-BBBB&name=Test"]
        app.launchInEnglish()
        let add = app.buttons["Add Server"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        add.tap()
        let scan = app.buttons["Scan QR Code"]
        XCTAssertTrue(scan.waitForExistence(timeout: 5))
        scan.tap()
        // The sheet closes by itself and the server is in the list.
        XCTAssertTrue(app.staticTexts["127.0.0.1"].firstMatch.waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["Scan QR Code"].exists)
    }

    @MainActor
    func testWithoutAScannerThereIsNoScanButton() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let add = app.buttons["Add Server"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        add.tap()
        XCTAssertTrue(app.buttons["Connect"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Scan QR Code"].exists)
    }

    /// The on-screen keyboard leaves little room on an iPhone: the switch to the sixteen-character code, below the fields,
    /// must stay within reach while the host is typed (I-70).
    @MainActor
    func testTheCodeSwitchStaysReachableWithTheKeyboardUp() throws {
        try checkTheCodeSwitch(.portrait, name: "portrait")
    }

    @MainActor
    func testTheCodeSwitchStaysReachableWithTheKeyboardUpInLandscape() throws {
        try checkTheCodeSwitch(.landscapeLeft, name: "landscape")
    }

    @MainActor
    private func checkTheCodeSwitch(_ orientation: UIDeviceOrientation, name: String) throws {
        XCUIDevice.shared.orientation = orientation
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = XCUIApplication()
        app.launchArguments = ["-DMNoWelcome", "-DMQRPayload", "deskmelt://pair?host=127.0.0.1&port=9&code=AAAA-BBBB&name=Test"]
        app.launchInEnglish()
        let add = app.buttons["Add Server"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        add.tap()
        let host = app.textFields.firstMatch
        XCTAssertTrue(host.waitForExistence(timeout: 5))
        host.tap()
        guard app.keyboards.firstMatch.waitForExistence(timeout: 3) else {
            throw XCTSkip("no on-screen keyboard: a hardware keyboard is connected")
        }
        host.typeText("100.64.0.1")
        attach("typing-\(name)")
        let codeKind = app.buttons["AddServerCodeKind"]
        let connect = app.buttons["Connect"]
        // A drag of the form, as a finger does: `tap()` alone would scroll by itself.
        for _ in 0..<3 where !codeKind.exists || codeKind.frame.maxY > connect.frame.minY {
            let start = app.coordinate(withNormalizedOffset: .zero)
                .withOffset(CGVector(dx: connect.frame.minX - 40, dy: connect.frame.minY - 24))
            start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -120)))
        }
        attach("switch-\(name)")
        XCTAssertTrue(codeKind.exists)
        XCTAssertLessThanOrEqual(codeKind.frame.maxY, connect.frame.minY, "the switch is under the buttons")
        codeKind.tap()
        XCTAssertTrue(app.buttons["Enter the Six-Digit Code"].waitForExistence(timeout: 3))
    }

    @MainActor
    private func attach(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    @MainActor
    func testOpeningAPairingURLPromptsBeforeConnecting() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let url = URL(string: "deskmelt://pair?host=example.local&port=47800&code=TESTCODE&name=DemoMac")!
        app.open(url)
        let alert = app.alerts["Add this server?"]
        if !alert.waitForExistence(timeout: 3) {
            let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            for label in ["Open", "開く"] {
                let button = springboard.buttons[label]
                if button.waitForExistence(timeout: 2) {
                    button.tap()
                    break
                }
            }
        }
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        XCTAssertTrue(alert.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "DemoMac")).firstMatch.exists)
        XCTAssertTrue(alert.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "example.local")).firstMatch.exists)
        XCTAssertFalse(alert.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "TESTCODE")).firstMatch.exists)
        XCTAssertTrue(alert.buttons["Connect"].exists)
        alert.buttons["Cancel"].tap()
        XCTAssertTrue(alert.waitForNonExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["example.local"].exists)
    }
}
