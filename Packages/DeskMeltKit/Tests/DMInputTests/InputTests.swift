import CoreGraphics
import Testing
@testable import DMInput

@Suite struct CoordinateMapperTests {
    @Test func normalizesBottomLeftViewPoints() {
        let size = CGSize(width: 800, height: 600)
        #expect(CoordinateMapper.normalize(CGPoint(x: 0, y: 600), in: size, isFlipped: false) == NormalizedPoint(x: 0, y: 0))
        #expect(CoordinateMapper.normalize(CGPoint(x: 400, y: 150), in: size, isFlipped: false) == NormalizedPoint(x: 0.5, y: 0.75))
        #expect(CoordinateMapper.normalize(CGPoint(x: 400, y: 150), in: size, isFlipped: true) == NormalizedPoint(x: 0.5, y: 0.25))
    }

    @Test func clampsPointsOutsideTheView() {
        let point = CoordinateMapper.normalize(CGPoint(x: -10, y: 700), in: CGSize(width: 800, height: 600), isFlipped: false)
        #expect(point == NormalizedPoint(x: 0, y: 0))
        #expect(CoordinateMapper.normalize(.zero, in: .zero, isFlipped: false) == NormalizedPoint(x: 0, y: 0))
    }

    @Test func mapsToGlobalCoordinatesOfTheServerWindow() {
        let frame = CGRect(x: 100, y: 50, width: 1000, height: 500)
        #expect(CoordinateMapper.globalPoint(NormalizedPoint(x: 0, y: 0), in: frame) == CGPoint(x: 100, y: 50))
        #expect(CoordinateMapper.globalPoint(NormalizedPoint(x: 0.25, y: 0.5), in: frame) == CGPoint(x: 350, y: 300))
        // A client window at a different size and scale still lands on the same spot.
        let clientPoint = CoordinateMapper.normalize(CGPoint(x: 125, y: 125), in: CGSize(width: 500, height: 250), isFlipped: false)
        #expect(CoordinateMapper.globalPoint(clientPoint, in: frame) == CGPoint(x: 350, y: 300))
    }
}

@Suite struct ModifierKeyTests {
    @Test(arguments: [
        (0x38, ModifierKey.shiftMask), (0x3C, ModifierKey.shiftMask),
        (0x3B, ModifierKey.controlMask), (0x3E, ModifierKey.controlMask),
        (0x3A, ModifierKey.optionMask), (0x3D, ModifierKey.optionMask),
        (0x37, ModifierKey.commandMask), (0x36, ModifierKey.commandMask),
        (0x39, ModifierKey.capsLockMask), (0x3F, ModifierKey.functionMask),
    ] as [(UInt16, UInt64)])
    func masks(_ keyCode: UInt16, _ mask: UInt64) {
        #expect(ModifierKey.mask(forKeyCode: keyCode) == mask)
    }

    @Test func detectsPressAndRelease() {
        #expect(ModifierKey.isDown(keyCode: 0x38, modifiers: 0x0002_0102))
        #expect(!ModifierKey.isDown(keyCode: 0x38, modifiers: 0x100))
        #expect(!ModifierKey.isDown(keyCode: 0x00, modifiers: 0x0002_0000))
        #expect(ModifierKey.mask(forKeyCode: 0x68) == nil)
    }
}

@Suite struct KeyForwardingPolicyTests {
    private let command = ModifierKey.commandMask
    private let control = ModifierKey.controlMask
    private let option = ModifierKey.optionMask
    private let shift = ModifierKey.shiftMask
    private let standard = KeyForwardingPolicy.standard

    @Test func keepsSystemShortcutsLocal() {
        #expect(standard.isLocal(keyCode: 0x30, modifiers: command))          // ⌘Tab
        #expect(standard.isLocal(keyCode: 0x30, modifiers: command | shift))  // ⌘⇧Tab
        #expect(standard.isLocal(keyCode: 0x31, modifiers: command))          // ⌘Space
        #expect(standard.isLocal(keyCode: 0x7E, modifiers: control))          // ⌃↑
        #expect(standard.isLocal(keyCode: 0x7B, modifiers: control))          // ⌃←
        #expect(standard.isLocal(keyCode: 0x0C, modifiers: control | option | command)) // ⌃⌥⌘Q
    }

    @Test func theIPadSendsControlWithArrowsAndDigitsButKeepsAppSwitchingAndSpotlight() {
        let tablet = KeyForwardingPolicy.tablet
        #expect(!tablet.isLocal(keyCode: 0x7B, modifiers: control))             // ⌃←
        #expect(!tablet.isLocal(keyCode: 0x7E, modifiers: control))             // ⌃↑
        #expect(!tablet.isLocal(keyCode: 0x12, modifiers: control))             // ⌃1
        #expect(!tablet.isLocal(keyCode: 0x31, modifiers: control))             // ⌃Space
        #expect(!tablet.isLocal(keyCode: 0x15, modifiers: command | shift))     // ⌘⇧4
        #expect(tablet.isLocal(keyCode: 0x30, modifiers: command))              // ⌘Tab
        #expect(tablet.isLocal(keyCode: 0x31, modifiers: command))              // ⌘Space
        #expect(tablet.isLocal(keyCode: 0x12, modifiers: control | option | command)) // ⌃⌥⌘1
    }

    @Test func forwardsEverythingElse() {
        #expect(!standard.isLocal(keyCode: 0x0C, modifiers: command))         // ⌘Q
        #expect(!standard.isLocal(keyCode: 0x0D, modifiers: command))         // ⌘W
        #expect(!standard.isLocal(keyCode: 0x30, modifiers: 0))               // Tab
        #expect(!standard.isLocal(keyCode: 0x31, modifiers: control))         // ⌃Space (input source)
        #expect(!standard.isLocal(keyCode: 0x7E, modifiers: 0))               // ↑
        #expect(!standard.isLocal(keyCode: 0x7E, modifiers: command))         // ⌘↑
        #expect(!standard.isLocal(keyCode: 0x68, modifiers: 0))               // Kana
        #expect(!standard.isLocal(keyCode: 0x66, modifiers: 0))               // Eisu
        #expect(!standard.isLocal(keyCode: 0x15, modifiers: command | shift)) // ⌘⇧4
    }

    @Test func groupsSystemShortcuts() {
        func group(_ keyCode: UInt16, _ modifiers: UInt64) -> SystemShortcut? {
            KeyForwardingPolicy.shortcut(keyCode: keyCode, modifiers: modifiers)
        }
        for digit: UInt16 in [0x14, 0x15, 0x17, 0x16] {                        // ⌘⇧3, 4, 5, 6
            #expect(group(digit, command | shift) == .screenshot)
        }
        #expect(group(0x15, command | shift | control) == .screenshot)          // ⌃⌘⇧4
        #expect(group(0x15, command | shift | option) == nil)                   // ⌥⌘⇧4
        #expect(group(0x14, command) == nil)                                    // ⌘3
        #expect(group(0x30, command | shift) == .appSwitcher)                   // ⌘⇧Tab
        #expect(group(0x31, control) == .inputSource)                           // ⌃Space
        #expect(group(0x31, control | option) == .inputSource)                  // ⌃⌥Space
        #expect(group(0x31, command) == .spotlight)                             // ⌘Space
        #expect(group(0x31, command | option) == .spotlight)                    // ⌥⌘Space
        #expect(group(0x7E, control) == .missionControl)                        // ⌃↑
        #expect(group(0x7E, control | command) == nil)                          // ⌃⌘↑
        for digit: UInt16 in [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19] {   // ⌃1 … 9
            #expect(group(digit, control) == .missionControl)
            #expect(group(digit, control | shift) == nil)                       // ⌃⇧1 is not a Spaces shortcut
            #expect(group(digit, control | option) == nil)                      // ⌃⌥1
            #expect(group(digit, control | command) == nil)                     // ⌃⌘1
            #expect(group(digit, 0) == nil)                                     // 1
        }
        #expect(group(0x1D, control) == nil)                                    // ⌃0
        #expect(group(0x31, 0) == nil)                                          // Space
        #expect(group(0x0C, control | option | command) == nil)                 // ⌃⌥⌘Q
    }

    @Test func takesChosenShortcutsAheadOfTheSystem() {
        let policy = KeyForwardingPolicy(sentShortcuts: [.appSwitcher])
        #expect(policy.takesAheadOfSystem(keyCode: 0x30, modifiers: command))   // ⌘Tab
        #expect(!policy.takesAheadOfSystem(keyCode: 0x31, modifiers: command))  // ⌘Space
        #expect(!policy.takesAheadOfSystem(keyCode: 0x0C, modifiers: command))  // ⌘Q goes by the process tap
        let everything = KeyForwardingPolicy(sentShortcuts: Set(SystemShortcut.allCases))
        #expect(!everything.takesAheadOfSystem(keyCode: 0x0D, modifiers: control | option | command))
        #expect(KeyForwardingPolicy.isReserved(keyCode: 0x0D, modifiers: control | option | command))
        #expect(!KeyForwardingPolicy.isReserved(keyCode: 0x0D, modifiers: control | command))
    }

    @Test func listIsLocalExactlyForTheShortcutsNotSent() {
        let nothingSent = KeyForwardingPolicy(sentShortcuts: [])
        #expect(nothingSent.isLocal(keyCode: 0x15, modifiers: command | shift))
        #expect(nothingSent.isLocal(keyCode: 0x31, modifiers: control))
        #expect(!nothingSent.isLocal(keyCode: 0x0C, modifiers: command))
        let everything = KeyForwardingPolicy(sentShortcuts: Set(SystemShortcut.allCases))
        #expect(!everything.isLocal(keyCode: 0x30, modifiers: command))
        #expect(everything.isLocal(keyCode: 0x0C, modifiers: control | option | command))
    }

    @Test func onlyTheGlobeKeyStaysOnThisMac() {
        #expect(KeyForwardingPolicy.staysOnThisMac(modifierKeyCode: 0x3F))
        for keyCode: UInt16 in [0x38, 0x3C, 0x3B, 0x3E, 0x3A, 0x3D, 0x37, 0x36, 0x39] {
            #expect(!KeyForwardingPolicy.staysOnThisMac(modifierKeyCode: keyCode))
        }
    }

    @Test func onlyModifierKeysSendAModifierChange() {
        for keyCode: UInt16 in [0x38, 0x3C, 0x3B, 0x3E, 0x3A, 0x3D, 0x37, 0x36, 0x39] {
            #expect(KeyForwardingPolicy.sendsModifierChange(keyCode: keyCode))
        }
        // The Globe key stays on this Mac; key code 0 (`a`, what macOS puts on a modifier change while switching apps, G-88)
        // and other keys are no modifier.
        for keyCode: UInt16 in [0x3F, 0x00, 0x30, 0x66, 0x68] {
            #expect(!KeyForwardingPolicy.sendsModifierChange(keyCode: keyCode))
        }
    }

    @Test func plainKeysCannotBeSystemShortcuts() {
        func isPlain(_ keyCode: UInt16, _ modifiers: UInt64) -> Bool {
            KeyForwardingPolicy.isPlain(keyCode: keyCode, modifiers: modifiers)
        }
        #expect(isPlain(0x00, 0x100))                                  // a
        #expect(isPlain(0x00, shift | 0x100))                          // A
        #expect(isPlain(0x68, 0x100))                                  // Kana
        #expect(isPlain(0x66, 0x100))                                  // Eisu
        #expect(isPlain(0x24, 0))                                      // Return
        #expect(isPlain(0x31, 0))                                      // Space
        #expect(!isPlain(0x00, command))                               // ⌘A
        #expect(!isPlain(0x00, control))                               // ⌃A
        #expect(!isPlain(0x00, option))                                // ⌥A
        #expect(!isPlain(0x7E, ModifierKey.functionMask))              // ↑ carries fn
        #expect(!isPlain(0x7A, 0))                                     // F1
        #expect(!isPlain(0x6F, 0))                                     // F12
    }
}

@Suite struct HeldModifierKeysTests {
    private let leftCommand: UInt16 = 0x37
    private let rightCommand: UInt16 = 0x36
    private let leftShift: UInt16 = 0x38
    private let rightControl: UInt16 = 0x3E
    private let command = ModifierKey.commandMask
    private let shift = ModifierKey.shiftMask
    private let control = ModifierKey.controlMask
    private let leftCommandDevice: UInt64 = 0x08
    private let rightCommandDevice: UInt64 = 0x10
    private let rightControlDevice: UInt64 = 0x2000

    @Test func aKeyIsReleasedByItsOwnCode() {
        var held = HeldModifierKeys()
        held.flagsChanged(keyCode: rightCommand, modifiers: command | rightCommandDevice | 0x100)
        #expect(held.releaseKeyCodes == [rightCommand])
        held.flagsChanged(keyCode: rightControl, modifiers: command | control | rightCommandDevice | rightControlDevice)
        #expect(held.releaseKeyCodes == [rightCommand, rightControl])
        held.flagsChanged(keyCode: rightCommand, modifiers: control | rightControlDevice)
        #expect(held.releaseKeyCodes == [rightControl])
        held.flagsChanged(keyCode: rightControl, modifiers: 0)
        #expect(held.releaseKeyCodes.isEmpty)
    }

    @Test func oneOfBothCommandKeysCanBeReleased() {
        var held = HeldModifierKeys()
        held.flagsChanged(keyCode: leftCommand, modifiers: command | leftCommandDevice)
        held.flagsChanged(keyCode: rightCommand, modifiers: command | leftCommandDevice | rightCommandDevice)
        #expect(held.releaseKeyCodes == [rightCommand, leftCommand])
        held.flagsChanged(keyCode: leftCommand, modifiers: command | rightCommandDevice)
        #expect(held.releaseKeyCodes == [rightCommand])
    }

    @Test func flagsWithoutDeviceBitsFollowTheKeyOfTheEvent() {
        var held = HeldModifierKeys()
        held.flagsChanged(keyCode: leftShift, modifiers: shift)
        #expect(held.releaseKeyCodes == [leftShift])
        held.flagsChanged(keyCode: leftShift, modifiers: 0)
        #expect(held.releaseKeyCodes.isEmpty)
    }

    @Test func aModifierWhoseFlagIsGoneIsNoLongerHeld() {
        var held = HeldModifierKeys()
        held.flagsChanged(keyCode: leftShift, modifiers: shift)
        held.flagsChanged(keyCode: leftCommand, modifiers: command | leftCommandDevice)   // the shift release was missed
        #expect(held.releaseKeyCodes == [leftCommand])
    }

    @Test func otherKeysAreNotTracked() {
        var held = HeldModifierKeys()
        held.flagsChanged(keyCode: 0x39, modifiers: ModifierKey.capsLockMask)   // caps lock
        held.flagsChanged(keyCode: 0x3F, modifiers: ModifierKey.functionMask)   // fn
        held.flagsChanged(keyCode: 0x00, modifiers: command)                    // a letter
        #expect(held.releaseKeyCodes.isEmpty)
        held.flagsChanged(keyCode: leftCommand, modifiers: command | leftCommandDevice)
        held.removeAll()
        #expect(held.releaseKeyCodes.isEmpty)
    }
}

@Suite struct WindowDragDetectorTests {
    private let start = CGRect(x: 100, y: 50, width: 800, height: 600)

    @Test func movesKeepTheSize() {
        #expect(WindowDragDetector.isWindowMove(from: start, to: start.offsetBy(dx: 12, dy: -3)))
    }

    @Test func resizesAndJitterAreNotMoves() {
        // Dragging the left edge moves the origin and changes the width.
        #expect(!WindowDragDetector.isWindowMove(from: start, to: CGRect(x: 90, y: 50, width: 810, height: 600)))
        #expect(!WindowDragDetector.isWindowMove(from: start, to: start.offsetBy(dx: 1, dy: 0)))
        #expect(!WindowDragDetector.isWindowMove(from: start, to: start))
    }
}

@Suite struct HIDKeyMapTests {
    @Test(arguments: [
        (0x04, 0x00), (0x1D, 0x06), (0x1E, 0x12), (0x27, 0x1D), (0x28, 0x24), (0x2A, 0x33), (0x2C, 0x31),
        (0x3A, 0x7A), (0x45, 0x6F), (0x50, 0x7B), (0x52, 0x7E), (0x4C, 0x75), (0x58, 0x4C), (0x62, 0x52),
        (0xE1, 0x38), (0xE3, 0x37), (0xE7, 0x36),
    ] as [(Int, UInt16)])
    func mapsUSKeys(_ usage: Int, _ keyCode: UInt16) {
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: usage) == keyCode)
    }

    @Test func mapsJISKeys() {
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x89) == 0x5D) // ¥
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x87) == 0x5E) // ろ / _
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x90) == 0x68) // かな (LANG1)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x91) == 0x66) // 英数 (LANG2)
    }

    @Test func theKeysOfAWindowsJapaneseKeyboardHaveCodesOfTheirOwn() {
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x8A) == JISKeyCode.henkan)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x8B) == JISKeyCode.muhenkan)
        for usage in [0x88, 0x92, 0x93] { #expect(HIDKeyMap.macKeyCode(forHIDUsage: usage) == JISKeyCode.katakanaHiragana) }
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x94) == JISKeyCode.inputMethodToggle) // LANG5
    }

    @Test func theGraveAccentPositionIsHalfWidthFullWidthOnlyOnAJapaneseKeyboard() {
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x35) == 0x32)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x35, isJIS: false) == 0x32)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x35, isJIS: true) == JISKeyCode.inputMethodToggle)
        // Nothing else changes with the layout.
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x04, isJIS: true) == 0x00)
    }

    @MainActor
    @Test func aKeyOnlyAJapaneseKeyboardHasSettlesTheAutomaticLayout() {
        let detector = KeyboardLayoutDetector()
        #expect(detector.resolve(layout: .automatic, identified: nil) == ResolvedLayout(keyboardType: nil, isJIS: false))
        // LANG1 and LANG2 are on Korean keyboards too; the grave accent is on every keyboard.
        for usage in [0x90, 0x91, 0x35, 0x04] { detector.note(hidUsage: usage) }
        #expect(!detector.resolve(layout: .automatic, identified: nil).isJIS)
        detector.note(hidUsage: 0x8A)
        #expect(detector.resolve(layout: .automatic, identified: nil) == ResolvedLayout(keyboardType: 42, isJIS: true))
        // The setting wins over what was seen.
        #expect(detector.resolve(layout: .jis, identified: nil).isJIS)
        #expect(!detector.resolve(layout: .ansi, identified: nil).isJIS)
        #expect(!detector.resolve(layout: .iso, identified: nil).isJIS)
    }

    @MainActor
    @Test func theCharacterOfASymbolKeyPointsToTheLayout() {
        let detector = KeyboardLayoutDetector()
        detector.note(hidUsage: 0x2F, characters: "[")        // ANSI: the key of "@" on a JIS keyboard
        #expect(detector.resolve(layout: .automatic, identified: nil) == ResolvedLayout(keyboardType: 40, isJIS: false))
        detector.note(hidUsage: 0x2F, characters: "@")        // iPadOS or Android now knows a JIS keyboard
        // The type is JIS but the grave accent stays the grave accent: only the keys or the user's word make a JIS keyboard.
        #expect(detector.resolve(layout: .automatic, identified: nil) == ResolvedLayout(keyboardType: 42, isJIS: false))
        // A key that is the same everywhere, or a character that is neither, says nothing and keeps what was known.
        detector.note(hidUsage: 0x04, characters: "a")
        detector.note(hidUsage: 0x2E, characters: "ß")
        #expect(detector.resolve(layout: .automatic, identified: nil).keyboardType == 42)
    }

    @MainActor
    @Test func identifyingTheKeyboardAgainBeatsWhatTheKeysShowedBefore() {
        let detector = KeyboardLayoutDetector()
        detector.note(hidUsage: 0x87)                                         // a JIS keyboard was used
        #expect(detector.resolve(layout: .automatic, identified: 40) == ResolvedLayout(keyboardType: 42, isJIS: true))
        detector.resetEvidence()                                              // identified again, as ANSI
        #expect(detector.resolve(layout: .automatic, identified: 40) == ResolvedLayout(keyboardType: 40, isJIS: false))
        detector.note(hidUsage: 0x64)                                         // keys every ISO or ANSI keyboard has say nothing
        #expect(detector.resolve(layout: .automatic, identified: 41) == ResolvedLayout(keyboardType: 41, isJIS: false))
    }

    @MainActor
    @Test func aSavedJISResultIsJISWithoutAnyKeyPressed() {
        // After a restart nothing was seen yet, and the first key may be 半角/全角 (the grave accent's position).
        let detector = KeyboardLayoutDetector()
        let resolved = detector.resolve(layout: .automatic, identified: 42)
        #expect(resolved.isJIS)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x35, isJIS: resolved.isJIS) == JISKeyCode.inputMethodToggle)
    }

    @Test(arguments: [(0x2E, "^", UInt32(42)), (0x2E, "=", 40), (0x2F, "@", 42), (0x2F, "[", 40), (0x30, "[", 42),
                      (0x30, "]", 40), (0x31, "]", 42), (0x31, "\\", 40), (0x34, ":", 42), (0x34, "'", 40)])
    func theSymbolKeysTellTheLayout(_ usage: Int, _ character: String, _ expected: UInt32) {
        #expect(HIDKeyMap.keyboardType(forHIDUsage: usage, character: character) == expected)
    }

    @Test func otherKeysAndCharactersTellNothing() {
        #expect(HIDKeyMap.keyboardType(forHIDUsage: 0x2E, character: nil) == nil)
        #expect(HIDKeyMap.keyboardType(forHIDUsage: 0x2E, character: "") == nil)
        #expect(HIDKeyMap.keyboardType(forHIDUsage: 0x2E, character: "ä") == nil)
        #expect(HIDKeyMap.keyboardType(forHIDUsage: 0x33, character: ";") == nil)
        #expect(HIDKeyMap.keyboardType(forHIDUsage: 0x04, character: "a") == nil)
    }

    @Test(arguments: [0x87, 0x88, 0x89, 0x8A, 0x8B, 0x92, 0x93, 0x94])
    func theKeysOnlyAJapaneseKeyboardHasAreKnown(_ usage: Int) {
        #expect(HIDKeyMap.isJapaneseKeyboardUsage(usage))
    }

    @Test func unknownUsagesHaveNoCode() {
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x00) == nil)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x1000) == nil)
    }

    @Test func modifierBitsMatchEventFlags() {
        // UIKeyModifierFlags: alphaShift 1<<16, shift 1<<17, control 1<<18, alternate 1<<19, command 1<<20,
        // numericPad 1<<21; anything above is not a modifier the server knows.
        let uiKit = 1 << 16 | 1 << 17 | 1 << 18 | 1 << 19 | 1 << 20 | 1 << 21 | 1 << 24
        #expect(HIDKeyMap.modifierFlags(fromUIKit: uiKit)
            == ModifierKey.capsLockMask | ModifierKey.shiftMask | ModifierKey.controlMask | ModifierKey.optionMask
            | ModifierKey.commandMask | 0x0020_0000)
    }

    @Test func layoutsGiveKeyboardTypesOfTheirKind() {
        #expect(KeyboardLayout.automatic.keyboardType == nil)
        #expect(KeyboardLayout.jis.keyboardType == 42)
        #expect(KeyboardLayout.ansi.keyboardType == 40)
        #expect(KeyboardLayout.iso.keyboardType == 41)
    }
}

@Suite struct PointerModelTests {
    @Test func clicksCloseInTimeAndPlaceCount() {
        var clicks = ClickSequence()
        #expect(clicks.click(at: CGPoint(x: 10, y: 10), time: 0) == 1)
        #expect(clicks.click(at: CGPoint(x: 12, y: 11), time: 0.2) == 2)
        #expect(clicks.click(at: CGPoint(x: 12, y: 11), time: 0.4) == 3)
        // Too late, then too far.
        #expect(clicks.click(at: CGPoint(x: 12, y: 11), time: 1) == 1)
        #expect(clicks.click(at: CGPoint(x: 40, y: 11), time: 1.1) == 1)
    }

    @Test func cursorMovesRelativelyAndStaysOnTheVideo() {
        var cursor = VirtualCursor(position: NormalizedPoint(x: 0.5, y: 0.5))
        let size = CGSize(width: 1000, height: 500)
        cursor.move(dx: 0, dy: 0, in: size)
        #expect(cursor.position == NormalizedPoint(x: 0.5, y: 0.5))
        // A slow movement is close to 1:1.
        cursor.move(dx: 2, dy: 0, in: size)
        #expect(abs(cursor.position.x - 0.502) < 0.0003)
        // A fast one goes further than its distance.
        var fast = VirtualCursor(position: NormalizedPoint(x: 0.5, y: 0.5))
        fast.move(dx: 100, dy: 0, in: size)
        #expect(fast.position.x > 0.5 + 100 / 1000 * 2)
        fast.move(dx: 5000, dy: -5000, in: size)
        #expect(fast.position == NormalizedPoint(x: 1, y: 0))
    }

    @Test func translatingIsExactAndStaysOnTheVideo() {
        var cursor = VirtualCursor(position: NormalizedPoint(x: 0.5, y: 0.5))
        // No speed-up, whatever the distance.
        cursor.translate(dx: 0.25, dy: -0.125)
        #expect(cursor.position == NormalizedPoint(x: 0.75, y: 0.375))
        cursor.translate(dx: 5, dy: -5)
        #expect(cursor.position == NormalizedPoint(x: 1, y: 0))
    }
}

@Suite struct UnicodeTypingTests {
    @Test func chunksKeepWholeCharacters() {
        #expect(UnicodeTyping.chunks(of: "") == [])
        #expect(UnicodeTyping.chunks(of: "abc", maximumUnits: 1) == ["a", "b", "c"])
        // The family emoji is 8 UTF-16 units; it is never split, even beyond the maximum.
        #expect(UnicodeTyping.chunks(of: "a👨‍👩‍👧b", maximumUnits: 4) == ["a", "👨‍👩‍👧", "b"])
        let long = String(repeating: "日", count: 45)
        #expect(UnicodeTyping.chunks(of: long).map(\.utf16.count) == [20, 20, 5])
        #expect(UnicodeTyping.chunks(of: long).joined() == long)
    }
}

@Suite struct ScrollMomentumTests {
    @Test func slowLiftOffsGlideNotAtAll() {
        #expect(ScrollMomentum(velocity: CGVector(dx: 20, dy: 30)) == nil)
        #expect(ScrollMomentum(velocity: CGVector(dx: 0, dy: 400)) != nil)
    }

    @Test func slowsDownAndFinishes() {
        var momentum = ScrollMomentum(velocity: CGVector(dx: 0, dy: 1000))!
        var travelled = 0.0
        var steps = 0
        while !momentum.isFinished, steps < 10_000 {
            travelled += momentum.step(elapsed: 1.0 / 60).dy
            steps += 1
        }
        #expect(momentum.isFinished)
        // The whole glide is v0 / -ln(k) / 1000 points: about 500 for 1000 points per second.
        let expected = 1000 / (-log(ScrollMomentum.decelerationPerMillisecond) * 1000)
        #expect(abs(travelled - expected) < expected * 0.05)
        // Finishes within a few seconds, like a scroll view.
        #expect(Double(steps) / 60 < 5)
    }

    @Test func distanceDoesNotDependOnTheStepSize() {
        var coarse = ScrollMomentum(velocity: CGVector(dx: 600, dy: -300))!
        var fine = coarse
        let big = coarse.step(elapsed: 0.1)
        var sum = CGVector.zero
        for _ in 0..<10 {
            let part = fine.step(elapsed: 0.01)
            sum = CGVector(dx: sum.dx + part.dx, dy: sum.dy + part.dy)
        }
        #expect(abs(big.dx - sum.dx) < 0.001)
        #expect(abs(big.dy - sum.dy) < 0.001)
    }

    @Test func keepsTheDirection() {
        var momentum = ScrollMomentum(velocity: CGVector(dx: -400, dy: 200))!
        let moved = momentum.step(elapsed: 0.016)
        #expect(moved.dx < 0)
        #expect(moved.dy > 0)
    }

    @Test func scalesFingerMovementToTheRemoteWindow() {
        #expect(ScrollScale.remotePointsPerViewPoint(remoteWidth: 1200, displayedWidth: 600) == 2)
        #expect(ScrollScale.remotePointsPerViewPoint(remoteWidth: 800, displayedWidth: 800) == 1)
        #expect(ScrollScale.remotePointsPerViewPoint(remoteWidth: 0, displayedWidth: 800) == 1)
        #expect(ScrollScale.remotePointsPerViewPoint(remoteWidth: 800, displayedWidth: 0) == 1)
    }
}

@Suite struct PressedInputTrackerTests {
    @Test func nothingToReleaseAfterBalancedInput() {
        var tracker = PressedInputTracker()
        tracker.keyDown(0)
        tracker.keyUp(0)
        tracker.buttonDown(.left, streamID: 1, at: CGPoint(x: 5, y: 5))
        tracker.buttonUp(.left)
        #expect(tracker.isEmpty)
        #expect(tracker.takeReleases() == PressedInputTracker.Release(buttons: [], keyCodes: []))
    }

    @Test func releasesWhatIsStillDownWhereThePointerLast() {
        var tracker = PressedInputTracker()
        tracker.keyDown(56)
        tracker.keyDown(0)
        tracker.buttonDown(.left, streamID: 1, at: CGPoint(x: 5, y: 5))
        tracker.buttonMoved(.left, to: CGPoint(x: 9, y: 7))
        let release = tracker.takeReleases()
        #expect(release == PressedInputTracker.Release(buttons: [(.left, CGPoint(x: 9, y: 7))], keyCodes: [0, 56]))
        #expect(tracker.isEmpty)
        // Taken once only.
        #expect(tracker.takeReleases() == PressedInputTracker.Release(buttons: [], keyCodes: []))
    }

    @Test func aStreamEndingReleasesOnlyItsButtons() {
        var tracker = PressedInputTracker()
        tracker.keyDown(56)
        tracker.buttonDown(.left, streamID: 1, at: CGPoint(x: 1, y: 1))
        tracker.buttonDown(.right, streamID: 2, at: CGPoint(x: 2, y: 2))
        #expect(tracker.takeReleases(streamID: 1) == PressedInputTracker.Release(buttons: [(.left, CGPoint(x: 1, y: 1))], keyCodes: []))
        let rest = tracker.takeReleases()
        #expect(rest == PressedInputTracker.Release(buttons: [(.right, CGPoint(x: 2, y: 2))], keyCodes: [56]))
    }

    @Test func knowsWhichKeysAreDown() {
        var tracker = PressedInputTracker()
        tracker.keyDown(56)
        #expect(tracker.isKeyDown(56))
        #expect(!tracker.isKeyDown(0))
        tracker.keyUp(56)
        #expect(!tracker.isKeyDown(56))
    }
}
