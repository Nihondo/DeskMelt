import Foundation
import Testing
@testable import DMInput

@Suite struct ModifierLatchTests {
    private let control = ModifierKey.controlMask
    private let shift = ModifierKey.shiftMask

    @Test func oneTapAppliesToTheNextKeyOnly() {
        var latch = ModifierLatch()
        #expect(latch.tap(.control, at: 0).isEmpty, "nothing is held on the remote machine yet")
        #expect(latch.state(of: .control) == .once)
        #expect(latch.makesShortcuts)
        #expect(latch.apply(to: 0) == control)
        #expect(latch.state(of: .control) == .off)
        #expect(latch.apply(to: 0) == 0, "spent")
    }

    @Test func twoQuickTapsLockAndHoldTheModifierUntilTappedAgain() {
        var latch = ModifierLatch()
        _ = latch.tap(.control, at: 10)
        #expect(latch.tap(.control, at: 10.2) == [.flagsChanged(keyCode: 0x3B, modifiers: control)])
        #expect(latch.state(of: .control) == .locked)
        #expect(latch.apply(to: 0) == control)
        #expect(latch.apply(to: shift) == control | shift, "still locked after a key")
        #expect(latch.tap(.control, at: 20) == [.flagsChanged(keyCode: 0x3B, modifiers: 0)])
        #expect(latch.state(of: .control) == .off)
    }

    @Test func aDoubleTapSeenAsOneGestureLocksOnce() {
        var latch = ModifierLatch()
        _ = latch.tap(.option, at: 0)
        #expect(latch.lock(.option) == [.flagsChanged(keyCode: 0x3A, modifiers: ModifierKey.optionMask)])
        #expect(latch.lock(.option).isEmpty, "already held")
        #expect(latch.state(of: .option) == .locked)
        // A double tap of a modifier that was off also locks it.
        #expect(latch.lock(.shift) == [.flagsChanged(keyCode: 0x38, modifiers: ModifierKey.optionMask | ModifierKey.shiftMask)])
    }

    @Test func aSlowSecondTapTurnsTheModifierOff() {
        var latch = ModifierLatch()
        _ = latch.tap(.shift, at: 0)
        #expect(latch.tap(.shift, at: 1).isEmpty)
        #expect(latch.state(of: .shift) == .off)
        #expect(!latch.makesShortcuts)
    }

    @Test func modifiersCombineAndShiftAloneMakesNoShortcut() {
        var latch = ModifierLatch()
        _ = latch.tap(.shift, at: 0)
        #expect(!latch.makesShortcuts)
        _ = latch.tap(.command, at: 1)
        #expect(latch.makesShortcuts)
        #expect(latch.apply(to: 0) == shift | ModifierKey.commandMask)
    }

    @Test func releasingEverythingLetsGoOfTheLockedModifiersOnTheRemoteMachine() {
        var latch = ModifierLatch()
        _ = latch.tap(.control, at: 0)
        _ = latch.tap(.control, at: 0.1)
        _ = latch.tap(.shift, at: 0.2)
        _ = latch.tap(.shift, at: 0.3)
        _ = latch.tap(.option, at: 0.4)
        let events = latch.releaseAll()
        #expect(events == [.flagsChanged(keyCode: 0x3B, modifiers: shift), .flagsChanged(keyCode: 0x38, modifiers: 0)])
        #expect(latch.activeFlags == 0)
        #expect(latch.releaseAll().isEmpty)
    }
}

@Suite struct KeyPaletteKeyTests {
    @Test func charactersHaveTheirKeysOnAnANSIKeyboard() throws {
        #expect(try #require(ANSIKeyCharacters.key(for: "c")) == (0x08, false))
        #expect(try #require(ANSIKeyCharacters.key(for: "C")) == (0x08, true))
        #expect(try #require(ANSIKeyCharacters.key(for: "|")) == (0x2A, true))
        #expect(try #require(ANSIKeyCharacters.key(for: "0")) == (0x1D, false))
        #expect(ANSIKeyCharacters.key(for: "あ") == nil)
        for character in ANSIKeyCharacters.offeredCharacters {
            #expect(ANSIKeyCharacters.key(for: character)?.needsShift == false, "\(character)")
        }
    }

    @Test func capsAndSpokenNames() throws {
        let controlC = try #require(KeyPaletteKey.combination(ModifierKey.controlMask, "c"))
        #expect(controlC.capTitle == "⌃C")
        #expect(controlC.spokenParts == ["Control", "C"])
        let redo = try #require(KeyPaletteKey.combination(ModifierKey.commandMask | ModifierKey.shiftMask, "z"))
        #expect(redo.capTitle == "⇧⌘Z")
        #expect(KeyPaletteKey.special(.escape).capTitle == "esc")
        #expect(KeyPaletteKey.special(.tab, modifiers: ModifierKey.shiftMask).spokenParts == ["Shift", "Tab"])
        #expect(KeyPaletteKey.special(.f5).capTitle == "F5")
        #expect(KeyPaletteKey.modifier(.option).capTitle == "⌥")
        #expect(KeyPaletteKey.text("|").capTitle == "|")
        #expect(KeyPaletteKey(kind: .text("ls -la\n"), title: "ls").capTitle == "ls")
    }

    @Test func aPresetsKeyIsReplacedInItsPlaceWithItsIdentity() {
        let first = KeyPaletteKey.special(.escape)
        let second = KeyPaletteKey.modifier(.option)
        var preset = KeyPalettePreset(name: "Mine", keys: [first, second, .text("|")])
        let replaced = preset.replaceKey(second.id, with: KeyPaletteKey(kind: .text("ls\n"), title: "ls"))
        #expect(replaced)
        #expect(preset.keys.map(\.id) == [first.id, second.id, preset.keys[2].id])
        #expect(preset.keys[1].kind == .text("ls\n") && preset.keys[1].title == "ls")
        #expect(preset.keys[0] == first)
        // A replacement without a title takes the title away.
        let untitled = preset.replaceKey(second.id, with: .modifier(.command))
        #expect(untitled)
        #expect(preset.keys[1].kind == .modifier(.command) && preset.keys[1].title == nil)
        let unknown = preset.replaceKey(UUID(), with: .text("x"))
        #expect(!unknown)
        #expect(preset.keys.count == 3)
    }

    @Test func onlyMovingAndDeletingKeysRepeat() {
        #expect(KeyPaletteKey.special(.leftArrow).repeats)
        #expect(KeyPaletteKey.special(.delete).repeats)
        #expect(!KeyPaletteKey.special(.returnKey).repeats)
        #expect(!KeyPaletteKey.modifier(.control).repeats)
        #expect(!KeyPaletteKey.text("|").repeats)
        #expect(KeyPaletteKey.mouse(.wheelUp).repeats, "the wheel goes on turning")
        #expect(!KeyPaletteKey.mouse(.rightClick).repeats)
    }

    @Test func mouseActionsClickOrTurnTheWheelOneNotchWhereThePointerIs() {
        let point = NormalizedPoint(x: 0.25, y: 0.75)
        let shift = ModifierKey.shiftMask
        #expect(KeyPaletteMouseAction.rightClick.events(at: point, modifiers: shift) == [
            .mouseMove(position: point, modifiers: shift),
            .mouseDown(button: .right, position: point, clickCount: 1, modifiers: shift),
            .mouseUp(button: .right, position: point, clickCount: 1, modifiers: shift),
        ])
        #expect(KeyPaletteMouseAction.middleClick.events(at: point, modifiers: 0)[1]
            == .mouseDown(button: .other, position: point, clickCount: 1, modifiers: 0))
        func wheel(_ action: KeyPaletteMouseAction) -> (Int32, Int32)? {
            guard case .scroll(let scroll) = action.events(at: point, modifiers: 0).first,
                  !scroll.isContinuous, scroll.scrollPhase == 0, scroll.momentumPhase == 0, scroll.position == point
            else { return nil }
            return (scroll.deltaX, scroll.deltaY)
        }
        // Up and left are positive, as the Mac's wheel; lines, which both servers turn into notches.
        #expect(wheel(.wheelUp)! == (0, 1))
        #expect(wheel(.wheelDown)! == (0, -1))
        #expect(wheel(.wheelLeft)! == (1, 0))
        #expect(wheel(.wheelRight)! == (-1, 0))
    }

    @Test func mouseActionsDrawASymbolUnlessTheyHaveATitle() {
        let backlog = KeyPaletteKey.mouse(.wheelUp)
        #expect(backlog.systemImage == "chevron.up.circle")
        #expect(backlog.capTitle == "Scroll Up")
        #expect(backlog.spokenParts == ["Scroll Up"])
        #expect(KeyPaletteKey(kind: .mouse(.wheelUp), title: "Log").systemImage == nil)
        #expect(KeyPaletteKey.special(.escape).systemImage == nil)
    }
}

@Suite struct FloatingKeyPalettePlacementTests {
    private let area = CGSize(width: 1000, height: 800)
    private let size = CGSize(width: 400, height: 50)

    @Test func theBarStaysWhereItWasPutInsideTheArea() {
        let center = FloatingKeyPalettePlacement.center(for: CGPoint(x: 0.5, y: 0.5), size: size, in: area, visibleHeight: 800)
        #expect(center == CGPoint(x: 500, y: 400))
        #expect(FloatingKeyPalettePlacement.position(for: center, in: area) == CGPoint(x: 0.5, y: 0.5))
    }

    @Test func theBarIsKeptWhollyOnScreenWithAMargin() {
        let corner = FloatingKeyPalettePlacement.center(for: CGPoint(x: 1, y: 1), size: size, in: area, visibleHeight: 800)
        #expect(corner == CGPoint(x: 1000 - 8 - 200, y: 800 - 8 - 25))
        let origin = FloatingKeyPalettePlacement.center(for: .zero, size: size, in: area, visibleHeight: 800)
        #expect(origin == CGPoint(x: 8 + 200, y: 8 + 25))
    }

    @Test func theBarRisesAboveTheKeyboardAndComesBackWhenItGoes() {
        let low = CGPoint(x: 0.5, y: 0.9)
        let covered = FloatingKeyPalettePlacement.center(for: low, size: size, in: area, visibleHeight: 400)
        #expect(covered.y == CGFloat(400 - 8 - 25))
        let uncovered = FloatingKeyPalettePlacement.center(for: low, size: size, in: area, visibleHeight: 800)
        #expect(uncovered.y == 720)
    }

    @Test func aBarWiderThanTheAreaStartsAtTheMargin() {
        let wide = CGSize(width: 1200, height: 50)
        #expect(FloatingKeyPalettePlacement.center(for: CGPoint(x: 0.9, y: 0.5), size: wide, in: area, visibleHeight: 800).x == CGFloat(8 + 600))
        #expect(FloatingKeyPalettePlacement.position(for: .zero, in: .zero) == FloatingKeyPalettePlacement.defaultPosition)
    }
}

@Suite struct KeyPaletteLibraryTests {
    @Test func builtInPresetsHaveFixedDistinctIdentitiesAndKeys() {
        let ids = KeyPalettePreset.builtIns.map(\.id)
        #expect(Set(ids).count == ids.count)
        #expect(ids.first == KeyPalettePreset.standardID)
        for preset in KeyPalettePreset.builtIns {
            #expect(preset.isBuiltIn)
            #expect(!preset.keys.isEmpty, "\(preset.name)")
            #expect(Set(preset.keys.map(\.id)).count == preset.keys.count, "\(preset.name)")
        }
        #expect(KeyPalettePreset.terminal.keys.contains { $0.capTitle == "⌃C" })
        #expect(KeyPalettePreset.standard.keys.contains { $0.kind == .modifier(.control) })
    }

    @Test func anAppUsesWhatWasAssignedToItElseTheStandardRow() throws {
        var library = KeyPaletteLibrary()
        let terminal = KeyPaletteLibrary.appKey(bundleID: "com.apple.Terminal", appName: "Terminal", isDisplay: false)
        #expect(library.preset(forApp: terminal).id == KeyPalettePreset.standardID)
        library.assign(KeyPalettePreset.terminalID, toApp: terminal, appName: "Terminal")
        #expect(library.preset(forApp: terminal).id == KeyPalettePreset.terminalID)
        // The same app on another server is the same key.
        #expect(KeyPaletteLibrary.appKey(bundleID: "com.apple.Terminal", appName: "ターミナル", isDisplay: false) == terminal)
        #expect(KeyPaletteLibrary.appKey(bundleID: nil, appName: "Game", isDisplay: false) == "name:Game")
        #expect(KeyPaletteLibrary.appKey(bundleID: "x", appName: "Display 1", isDisplay: true) == KeyPaletteLibrary.displayAppKey)
    }

    @Test func theUsersPresetsAreCopiesThatCanChangeAndGo() throws {
        var library = KeyPaletteLibrary()
        let duplicated = library.duplicate(KeyPalettePreset.terminalID, name: "Mine")
        var mine = try #require(duplicated)
        #expect(!mine.isBuiltIn)
        #expect(mine.keys.map(\.kind) == KeyPalettePreset.terminal.keys.map(\.kind))
        #expect(Set(mine.keys.map(\.id)).isDisjoint(with: KeyPalettePreset.terminal.keys.map(\.id)))
        mine.keys.append(.special(.f12))
        library.update(mine)
        #expect(library.preset(id: mine.id)?.keys.last?.kind == KeyPaletteKey.special(.f12).kind)
        // A built-in preset does not change.
        var standard = KeyPalettePreset.standard
        standard.keys = []
        library.update(standard)
        #expect(library.preset(id: KeyPalettePreset.standardID)?.keys.isEmpty == false)
        // Deleting a preset takes its assignments with it.
        library.assign(mine.id, toApp: "app", appName: "App")
        library.delete(mine.id)
        #expect(library.preset(id: mine.id) == nil)
        #expect(library.assignments["app"] == nil)
        #expect(library.preset(forApp: "app").id == KeyPalettePreset.standardID)
    }

    @Test func whetherTheBarFloatsIsRememberedPerAppWithItsPreset() {
        var library = KeyPaletteLibrary()
        #expect(!library.isFloating(forApp: "game"))
        // An app with no preset of its own floats the standard row.
        library.setFloating(true, forApp: "game", appName: "Game")
        #expect(library.isFloating(forApp: "game"))
        #expect(library.preset(forApp: "game").id == KeyPalettePreset.standardID)
        // Choosing a preset keeps it floating, and floating keeps the preset.
        library.assign(KeyPalettePreset.novelGameID, toApp: "game", appName: "Game")
        #expect(library.isFloating(forApp: "game"))
        library.setFloating(false, forApp: "game", appName: "Game")
        #expect(library.preset(forApp: "game").id == KeyPalettePreset.novelGameID)
        #expect(!library.isFloating(forApp: "game"))
        #expect(KeyPalettePreset.novelGame.keys.contains { $0.kind == .mouse(.wheelUp) })
    }

    @Test func assignmentsSavedBeforeFloatingDoNotFloat() throws {
        let json = #"{"custom":[],"assignments":{"app":{"presetID":"6D9C8A1E-0000-4000-8000-000000000002","appName":"App"}}}"#
        let library = try JSONDecoder().decode(KeyPaletteLibrary.self, from: Data(json.utf8))
        #expect(library.preset(forApp: "app").id == KeyPalettePreset.terminalID)
        #expect(!library.isFloating(forApp: "app"))
    }

    @Test func roundTripsThroughJSON() throws {
        var library = KeyPaletteLibrary()
        let duplicated = library.duplicate(KeyPalettePreset.codeEditorID, name: "コード")
        let copy = try #require(duplicated)
        library.assign(copy.id, toApp: "com.microsoft.VSCode", appName: "Code")
        library.setFloating(true, forApp: "game", appName: "Game")
        var mine = copy
        mine.keys.append(.mouse(.middleClick))
        library.update(mine)
        let data = try JSONEncoder().encode(library)
        #expect(try JSONDecoder().decode(KeyPaletteLibrary.self, from: data) == library)
    }
    @Test func anAppsDirectModeFromAnEarlierVersionBecomesTouch() throws {
        let json = #"{"presetID":"00000000-0000-0000-0000-000000000001","appName":"A","isFloating":false,"touchMode":"direct"}"#
        let assignment = try JSONDecoder().decode(KeyPaletteAssignment.self, from: Data(json.utf8))
        #expect(assignment.touchMode == .oneFingerScroll)
    }
    @Test func touchModesFollowTheDefaultOrTheAppsOverride() {
        var library = KeyPaletteLibrary()
        #expect(library.touchMode(forApp: "a", default: .trackpad) == .trackpad)
        library.setTouchMode(.oneFingerScroll, forApp: "a", appName: "A")
        #expect(library.touchMode(forApp: "a", default: .trackpad) == .oneFingerScroll)
        #expect(library.touchMode(forApp: "b", default: .trackpad) == .trackpad)
        library.setFloating(true, forApp: "a", appName: "A")
        library.setTouchMode(nil, forApp: "a", appName: "A")
        #expect(library.touchMode(forApp: "a", default: .trackpad) == .trackpad)
        #expect(library.isFloating(forApp: "a"))
    }

    @Test func touchOverridesSurvivePresetDeletionAndJSON() throws {
        var library = KeyPaletteLibrary()
        let copy = library.duplicate(KeyPalettePreset.standardID, name: "Custom")
        let preset = try #require(copy)
        library.assign(preset.id, toApp: "a", appName: "A")
        library.setTouchMode(.trackpad, forApp: "a", appName: "A")
        library.delete(preset.id)
        #expect(library.assignments["a"]?.touchMode == .trackpad)
        library.assignGamepadProfile(GamepadProfile.wasdID, toApp: "a", appName: "A")
        library.setShowsVirtualGamepad(true, forApp: "a", appName: "A")
        #expect(library.assignments["a"]?.touchMode == .trackpad)
        let decoded = try JSONDecoder().decode(KeyPaletteLibrary.self, from: JSONEncoder().encode(library))
        #expect(decoded == library)
    }

    @Test func oldAndFutureTouchValuesKeepTheRestOfTheLibrary() throws {
        let id = KeyPalettePreset.standardID.uuidString
        for field in ["", ",\"touchMode\":\"futureMode\""] {
            let json = "{\"custom\":[],\"assignments\":{\"a\":{\"presetID\":\"\(id)\",\"appName\":\"A\",\"isFloating\":true\(field)}}}"
            let library = try JSONDecoder().decode(KeyPaletteLibrary.self, from: Data(json.utf8))
            #expect(library.assignments["a"]?.touchMode == nil)
            #expect(library.isFloating(forApp: "a"))
        }
    }

}
