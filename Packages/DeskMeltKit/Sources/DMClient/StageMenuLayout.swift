import DMInput

// parity: P-stage-menu
/// The stage's "…" menu of the iPad / iPhone and Android (G-95, the first part of A-62): which rows it has, in which
/// order and submenus, and which are enabled and checked. Each client gives the rows their words and pictures by `id`
/// and does what they ask. The Rust side is `dm_client_core::stage_menu_layout`; both are checked against
/// `Tests/Fixtures/stage/stage-menu.json`.
///
/// The top level holds what is used most (stop viewing, the other window actions, the toolbar), one row per topic
/// in the order of the settings pages (keyboard, touch, key palette, game controller), then the server's widgets (only
/// when it offers them), the servers, the settings and the help.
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
        public var isPaletteFloating = false
        public var presets: [Choice] = []
        public var showsOnScreenGamepad = false
        /// The window's server can show a virtual game controller.
        public var canSendAsController = false
        public var sendsAsController = false
        public var profiles: [Choice] = []
        /// The stage has room for two halves, the window above and the controls below (I-71 / A-75).
        public var canSplitStage = false
        public var isStageSplit = false
        /// The device can show the window's picture over other apps (Picture in Picture, G-119).
        public var canUsePictureInPicture = false
        /// The stage has the controls and no picture ("Controls Only", G-118): the rows about the picture and about where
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
        case toolbar, splitStage, pictureInPicture, controlsOnly, touch, touchOneFinger, touchTrackpad, touchDefault
        case keyPalette, floatKeyPalette, managePresets
        case gameController, showOnScreenGamepad, sendAsController
        case keyboard, localInput, widgets, chooseWidgets, servers, settings, help, shortcuts, tutorial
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

        var window = [row(.picture, enabled && context.canTakePicture), row(.sendFiles, enabled && context.canSendFiles)]
        if !context.isControlsOnly {
            window.append(.separator("size"))
            if !context.isDisplay, !context.isChild { window.append(row(.keepSize, enabled, checked: context.keepsRemoteSize)) }
            window.append(row(.showWholeWindow, enabled && context.isZoomedIn))
        }
        if !context.isDisplay {
            window.append(.separator("remote"))
            if !context.isChild, !context.isControlsOnly { window.append(row(.minimizeRemote, enabled)) }
            window.append(row(.closeRemote, enabled, destructive: true))
        }

        let touch = [row(.touchOneFinger, enabled, checked: context.appTouchMode == .oneFingerScroll),
                     row(.touchTrackpad, enabled, checked: context.appTouchMode == .trackpad),
                     .separator("touchDefault"),
                     row(.touchDefault, enabled, checked: context.appTouchMode == nil)]

        let palette = (context.isControlsOnly ? [] : [row(.floatKeyPalette, enabled, checked: context.isPaletteFloating), .separator("presets")])
            + context.presets.map { Item(id: Item.presetPrefix + $0.id, isEnabled: enabled, isChecked: $0.isChosen) }
            + [.separator("managePresets"), row(.managePresets, free)]

        let gamepad = [row(.showOnScreenGamepad, enabled, checked: context.showsOnScreenGamepad),
                       row(.sendAsController, enabled && context.canSendAsController,
                           checked: context.canSendAsController && context.sendsAsController),
                       .separator("profiles")]
            + context.profiles.map { Item(id: Item.profilePrefix + $0.id, isEnabled: enabled, isChecked: $0.isChosen) }

        let controlsOnly = row(.controlsOnly, enabled, checked: context.isControlsOnly)
        let first = context.isControlsOnly
            ? [submenu(.windowActions, enabled, window), controlsOnly]
            : [row(.stopViewing, enabled), submenu(.windowActions, enabled, window), row(.toolbar, enabled)]
                + (context.canSplitStage ? [row(.splitStage, enabled, checked: context.isStageSplit)] : [])
                + (context.canUsePictureInPicture ? [row(.pictureInPicture, enabled)] : []) + [controlsOnly]
        return first
            + [.separator("topics"),
                submenu(.keyboard, enabled, [row(.localInput, enabled, checked: context.usesLocalInputMethod)])]
            + (context.isControlsOnly ? [] : [submenu(.touch, enabled, touch)])
            + [submenu(.keyPalette, enabled, palette),
                submenu(.gameController, enabled, gamepad),
                .separator("navigation")]
            + (context.hasWidgets ? [row(context.hasChosenWidgets ? .widgets : .chooseWidgets, enabled)] : [])
            + [row(.servers, free),
                row(.settings, free),
                submenu(.help, free, [row(.shortcuts, free), row(.tutorial, free)])]
    }
}
