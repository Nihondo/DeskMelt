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
