import CoreGraphics
import DMInput
import DMProtocol
import Foundation
import Testing

private let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appending(path: "Fixtures")

/// A list of a fixture that the Rust side reads too.
private func sharedFixture(_ path: String, key: String) throws -> [[String: Any]] {
    let object = try JSONSerialization.jsonObject(with: Data(contentsOf: fixtures.appending(path: path))) as? [String: Any]
    return try #require(object?[key] as? [[String: Any]])
}

/// The stage in two halves and its keyboard.
@Suite struct FoldLayoutTests {
    @Test func aFoldAcrossSplitsTheStage() throws {
        let layout = try #require(FoldLayout(size: FoldLayout.duoSize, folds: [CGRect(x: 0, y: 455, width: 669, height: 40)]))
        #expect(layout.upper == CGRect(x: 0, y: 0, width: 669, height: 455))
        #expect(layout.lower == CGRect(x: 0, y: 495, width: 669, height: 456))
    }

    @Test func aBookOrNoFoldDoesNot() {
        #expect(FoldLayout(size: CGSize(width: 951, height: 669), folds: [CGRect(x: 455, y: 0, width: 40, height: 669)]) == nil)
        #expect(FoldLayout(size: FoldLayout.duoSize, folds: []) == nil)
        // A window too low for two halves.
        #expect(FoldLayout(size: CGSize(width: 669, height: 400), folds: [CGRect(x: 0, y: 180, width: 669, height: 40)]) == nil)
    }

    @Test func theStandInHasItsFoldInTheMiddle() throws {
        let layout = try #require(FoldLayout(withoutFoldIn: CGSize(width: 820, height: 1140)))
        #expect(layout.upper.height == layout.lower.height)
        #expect(layout.lower.minY - layout.upper.maxY == FoldLayout.duoFoldHeight)
    }

    @Test func theHalvesTheUserSplitAreThoseOfTheSharedFixture() throws {
        for entry in try sharedFixture("stage/stage-split.json", key: "layouts") {
            let size = CGSize(width: try #require(entry["width"] as? CGFloat), height: try #require(entry["height"] as? CGFloat))
            let layout = FoldLayout(size: size, upperShare: try #require(entry["share"] as? CGFloat))
            #expect(FoldLayout.canSplit(size) == (layout != nil), "\(entry)")
            #expect(layout?.upper.height == entry["upperHeight"] as? CGFloat, "\(entry)")
            #expect(layout?.lower.minY == entry["lowerY"] as? CGFloat, "\(entry)")
            #expect(layout?.lower.height == entry["lowerHeight"] as? CGFloat, "\(entry)")
            if let layout { #expect(layout.upper.width == size.width && layout.lower.width == size.width) }
        }
        for entry in try sharedFixture("stage/stage-split.json", key: "grips") {
            let share = FoldLayout.share(gripAt: try #require(entry["y"] as? CGFloat), height: try #require(entry["height"] as? CGFloat))
            #expect(abs(share - (try #require(entry["share"] as? CGFloat))) < 1e-9, "\(entry): \(share)")
        }
        #expect(FoldLayout.clampedShare(.nan) == FoldLayout.defaultShare)
    }

    @Test func theDuoIsShownAtItsRealSizeWhereItFits() {
        // An 11-inch iPad has 132 points per inch, an iPad mini 163.
        let regular = FoldLayout.duoScale(in: CGSize(width: 820, height: 1140), pointsPerInch: 132)
        #expect(abs(regular * FoldLayout.duoSize.width / 132 - 1878.0 / 430) < 0.001)
        #expect(FoldLayout.duoScale(in: CGSize(width: 744, height: 1089), pointsPerInch: 163) > 1)
        #expect(FoldLayout.duoScale(in: CGSize(width: 400, height: 1089), pointsPerInch: 163) == 400 / FoldLayout.duoSize.width)
    }
}

@Suite struct WheelDragTests {
    @Test func everyWalkOfTheSharedFixture() throws {
        for walk in try sharedFixture("input/wheel-drag.json", key: "walks") {
            var drag = WheelDrag(start: try #require(walk["start"] as? CGFloat))
            for step in try #require(walk["steps"] as? [[String: Any]]) {
                #expect(drag.moved(to: try #require(step["y"] as? CGFloat)) == step["notches"] as? Int, "\(walk["name"] ?? "") \(step)")
                #expect(drag.isTap == step["isTap"] as? Bool, "\(walk["name"] ?? "") \(step)")
            }
        }
    }
}

@Suite struct OnScreenKeyboardLayoutTests {
    private static let all = OnScreenKeyboardLayout.Kind.allCases.flatMap { kind in
        OnScreenKeyboardLayout.Style.allCases.flatMap { style in
            [false, true].map { OnScreenKeyboardLayout(kind, style: style, isWindowsServer: $0) }
        }
    }

    @Test(arguments: all)
    func theKeysFillTheirRowsWithoutOverlapping(_ layout: OnScreenKeyboardLayout) {
        let keys = layout.keys
        #expect(Set(keys.map(\.usage)).count == keys.count)
        for (index, key) in keys.enumerated() {
            for other in keys[(index + 1)...] {
                for rect in key.rects {
                    #expect(!other.rects.contains { $0.intersection(rect).width > 0.001 && $0.intersection(rect).height > 0.001 },
                            "\(key.label) and \(other.label)")
                }
            }
        }
        for row in 0..<OnScreenKeyboardLayout.rowCount {
            // Counted along the upper part of the row, where the two arrows are one above the other.
            let line = CGFloat(row) + 0.25
            let covered = keys.reduce(0) { sum, key in
                sum + (key.rects.filter { $0.minY <= line && $0.maxY > line }.map(\.width).max() ?? 0)
            }
            #expect(abs(covered - OnScreenKeyboardLayout.unitsWide) < 0.001, "row \(row)")
        }
    }

    @Test(arguments: all)
    func everyKeyHasACodeToSend(_ layout: OnScreenKeyboardLayout) {
        for key in layout.keys where key.role != .function {
            #expect(HIDKeyMap.macKeyCode(forHIDUsage: key.usage) != nil, "\(key.label)")
            if let usage = key.functionUsage { #expect(HIDKeyMap.macKeyCode(forHIDUsage: usage) != nil, "\(key.label)") }
        }
    }

    @Test func theJapaneseKeysAreWhereTheyArePrinted() throws {
        let layout = OnScreenKeyboardLayout(.jis)
        func code(_ label: String) throws -> UInt16? {
            let key = try #require(layout.keys.first { $0.label == label })
            return HIDKeyMap.macKeyCode(forHIDUsage: key.usage)
        }
        #expect(try code("英数") == JISKeyCode.eisu)
        #expect(try code("かな") == JISKeyCode.kana)
        #expect(try code("¥") == JISKeyCode.yen)
        #expect(try code("ろ") == JISKeyCode.underscore)
        #expect(try code("@") == 0x21)
        #expect(try code("[") == 0x1E)
        #expect(try code("]") == 0x2A)
        #expect(try code(":") == 0x27)
        #expect(try code("^") == 0x18)
    }

    @Test func theKeyOnlyAnISOKeyboardHasIsWhereItsMakerPutsIt() throws {
        func usage(leftOf1 isLeftOf1: Bool, _ layout: OnScreenKeyboardLayout) throws -> Int {
            try #require(layout.key(at: isLeftOf1 ? CGPoint(x: 1.5, y: 0.5) : CGPoint(x: 1.75, y: 3.5))).usage
        }
        let mac = OnScreenKeyboardLayout(.iso)
        #expect(mac.keys.first { $0.usage == 0x64 }?.label == "§")
        #expect(try usage(leftOf1: true, mac) == 0x64)
        #expect(try usage(leftOf1: false, mac) == 0x35)
        for layout in [OnScreenKeyboardLayout(.iso, style: .windows), OnScreenKeyboardLayout(.iso, isWindowsServer: true)] {
            #expect(try usage(leftOf1: true, layout) == 0x35)
            #expect(try usage(leftOf1: false, layout) == 0x64)
        }
        #expect(OnScreenKeyboardLayout(.iso, isWindowsServer: true).keys.first { $0.usage == 0x64 }?.label == "\\")
        #expect(OnScreenKeyboardLayout.Kind.iso.keyboardType == 41)
    }

    @Test func aTouchBetweenKeysPressesTheNearest() {
        let layout = OnScreenKeyboardLayout(.jis)
        #expect(layout.key(at: CGPoint(x: 14.5, y: 2.5))?.label == "↩")
        #expect(layout.key(at: CGPoint(x: -0.2, y: 0.5))?.label == "esc")
        #expect(layout.key(at: CGPoint(x: 7, y: 6)) == nil)
    }

    @Test func theLayoutFollowsTheSettingThenTheLanguage() {
        #expect(OnScreenKeyboardLayout.Kind(setting: .jis, identified: 40, isJapanese: false) == .jis)
        #expect(OnScreenKeyboardLayout.Kind(setting: .ansi, identified: 42, isJapanese: true) == .ansi)
        #expect(OnScreenKeyboardLayout.Kind(setting: .automatic, identified: 42, isJapanese: false) == .jis)
        #expect(OnScreenKeyboardLayout.Kind(setting: .iso, identified: 42, isJapanese: true) == .iso)
        #expect(OnScreenKeyboardLayout.Kind(setting: .automatic, identified: 41, isJapanese: true) == .iso)
        #expect(OnScreenKeyboardLayout.Kind(setting: .automatic, identified: nil, isJapanese: true) == .jis)
        #expect(OnScreenKeyboardLayout.Kind(setting: .automatic, identified: nil, isJapanese: false) == .ansi)
    }
}

/// The table that the Rust side reads (P-on-screen-keyboard-layout), with the touches and the choice of the layout:
/// `DM_UPDATE_FIXTURES=1` writes it, otherwise it must still match.
@Suite struct OnScreenKeyboardTableTests {
    private typealias Layout = OnScreenKeyboardLayout

    private static func role(_ role: Layout.Key.Role) -> String {
        switch role {
        case .character: "character"
        case .special: "special"
        case .modifier(let modifier): modifier.rawValue
        case .windowsKey: "windowsKey"
        case .capsLock: "capsLock"
        case .function: "function"
        }
    }

    private static func json(_ key: Layout.Key) -> [String: Any] {
        var object: [String: Any] = ["usage": key.usage, "role": role(key.role), "label": key.label,
                                     "rects": key.rects.map { [$0.minX, $0.minY, $0.width, $0.height] }]
        func code(_ usage: Int?) -> Int? {
            usage.flatMap { HIDKeyMap.macKeyCode(forHIDUsage: $0) }.map(Int.init)
        }
        object["shiftedLabel"] = key.shiftedLabel
        object["functionUsage"] = key.functionUsage
        object["functionLabel"] = key.functionLabel
        object["keyCode"] = code(key.usage)
        object["functionKeyCode"] = code(key.functionUsage)
        return object
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        var layouts: [String: Any] = [:]
        var touches: [[String: Any]] = []
        for kind in Layout.Kind.allCases {
            for style in Layout.Style.allCases {
                for isWindowsServer in [false, true] {
                    let name = "\(kind.rawValue)-\(style.rawValue)-\(isWindowsServer ? "windowsServer" : "macServer")"
                    let layout = Layout(kind, style: style, isWindowsServer: isWindowsServer)
                    layouts[name] = layout.keys.map(Self.json)
                    guard !isWindowsServer else { continue }
                    for point in [CGPoint(x: 14.5, y: 2.5), CGPoint(x: -0.2, y: 0.5), CGPoint(x: 7, y: 6), CGPoint(x: 1.6, y: 3.4),
                                  CGPoint(x: 13.2, y: 4.2), CGPoint(x: 13.2, y: 4.8), CGPoint(x: 15.6, y: 1.5), CGPoint(x: 7.4, y: 5.3)] {
                        let usage: Any = layout.key(at: point).map(\.usage) ?? NSNull()
                        touches.append(["layout": name, "x": point.x, "y": point.y, "usage": usage])
                    }
                }
            }
        }
        var kinds: [[String: Any]] = []
        for setting in [KeyboardLayout.automatic, .jis, .ansi, .iso] {
            for identified: UInt32? in [nil, 40, 41, 42] {
                for isJapanese in [false, true] {
                    kinds.append(["setting": setting.rawValue, "identified": identified.map { Int($0) as Any } ?? NSNull(), "isJapanese": isJapanese,
                                  "kind": Layout.Kind(setting: setting, identified: identified, isJapanese: isJapanese).rawValue])
                }
            }
        }
        let data = try JSONSerialization.data(withJSONObject: ["layouts": layouts, "touches": touches, "kinds": kinds], options: [.sortedKeys, .prettyPrinted])
        let url = fixtures.appending(path: "input/on-screen-keyboard-layout.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" { try (data + Data("\n".utf8)).write(to: url) }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        #expect(stored == (try JSONSerialization.jsonObject(with: data) as? NSDictionary), "run with DM_UPDATE_FIXTURES=1 after changing the layout")
    }
}

/// The scenarios that the Rust side walks too (P-on-screen-keyboard-input).
@MainActor
@Suite struct OnScreenKeyboardScenarioTests {
    private static func short(_ event: InputEvent) -> [AnyHashable] {
        switch event {
        case .flagsChanged(let keyCode, let modifiers): ["flags", Int(keyCode), Int(modifiers)]
        case .key(let keyCode, let isDown, let isRepeat, let modifiers):
            [!isDown ? "up" : isRepeat ? "repeat" : "down", Int(keyCode), Int(modifiers)]
        default: ["\(event)"]
        }
    }

    @Test func everyScenarioOfTheSharedFixture() throws {
        for scenario in try sharedFixture("input/on-screen-keyboard-input.json", key: "scenarios") {
            let name = scenario["name"] as? String ?? ""
            let kind = try #require((scenario["kind"] as? String).flatMap(OnScreenKeyboardLayout.Kind.init(rawValue:)))
            let layout = OnScreenKeyboardLayout(kind, style: try #require((scenario["style"] as? String).flatMap(OnScreenKeyboardLayout.Style.init(rawValue:))),
                                                isWindowsServer: scenario["isWindowsServer"] as? Bool ?? false)
            let input = OnScreenKeyboardInput()
            input.router.keyboardLayout = { kind == .jis ? .jis : .ansi }
            if let rules = scenario["rules"] {
                let data = try JSONSerialization.data(withJSONObject: ["macServer": rules])
                let set = KeyRemapSet(json: String(decoding: data, as: UTF8.self))
                input.router.remapRules = { set.macServer }
            }
            var tapped: KeyPaletteModifier?
            input.onModifierTap = { tapped = $0 }
            var isRepeating = false
            func events(_ outcome: HardwareKeyRouter.Outcome) -> [InputEvent] {
                switch outcome.repeatChange {
                case .start: isRepeating = true
                case .stop: isRepeating = false
                case .none: break
                }
                return outcome.events
            }
            for (index, step) in try #require(scenario["steps"] as? [[String: Any]]).enumerated() {
                let usage = step["usage"] as? Int ?? 0
                let palette = UInt64(step["palette"] as? Int ?? 0)
                input.router.paletteModifiersForPress = { palette }
                input.router.heldPaletteModifiers = { palette }
                tapped = nil
                var sent: [InputEvent] = []
                switch step["do"] as? String {
                case "down":
                    let key = try #require(layout.keys.first { $0.usage == usage || $0.functionUsage == usage })
                    sent = events(input.down(key, usage: usage))
                case "up": sent = events(input.up(usage: usage))
                case "cancel": sent = events(input.up(usage: usage, isCancelled: true))
                case "hold": sent = input.engageHeldModifiers()
                case "repeat": sent = input.router.repeatTick().map { [$0] } ?? []
                case "pointer": #expect(Int(input.modifiersForPointer()) == step["modifiers"] as? Int, "\(name) \(index)")
                case "releaseAll":
                    sent = input.releaseAll()
                    isRepeating = false
                default: Issue.record("\(step)")
                }
                let expected = step["events"] as? [[AnyHashable]] ?? []
                #expect(sent.map(Self.short) == expected, "\(name) \(index)")
                #expect(tapped?.rawValue == step["tapped"] as? String, "\(name) \(index)")
                if let repeats = step["repeats"] as? Bool { #expect(isRepeating == repeats, "\(name) \(index)") }
                if let isOn = step["capsLock"] as? Bool { #expect(input.isCapsLockOn == isOn, "\(name) \(index)") }
            }
        }
    }
}

@MainActor
@Suite struct OnScreenKeyboardInputTests {
    private let layout = OnScreenKeyboardLayout(.jis)
    private let input = OnScreenKeyboardInput()

    private func press(_ label: String) throws -> [InputEvent] {
        let key = try #require(layout.keys.first { $0.label == label })
        return input.down(key, usage: key.usage).events
    }

    private func release(_ label: String) throws -> [InputEvent] {
        let key = try #require(layout.keys.first { $0.label == label })
        return input.up(usage: key.usage).events
    }

    @Test func aTappedModifierSendsNothingAndIsReported() throws {
        var taps: [KeyPaletteModifier] = []
        input.onModifierTap = { taps.append($0) }
        #expect(try press("⌘").isEmpty)
        #expect(try release("⌘").isEmpty)
        #expect(taps == [.command])
    }

    @Test func aHeldModifierIsDownAroundTheKey() throws {
        var taps = 0
        input.onModifierTap = { _ in taps += 1 }
        let command = ModifierKey.commandMask
        #expect(try press("⌘").isEmpty)
        // ⌘Tab goes to the remote machine from this keyboard.
        #expect(try press("⇥") == [.flagsChanged(keyCode: 0x37, modifiers: command),
                                   .key(keyCode: 0x30, isDown: true, isRepeat: false, modifiers: command)])
        #expect(try release("⇥") == [.key(keyCode: 0x30, isDown: false, isRepeat: false, modifiers: command)])
        #expect(try release("⌘") == [.flagsChanged(keyCode: 0x37, modifiers: 0)])
        #expect(taps == 0)
    }

    @Test func aModifierHeldByItselfGoesDown() throws {
        _ = try press("⇧")
        #expect(input.engageHeldModifiers() == [.flagsChanged(keyCode: 0x38, modifiers: ModifierKey.shiftMask)])
        #expect(input.engageHeldModifiers().isEmpty)
        #expect(try release("⇧") == [.flagsChanged(keyCode: 0x38, modifiers: 0)])
    }

    @Test func bothKeysOfAPairAreOneModifier() throws {
        let left = try #require(layout.keys.first { $0.usage == 0xE1 })
        let right = try #require(layout.keys.first { $0.usage == 0xE5 })
        let shift = ModifierKey.shiftMask
        _ = input.down(left, usage: left.usage)
        _ = input.down(right, usage: right.usage)
        #expect(input.engageHeldModifiers() == [.flagsChanged(keyCode: 0x38, modifiers: shift)])
        // The other one still holds it.
        #expect(input.up(usage: left.usage).events.isEmpty)
        #expect(try press("A") == [.key(keyCode: 0x00, isDown: true, isRepeat: false, modifiers: shift)])
        #expect(try release("A") == [.key(keyCode: 0x00, isDown: false, isRepeat: false, modifiers: shift)])
        #expect(input.up(usage: right.usage).events == [.flagsChanged(keyCode: 0x38, modifiers: 0)])
    }

    @Test func aModifierUsedForAClickIsNotATap() throws {
        var taps = 0
        input.onModifierTap = { _ in taps += 1 }
        _ = try press("⌘")
        #expect(input.modifiersForPointer() == ModifierKey.commandMask)
        #expect(try release("⌘").isEmpty)
        #expect(taps == 0)
        #expect(input.modifiersForPointer() == 0)
    }

    @Test func theWindowsKeyIsAKeyOfItsOwnOnAWindowsServer() throws {
        var taps = 0
        input.onModifierTap = { _ in taps += 1 }
        let command = ModifierKey.commandMask
        let win = try #require(OnScreenKeyboardLayout(.ansi, style: .windows, isWindowsServer: true).keys.first { $0.label == "Win" })
        // A tap opens the Start menu, so it is sent.
        #expect(input.down(win, usage: win.usage).events == [.flagsChanged(keyCode: 0x36, modifiers: command)])
        #expect(try press("E") == [.key(keyCode: 0x0E, isDown: true, isRepeat: false, modifiers: command)])
        #expect(try release("E") == [.key(keyCode: 0x0E, isDown: false, isRepeat: false, modifiers: command)])
        #expect(input.up(usage: win.usage).events == [.flagsChanged(keyCode: 0x36, modifiers: 0)])
        #expect(taps == 0)
        #expect(!input.isHoldingModifier)
    }

    @Test func capsLockStaysOnUntilItIsPressedAgain() throws {
        let caps = try #require(OnScreenKeyboardLayout(.jis, style: .windows).keys.first { $0.role == .capsLock })
        let mask = ModifierKey.capsLockMask
        #expect(input.down(caps, usage: caps.usage).events == [.flagsChanged(keyCode: 0x39, modifiers: mask)])
        #expect(input.up(usage: caps.usage).events.isEmpty)
        #expect(input.isCapsLockOn)
        #expect(try press("A") == [.key(keyCode: 0x00, isDown: true, isRepeat: false, modifiers: mask)])
        _ = try release("A")
        #expect(input.down(caps, usage: caps.usage).events == [.flagsChanged(keyCode: 0x39, modifiers: 0)])
    }

    @Test func theKeyLeftOf1TurnsTheInputMethodOnAndOffOnAJapanesePC() throws {
        let key = try #require(OnScreenKeyboardLayout(.jis, style: .windows).keys.first { $0.usage == 0x35 })
        input.router.keyboardLayout = { .jis }
        #expect(input.down(key, usage: key.usage).events
            == [.key(keyCode: JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false, modifiers: 0)])
    }

    @Test func everythingHeldIsLetGo() throws {
        _ = try press("⇧")
        _ = try press("A")
        #expect(input.releaseAll() == [.key(keyCode: 0x00, isDown: false, isRepeat: false, modifiers: 0),
                                       .flagsChanged(keyCode: 0x38, modifiers: 0)])
        #expect(input.releaseAll().isEmpty)
    }

    @Test func aKeyRuleApplies() throws {
        input.router.remapRules = { [KeyRemapRule(from: JISKeyCode.eisu, to: KeyChord(keyCode: 0x35))] }
        #expect(try press("英数") == [.key(keyCode: 0x35, isDown: true, isRepeat: false, modifiers: 0)])
    }
}
