import XCTest

final class WindowPictureUITests: XCTestCase {
    @MainActor private func launch(_ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMPictureTest"] + arguments
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        return app
    }

    @MainActor private func request(_ app: XCUIApplication) {
        let options = app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch
        XCTAssertTrue(options.waitForExistence(timeout: 5))
        options.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch.tap()
        app.buttons["Window Picture…"].tap()
    }

    @MainActor func testPreviewPreservesOriginalDimensionsAndFilesCancellationReturnsToIt() {
        let app = launch()
        request(app)
        XCTAssertTrue(app.images["WindowPicturePreview"].waitForExistence(timeout: 10))
        XCTAssertEqual(app.staticTexts["WindowPictureSize"].label.replacingOccurrences(of: ",", with: ""), "2048 × 1024")
        let preview = XCTAttachment(screenshot: app.screenshot())
        preview.name = "WindowPicturePreview"
        preview.lifetime = .keepAlways
        add(preview)
        app.buttons["SaveWindowPicture"].tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 5), app.debugDescription)
        let files = XCTAttachment(screenshot: app.screenshot())
        files.name = "WindowPictureFiles"
        files.lifetime = .keepAlways
        add(files)
        cancel.tap()
        XCTAssertTrue(app.buttons["ShareWindowPicture"].waitForExistence(timeout: 5))
        app.buttons["CloseWindowPicture"].tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        request(app)
        XCTAssertTrue(app.images["WindowPicturePreview"].waitForExistence(timeout: 10), "Dismissal must release the previous export")
    }

    @MainActor func testSharingPresentsTheSystemSheetWithoutSending() {
        let app = launch()
        request(app)
        let share = app.buttons["ShareWindowPicture"]
        XCTAssertTrue(share.waitForExistence(timeout: 10))
        share.tap()
        XCTAssertTrue(app.otherElements["ActivityListView"].waitForExistence(timeout: 5), app.debugDescription)
        let sheet = XCTAttachment(screenshot: app.screenshot())
        sheet.name = "WindowPictureShare"
        sheet.lifetime = .keepAlways
        add(sheet)
        // Do not select a destination: the test only opens the standard sheet.
    }

    @MainActor func testFilesExportPreservesPNGBytes() {
        let app = launch(["-DMPictureSaveProbe"])
        request(app)
        let save = app.buttons["SaveWindowPicture"]
        XCTAssertTrue(save.waitForExistence(timeout: 10))
        save.tap()
        let confirm = app.buttons["Save"].firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), app.debugDescription)
        confirm.tap()
        XCTAssertTrue(app.buttons["ShareWindowPicture"].waitForExistence(timeout: 10))
        app.buttons["CloseWindowPicture"].tap()
        expectation(for: NSPredicate(format: "label CONTAINS %@", "picture export bytes matched and cleaned"), evaluatedWith: app.staticTexts["InputLog"])
        waitForExpectations(timeout: 15)
        XCTAssertTrue(app.staticTexts["InputLog"].label.contains("picture export bytes matched and cleaned"), app.staticTexts["InputLog"].label)
    }

    @MainActor func testRequestFailureCanBeDismissed() {
        let app = launch(["-DMPictureFailure"])
        request(app)
        let alert = app.alerts["The window picture could not be taken."]
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        XCTAssertTrue(alert.staticTexts["The server did not send the picture."].exists)
        alert.buttons["OK"].tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].exists)
    }

    @MainActor func testCancelDiscardsTheLateResponse() {
        let app = launch(["-DMPictureDelay"])
        request(app)
        let cancel = app.buttons["CancelWindowPicture"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 5))
        cancel.tap()
        expectation(for: NSPredicate(format: "label CONTAINS %@", "demo picture response"), evaluatedWith: app.staticTexts["InputLog"])
        waitForExpectations(timeout: 12)
        XCTAssertFalse(app.images["WindowPicturePreview"].exists)
        XCTAssertFalse(app.alerts.firstMatch.exists)
    }

    @MainActor func testRequestLifecycleAndUnchangedPNGThroughTheProductionCoordinator() {
        let app = launch(["-DMMenuTestWindows", "-DMWindowPictureProbe"])
        let log = app.staticTexts["InputLog"]
        let finished = NSPredicate(format: "label CONTAINS %@", "window picture probe ")
        expectation(for: finished, evaluatedWith: log)
        waitForExpectations(timeout: 15)
        XCTAssertTrue(log.label.contains("window picture probe passed"), log.label)
    }
}
