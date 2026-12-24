import DMInput
import Foundation
import Testing

private let middle = NormalizedPoint(x: 0.5, y: 0.5)
private let controlMask = ModifierKey.controlMask

private func down(_ keyCode: UInt16, _ modifiers: UInt64 = 0) -> InputEvent {
    .key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: modifiers)
}

private func up(_ keyCode: UInt16, _ modifiers: UInt64 = 0) -> InputEvent {
    .key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers)
}

@Suite struct GamepadStateTests {
    @Test func twoPadsMergeIntoOne() {
        let a = GamepadState(buttons: [.a], leftTrigger: 0.2, leftStick: GamepadStick(x: 0.3, y: -0.9))
        let b = GamepadState(buttons: [.dpadUp], leftTrigger: 0.7, leftStick: GamepadStick(x: -0.6, y: 0.1))
        let merged = a.merged(with: b)
        #expect(merged.buttons == [.a, .dpadUp])
        #expect(merged.leftTrigger == 0.7)
        #expect(merged.leftStick == GamepadStick(x: -0.6, y: -0.9))
        #expect(GamepadState.neutral.merged(with: .neutral) == .neutral)
    }

    @Test func anAnalogControlHasHysteresis() {
        let half = GamepadState(leftStick: GamepadStick(x: 0, y: 0.4))
        #expect(!GamepadControl.leftStickUp.isPressed(in: half, wasPressed: false))
        #expect(GamepadControl.leftStickUp.isPressed(in: half, wasPressed: true))
        #expect(!GamepadControl.leftStickDown.isPressed(in: half, wasPressed: true))
        #expect(GamepadControl.rightTrigger.isPressed(in: GamepadState(rightTrigger: 0.6), wasPressed: false))
        #expect(GamepadControl.a.isPressed(in: GamepadState(buttons: [.a]), wasPressed: false))
    }
}

@Suite struct GamepadKeyMapperTests {
    @Test func aButtonHoldsItsKeyUntilLetGo() {
        var mapper = GamepadKeyMapper()
        let profile = GamepadProfile.arrowKeys
        #expect(mapper.update(GamepadState(buttons: [.a]), profile: profile, pointer: middle) == [down(0x06)])
        // Nothing changed: nothing is sent.
        #expect(mapper.update(GamepadState(buttons: [.a]), profile: profile, pointer: middle).isEmpty)
        #expect(mapper.update(.neutral, profile: profile, pointer: middle) == [up(0x06)])
        #expect(mapper.isIdle)
    }

    @Test func twoControlsOnOneKeyShareIt() {
        var mapper = GamepadKeyMapper()
        let profile = GamepadProfile.arrowKeys
        let upArrow = KeyPaletteSpecialKey.upArrow.keyCode
        #expect(mapper.update(GamepadState(buttons: [.dpadUp]), profile: profile, pointer: middle) == [down(upArrow)])
        let both = GamepadState(buttons: [.dpadUp], leftStick: GamepadStick(x: 0, y: 1))
        #expect(mapper.update(both, profile: profile, pointer: middle).isEmpty)
        // The D-pad let go, the stick still up: the key stays down.
        #expect(mapper.update(GamepadState(leftStick: GamepadStick(x: 0, y: 1)), profile: profile, pointer: middle).isEmpty)
        #expect(mapper.update(.neutral, profile: profile, pointer: middle) == [up(upArrow)])
    }

    @Test func aHeldModifierAppliesToKeysAndIsLetGo() {
        var mapper = GamepadKeyMapper()
        let profile = GamepadProfile.arrowKeys
        let control = KeyPaletteModifier.control.keyCode
        // The shoulder (⌃) and A (Z) pressed together: the modifier goes first and applies to the key.
        #expect(mapper.update(GamepadState(buttons: [.a, .rightShoulder]), profile: profile, pointer: middle)
                == [.flagsChanged(keyCode: control, modifiers: controlMask), down(0x06, controlMask)])
        #expect(mapper.heldModifiers == controlMask)
        #expect(mapper.update(GamepadState(buttons: [.rightShoulder]), profile: profile, pointer: middle) == [up(0x06, controlMask)])
        #expect(mapper.update(.neutral, profile: profile, pointer: middle) == [.flagsChanged(keyCode: control, modifiers: 0)])
    }

    @Test func mouseButtonsAreHeldAndWheelNotchesTurnOncePerPress() {
        var mapper = GamepadKeyMapper()
        let profile = GamepadProfile.novelGame
        let point = NormalizedPoint(x: 0.25, y: 0.75)
        #expect(mapper.update(GamepadState(buttons: [.b]), profile: profile, pointer: point)
                == [.mouseMove(position: point, modifiers: 0), .mouseDown(button: .right, position: point, clickCount: 1, modifiers: 0)])
        #expect(mapper.update(.neutral, profile: profile, pointer: point)
                == [.mouseUp(button: .right, position: point, clickCount: 1, modifiers: 0)])
        let wheel = mapper.update(GamepadState(buttons: [.dpadUp]), profile: profile, pointer: point)
        #expect(wheel == KeyPaletteMouseAction.wheelUp.events(at: point, modifiers: 0))
        #expect(mapper.update(.neutral, profile: profile, pointer: point).isEmpty)
    }

    @Test func releaseAllLetsGoOfEverythingAndPressesAgainLater() {
        var mapper = GamepadKeyMapper()
        let profile = GamepadProfile.arrowKeys
        let state = GamepadState(buttons: [.a, .leftShoulder])
        _ = mapper.update(state, profile: profile, pointer: middle)
        let shift = ModifierKey.shiftMask
        // Keys before the modifiers that apply to them.
        #expect(mapper.releaseAll(pointer: middle)
                == [up(0x06, shift), .flagsChanged(keyCode: KeyPaletteModifier.shift.keyCode, modifiers: 0)])
        #expect(mapper.isIdle)
        // Still held: pressed again with the next state.
        #expect(!mapper.update(state, profile: profile, pointer: middle).isEmpty)
    }

    @Test func aControlIsLetGoAsItWasPressedAfterTheProfileChanged() {
        var mapper = GamepadKeyMapper()
        _ = mapper.update(GamepadState(buttons: [.a]), profile: .arrowKeys, pointer: middle)
        #expect(mapper.update(.neutral, profile: .wasd, pointer: middle) == [up(0x06)])
    }

    @Test func baseModifiersArePutOnWhatIsSent() {
        var mapper = GamepadKeyMapper()
        #expect(mapper.update(GamepadState(buttons: [.a]), profile: .arrowKeys, pointer: middle, baseModifiers: controlMask)
                == [down(0x06, controlMask)])
    }

    @Test func unboundControlsSendNothing() {
        var mapper = GamepadKeyMapper()
        #expect(mapper.update(GamepadState(buttons: [.guide, .rightStickButton]), profile: .arrowKeys, pointer: middle).isEmpty)
        #expect(mapper.update(.neutral, profile: .arrowKeys, pointer: middle).isEmpty)
    }
}

@Suite struct GamepadProfileTests {
    @Test func builtInProfilesHaveFixedDistinctIdentities() {
        let ids = GamepadProfile.builtIns.map(\.id)
        #expect(Set(ids).count == ids.count)
        #expect(ids.first == GamepadProfile.arrowKeysID)
        #expect(Set(ids).isDisjoint(with: KeyPalettePreset.builtIns.map(\.id)))
        for profile in GamepadProfile.builtIns {
            #expect(profile.isBuiltIn)
            #expect(!profile.bindings.isEmpty, "\(profile.name)")
        }
    }

    @Test func anAppUsesItsProfileElseTheDefaultAndKeepsItsPreset() {
        var library = KeyPaletteLibrary()
        #expect(library.gamepadProfile(forApp: "game").id == GamepadProfile.arrowKeysID)
        library.assign(KeyPalettePreset.novelGameID, toApp: "game", appName: "Game")
        library.setFloating(true, forApp: "game", appName: "Game")
        library.assignGamepadProfile(GamepadProfile.novelGameID, toApp: "game", appName: "Game")
        library.setShowsVirtualGamepad(true, forApp: "game", appName: "Game")
        #expect(library.gamepadProfile(forApp: "game").id == GamepadProfile.novelGameID)
        #expect(library.showsVirtualGamepad(forApp: "game"))
        // Choosing a preset or floating keeps the profile, and the other way round.
        library.assign(KeyPalettePreset.standardID, toApp: "game", appName: "Game")
        library.setFloating(false, forApp: "game", appName: "Game")
        #expect(library.gamepadProfile(forApp: "game").id == GamepadProfile.novelGameID)
        #expect(library.showsVirtualGamepad(forApp: "game"))
        // Deleting the preset keeps what else the app remembers.
        let mine = library.duplicate(KeyPalettePreset.terminalID, name: "Mine")!
        library.assign(mine.id, toApp: "game", appName: "Game")
        library.delete(mine.id)
        #expect(library.preset(forApp: "game").id == KeyPalettePreset.standardID)
        #expect(library.gamepadProfile(forApp: "game").id == GamepadProfile.novelGameID)
    }

    @Test func theUsersProfilesAreCopiesThatCanChangeAndGo() throws {
        var library = KeyPaletteLibrary()
        let duplicated = library.duplicateGamepadProfile(GamepadProfile.wasdID, name: "Mine")
        var mine = try #require(duplicated)
        #expect(!mine.isBuiltIn)
        #expect(mine.bindings.mapValues(\.kind) == GamepadProfile.wasd.bindings.mapValues(\.kind))
        mine.bindings[.a] = .special(.returnKey)
        library.updateGamepadProfile(mine)
        #expect(library.gamepadProfile(id: mine.id)?.bindings[.a]?.kind == KeyPaletteKey.special(.returnKey).kind)
        var builtIn = GamepadProfile.wasd
        builtIn.bindings = [:]
        library.updateGamepadProfile(builtIn)
        #expect(library.gamepadProfile(id: GamepadProfile.wasdID)?.bindings.isEmpty == false)
        library.assignGamepadProfile(mine.id, toApp: "app", appName: "App")
        library.deleteGamepadProfile(mine.id)
        #expect(library.gamepadProfile(id: mine.id) == nil)
        #expect(library.gamepadProfile(forApp: "app").id == GamepadProfile.arrowKeysID)
    }

    @Test func aLibrarySavedBeforeGameControllersStillReads() throws {
        // As saved by I-32: no profiles, assignments without the game controller fields.
        let json = #"{"custom":[{"id":"6D9C8A1E-0000-4000-8000-0000000000AA","name":"Mine","isBuiltIn":false,"keys":[{"id":"6D9C8A1E-0000-4000-8000-0000000000AB","kind":{"mouse":{"_0":"wheelUp"}}}]}],"assignments":{"app":{"presetID":"6D9C8A1E-0000-4000-8000-0000000000AA","appName":"App","isFloating":true}}}"#
        let library = try JSONDecoder().decode(KeyPaletteLibrary.self, from: Data(json.utf8))
        #expect(library.custom.map(\.name) == ["Mine"])
        #expect(library.preset(forApp: "app").name == "Mine")
        #expect(library.isFloating(forApp: "app"))
        #expect(library.customGamepadProfiles.isEmpty)
        #expect(library.gamepadProfile(forApp: "app").id == GamepadProfile.arrowKeysID)
        #expect(!library.showsVirtualGamepad(forApp: "app"))
        #expect(!library.sendsControllerDirectly(forApp: "app"))
    }

    @Test func anAppRemembersThatItGetsThePadAsAPad() throws {
        var library = KeyPaletteLibrary()
        #expect(!library.sendsControllerDirectly(forApp: "game"))
        library.setSendsControllerDirectly(true, forApp: "game", appName: "Game")
        library.assignGamepadProfile(GamepadProfile.wasdID, toApp: "game", appName: "Game")
        library.setFloating(true, forApp: "game", appName: "Game")
        #expect(library.sendsControllerDirectly(forApp: "game"))
        // The profile stays for servers without a virtual controller.
        #expect(library.gamepadProfile(forApp: "game").id == GamepadProfile.wasdID)
        let data = try JSONEncoder().encode(library)
        #expect(try JSONDecoder().decode(KeyPaletteLibrary.self, from: data) == library)
        // It alone keeps the app remembered when its preset goes.
        var other = KeyPaletteLibrary()
        let copy = other.duplicate(KeyPalettePreset.terminalID, name: "Mine")
        let mine = try #require(copy)
        other.assign(mine.id, toApp: "game", appName: "Game")
        other.setSendsControllerDirectly(true, forApp: "game", appName: "Game")
        other.delete(mine.id)
        #expect(other.sendsControllerDirectly(forApp: "game"))
        other.setSendsControllerDirectly(false, forApp: "game", appName: "Game")
        #expect(!other.sendsControllerDirectly(forApp: "game"))
    }

    @Test func profilesRoundTripThroughJSON() throws {
        var library = KeyPaletteLibrary()
        let duplicated = library.duplicateGamepadProfile(GamepadProfile.novelGameID, name: "ノベル")
        let mine = try #require(duplicated)
        library.assignGamepadProfile(mine.id, toApp: "game", appName: "Game")
        library.setShowsVirtualGamepad(true, forApp: "game", appName: "Game")
        let data = try JSONEncoder().encode(library)
        #expect(try JSONDecoder().decode(KeyPaletteLibrary.self, from: data) == library)
        // The bindings are an object keyed by the control's name.
        let text = String(decoding: data, as: UTF8.self)
        #expect(text.contains(#""rightShoulder""#))
    }
}

@Suite struct VirtualGamepadLayoutTests {
    private let width: CGFloat = 150
    private var top: CGFloat { VirtualGamepadLayout.shoulderHeight + VirtualGamepadLayout.gap }

    @Test func theDpadPressesEightWaysWithADeadZone() {
        let center = CGPoint(x: width / 2, y: top + width / 2)
        func at(_ dx: CGFloat, _ dy: CGFloat) -> GamepadButtons {
            VirtualGamepadLayout.state(at: CGPoint(x: center.x + dx, y: center.y + dy), in: .left, unit: width).buttons
        }
        #expect(at(0, 0).isEmpty)
        #expect(at(0, -50) == .dpadUp)
        #expect(at(50, 0) == .dpadRight)
        #expect(at(0, 50) == .dpadDown)
        #expect(at(-50, 0) == .dpadLeft)
        #expect(at(40, -40) == [.dpadUp, .dpadRight])
        #expect(at(-40, 40) == [.dpadDown, .dpadLeft])
    }

    @Test func faceButtonsShouldersTriggersAndTheSmallButtons() {
        func element(_ label: String, _ group: VirtualGamepadLayout.Group) -> CGPoint {
            let frame = VirtualGamepadLayout.elements(group, unit: width).first { $0.label == label }!.frame
            return CGPoint(x: frame.midX, y: frame.midY)
        }
        func state(_ label: String, _ group: VirtualGamepadLayout.Group) -> GamepadState {
            VirtualGamepadLayout.state(at: element(label, group), in: group, unit: width)
        }
        #expect(state("A", .right) == GamepadState(buttons: .a))
        #expect(state("B", .right) == GamepadState(buttons: .b))
        #expect(state("X", .right) == GamepadState(buttons: .x))
        #expect(state("Y", .right) == GamepadState(buttons: .y))
        #expect(state("RB", .right) == GamepadState(buttons: .rightShoulder))
        #expect(state("RT", .right) == GamepadState(rightTrigger: 1))
        #expect(state("LB", .left) == GamepadState(buttons: .leftShoulder))
        #expect(state("LT", .left) == GamepadState(leftTrigger: 1))
        #expect(state("View", .left) == GamepadState(buttons: .back))
        #expect(state("Menu", .right) == GamepadState(buttons: .start))
        // Between the face buttons, in the middle, nothing.
        let faces = width * VirtualGamepadLayout.stickScale + VirtualGamepadLayout.gap
        #expect(VirtualGamepadLayout.state(at: CGPoint(x: faces + width / 2, y: top + width / 2), in: .right, unit: width) == .neutral)
        #expect(VirtualGamepadLayout.state(at: CGPoint(x: -1, y: 0), in: .right, unit: width) == .neutral)
    }
}
