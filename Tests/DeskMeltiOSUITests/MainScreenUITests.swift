import UIKit
import XCTest

/// The settings gear of the main screen is at the top right on every client (the iPad and the iPhone, in both orientations; the
/// Mac has it in the toolbar, Windows and Android at the top right too): beside the search field, never at the bottom.
final class MainScreenUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testTheSettingsGearIsAtTheTopRightOfTheMainScreen() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let gear = app.buttons["Settings"].firstMatch
        XCTAssertTrue(gear.waitForExistence(timeout: 8))
        let screen = app.windows.firstMatch.frame
        let frame = gear.frame
        // An iPad has it in the navigation bar; the iPhone Duo of the simulator has its status items in a column at the right, above it.
        let topShare = UIDevice.current.userInterfaceIdiom == .pad ? 0.12 : 0.35
        XCTAssertLessThan(frame.minY, screen.minY + screen.height * topShare, "the gear is in the top bar: \(frame) in \(screen)")
        XCTAssertGreaterThan(frame.midX, screen.minX + screen.width * 0.80, "the gear is at the right: \(frame) in \(screen)")
        gear.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 5), "the gear opens the settings")
    }
}
