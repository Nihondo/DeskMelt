import CoreGraphics
import DMInput
import Foundation
import Testing

/// `Tests/Fixtures/stage/stage-input-state.json` (P-stage-input-state) is written here from every state of the stage and read by
/// `dm-client-core/tests/stage_input_state.rs`: the iPad's and Android's three buttons do the same.
@Suite struct StageInputStateTests {
    private typealias Layout = StageInputState.Layout
    private typealias Button = StageInputState.Button

    private static var states: [StageInputState] {
        var states: [StageInputState] = []
        for layout in Layout.allCases {
            for bits in 0..<(layout == .whole ? 4 : 8) {
                states.append(StageInputState(layout: layout, isTyping: bits & 1 != 0, showsGamepad: bits & 2 != 0, returnsToTyping: bits & 4 != 0))
            }
        }
        return states
    }

    private static func json(_ state: StageInputState) -> [String: Any] {
        ["layout": state.layout.rawValue, "isTyping": state.isTyping, "showsGamepad": state.showsGamepad, "returnsToTyping": state.returnsToTyping]
    }

    private static func table() -> [String: Any] {
        [
            "about": "P-stage-input-state, written by Swift StageInputStateTests (DM_UPDATE_FIXTURES=1), read by Rust dm-client-core stage_input_state: every state of the stage, which buttons are lit in it, what each button makes of it, and what it becomes when the stage comes into another layout by itself.",
            "buttons": [(false, 360), (false, 479), (false, 480), (false, 900), (true, 600), (true, 1180)].map { (hasHalves: Bool, width: Int) -> [String: Any] in
                ["hasHalves": hasHalves, "width": width, "buttons": StageInputState.buttons(hasHalves: hasHalves, width: CGFloat(width)).map(\.rawValue)]
            },
            "cases": states.map { state -> [String: Any] in
                [
                    "state": json(state),
                    "panel": state.panel.rawValue,
                    "on": Button.allCases.filter(state.isOn).map(\.rawValue),
                    "pressing": Dictionary(uniqueKeysWithValues: Button.allCases.map { ($0.rawValue, json(state.pressing($0))) }),
                    "moved": Dictionary(uniqueKeysWithValues: Layout.allCases.map { ($0.rawValue, json(state.moved(to: $0))) }),
                ]
            },
        ]
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        try VirtualGamepadFixture.check(Self.table(), file: "../stage/stage-input-state.json")
    }

    @Test(arguments: [false, true]) func theDrawnKeyboardOpensTheHalvesAndLeavesThem(isTyping: Bool) {
        let whole = StageInputState(layout: .whole, isTyping: isTyping, showsGamepad: true)
        let split = whole.pressing(.keyboardTrackpad)
        #expect(split == StageInputState(layout: .split, isTyping: false, showsGamepad: false, returnsToTyping: isTyping))
        #expect(split.isOn(.keyboardTrackpad) && split.isOn(.handheldMode))
        #expect(split.pressing(.keyboardTrackpad) == StageInputState(layout: .whole, isTyping: isTyping, showsGamepad: false))
        // The menu's row does the same.
        #expect(whole.pressing(.handheldMode) == split)
    }

    @Test func theLowerHalfSwitchesAndALitButtonLeaves() {
        let split = StageInputState(layout: .split, isTyping: false, showsGamepad: false, returnsToTyping: true)
        let gamepad = split.pressing(.gamepad)
        #expect(gamepad.panel == .gamepad && gamepad.layout == .split)
        #expect(gamepad.pressing(.gamepad) == StageInputState(layout: .whole, isTyping: true, showsGamepad: false))
        #expect(gamepad.pressing(.handheldMode) == StageInputState(layout: .whole, isTyping: true, showsGamepad: false))
        // This device's keyboard put away there does not come back.
        let typing = split.pressing(.deviceKeyboard)
        #expect(typing.panel == .deviceKeyboard && typing.layout == .split)
        #expect(typing.pressing(.deviceKeyboard) == StageInputState(layout: .whole, isTyping: false, showsGamepad: false))
    }

    @Test func aFoldIsNeverLeft() {
        for state in Self.states where state.layout == .fold {
            for button in Button.allCases {
                let next = state.pressing(button)
                #expect(next.layout == .fold)
                if state.isOn(button), button != .handheldMode { #expect(next.panel == .keyboardTrackpad) }
            }
        }
    }
}
