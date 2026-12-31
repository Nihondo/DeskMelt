import XCTest

extension XCUIApplication {
    /// Existing interaction tests use English labels regardless of the simulator's language.
    @MainActor
    /// `keepsSplitSettings`: with what an earlier launch stored for the two halves; otherwise as they are at first, whatever a
    /// test left behind (a word given as an argument does not count as a value and hides the stored one).
    func launchInEnglish(keepsSplitSettings: Bool = false) {
        if !keepsSplitSettings { launchArguments += ["-keyboardButtonOpensSplit", "default", "-stageSplitShare", "default"] }
        launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-DMNoAutoKeyboardIdentification", "-DMNoWelcome"]
        launch()
    }

    /// Geometry/gesture regressions use an unobscured canvas on both phones and tablets.
    @MainActor
    func useKeysMode() {
        XCTAssertTrue(buttons["StageKeyboard"].waitForExistence(timeout: 5))
        if textFields["TextInput"].exists {
            buttons["StageKeyboard"].tap()
            XCTAssertTrue(textFields["TextInput"].waitForNonExistence(timeout: 5))
        }
    }
}

final class LocalizationUITests: XCTestCase {
    @MainActor
    func testJapaneseChromeKeepsRemoteMenusUnchanged() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP",
                               "-keyboardButtonOpensSplit", "default", "-stageSplitShare", "default"]
        app.launch()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        app.buttons["メニュー"].tap()
        // The remote app's titles and paths belong to the server; DeskMelt must preserve them.
        app.buttons["File"].tap()
        app.buttons["Save"].tap()
        XCTAssertTrue(app.staticTexts["InputLog"].label.hasSuffix("menu File > Save"))
        let field = app.textFields["TextInput"]
        // Phones start in text mode; iPads start in keys mode.
        if !field.exists { app.buttons["StageKeyboard"].tap() }
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertEqual(field.placeholderValue, "ここに入力してリモートマシンに送信")
        let touch = app.descendants(matching: .any).matching(identifier: "TouchMode").firstMatch
        // One tap switches from touch (the default) to the trackpad.
        XCTAssertTrue((touch.value as? String)?.contains("タッチ操作") == true)
        touch.tap()
        XCTAssertTrue((touch.value as? String)?.contains("トラックパッド") == true)
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        let stop = app.buttons["StageMenu.stopViewing"]
        XCTAssertEqual(stop.label, "ウィンドウの表示を終了")
        XCTAssertTrue(stop.isHittable)
        // G-95: the app's controls are submenus; the rows inside a submenu are found by their words.
        XCTAssertEqual(app.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch.label, "その他のウィンドウ操作")
        app.descendants(matching: .any).matching(identifier: "StageMenu.keyPalette").firstMatch.tap()
        XCTAssertTrue(app.buttons["キーパレットを浮かせる"].waitForExistence(timeout: 3))
    }

    @MainActor
    func testJapaneseSettings() {
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP", "-DMNoAutoKeyboardIdentification", "-DMNoWelcome"]
        app.launch()
        let settings = app.buttons["設定"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        app.buttons["一般"].tap()
        XCTAssertTrue(app.staticTexts["クリップボードを共有"].waitForExistence(timeout: 5)
                      || app.switches["クリップボードを共有"].exists)

        // The keyboard page: the input, key (key mapping, the right ⌘) and palette sections (G-66). Settings is a
        // navigation stack, so go back from General first.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.buttons["キーボード"].tap()
        XCTAssertTrue(app.switches["この端末の入力メソッドで入力"].waitForExistence(timeout: 5))
        // "Identify Keyboard" (I-47): what was found, and the way to find it out again (near the top of the page).
        XCTAssertTrue(app.staticTexts["接続したキーボード"].firstMatch.exists)
        XCTAssertTrue(app.buttons["キーボードを確認…"].firstMatch.exists)
        let rightCommand = app.switches["右の⌘を Windows キーにする"]
        if !rightCommand.exists { app.swipeUp() }
        XCTAssertTrue(rightCommand.waitForExistence(timeout: 5))
        // The Keys group sits near the edge a swipe leaves it at; one row more or less above it moves it out of sight.
        let keyMapping = app.descendants(matching: .any)["キー割り当て"].firstMatch
        if !keyMapping.exists { app.swipeDown() }
        XCTAssertTrue(keyMapping.exists)
        XCTAssertTrue(app.staticTexts["キー"].firstMatch.exists)
    }
}
