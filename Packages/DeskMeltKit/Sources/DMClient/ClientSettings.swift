import DMInput
import DMProtocol
import Foundation
import Observation

/// How a remote window is shown on a device that shows one window at a time (iPad, iPhone).
public enum WindowSizeMode: String, Sendable, CaseIterable {
    /// The remote window is resized to the space it has here, so that it is shown at its own scale.
    case fit
    /// The remote window keeps its size; it is scaled down to fit and can be zoomed.
    case keep
}

/// Compatibility name for the shared app interaction setting.
public typealias TouchMode = DMInput.TouchMode

/// What the close button of a remote window does.
public enum CloseButtonAction: String, Sendable, CaseIterable {
    /// Only the window here closes; the remote window stays open.
    case stopViewing
    /// The window closes on the remote Mac (its app may ask to save first), and then here.
    case closeRemote
}

/// The local title bar of windows from servers that are not Macs, whose own title bar is part of the video (the Mac).
public enum WindowsTitleBar: String, Sendable, CaseIterable {
    /// A standard Mac title bar above the video, with the local close, minimize and zoom buttons.
    case mac
    /// No local title bar: only the remote window's own, whose buttons act on the remote window.
    case windowsOnly
}

/// The amount of information shown over each remote window.
public enum StatisticsStyle: String, Sendable, CaseIterable {
    case compact
    case detailed
}

/// The corner used for a remote window's statistics.
public enum OverlayCorner: String, Sendable, CaseIterable {
    case topLeading
    case topTrailing
    case bottomLeading
    case bottomTrailing

    public var isTop: Bool { self == .topLeading || self == .topTrailing }
    public var isLeading: Bool { self == .topLeading || self == .bottomLeading }
}

/// An optional inner border that distinguishes remote windows on the Mac.
public enum WindowBorder: String, Sendable, CaseIterable {
    case off
    case accent
    case server
}

// parity: P-settings-schema
/// The client's preferences, kept in the standard user defaults. The keys predate this type and stay the same,
/// so that settings made with earlier versions carry over.
@MainActor @Observable
public final class ClientSettings {
    public static let shared = ClientSettings()

    private enum Key {
        static let windowListSortOrder = "windowListSortOrder"
        static let appListSortOrder = "appListSortOrder"
        static let windowCardScale = "windowCardScale"
        static let audioMode = "audioMode"
        static let priority = "streamPriority"
        static let sharesClipboard = "shareClipboard"
        static let transfersFiles = "transferFiles"
        static let showsRemoteNotifications = "showRemoteNotifications"
        static let showsStatistics = "showStatistics"
        static let showsDiagnostics = "showDiagnostics"
        static let statisticsStyle = "statisticsStyle"
        static let statisticsCorner = "statisticsCorner"
        static let windowBorder = "windowBorder"
        static let showsRemoteAppsInDock = "showRemoteAppsInDock"
        static let windowSizeMode = "windowSizeMode"
        static let touchMode = "touchMode"
        static let trackpadEdgeScroll = "trackpadEdgeScroll"
        static let longPressDuration = "longPressDuration"
        static let stageSplitShare = "stageSplitShare"
        static let startsPictureInPictureOnLeave = "startsPictureInPictureOnLeave"
        static let screenKeyboardLayout = "screenKeyboardLayout"
        static let screenKeyboardStyle = "screenKeyboardStyle"
        static let keyboardLayout = "keyboardLayout"
        static let identifiedKeyboard = "identifiedKeyboard"
        static let closeButtonAction = "closeButtonAction"
        static let windowsTitleBar = "windowsTitleBar"
        static let usesLocalInputMethod = "usesLocalInputMethod"
        static let ghostedWindowOpacity = "ghostedWindowOpacity"
        static let windowShortcutsSentToRemote = "windowShortcutsSentToRemote"
        static let displayShortcutsSentToRemote = "displayShortcutsSentToRemote"
        static let rightCommandIsWindowsKey = "rightCommandIsWindowsKey"
        static let showsWelcomeOnLaunch = "showWelcomeOnLaunch"
        static let seenHints = "seenHints"
        // The key palette was called the key bar (I-30/I-32); its stored names stay, so saved presets carry over.
        static let keyPaletteLibrary = "keyBarLibrary"
        static let keyRemap = "keyRemapLibrary"
        static let floatingKeyPalettePosition = "floatingKeyBarPosition"
        static let isFloatingKeyPaletteCollapsed = "floatingKeyBarCollapsed"
    }

    @ObservationIgnored private let defaults: UserDefaults

    public let windowListHistory: WindowListHistoryStore
    public let appListHistory: AppListHistoryStore
    /// The desktop widgets chosen per server (G-102).
    public let widgetSelection: WidgetSelectionStore
    public var windowListSortOrder: WindowListSortOrder {
        didSet { defaults.set(windowListSortOrder.rawValue, forKey: Key.windowListSortOrder) }
    }
    public var appListSortOrder: AppListSortOrder {
        didSet { defaults.set(appListSortOrder.rawValue, forKey: Key.appListSortOrder) }
    }

    /// The main list's card width relative to its original size; shared by every server.
    public var windowCardScale: Double {
        didSet {
            let value = Self.clampedWindowCardScale(windowCardScale)
            if value != windowCardScale { windowCardScale = value }
            defaults.set(value, forKey: Key.windowCardScale)
        }
    }
    public static let windowCardScaleRange: ClosedRange<Double> = 0.5...2.0

    private static func clampedWindowCardScale(_ value: Double) -> Double {
        value.isFinite ? min(max(value, windowCardScaleRange.lowerBound), windowCardScaleRange.upperBound) : 1
    }

    /// Which sound of the remote Mac plays here.
    public var audioMode: AudioMode {
        didSet { defaults.set(audioMode.rawValue, forKey: Key.audioMode) }
    }
    /// What the server gives up when a large window is more than it can encode smoothly.
    public var priority: StreamPriority {
        didSet { defaults.set(priority.rawValue, forKey: Key.priority) }
    }
    public var sharesClipboard: Bool {
        didSet { defaults.set(sharesClipboard, forKey: Key.sharesClipboard) }
    }
    /// Files dropped on remote windows are sent to the server, and files dragged out of them are received.
    public var transfersFiles: Bool {
        didSet { defaults.set(transfersFiles, forKey: Key.transfersFiles) }
    }
    /// Notifications that appear on a server are shown here, and a click opens the app that sent them.
    public var showsRemoteNotifications: Bool {
        didSet { defaults.set(showsRemoteNotifications, forKey: Key.showsRemoteNotifications) }
    }
    /// The statistics overlay of remote windows (⌃⌥⌘I).
    public var showsStatistics: Bool {
        didSet { defaults.set(showsStatistics, forKey: Key.showsStatistics) }
    }
    /// The diagnostics line of the overlay (dirty rectangles and capture geometry).
    public var showsDiagnostics: Bool {
        didSet { defaults.set(showsDiagnostics, forKey: Key.showsDiagnostics) }
    }

    public var statisticsStyle: StatisticsStyle {
        didSet { defaults.set(statisticsStyle.rawValue, forKey: Key.statisticsStyle) }
    }
    public var statisticsCorner: OverlayCorner {
        didSet { defaults.set(statisticsCorner.rawValue, forKey: Key.statisticsCorner) }
    }
    public var windowBorder: WindowBorder {
        didSet { defaults.set(windowBorder.rawValue, forKey: Key.windowBorder) }
    }

    /// Each remote app gets an icon of its own in the Dock and in the app switcher (the Mac's Dock proxies).
    public var showsRemoteAppsInDock: Bool {
        didSet { defaults.set(showsRemoteAppsInDock, forKey: Key.showsRemoteAppsInDock) }
    }

    /// How new remote windows are sized where one window is shown at a time.
    public var windowSizeMode: WindowSizeMode {
        didSet { defaults.set(windowSizeMode.rawValue, forKey: Key.windowSizeMode) }
    }
    public var touchMode: TouchMode {
        didSet { defaults.set(touchMode.rawValue, forKey: Key.touchMode) }
    }
    /// In the trackpad touch mode, a zoomed-in view scrolls by itself while the cursor is near the edge of the visible
    /// area (I-35).
    public var scrollsAtEdgesInTrackpadMode: Bool {
        didSet { defaults.set(scrollsAtEdgesInTrackpadMode, forKey: Key.trackpadEdgeScroll) }
    }

    /// How long a finger rests before it is a long press, in seconds (iPad, iPhone; I-36). The ring around the finger
    /// fills up in this time. Open windows follow a change at once.
    public var longPressDuration: Double {
        didSet {
            let clamped = Self.clampedLongPressDuration(longPressDuration)
            if clamped != longPressDuration { longPressDuration = clamped; return }
            defaults.set(longPressDuration, forKey: Key.longPressDuration)
        }
    }
    /// What the setting offers: shorter fires by mistake while a finger rests, longer is a wait.
    public static let longPressDurationRange: ClosedRange<Double> = 0.3...1.2
    public static let defaultLongPressDuration = 0.5

    /// Within the range and in whole tenths of a second (what the slider steps by); not a number is the default.
    public static func clampedLongPressDuration(_ value: Double) -> Double {
        guard value.isFinite else { return defaultLongPressDuration }
        let rounded = (value * 10).rounded() / 10
        return min(max(rounded, longPressDurationRange.lowerBound), longPressDurationRange.upperBound)
    }

    /// The upper half's share of a stage in two halves (`FoldLayout`), as the grip between them was left.
    public var stageSplitShare: Double {
        didSet { defaults.set(stageSplitShare, forKey: Key.stageSplitShare) }
    }

    /// Leaving the app with a window on the stage shows its picture over the other apps (iPad, iPhone; I-76).
    public var startsPictureInPictureOnLeave: Bool {
        didSet { defaults.set(startsPictureInPictureOnLeave, forKey: Key.startsPictureInPictureOnLeave) }
    }

    /// The keyboard drawn below the window: its layout (automatic: that of the attached keyboard, else by the device's language),
    /// and whether it has a Mac's keys or a PC's.
    public var screenKeyboardLayout: KeyboardLayout {
        didSet { defaults.set(screenKeyboardLayout.rawValue, forKey: Key.screenKeyboardLayout) }
    }
    public var screenKeyboardStyle: OnScreenKeyboardLayout.Style {
        didSet { defaults.set(screenKeyboardStyle.rawValue, forKey: Key.screenKeyboardStyle) }
    }

    /// What `hello` says about the right ⌘: the drawn keyboard's Win key is sent as it too.
    public var sendsRightCommandAsWindowsKey: Bool { rightCommandIsWindowsKey || screenKeyboardStyle == .windows }

    public var closeButtonAction: CloseButtonAction {
        didSet { defaults.set(closeButtonAction.rawValue, forKey: Key.closeButtonAction) }
    }

    /// For windows opened afterwards.
    public var windowsTitleBar: WindowsTitleBar {
        didSet { defaults.set(windowsTitleBar.rawValue, forKey: Key.windowsTitleBar) }
    }

    /// Whether new windows on the Mac start with typing through the local input method; each window can still be
    /// changed from the Remote menu. (Keeping a window on top and fading it while inactive are never a default.)
    public var usesLocalInputMethod: Bool {
        didSet { defaults.set(usesLocalInputMethod, forKey: Key.usesLocalInputMethod) }
    }

    /// How opaque a remote window stays while it is faded because another window is active (Mac: "Fade Window While
    /// Inactive"). Open windows follow a change at once (`ghostedWindowOpacityDidChange`).
    public var ghostedWindowOpacity: Double {
        didSet {
            let clamped = Self.clampedGhostedWindowOpacity(ghostedWindowOpacity)
            if clamped != ghostedWindowOpacity { ghostedWindowOpacity = clamped; return }
            defaults.set(ghostedWindowOpacity, forKey: Key.ghostedWindowOpacity)
            NotificationCenter.default.post(name: Self.ghostedWindowOpacityDidChange, object: self)
        }
    }
    /// What the slider offers: a window fainter than this is hard to read, and 1 would be no fading.
    public static let ghostedWindowOpacityRange: ClosedRange<Double> = 0.2...0.9
    public static let defaultGhostedWindowOpacity = 0.4
    /// Posted on the main actor after `ghostedWindowOpacity` changed.
    public nonisolated static let ghostedWindowOpacityDidChange = Notification.Name("DMClient.ghostedWindowOpacityDidChange")

    private static func clampedGhostedWindowOpacity(_ value: Double) -> Double {
        guard value.isFinite else { return defaultGhostedWindowOpacity }
        return min(max(value, ghostedWindowOpacityRange.lowerBound), ghostedWindowOpacityRange.upperBound)
    }

    /// The hardware keyboard's layout where the platform cannot tell (iPad, iPhone).
    public var keyboardLayout: KeyboardLayout {
        didSet { defaults.set(keyboardLayout.rawValue, forKey: Key.keyboardLayout) }
    }

    /// What "Identify Keyboard" found for the hardware keyboard (G-69), or that it was skipped; nil while it was never asked about.
    /// The iPad cannot tell keyboards apart, so there is one record. It counts while the layout is `automatic`; the record
    /// changing is posted (`identifiedKeyboardDidChange`) so that what the keys showed before is forgotten.
    public var identifiedKeyboard: KeyboardIdentificationRecord? {
        didSet {
            if let identifiedKeyboard {
                defaults.set(identifiedKeyboard.rawValue, forKey: Key.identifiedKeyboard)
            } else {
                defaults.removeObject(forKey: Key.identifiedKeyboard)
            }
            NotificationCenter.default.post(name: Self.identifiedKeyboardDidChange, object: self)
        }
    }
    /// Posted on the main actor after `identifiedKeyboard` changed.
    public nonisolated static let identifiedKeyboardDidChange = Notification.Name("DMClient.identifiedKeyboardDidChange")

    /// System shortcuts that go to the remote machine from a window (the Mac client). The others stay with this Mac.
    public var windowShortcutsSentToRemote: Set<SystemShortcut> {
        didSet { Self.store(windowShortcutsSentToRemote, forKey: Key.windowShortcutsSentToRemote, in: defaults) }
    }
    /// The same for a window that shows a whole display.
    public var displayShortcutsSentToRemote: Set<SystemShortcut> {
        didSet { Self.store(displayShortcutsSentToRemote, forKey: Key.displayShortcutsSentToRemote, in: defaults) }
    }

    /// The right ⌘ is the Windows key on Windows servers whose ⌘ is Ctrl. Sent with `hello`, so it applies from the
    /// next connection.
    public var rightCommandIsWindowsKey: Bool {
        didSet { defaults.set(rightCommandIsWindowsKey, forKey: Key.rightCommandIsWindowsKey) }
    }
    /// The welcome tutorial opens at launch until "Don't show this again" is checked (G-76).
    public var showsWelcomeOnLaunch: Bool {
        didSet { defaults.set(showsWelcomeOnLaunch, forKey: Key.showsWelcomeOnLaunch) }
    }
    /// The hints already shown once (`OnboardingHint` raw values); names of a newer build are kept.
    public var seenHints: [String] {
        didSet { defaults.set(seenHints, forKey: Key.seenHints) }
    }

    /// The key palette's presets of the user and which preset each remote app uses (iPad, iPhone).
    public var keyPaletteLibrary: KeyPaletteLibrary {
        didSet {
            if let data = try? JSONEncoder().encode(keyPaletteLibrary) { defaults.set(data, forKey: Key.keyPaletteLibrary) }
        }
    }

    /// The key remapping rules of this device (G-64 / I-44): which key is sent as which, for Mac servers and for Windows
    /// servers. Kept as JSON (`KeyRemapSet`, the format every client reads); a rule that cannot work is dropped when it is read.
    public var keyRemap: KeyRemapSet {
        didSet { defaults.set(keyRemap.json(), forKey: Key.keyRemap) }
    }

    /// Where the floating key palette was left: its center as fractions of the area it floats in (`FloatingKeyPalettePlacement`).
    public var floatingKeyPalettePosition: CGPoint {
        didSet { defaults.set([floatingKeyPalettePosition.x, floatingKeyPalettePosition.y].map(Double.init), forKey: Key.floatingKeyPalettePosition) }
    }
    /// Whether the floating key palette is folded into one small button.
    public var isFloatingKeyPaletteCollapsed: Bool {
        didSet { defaults.set(isFloatingKeyPaletteCollapsed, forKey: Key.isFloatingKeyPaletteCollapsed) }
    }

    private static func floatingKeyPalettePosition(in defaults: UserDefaults) -> CGPoint {
        guard let values = defaults.array(forKey: Key.floatingKeyPalettePosition) as? [Double], values.count == 2,
              values.allSatisfy({ $0.isFinite && (0...1).contains($0) }) else { return FloatingKeyPalettePlacement.defaultPosition }
        return CGPoint(x: values[0], y: values[1])
    }

    /// Where the shortcut goes, as the settings screen shows it. A shortcut sent from a window is sent from a display too
    /// (`init` makes the sets so), so the window set decides `always`.
    public func scope(of shortcut: SystemShortcut) -> ShortcutScope {
        if windowShortcutsSentToRemote.contains(shortcut) { return .always }
        return displayShortcutsSentToRemote.contains(shortcut) ? .entireScreen : .local
    }

    /// Writes both sets for one shortcut and leaves the others as they are.
    public func setScope(_ scope: ShortcutScope, for shortcut: SystemShortcut) {
        if scope == .always { windowShortcutsSentToRemote.insert(shortcut) } else { windowShortcutsSentToRemote.remove(shortcut) }
        if scope == .local { displayShortcutsSentToRemote.remove(shortcut) } else { displayShortcutsSentToRemote.insert(shortcut) }
    }

    /// Which key presses stay with this Mac while a remote window is key.
    public func keyForwardingPolicy(isDisplay: Bool) -> KeyForwardingPolicy {
        KeyForwardingPolicy(sentShortcuts: isDisplay ? displayShortcutsSentToRemote : windowShortcutsSentToRemote)
    }

    /// The input source switches the remote machine's input method, as it always did.
    private static let defaultSentShortcuts: Set<SystemShortcut> = [.inputSource]

    private static func store(_ shortcuts: Set<SystemShortcut>, forKey key: String, in defaults: UserDefaults) {
        defaults.set(shortcuts.map(\.rawValue).sorted(), forKey: key)
    }

    private static func shortcuts(forKey key: String, in defaults: UserDefaults) -> Set<SystemShortcut> {
        guard let names = defaults.stringArray(forKey: key) else { return defaultSentShortcuts }
        return Set(names.compactMap(SystemShortcut.init(rawValue:)))
    }

    /// Defaults that depend on the device, registered before `shared` is first used.
    public static func registerDefaults(windowSizeMode: WindowSizeMode, usesLocalInputMethod: Bool? = nil, defaults: UserDefaults = .standard) {
        defaults.register(defaults: deviceDefaults(windowSizeMode: windowSizeMode, usesLocalInputMethod: usesLocalInputMethod))
    }

    /// The defaults of a Mac or an iPad, when nothing is registered or stored.
    static let fallbackWindowSizeMode = WindowSizeMode.fit
    static let fallbackUsesLocalInputMethod = false

    /// The defaults a device registers before `shared` is first used: an iPhone's screen is too small for most windows
    /// (they are scaled down instead of resized) and it has no hardware keyboard to speak of (it types with the device's
    /// own input method). A Mac or an iPad registers nothing. The iOS app and `SettingsSchemaTests` both use this
    /// (review R7, 2026-11-30).
    public static func registerDeviceDefaults(isPhone: Bool, defaults: UserDefaults = .standard) {
        defaults.register(defaults: deviceDefaults(isPhone: isPhone))
    }

    /// What `registerDeviceDefaults` registers, under the stored names (the registration domain is shared by the whole
    /// process, so tests read this instead of registering).
    public static func deviceDefaults(isPhone: Bool) -> [String: Any] {
        isPhone ? deviceDefaults(windowSizeMode: .keep, usesLocalInputMethod: true) : [:]
    }

    /// What `registerDefaults` registers, under the stored names.
    public static func deviceDefaults(windowSizeMode: WindowSizeMode, usesLocalInputMethod: Bool? = nil) -> [String: Any] {
        var registered: [String: Any] = [Key.windowSizeMode: windowSizeMode.rawValue]
        // An iPhone has no hardware keyboard to speak of: it types with the device's own input method from the start.
        if let usesLocalInputMethod { registered[Key.usesLocalInputMethod] = usesLocalInputMethod }
        return registered
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        windowListHistory = WindowListHistoryStore(defaults: defaults)
        windowListSortOrder = defaults.string(forKey: Key.windowListSortOrder).flatMap(WindowListSortOrder.init(rawValue:)) ?? .appName
        appListHistory = AppListHistoryStore(defaults: defaults)
        widgetSelection = WidgetSelectionStore(defaults: defaults)
        appListSortOrder = defaults.string(forKey: Key.appListSortOrder).flatMap(AppListSortOrder.init(rawValue:)) ?? .registered
        windowCardScale = Self.clampedWindowCardScale(defaults.object(forKey: Key.windowCardScale) as? Double ?? 1)
        audioMode = defaults.string(forKey: Key.audioMode).flatMap(AudioMode.init(rawValue:)) ?? .viewedApps
        priority = defaults.string(forKey: Key.priority).flatMap(StreamPriority.init(rawValue:)) ?? .smoothness
        sharesClipboard = defaults.object(forKey: Key.sharesClipboard) as? Bool ?? true
        transfersFiles = defaults.object(forKey: Key.transfersFiles) as? Bool ?? true
        showsRemoteNotifications = defaults.object(forKey: Key.showsRemoteNotifications) as? Bool ?? true
        showsStatistics = defaults.object(forKey: Key.showsStatistics) as? Bool ?? true
        showsDiagnostics = defaults.object(forKey: Key.showsDiagnostics) as? Bool ?? false
        statisticsStyle = defaults.string(forKey: Key.statisticsStyle).flatMap(StatisticsStyle.init(rawValue:)) ?? .compact
        statisticsCorner = defaults.string(forKey: Key.statisticsCorner).flatMap(OverlayCorner.init(rawValue:)) ?? .bottomLeading
        windowBorder = defaults.string(forKey: Key.windowBorder).flatMap(WindowBorder.init(rawValue:)) ?? .off
        showsRemoteAppsInDock = defaults.object(forKey: Key.showsRemoteAppsInDock) as? Bool ?? true
        windowSizeMode = defaults.string(forKey: Key.windowSizeMode).flatMap(WindowSizeMode.init(rawValue:)) ?? Self.fallbackWindowSizeMode
        touchMode = defaults.string(forKey: Key.touchMode).flatMap(TouchMode.init(storedValue:)) ?? .oneFingerScroll
        scrollsAtEdgesInTrackpadMode = defaults.object(forKey: Key.trackpadEdgeScroll) as? Bool ?? true
        longPressDuration = Self.clampedLongPressDuration(
            defaults.object(forKey: Key.longPressDuration) as? Double ?? Self.defaultLongPressDuration)
        stageSplitShare = Double(FoldLayout.clampedShare(
            CGFloat(defaults.object(forKey: Key.stageSplitShare) as? Double ?? Double(FoldLayout.defaultShare))))
        startsPictureInPictureOnLeave = defaults.object(forKey: Key.startsPictureInPictureOnLeave) as? Bool ?? false
        screenKeyboardLayout = defaults.string(forKey: Key.screenKeyboardLayout).flatMap(KeyboardLayout.init(rawValue:)) ?? .automatic
        screenKeyboardStyle = defaults.string(forKey: Key.screenKeyboardStyle).flatMap(OnScreenKeyboardLayout.Style.init(rawValue:)) ?? .mac
        keyboardLayout = defaults.string(forKey: Key.keyboardLayout).flatMap(KeyboardLayout.init(rawValue:)) ?? .automatic
        identifiedKeyboard = defaults.string(forKey: Key.identifiedKeyboard).flatMap(KeyboardIdentificationRecord.init(rawValue:))
        closeButtonAction = defaults.string(forKey: Key.closeButtonAction).flatMap(CloseButtonAction.init(rawValue:)) ?? .stopViewing
        windowsTitleBar = defaults.string(forKey: Key.windowsTitleBar).flatMap(WindowsTitleBar.init(rawValue:)) ?? .mac
        usesLocalInputMethod = defaults.object(forKey: Key.usesLocalInputMethod) as? Bool ?? Self.fallbackUsesLocalInputMethod
        ghostedWindowOpacity = Self.clampedGhostedWindowOpacity(
            defaults.object(forKey: Key.ghostedWindowOpacity) as? Double ?? Self.defaultGhostedWindowOpacity)
        // A shortcut sent from a window only (the old "Window" switch alone) is sent from a display too: the settings
        // screen has no such state (G-66). Only the value in memory changes; the stored sets are rewritten with the next change.
        let windowShortcuts = Self.shortcuts(forKey: Key.windowShortcutsSentToRemote, in: defaults)
        windowShortcutsSentToRemote = windowShortcuts
        displayShortcutsSentToRemote = Self.shortcuts(forKey: Key.displayShortcutsSentToRemote, in: defaults).union(windowShortcuts)
        rightCommandIsWindowsKey = defaults.object(forKey: Key.rightCommandIsWindowsKey) as? Bool ?? false
        showsWelcomeOnLaunch = defaults.object(forKey: Key.showsWelcomeOnLaunch) as? Bool ?? true
        seenHints = defaults.stringArray(forKey: Key.seenHints) ?? []
        // What cannot be read is the empty library: the built-in presets, nothing assigned.
        keyRemap = defaults.string(forKey: Key.keyRemap).map { KeyRemapSet(json: $0) } ?? KeyRemapSet()
        keyPaletteLibrary = defaults.data(forKey: Key.keyPaletteLibrary).flatMap { try? JSONDecoder().decode(KeyPaletteLibrary.self, from: $0) }
            ?? KeyPaletteLibrary()
        floatingKeyPalettePosition = Self.floatingKeyPalettePosition(in: defaults)
        isFloatingKeyPaletteCollapsed = defaults.object(forKey: Key.isFloatingKeyPaletteCollapsed) as? Bool ?? false
    }
}
