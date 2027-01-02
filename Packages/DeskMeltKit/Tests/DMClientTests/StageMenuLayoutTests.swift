import DMInput
import Foundation
import Testing
@testable import DMClient

/// `Tests/Fixtures/stage/stage-menu.json` is read by `dm-client-core/tests/stage_menu_layout.rs` too (P-stage-menu): the
/// iPad's and Android's "…" menus have the same rows. `DM_UPDATE_FIXTURES=1` writes it from the cases below.
@Suite struct StageMenuLayoutTests {
    private typealias Layout = StageMenuLayout

    private static var cases: [(name: String, context: Layout.Context)] {
        var window = Layout.Context()
        window.hasWindow = true
        window.canTakePicture = true
        window.canSendFiles = true
        window.presets = [.init(id: "standard", isChosen: true), .init(id: "terminal", isChosen: false)]
        window.profiles = [.init(id: "arrows", isChosen: false), .init(id: "mine", isChosen: true)]

        var chosen = window
        chosen.keepsRemoteSize = true
        chosen.isZoomedIn = true
        chosen.appTouchMode = .trackpad
        chosen.usesLocalInputMethod = true
        chosen.isPaletteFloating = true
        chosen.showsOnScreenGamepad = true
        chosen.canSendAsController = true
        chosen.sendsAsController = true

        var touch = window
        touch.appTouchMode = .oneFingerScroll
        touch.sendsAsController = true  // remembered, but this server has no virtual controller

        var display = window
        display.isDisplay = true
        display.canSendFiles = false

        var child = window
        child.isChild = true

        var modal = chosen
        modal.isModalOpen = true

        var noWindow = Layout.Context()
        noWindow.presets = window.presets

        var busy = window
        busy.canTakePicture = false
        busy.canSendFiles = false

        var widgets = window
        widgets.hasWidgets = true
        widgets.hasChosenWidgets = true

        var noChosenWidgets = widgets
        noChosenWidgets.hasChosenWidgets = false

        var widgetsUnderSheet = widgets
        widgetsUnderSheet.isModalOpen = true

        var canSplit = window
        canSplit.canSplitStage = true

        var split = canSplit
        split.isStageSplit = true

        var controls = window
        controls.isControlsOnly = true

        var drawnKeyboard = split
        drawnKeyboard.canDrawKeyboard = true
        drawnKeyboard.screenKeyboardLayout = .iso
        drawnKeyboard.screenKeyboardStyle = .windows
        // The fold of an iPhone Duo decides: nothing to leave, and the bar has its place.
        var folded = drawnKeyboard
        folded.canSplitStage = false

        var controlsWithKeyboard = controls
        controlsWithKeyboard.canDrawKeyboard = true
        controlsWithKeyboard.screenKeyboardLayout = .jis

        var controlsOfDisplay = display
        controlsOfDisplay.isControlsOnly = true

        var canFloat = canSplit
        canFloat.canUsePictureInPicture = true

        var controlsOfFloating = canFloat
        controlsOfFloating.isControlsOnly = true

        return [("a window", window), ("everything chosen", chosen), ("touch, no virtual controller", touch),
                ("an entire screen", display), ("a sheet is open", modal), ("no window", noWindow),
                ("no picture or files", busy), ("a settings window on its own stage", child),
                ("a server with chosen widgets", widgets), ("a server with widgets, none chosen", noChosenWidgets),
                ("widgets under a sheet", widgetsUnderSheet),
                ("a stage with room for two halves", canSplit), ("a stage in two halves", split),
                ("the controls only", controls), ("the controls only, of an entire screen", controlsOfDisplay),
                ("a device with Picture in Picture", canFloat), ("the controls only, with Picture in Picture", controlsOfFloating),
                ("a stage in two halves, with a drawn keyboard", drawnKeyboard), ("a stage at a fold", folded),
                ("the controls only, with a drawn keyboard", controlsWithKeyboard)]
    }

    private static func touchName(_ mode: TouchMode?) -> Any {
        switch mode {
        case .oneFingerScroll: "touch"
        case .trackpad: "trackpad"
        case nil: NSNull()
        }
    }

    private static func json(_ choices: [Layout.Choice]) -> [[String: Any]] {
        choices.map { ["id": $0.id, "isChosen": $0.isChosen] }
    }

    private static func json(_ context: Layout.Context) -> [String: Any] {
        ["isModalOpen": context.isModalOpen, "hasWindow": context.hasWindow, "isDisplay": context.isDisplay,
         "isChild": context.isChild,
         "canTakePicture": context.canTakePicture, "canSendFiles": context.canSendFiles,
         "keepsRemoteSize": context.keepsRemoteSize, "isZoomedIn": context.isZoomedIn,
         "appTouchMode": touchName(context.appTouchMode), "usesLocalInputMethod": context.usesLocalInputMethod,
         "canDrawKeyboard": context.canDrawKeyboard, "screenKeyboardLayout": context.screenKeyboardLayout.rawValue,
         "screenKeyboardStyle": context.screenKeyboardStyle.rawValue,
         "isPaletteFloating": context.isPaletteFloating, "presets": json(context.presets),
         "showsOnScreenGamepad": context.showsOnScreenGamepad, "canSendAsController": context.canSendAsController,
         "sendsAsController": context.sendsAsController, "profiles": json(context.profiles),
         "hasWidgets": context.hasWidgets, "hasChosenWidgets": context.hasChosenWidgets,
         "canSplitStage": context.canSplitStage, "isStageSplit": context.isStageSplit,
         "canUsePictureInPicture": context.canUsePictureInPicture,
         "isControlsOnly": context.isControlsOnly]
    }

    private static func json(_ items: [Layout.Item]) -> [[String: Any]] {
        items.map { item in
            var object: [String: Any] = ["id": item.id, "isEnabled": item.isEnabled, "isChecked": item.isChecked,
                                         "isDestructive": item.isDestructive]
            if let children = item.children { object["children"] = json(children) }
            return object
        }
    }

    @Test func theFixtureSharedWithRustIsUnchanged() throws {
        let cases: [[String: Any]] = Self.cases.map { ["name": $0.name, "context": Self.json($0.context), "items": Self.json(Layout.items($0.context))] }
        let data = try JSONSerialization.data(withJSONObject: ["cases": cases], options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/stage/stage-menu.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        let current = try JSONSerialization.jsonObject(with: data) as? NSDictionary
        #expect(stored == current, "run with DM_UPDATE_FIXTURES=1 after changing StageMenuLayout")
    }

    private static func ids(_ items: [Layout.Item]) -> [String] { items.map(\.id) }

    private static func find(_ id: String, in items: [Layout.Item]) -> Layout.Item? {
        for item in items {
            if item.id == id { return item }
            if let found = item.children.flatMap({ find(id, in: $0) }) { return found }
        }
        return nil
    }

    @Test func theTopLevelIsShortAndKeepsTheWindowActionsTogether() {
        let items = Layout.items(Self.cases[0].context)
        #expect(Self.ids(items) == ["windowActions", "display", "toolbar", "separator:topics", "keyboard", "touch", "keyPalette",
                                    "gameController", "controlsOnly", "separator:navigation", "servers", "settings", "help"])
        let window = Self.find("windowActions", in: items)?.children ?? []
        #expect(Self.ids(window) == ["stopViewing", "separator:stopViewing", "picture", "sendFiles",
                                     "separator:remote", "minimizeRemote", "closeRemote"])
        #expect(Self.ids(Self.find("display", in: items)?.children ?? []) == ["keepSize", "showWholeWindow"])
        #expect(Self.find("closeRemote", in: items)?.isDestructive == true)
    }

    @Test func theTwoHalvesAreOfferedOnlyWhereTheyFit() {
        #expect(Self.find("splitStage", in: Layout.items(Self.cases[0].context)) == nil)
        let items = Layout.items(Self.cases[12].context)
        #expect(Self.ids(Self.find("display", in: items)?.children ?? []) == ["keepSize", "showWholeWindow", "separator:modes", "splitStage"])
        #expect(Self.find("splitStage", in: items)?.isChecked == true)
        #expect(Self.find("splitStage", in: Layout.items(Self.cases[11].context))?.isChecked == false)
    }

    /// The lower half has its own place for the bar and the key palette: nothing to hide, nothing to float.
    @Test func inTwoHalvesNothingIsHiddenOrFloats() {
        for index in [12, 18] {
            let items = Layout.items(Self.cases[index].context)
            #expect(Self.ids(items).prefix(3) == ["windowActions", "display", "separator:topics"])
            #expect(Self.ids(Self.find("keyPalette", in: items)?.children ?? []).first == "preset:standard")
        }
        #expect(Self.find("splitStage", in: Layout.items(Self.cases[18].context)) == nil)
    }

    @Test func theDrawnKeyboardIsChosenWhereItCanBeShown() {
        #expect(Self.ids(Self.find("keyboard", in: Layout.items(Self.cases[0].context))?.children ?? []) == ["localInput"])
        let keyboard = Self.find("keyboard", in: Layout.items(Self.cases[17].context))?.children ?? []
        #expect(Self.ids(keyboard) == ["localInput", "separator:screenKeyboardLayout", "screenKeyboardAutomatic", "screenKeyboardJIS",
                                       "screenKeyboardANSI", "screenKeyboardISO", "separator:screenKeyboardStyle", "screenKeyboardMac",
                                       "screenKeyboardWindows"])
        #expect(keyboard.filter(\.isChecked).map(\.id) == ["screenKeyboardISO", "screenKeyboardWindows"])
        #expect(Self.find("screenKeyboardJIS", in: Layout.items(Self.cases[19].context))?.isChecked == true)
    }

    /// A separator never stands at an end of a list or beside another.
    @Test func everySeparatorIsBetweenRows() {
        func check(_ items: [Layout.Item], _ name: String) {
            #expect(items.first?.isSeparator != true && items.last?.isSeparator != true, "\(name)")
            #expect(!zip(items, items.dropFirst()).contains { $0.isSeparator && $1.isSeparator }, "\(name)")
            for item in items { item.children.map { check($0, name + " / " + item.id) } }
        }
        for (name, context) in Self.cases where !context.presets.isEmpty && !context.profiles.isEmpty { check(Layout.items(context), name) }
    }

    @Test func theControlsWithoutAPictureHaveNoRowsAboutIt() {
        let items = Layout.items(Self.cases[13].context)
        #expect(Self.ids(items) == ["windowActions", "separator:topics", "keyboard", "keyPalette", "gameController", "controlsOnly",
                                    "separator:navigation", "servers", "settings", "help"])
        #expect(Self.find("controlsOnly", in: items)?.isChecked == true)
        #expect(Self.ids(Self.find("windowActions", in: items)?.children ?? []) == ["picture", "sendFiles", "separator:remote", "closeRemote"])
    }

    @Test func pictureInPictureIsOfferedWhereThereIsAPictureToShow() {
        #expect(Self.find("pictureInPicture", in: Layout.items(Self.cases[0].context)) == nil)
        let items = Layout.items(Self.cases[15].context)
        #expect(Self.ids(Self.find("display", in: items)?.children ?? []).suffix(3) == ["separator:modes", "splitStage", "pictureInPicture"])
        #expect(Self.find("pictureInPicture", in: Layout.items(Self.cases[16].context)) == nil)
    }

    @Test func theWidgetsRowComesOnlyFromAServerThatOffersThem() {
        #expect(Self.find("widgets", in: Layout.items(Self.cases[0].context)) == nil)
        #expect(Self.find("chooseWidgets", in: Layout.items(Self.cases[0].context)) == nil)
        let items = Layout.items(Self.cases[8].context)
        #expect(Self.ids(items).suffix(5) == ["separator:navigation", "widgets", "servers", "settings", "help"])
        #expect(Self.find("chooseWidgets", in: Layout.items(Self.cases[9].context))?.isEnabled == true)
        #expect(Self.find("widgets", in: Layout.items(Self.cases[10].context))?.isEnabled == false)
    }

    @Test func anEntireScreenHasNoSizeOfItsOwnAndNothingToMinimizeOrClose() {
        let items = Layout.items(Self.cases[3].context)
        #expect(Self.ids(Self.find("windowActions", in: items)?.children ?? []) == ["stopViewing", "separator:stopViewing", "picture", "sendFiles"])
        #expect(Self.ids(Self.find("display", in: items)?.children ?? []) == ["showWholeWindow"])
    }

    @Test func sendingAsAControllerNeedsAServerThatHasOne() {
        let items = Layout.items(Self.cases[2].context)
        let send = Self.find("sendAsController", in: items)
        #expect(send?.isEnabled == false)
        #expect(send?.isChecked == false)
        #expect(Self.find("touchOneFinger", in: items)?.isChecked == true)
        #expect(Self.find("touchDefault", in: items)?.isChecked == false)
    }

    @Test func aSheetOrNoWindowLeavesOnlyNothing() {
        for context in [Self.cases[4].context, Self.cases[5].context] {
            let items = Layout.items(context)
            #expect(Self.find("stopViewing", in: items)?.isEnabled == false)
            #expect(Self.find("preset:standard", in: items)?.isEnabled == false)
        }
        // With no window the servers, the settings and the help still work; with a sheet up nothing does.
        #expect(Self.find("settings", in: Layout.items(Self.cases[5].context))?.isEnabled == true)
        #expect(Self.find("settings", in: Layout.items(Self.cases[4].context))?.isEnabled == false)
    }
}
