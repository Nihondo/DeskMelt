import DMClient
import DMClientUI
import DMInput
import DMLocalization
import Observation
import SwiftUI
import UIKit

/// What a row of the stage menu does: a row of `StageMenuLayout`, a preset or a profile of its lists, or "App Controls…"
/// (the key palette's own menu). `key` is the layout's item id, which the iPad's menu bar carries in its commands.
enum StageMenuAction: Hashable {
    case row(StageMenuLayout.Row)
    case preset(String)
    case profile(String)
    case appSettings

    static let stopViewing = row(.stopViewing), picture = row(.picture), sendFiles = row(.sendFiles), keepSize = row(.keepSize)
    static let showWholeWindow = row(.showWholeWindow), minimizeRemote = row(.minimizeRemote), closeRemote = row(.closeRemote)
    static let toolbar = row(.toolbar), splitStage = row(.splitStage), touchOneFinger = row(.touchOneFinger), touchTrackpad = row(.touchTrackpad)
    static let touchDefault = row(.touchDefault), localInput = row(.localInput), servers = row(.servers), settings = row(.settings)
    static let controlsOnly = row(.controlsOnly), pictureInPicture = row(.pictureInPicture)
    static let shortcuts = row(.shortcuts), tutorial = row(.tutorial), widgets = row(.widgets), chooseWidgets = row(.chooseWidgets)

    var key: String {
        switch self {
        case .row(let row): row.rawValue
        case .preset(let id): StageMenuLayout.Item.presetPrefix + id
        case .profile(let id): StageMenuLayout.Item.profilePrefix + id
        case .appSettings: "appSettings"
        }
    }

    init?(key: String) {
        if let row = StageMenuLayout.Row(rawValue: key) { self = .row(row) }
        else if key.hasPrefix(StageMenuLayout.Item.presetPrefix) { self = .preset(String(key.dropFirst(StageMenuLayout.Item.presetPrefix.count))) }
        else if key.hasPrefix(StageMenuLayout.Item.profilePrefix) { self = .profile(String(key.dropFirst(StageMenuLayout.Item.profilePrefix.count))) }
        else if key == "appSettings" { self = .appSettings }
        else { return nil }
    }
}

extension OnboardingRule {
    /// No tutorial and no hints for the demo window and the UI tests (G-76, `-DMNoWelcome`).
    static var isSuppressedOnThisDevice: Bool {
        DemoWindow.isRequested || ProcessInfo.processInfo.arguments.contains(suppressArgument)
    }
}

struct StageMenuEntry: Identifiable {
    let id: String
    var title = ""
    var image = ""
    var action: StageMenuAction?
    var children: [StageMenuEntry]?
    var isEnabled = true
    var isChecked = false
    var isDestructive = false
    /// A separator with a title heads the rows that follow it.
    var isSeparator: Bool { action == nil && children == nil }
}

/// The stage button and iPad menu bar share one command tree and dispatch through a captured window target.
@MainActor @Observable
final class StageMenuModel {
    @MainActor final class Snapshot {
        let id = UUID().uuidString
        weak var surface: RemoteSurface?
        let appKey: String?
        let appName: String
        init(surface: RemoteSurface?) {
            self.surface = surface
            // A child on a stage of its own belongs to its window's app (an Open panel's service has an app of its own).
            let window = surface?.appSurface.remoteWindow
            appKey = window.map { KeyPaletteLibrary.appKey(bundleID: $0.bundleID, appName: $0.appName, isDisplay: $0.isDisplay) }
            appName = window?.appName ?? ""
        }
    }
    enum Sheet: Identifiable {
        case settings, presets, app(String, String), picture(WindowPictureModel.Picture), keyboardIdentification, welcome, shortcuts
        /// Choosing the widgets of the server with this `HostConnection.hostKey` (G-102).
        case widgets(String)
        var id: String {
            switch self {
            case .widgets(let hostKey): "widgets:" + hostKey
            case .welcome: "welcome"
            case .shortcuts: "shortcuts"
            case .settings: "settings"
            case .presets: "presets"
            case .app(let key, _): "app:" + key
            case .picture(let picture): "picture:" + picture.id.uuidString
            case .keyboardIdentification: "keyboardIdentification"
            }
        }
    }
    let stage: WindowStage
    let settings: ClientSettings
    /// The connection to a server by its `hostKey`.
    let connection: (String) -> HostConnection?
    let pictureInPicture: StagePictureInPicture
    let pictures = WindowPictureModel()
    var sheet: Sheet? {
        didSet {
            if sheet != nil {
                pictures.cancel()
                isFilePickerPresented = false
                filePickerTarget = nil
            }
            if (sheet == nil) != (oldValue == nil) { UIMenuSystem.main.setNeedsRebuild() }
        }
    }
    var isFilePickerPresented = false {
        didSet {
            if isFilePickerPresented { pictures.cancel() }
            if isFilePickerPresented != oldValue { UIMenuSystem.main.setNeedsRebuild() }
        }
    }
    @ObservationIgnored private var filePickerTarget: RemoteSurface?
    @ObservationIgnored private var nativeSnapshots: [String: Snapshot] = [:]
    @ObservationIgnored private var nativeSnapshotOrder: [String] = []

    init(stage: WindowStage, settings: ClientSettings, pictureInPicture: StagePictureInPicture, connection: @escaping (String) -> HostConnection?) {
        self.stage = stage
        self.settings = settings
        self.pictureInPicture = pictureInPicture
        self.connection = connection
        stage.onWidgetGesture = { [weak self] in self?.toggleWidgets() }
    }

    // MARK: Widgets (G-102)

    /// The connection of the snapshot's window when its server offers widgets.
    private func widgetConnection(_ snapshot: Snapshot) -> HostConnection? {
        guard let hostKey = snapshot.surface?.hostKey, let connection = connection(hostKey),
              connection.supportsWidgets else { return nil }
        return connection
    }

    /// Three fingers swiped up, or ⌃⌥⌘G: the widgets of the window's server come over the stage, or go when they are up.
    /// With none chosen the user chooses first.
    func toggleWidgets() {
        if stage.widgetOverlayHostKey != nil {
            closeWidgets()
            return
        }
        let snapshot = snapshot()
        guard sheet == nil, !isFilePickerPresented, isValid(snapshot), let connection = widgetConnection(snapshot) else { return }
        if connection.chosenWidgetKeys.isEmpty {
            sheet = .widgets(connection.hostKey)
        } else {
            stage.widgetOverlayHostKey = connection.hostKey
        }
    }

    func closeWidgets() {
        stage.widgetOverlayHostKey = nil
    }

    /// The picker is done: the chosen widgets come over the stage when its window is still that server's.
    func finishChoosingWidgets(hostKey: String) {
        sheet = nil
        guard stage.isPresented, stage.current?.hostKey == hostKey,
              let connection = connection(hostKey), connection.supportsWidgets, !connection.chosenWidgetKeys.isEmpty else { return }
        stage.widgetOverlayHostKey = hostKey
    }

    /// From the widgets over the stage: none of the chosen ones is on the server, so the user chooses again.
    func chooseWidgets(hostKey: String) {
        closeWidgets()
        sheet = .widgets(hostKey)
    }

    func snapshot() -> Snapshot { Snapshot(surface: stage.isPresented ? stage.current : nil) }
    func isValid(_ snapshot: Snapshot) -> Bool {
        guard stage.isPresented, let surface = snapshot.surface else { return false }
        return stage.surfaces.contains { $0 === surface }
    }
    func stageDidChange() {
        pictures.cancelIfInvalid()
        // The widgets belong to the server of the window they were asked over.
        if let hostKey = stage.widgetOverlayHostKey, !stage.isPresented || stage.current?.hostKey != hostKey { closeWidgets() }
        if !stage.isPresented, case .picture = sheet {
            // Let the real sheet dismissal finish before releasing a source used by Files/ShareLink.
            sheet = nil
        }
        if !stage.isPresented || filePickerTarget?.isOpen == false {
            isFilePickerPresented = false
            filePickerTarget = nil
        }
        dismissAppSettingsIfNeeded()
    }

    func handleFilePickerResult(_ result: Result<[URL], Error>) {
        let target = filePickerTarget
        filePickerTarget = nil
        isFilePickerPresented = false
        guard let target, target.isOpen else { return }
        switch result {
        case .success(let urls):
            if !urls.isEmpty { target.sendPickedFiles(urls) }
        case .failure(let error):
            target.reportFilePickerFailure(error.localizedDescription)
        }
    }

    func dismissAppSettingsIfNeeded() {
        guard case .app(let key, _) = sheet else { return }
        if !stage.isPresented || stage.keyPalette.appKey != key { sheet = nil }
    }
    func showAppSettings() { perform(.appSettings, in: snapshot()) }
    /// The menu's rows are found by `StageMenuLayout`; `entries(in:)` gives them their words and pictures.

    static func touchName(_ mode: TouchMode) -> String {
        switch mode { case .oneFingerScroll: L10n.text("Touch"); case .trackpad: L10n.text("Trackpad") }
    }
    static let controlsOnlyImage = "av.remote"
    static func touchImage(_ mode: TouchMode) -> String {
        switch mode { case .oneFingerScroll: "hand.point.up.left"; case .trackpad: "rectangle.and.hand.point.up.left" }
    }
    func touchEntries(in snapshot: Snapshot) -> [StageMenuEntry] {
        entries(in: snapshot).first { $0.id == StageMenuLayout.Row.touch.rawValue }?.children ?? []
    }

    /// The live hooks of the menu's app when the key palette is its (`WindowStage.appControlsLive`).
    private func live(_ snapshot: Snapshot) -> AppControlsLive? {
        snapshot.appKey.flatMap { stage.appControlsLive($0) }
    }

    func context(in snapshot: Snapshot) -> StageMenuLayout.Context {
        var context = StageMenuLayout.Context()
        context.isModalOpen = sheet != nil || isFilePickerPresented
        context.hasWindow = isValid(snapshot)
        context.usesLocalInputMethod = stage.keyInputMode == .text
        context.canDrawKeyboard = stage.canDrawKeyboard
        context.screenKeyboardLayout = settings.screenKeyboardLayout
        context.screenKeyboardStyle = settings.screenKeyboardStyle
        context.canSplitStage = stage.canSplit
        context.isStageSplit = stage.isDeckShown
        context.canUsePictureInPicture = StagePictureInPicture.isSupported
        context.isControlsOnly = stage.isControlsOnly
        if let surface = snapshot.surface {
            context.isDisplay = surface.remoteWindow.isDisplay
            context.isChild = surface.parentStreamID != nil
            context.canTakePicture = pictures.pending == nil && pictures.picture == nil && surface.status == nil && surface.onScreenshotRequest != nil
            context.canSendFiles = surface.status == nil && surface.onFileDrop != nil
            context.keepsRemoteSize = surface.sizeMode == .keep
            context.isZoomedIn = surface.isZoomedIn
        }
        let library = settings.keyPaletteLibrary
        let key = snapshot.appKey ?? ""
        context.appTouchMode = library.assignments[key]?.touchMode
        context.isPaletteFloating = library.isFloating(forApp: key)
        let preset = library.preset(forApp: key).id
        context.presets = library.presets.map { .init(id: $0.id.uuidString, isChosen: $0.id == preset) }
        context.showsOnScreenGamepad = library.showsVirtualGamepad(forApp: key)
        context.canSendAsController = live(snapshot)?.canSendAsController() ?? false
        context.sendsAsController = library.sendsControllerDirectly(forApp: key)
        let profile = library.gamepadProfile(forApp: key).id
        context.profiles = library.gamepadProfiles.map { .init(id: $0.id.uuidString, isChosen: $0.id == profile) }
        if let connection = widgetConnection(snapshot) {
            context.hasWidgets = true
            context.hasChosenWidgets = !connection.chosenWidgetKeys.isEmpty
        }
        return context
    }

    func entries(in snapshot: Snapshot) -> [StageMenuEntry] {
        StageMenuLayout.items(context(in: snapshot)).map { entry($0, in: snapshot) }
    }

    /// The heading of the rows after a separator; most have none.
    private static func heading(_ id: String) -> String {
        switch String(id.dropFirst(StageMenuLayout.Item.separatorPrefix.count)) {
        case "screenKeyboardLayout": L10n.text("On-Screen Keyboard")
        case "screenKeyboardStyle": L10n.text("Key Arrangement")
        default: ""
        }
    }

    private func entry(_ item: StageMenuLayout.Item, in snapshot: Snapshot) -> StageMenuEntry {
        if item.isSeparator { return StageMenuEntry(id: item.id, title: Self.heading(item.id)) }
        guard let action = StageMenuAction(key: item.id) else { return StageMenuEntry(id: item.id) }
        let (title, image) = label(action, in: snapshot)
        return StageMenuEntry(id: item.id, title: title, image: image, action: item.children == nil ? action : nil,
                              children: item.children?.map { entry($0, in: snapshot) },
                              isEnabled: item.isEnabled, isChecked: item.isChecked, isDestructive: item.isDestructive)
    }

    /// The words and the picture of a row.
    private func label(_ action: StageMenuAction, in snapshot: Snapshot) -> (String, String) {
        let library = settings.keyPaletteLibrary
        switch action {
        case .preset(let id):
            return (UUID(uuidString: id).flatMap { library.preset(id: $0) }.map(KeyPaletteText.name(of:)) ?? id, "")
        case .profile(let id):
            return (UUID(uuidString: id).flatMap { library.gamepadProfile(id: $0) }.map(KeyPaletteText.name(of:)) ?? id, "")
        case .appSettings:
            return (L10n.text("App Controls…"), "slider.horizontal.3")
        case .row(let row):
            let platform = snapshot.surface?.serverPlatform.displayName
            switch row {
            case .stopViewing: return (L10n.text("Stop Viewing Window"), "xmark")
            case .windowActions: return (L10n.text("Window Actions"), "macwindow")
            case .picture: return (L10n.text("Window Picture…"), "photo")
            case .sendFiles: return (L10n.text("Send Files…"), "doc.badge.arrow.up")
            case .keepSize: return (L10n.text("Keep Remote Size"), "arrow.up.left.and.arrow.down.right")
            case .showWholeWindow: return (L10n.text("Show Whole Window"), "arrow.down.right.and.arrow.up.left")
            case .minimizeRemote:
                return (platform.map { L10n.text("Minimize on Remote \($0)") } ?? L10n.text("Minimize on Remote Machine"), "minus.square")
            case .closeRemote:
                return (platform.map { L10n.text("Close on Remote \($0)") } ?? L10n.text("Close on Remote Machine"), "xmark.square")
            case .display: return (L10n.text("Display"), "display")
            case .toolbar:
                return stage.isBarHidden ? (L10n.text("Show Toolbar"), "chevron.down") : (L10n.text("Hide Toolbar"), "chevron.up")
            case .splitStage: return (L10n.text("Handheld Mode"), "rectangle.split.1x2")
            case .pictureInPicture: return (L10n.text("Picture in Picture"), "pip.enter")
            case .controlsOnly: return (L10n.text("Headless Mode"), Self.controlsOnlyImage)
            case .touch:
                let mode = snapshot.appKey.map { library.touchMode(forApp: $0, default: settings.touchMode) } ?? settings.touchMode
                return (L10n.text("Touch"), Self.touchImage(mode))
            case .touchOneFinger: return (L10n.text("Touch"), Self.touchImage(.oneFingerScroll))
            case .touchTrackpad: return (L10n.text("Trackpad"), Self.touchImage(.trackpad))
            case .touchDefault: return (L10n.text("Use Default (\(Self.touchName(settings.touchMode)))"), "")
            case .keyPalette: return (L10n.text("Key Palette"), "keyboard.badge.ellipsis")
            case .floatKeyPalette: return (L10n.text("Float Key Palette"), "rectangle.on.rectangle")
            case .managePresets: return (L10n.text("Manage Presets…"), "list.bullet")
            case .gameController: return (L10n.text("Game Controller"), "gamecontroller")
            case .showOnScreenGamepad: return (L10n.text("Show On-Screen Game Pad"), "circle.grid.cross")
            case .sendAsController: return (L10n.text("Send as Game Controller"), "arrow.up.forward.app")
            case .keyboard: return (L10n.text("Keyboard"), "keyboard")
            case .localInput: return (L10n.text("Use This Device's Input Method"), "character.cursor.ibeam")
            case .screenKeyboardAutomatic: return (KeyboardLayout.automatic.displayName, "")
            case .screenKeyboardJIS: return (KeyboardLayout.jis.displayName, "")
            case .screenKeyboardANSI: return (KeyboardLayout.ansi.displayName, "")
            case .screenKeyboardISO: return (KeyboardLayout.iso.displayName, "")
            // Names of products, not looked up, as in `ScreenKeyboardPickers`.
            case .screenKeyboardMac: return ("Mac", "")
            case .screenKeyboardWindows: return ("Windows", "")
            case .servers: return (L10n.text("Show Servers"), "sidebar.left")
            case .settings: return (L10n.text("Settings…"), "gearshape")
            case .help: return (L10n.text("Help"), "questionmark.circle")
            case .shortcuts: return (L10n.text("Gestures & Buttons"), "hand.tap")
            case .tutorial: return (L10n.text("Show Tutorial…"), "book")
            case .widgets: return (L10n.text("Show Widgets"), "square.grid.2x2")
            case .chooseWidgets: return (L10n.text("Choose Widgets…"), "square.grid.2x2")
            }
        }
    }

    func perform(_ action: StageMenuAction, in snapshot: Snapshot) {
        // A captured native command may arrive after the menu was removed for a modal sheet.
        guard sheet == nil, !isFilePickerPresented else { return }
        switch action {
        case .settings: sheet = .settings; return
        case .servers: stage.isPresented = false; return
        case .tutorial: sheet = .welcome; return
        case .shortcuts: sheet = .shortcuts; return
        case .row(.managePresets): sheet = .presets; return
        default: break
        }
        guard isValid(snapshot), let surface = snapshot.surface else { return }
        let library = settings.keyPaletteLibrary
        let live = live(snapshot)
        switch action {
        case .stopViewing: surface.close()
        case .picture:
            guard sheet == nil else { return }
            let revision = surface.pictureRevision
            let streamID = surface.streamID
            let visible = stage.current
            pictures.take(from: surface, isValid: { [weak self, weak surface, weak visible] in
                guard let self, let surface, surface.isOpen, surface.status == nil else { return false }
                return isValid(snapshot) && sheet == nil && stage.current === visible
                    && surface.pictureRevision == revision && surface.streamID == streamID
            }, ready: { [weak self] picture in self?.sheet = .picture(picture) })
        case .sendFiles:
            let candidate = stage.keySurface.flatMap { $0.stageSurface === surface ? $0 : nil } ?? surface
            let target = candidate.onFileDrop != nil ? candidate : surface
            guard target.onFileDrop != nil, surface.status == nil else { return }
            filePickerTarget = target
            isFilePickerPresented = true
        case .keepSize: if surface.parentStreamID == nil { surface.sizeMode = surface.sizeMode == .keep ? .fit : .keep }
        // The buttons' rows do what the buttons do (`StageInputState`); Headless Mode's rows go back to the trackpad.
        case .localInput: stage.press(stage.isControlsOnly && stage.deckPanel == .text ? .keyboardTrackpad : .deviceKeyboard)
        case .showWholeWindow: surface.canvas.resetZoom()
        case .toolbar: stage.isBarHidden.toggle()
        case .splitStage: stage.press(.handheldMode)
        case .pictureInPicture: if surface === stage.current { pictureInPicture.start() }
        case .controlsOnly:
            if stage.isControlsOnly { stage.leaveControlsOnly() } else if let connection = connection(surface.hostKey) { stage.enterControlsOnly(connection) }
        case .appSettings:
            guard let key = snapshot.appKey, key == stage.keyPalette.appKey else { return }
            sheet = .app(key, snapshot.appName)
        case .widgets:
            guard let connection = widgetConnection(snapshot) else { return }
            stage.widgetOverlayHostKey = connection.hostKey
        case .chooseWidgets:
            guard let connection = widgetConnection(snapshot) else { return }
            sheet = .widgets(connection.hostKey)
        case .minimizeRemote: if !surface.remoteWindow.isDisplay, surface.parentStreamID == nil { surface.minimizeOnRemote() }
        case .closeRemote: if !surface.remoteWindow.isDisplay { surface.closeOnRemote() }
        case .touchOneFinger, .touchTrackpad, .touchDefault:
            guard let key = snapshot.appKey else { return }
            let mode: TouchMode? = switch action { case .touchOneFinger: .oneFingerScroll; case .touchTrackpad: .trackpad; default: nil }
            settings.keyPaletteLibrary.setTouchMode(mode, forApp: key, appName: snapshot.appName)
        case .row(.screenKeyboardAutomatic): settings.screenKeyboardLayout = .automatic
        case .row(.screenKeyboardJIS): settings.screenKeyboardLayout = .jis
        case .row(.screenKeyboardANSI): settings.screenKeyboardLayout = .ansi
        case .row(.screenKeyboardISO): settings.screenKeyboardLayout = .iso
        case .row(.screenKeyboardMac): settings.screenKeyboardStyle = .mac
        case .row(.screenKeyboardWindows): settings.screenKeyboardStyle = .windows
        case .row(.floatKeyPalette):
            guard let key = snapshot.appKey else { return }
            let isFloating = !library.isFloating(forApp: key)
            if let live { live.setFloating(isFloating) } else { settings.keyPaletteLibrary.setFloating(isFloating, forApp: key, appName: snapshot.appName) }
        case .preset(let id):
            guard let key = snapshot.appKey, let presetID = UUID(uuidString: id) else { return }
            settings.keyPaletteLibrary.assign(presetID, toApp: key, appName: snapshot.appName)
        case .row(.showOnScreenGamepad):
            guard let key = snapshot.appKey else { return }
            if key == stage.keyPalette.appKey {
                stage.press(stage.isControlsOnly && stage.deckPanel == .gamepad ? .keyboardTrackpad : .gamepad)
                return
            }
            settings.keyPaletteLibrary.setShowsVirtualGamepad(!library.showsVirtualGamepad(forApp: key), forApp: key, appName: snapshot.appName)
        case .row(.sendAsController):
            guard let key = snapshot.appKey, let live, live.canSendAsController() else { return }
            live.setSendsAsController(!library.sendsControllerDirectly(forApp: key))
        case .profile(let id):
            guard let key = snapshot.appKey, let profileID = UUID(uuidString: id) else { return }
            if let live { live.chooseGamepadProfile(profileID) } else { settings.keyPaletteLibrary.assignGamepadProfile(profileID, toApp: key, appName: snapshot.appName) }
        default: break
        }
    }

    func nativeElements(_ entries: [StageMenuEntry], snapshot: Snapshot) -> [UIMenuElement] {
        if nativeSnapshots[snapshot.id] == nil {
            nativeSnapshots[snapshot.id] = snapshot
            nativeSnapshotOrder.append(snapshot.id)
            if nativeSnapshotOrder.count > 16 { nativeSnapshots.removeValue(forKey: nativeSnapshotOrder.removeFirst()) }
        }
        var groups: [[UIMenuElement]] = [[]], headings = [""]
        for entry in entries {
            if entry.isSeparator { groups.append([]); headings.append(entry.title); continue }
            if let children = entry.children {
                // UIKit cannot disable a submenu; use a disabled item, as for remote menus.
                if entry.isEnabled {
                    groups[groups.count - 1].append(UIMenu(title: entry.title, image: UIImage(systemName: entry.image), children: nativeElements(children, snapshot: snapshot)))
                } else {
                    groups[groups.count - 1].append(UIAction(title: entry.title, image: UIImage(systemName: entry.image), attributes: .disabled) { _ in })
                }
            } else if let action = entry.action {
                let command = UICommand(title: entry.title, image: UIImage(systemName: entry.image), action: #selector(AppDelegate.chooseClientMenuItem(_:)), propertyList: ["action": action.key, "snapshot": snapshot.id])
                var attributes: UIMenuElement.Attributes = []
                if !entry.isEnabled { attributes.insert(.disabled) }
                if entry.isDestructive { attributes.insert(.destructive) }
                command.attributes = attributes
                command.state = entry.isChecked ? .on : .off
                groups[groups.count - 1].append(command)
            }
        }
        return zip(headings, groups).filter { !$0.1.isEmpty }.map { UIMenu(title: $0.0, options: .displayInline, children: $0.1) }
    }
    func perform(_ command: UICommand) {
        guard let value = command.propertyList as? [String: String], let raw = value["action"],
              let action = StageMenuAction(key: raw), let id = value["snapshot"],
              let snapshot = nativeSnapshots[id] else { return }
        perform(action, in: snapshot)
    }

    func validate(_ command: UICommand) {
        guard let value = command.propertyList as? [String: String], let raw = value["action"],
              let id = value["snapshot"], let snapshot = nativeSnapshots[id] else {
            command.attributes.insert(.disabled)
            return
        }
        func find(_ entries: [StageMenuEntry]) -> StageMenuEntry? {
            for entry in entries {
                if entry.action?.key == raw { return entry }
                if let children = entry.children, let found = find(children) { return found }
            }
            return nil
        }
        guard let entry = find(entries(in: snapshot)) else { command.attributes.insert(.disabled); return }
        command.title = entry.title
        command.state = entry.isChecked ? .on : .off
        if entry.isEnabled { command.attributes.remove(.disabled) } else { command.attributes.insert(.disabled) }
    }
}

/// Rendering uses one level per recursive component, avoiding a recursive opaque SwiftUI view type.
struct StageMenuRows: View {
    let entries: [StageMenuEntry]
    let perform: (StageMenuAction) -> Void

    /// The rows from a separator with a title to the next one; the first has none.
    private var sections: [(heading: StageMenuEntry?, rows: [StageMenuEntry])] {
        entries.reduce(into: [(nil, [])]) { sections, entry in
            if entry.isSeparator, !entry.title.isEmpty { sections.append((entry, [])) } else { sections[sections.count - 1].rows.append(entry) }
        }
    }

    var body: some View {
        ForEach(sections, id: \.heading?.id) { section in
            if let heading = section.heading { Section(heading.title) { rows(section.rows) } } else { rows(section.rows) }
        }
    }

    private func rows(_ entries: [StageMenuEntry]) -> some View {
        ForEach(entries) { entry in
            if entry.isSeparator { Divider() }
            else if let children = entry.children {
                Menu {
                    StageMenuRows(entries: children, perform: perform)
                } label: { Label(entry.title, systemImage: entry.image) }
                .menuOrder(.fixed)
                .accessibilityIdentifier("StageMenu." + entry.id)
                .disabled(!entry.isEnabled)
            } else if let action = entry.action {
                Button(role: entry.isDestructive ? .destructive : nil) { perform(action) } label: {
                    if entry.isChecked { Label(entry.title, systemImage: "checkmark") }
                    else if !entry.image.isEmpty { Label(entry.title, systemImage: entry.image) }
                    else { Text(entry.title) }
                }
                .accessibilityIdentifier("StageMenu." + action.key)
                .disabled(!entry.isEnabled)
            }
        }
    }
}

#if DEBUG
extension StageMenuModel {
    /// An isolated demo regression through real UICommands, including a rebuild after focus changes.
    func runNativeCommandProbe() -> Bool {
        guard let first = stage.current,
              let second = stage.surfaces.first(where: { $0.remoteWindow.bundleID != first.remoteWindow.bundleID }) else { return false }
        let captured = snapshot()
        let definition = entries(in: captured)
        func commands(_ elements: [UIMenuElement]) -> [UICommand] {
            elements.flatMap { element in
                if let menu = element as? UIMenu { return commands(menu.children) }
                return (element as? UICommand).map { [$0] } ?? []
            }
        }
        let native = commands(nativeElements(definition, snapshot: captured))
        func leaves(_ entries: [StageMenuEntry]) -> [StageMenuEntry] {
            entries.flatMap { entry in entry.children.map(leaves) ?? (entry.action == nil ? [] : [entry]) }
        }
        let expected = leaves(definition)
        guard native.count == expected.count, zip(native, expected).allSatisfy({ command, entry in
            command.title == entry.title && command.state == (entry.isChecked ? .on : .off)
                && command.attributes.contains(.disabled) == !entry.isEnabled
                && command.attributes.contains(.destructive) == entry.isDestructive
        }) else { return false }
        guard native.first?.title == L10n.text("Stop Viewing Window"),
              let touch = native.first(where: { ($0.propertyList as? [String: String])?["action"] == StageMenuAction.touchTrackpad.key }),
              let resize = native.first(where: { ($0.propertyList as? [String: String])?["action"] == StageMenuAction.keepSize.key }),
              let firstKey = captured.appKey else { return false }
        guard let dialog = first.children.first else { return false }
        let previousCallback = stage.onClientMenusChanged
        var rebuilds = 0
        stage.onClientMenusChanged = { rebuilds += 1; previousCallback?() }
        defer { stage.onClientMenusChanged = previousCallback }
        stage.focus(first)
        stage.focus(dialog)
        guard rebuilds == 0, stage.keyPalette.appKey == firstKey else { return false }
        sheet = .app(firstKey, captured.appName)
        stage.show(second)
        guard sheet == nil else { return false }
        let rebuilt = snapshot()
        _ = nativeElements(entries(in: rebuilt), snapshot: rebuilt)
        perform(touch)
        let secondKey = stage.keyPalette.appKey ?? ""
        guard settings.keyPaletteLibrary.assignments[firstKey]?.touchMode == .trackpad,
              settings.keyPaletteLibrary.assignments[secondKey]?.touchMode == nil else { return false }
        second.sizeMode = .keep
        first.close()
        perform(resize)
        guard second.sizeMode == .keep else { return false }
        stage.isPresented = false
        validate(touch)
        let disabled = touch.attributes.contains(.disabled)
        stage.isPresented = true
        guard let display = stage.surfaces.first(where: { $0.remoteWindow.isDisplay }) else { return false }
        stage.show(display)
        let displayTarget = snapshot()
        let displayEntries = entries(in: displayTarget)
        guard displayTarget.appKey == KeyPaletteLibrary.displayAppKey,
              !leaves(displayEntries).contains(where: { $0.action == .keepSize || $0.action == .minimizeRemote || $0.action == .closeRemote }) else { return false }
        return disabled
    }
}
#endif
