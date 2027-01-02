import DMInput

// parity: P-stage-menu
/// The stage's "…" menu of the iPad / iPhone and Android (G-95, the first part of A-62): which rows it has, in which
/// order and submenus, and which are enabled and checked. Each client gives the rows their words and pictures by `id`
/// and does what they ask. The Rust side is `dm_client_core::stage_menu_layout`; both are checked against
/// `Tests/Fixtures/stage/stage-menu.json`.
///
/// The top level holds what acts on the window, how it is shown and the toolbar, one row per topic of the input in the order
/// of the settings pages (keyboard, touch, key palette, game controller) with Headless Mode after them, then the server's
/// widgets (only when it offers them), the servers, the settings and the help (G-121).
public enum StageMenuLayout {
    /// A preset or a profile in a list, and whether it is the app's.
    public struct Choice: Equatable, Sendable {
        public var id: String
        public var isChosen: Bool

        public init(id: String, isChosen: Bool) {
            self.id = id
            self.isChosen = isChosen
        }
    }

    /// What the menu depends on, read when it opens.
    public struct Context: Equatable, Sendable {
        /// A sheet or the file picker is up: only the rows that need no window could act, and nothing does.
        public var isModalOpen = false
        /// The menu has a window on the stage to act on.
        public var hasWindow = false
        /// The window is an entire screen (no size of its own, nothing to minimize or close).
        public var isDisplay = false
        /// The window is a server's child window on a stage of its own (`ChildStage`): it keeps its size and cannot be
        /// minimized, but can be closed there.
        public var isChild = false
        public var canTakePicture = false
        public var canSendFiles = false
        public var keepsRemoteSize = false
        public var isZoomedIn = false
        /// The app's own touch mode; nil follows the default.
        public var appTouchMode: TouchMode?
        public var usesLocalInputMethod = false
        /// The stage has room for the drawn keyboard, so its layout and its keys can be chosen here.
        public var canDrawKeyboard = false
        public var screenKeyboardLayout = KeyboardLayout.automatic
        public var screenKeyboardStyle = OnScreenKeyboardLayout.Style.mac
        public var isPaletteFloating = false
        public var presets: [Choice] = []
        public var showsOnScreenGamepad = false
        /// The window's server can show a virtual game controller.
        public var canSendAsController = false
        public var sendsAsController = false
        public var profiles: [Choice] = []
        /// The stage has room for Handheld Mode, the window above and the controls below (I-71 / A-75).
        public var canSplitStage = false
        /// It is in two halves, as the user asked or as its fold decides: the buttons and the key palette have their place there.
        public var isStageSplit = false
        /// The device can show the window's picture over other apps (Picture in Picture, G-119).
        public var canUsePictureInPicture = false
        /// The stage has the controls and no picture (Headless Mode, G-118): the rows about the picture and about where
        /// the controls are have nothing to act on.
        public var isControlsOnly = false
        /// The window's server offers its desktop widgets (G-102).
        public var hasWidgets = false
        /// Some of that server's widgets are chosen: the row shows them; otherwise it asks to choose.
        public var hasChosenWidgets = false

        public init() {}
    }

    public struct Item: Equatable, Sendable {
        /// What the row is (`Row`), a separator (`separator:` and a name), or a list entry (`preset:` / `profile:` and
        /// the choice's id).
        public var id: String
        public var isEnabled: Bool
        public var isChecked: Bool
        public var isDestructive: Bool
        /// A submenu's rows; nil for a row.
        public var children: [Item]?

        public var isSeparator: Bool { id.hasPrefix(Self.separatorPrefix) }

        public static let separatorPrefix = "separator:"
        public static let presetPrefix = "preset:"
        public static let profilePrefix = "profile:"

        public init(id: String, isEnabled: Bool = true, isChecked: Bool = false, isDestructive: Bool = false, children: [Item]? = nil) {
            self.id = id
            self.isEnabled = isEnabled
            self.isChecked = isChecked
            self.isDestructive = isDestructive
            self.children = children
        }

        static func separator(_ name: String) -> Item { Item(id: separatorPrefix + name, isEnabled: false) }
    }

    /// The rows' ids.
    public enum Row: String, CaseIterable, Sendable {
        case stopViewing, windowActions, picture, sendFiles, keepSize, showWholeWindow, minimizeRemote, closeRemote
        case display, toolbar, splitStage, pictureInPicture, controlsOnly, touch, touchOneFinger, touchTrackpad, touchDefault
        case keyPalette, floatKeyPalette, managePresets
        case gameController, showOnScreenGamepad, sendAsController
        case keyboard, localInput, screenKeyboardAutomatic, screenKeyboardJIS, screenKeyboardANSI, screenKeyboardISO
        case screenKeyboardMac, screenKeyboardWindows
        case widgets, chooseWidgets, servers, settings, help, shortcuts, tutorial
    }

    public static func items(_ context: Context) -> [Item] {
        let enabled = !context.isModalOpen && context.hasWindow
        let free = !context.isModalOpen
        func row(_ row: Row, _ isEnabled: Bool, checked: Bool = false, destructive: Bool = false) -> Item {
            Item(id: row.rawValue, isEnabled: isEnabled, isChecked: checked, isDestructive: destructive)
        }
        func submenu(_ row: Row, _ isEnabled: Bool, _ children: [Item]) -> Item {
            Item(id: row.rawValue, isEnabled: isEnabled, children: children)
        }

        var window = context.isControlsOnly ? [] : [row(.stopViewing, enabled), .separator("stopViewing")]
        window += [row(.picture, enabled && context.canTakePicture), row(.sendFiles, enabled && context.canSendFiles)]
        if !context.isDisplay {
            window.append(.separator("remote"))
            if !context.isChild, !context.isControlsOnly { window.append(row(.minimizeRemote, enabled)) }
            window.append(row(.closeRemote, enabled, destructive: true))
        }

        var display: [Item] = []
        if !context.isDisplay, !context.isChild { display.append(row(.keepSize, enabled, checked: context.keepsRemoteSize)) }
        display.append(row(.showWholeWindow, enabled && context.isZoomedIn))
        if context.canSplitStage || context.canUsePictureInPicture { display.append(.separator("modes")) }
        if context.canSplitStage { display.append(row(.splitStage, enabled, checked: context.isStageSplit)) }
        if context.canUsePictureInPicture { display.append(row(.pictureInPicture, enabled)) }

        var keyboard = [row(.localInput, enabled, checked: context.usesLocalInputMethod)]
        if context.canDrawKeyboard {
            let layouts: [(Row, KeyboardLayout)] = [(.screenKeyboardAutomatic, .automatic), (.screenKeyboardJIS, .jis),
                                                    (.screenKeyboardANSI, .ansi), (.screenKeyboardISO, .iso)]
            let styles: [(Row, OnScreenKeyboardLayout.Style)] = [(.screenKeyboardMac, .mac), (.screenKeyboardWindows, .windows)]
            keyboard.append(.separator("screenKeyboardLayout"))
            keyboard += layouts.map { row($0.0, enabled, checked: context.screenKeyboardLayout == $0.1) }
            keyboard.append(.separator("screenKeyboardStyle"))
            keyboard += styles.map { row($0.0, enabled, checked: context.screenKeyboardStyle == $0.1) }
        }

        let touch = [row(.touchOneFinger, enabled, checked: context.appTouchMode == .oneFingerScroll),
                     row(.touchTrackpad, enabled, checked: context.appTouchMode == .trackpad),
                     .separator("touchDefault"),
                     row(.touchDefault, enabled, checked: context.appTouchMode == nil)]

        // In the lower half the key palette has its place: nothing floats.
        let palette = (context.isControlsOnly || context.isStageSplit ? [] : [row(.floatKeyPalette, enabled, checked: context.isPaletteFloating), .separator("presets")])
            + context.presets.map { Item(id: Item.presetPrefix + $0.id, isEnabled: enabled, isChecked: $0.isChosen) }
            + [.separator("managePresets"), row(.managePresets, free)]

        let gamepad = [row(.showOnScreenGamepad, enabled, checked: context.showsOnScreenGamepad),
                       row(.sendAsController, enabled && context.canSendAsController,
                           checked: context.canSendAsController && context.sendsAsController),
                       .separator("profiles")]
            + context.profiles.map { Item(id: Item.profilePrefix + $0.id, isEnabled: enabled, isChecked: $0.isChosen) }

        var items = [submenu(.windowActions, enabled, window)]
        if !context.isControlsOnly {
            items.append(submenu(.display, enabled, display))
            // The lower half's bar cannot be hidden.
            if !context.isStageSplit { items.append(row(.toolbar, enabled)) }
        }
        items += [.separator("topics"), submenu(.keyboard, enabled, keyboard)]
        if !context.isControlsOnly { items.append(submenu(.touch, enabled, touch)) }
        return items
            + [submenu(.keyPalette, enabled, palette),
                submenu(.gameController, enabled, gamepad),
                row(.controlsOnly, enabled, checked: context.isControlsOnly),
                .separator("navigation")]
            + (context.hasWidgets ? [row(context.hasChosenWidgets ? .widgets : .chooseWidgets, enabled)] : [])
            + [row(.servers, free),
                row(.settings, free),
                submenu(.help, free, [row(.shortcuts, free), row(.tutorial, free)])]
    }
}
