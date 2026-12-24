import XCTest

/// G-68 (protocol 26): `setKeyboardType` changes the layout a Mac server types with, from the next key on. The value is read
/// from a key event made by the injector's event source (the source's own getter answers 48 whatever was set); making an
/// event needs no Accessibility permission, so these run anywhere.
final class InputInjectorKeyboardTypeTests: XCTestCase {
    private func makeInjector(keyboardType: UInt32 = 40) -> InputInjector {
        InputInjector(keyboardType: keyboardType, onWindowDrag: { _ in }, isInputMethodOn: { nil })
    }

    func testTheHelloValueIsTheStartingPoint() {
        XCTAssertEqual(makeInjector(keyboardType: 41).keyboardType, 41)
    }

    func testAnAnsiKeyboardBecomesJIS() {
        let injector = makeInjector(keyboardType: 40)
        injector.setKeyboardType(42)
        XCTAssertEqual(injector.keyboardType, 42)
    }

    func testEveryKnownLayoutCanBeSet() {
        let injector = makeInjector()
        for type: UInt32 in [41, 42, 40] {
            injector.setKeyboardType(type)
            XCTAssertEqual(injector.keyboardType, Int64(type))
        }
    }

    func testValuesOutsideTheKnownLayoutsAreIgnored() {
        let injector = makeInjector(keyboardType: 42)
        for type: UInt32 in [0, 39, 43, 99, .max] {
            injector.setKeyboardType(type)
            XCTAssertEqual(injector.keyboardType, 42, "\(type) must not change the layout")
        }
    }

    func testTheSameValueAgainChangesNothing() {
        let injector = makeInjector(keyboardType: 42)
        injector.setKeyboardType(42)
        XCTAssertEqual(injector.keyboardType, 42)
    }
}
