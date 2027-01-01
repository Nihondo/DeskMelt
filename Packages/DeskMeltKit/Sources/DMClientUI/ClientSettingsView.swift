import DMClient
import DMInput
import DMLocalization
import DMProtocol
import DMSettingsPictures
import DMTheme
import DMVideo
import SwiftUI
#if canImport(AppKit) && !targetEnvironment(macCatalyst)
import AppKit
#endif

/// The client's settings: a sidebar of pages on the Mac (the Settings window), a list on iPad. The platform adds its own
/// permissions section through `permissions`.
public struct ClientSettingsView<Permissions: View>: View {
    private let manager: ConnectionManager
    private let permissions: Permissions
    private let mcpActions: MCPSettingsActions?
    private let tailscaleStatus: (@Sendable () async -> TailscaleProbeStatus)?
    private let updates: AnyView?

    /// `mcp` is given by the Mac app, which embeds the MCP server; the page appears only then.
    /// `tailscaleStatus` is given by the Mac app, which queries the Tailscale CLI for peer discovery.
    /// `updates` is the Mac app's page about its own updates; the App Store updates the iPad's.
    public init(manager: ConnectionManager, mcp: MCPSettingsActions? = nil,
                tailscaleStatus: (@Sendable () async -> TailscaleProbeStatus)? = nil,
                updates: AnyView? = nil,
                @ViewBuilder permissions: () -> Permissions) {
        self.manager = manager
        self.mcpActions = mcp
        self.tailscaleStatus = tailscaleStatus
        self.updates = updates
        self.permissions = permissions()
    }

    #if os(macOS)
    private enum Page: String, SidebarSettingsPage {
        case general, keyboard, gameController, display, statistics, servers, mcp, permissions, updates, about

        var id: String { rawValue }

        var title: String {
            switch self {
            case .general: L10n.text("General")
            case .keyboard: L10n.text("Keyboard")
            case .gameController: L10n.text("Game Controller")
            case .display: L10n.text("Display")
            case .statistics: L10n.text("Statistics")
            case .servers: L10n.text("Servers")
            case .mcp: L10n.text("MCP")
            case .permissions: L10n.text("Permissions")
            case .updates: L10n.text("Updates")
            case .about: L10n.text("About")
            }
        }

        var systemImage: String {
            switch self {
            case .general: "gearshape"
            case .keyboard: "keyboard"
            case .gameController: "gamecontroller"
            case .display: "macwindow"
            case .statistics: "chart.bar"
            case .servers: "server.rack"
            case .mcp: "terminal"
            case .permissions: "hand.raised"
            case .updates: "arrow.triangle.2.circlepath"
            case .about: "info.circle"
            }
        }
    }

    private var mcpHelper: MCPHelper? {
        mcpActions == nil ? nil : MCPHelper.bundled()
    }

    private var pages: [Page] {
        [.general, .keyboard, .gameController, .display, .statistics, .servers] + (mcpHelper != nil ? [.mcp] : [])
            + (Permissions.self != EmptyView.self ? [.permissions] : []) + (updates != nil ? [.updates] : []) + [.about]
    }
    #endif

    public var body: some View {
        #if os(iOS)
        NavigationStack {
            List {
                NavigationLink { GeneralSettings(manager: manager).navigationTitle(L10n.text("General")) } label: {
                    Label(L10n.text("General"), systemImage: "gearshape")
                }
                NavigationLink { KeyboardSettings(manager: manager).navigationTitle(L10n.text("Keyboard")) } label: {
                    Label(L10n.text("Keyboard"), systemImage: "keyboard")
                }
                NavigationLink { TouchSettings(manager: manager).navigationTitle(L10n.text("Touch")) } label: {
                    Label(L10n.text("Touch"), systemImage: "hand.tap")
                }
                NavigationLink { GameControllerSettings(settings: manager.settings).navigationTitle(L10n.text("Game Controller")) } label: {
                    Label(L10n.text("Game Controller"), systemImage: "gamecontroller")
                }
                NavigationLink { AppSettingsList(settings: manager.settings).navigationTitle(L10n.text("App Settings")) } label: {
                    Label(L10n.text("App Settings"), systemImage: "square.grid.2x2")
                }
                NavigationLink { DisplaySettings(manager: manager).navigationTitle(L10n.text("Display")) } label: {
                    Label(L10n.text("Display"), systemImage: "rectangle.on.rectangle")
                }
                NavigationLink { StatisticsSettings(manager: manager).navigationTitle(L10n.text("Statistics")) } label: {
                    Label(L10n.text("Statistics"), systemImage: "chart.bar")
                }
                NavigationLink { ServerSettingsList(manager: manager).navigationTitle(L10n.text("Servers")) } label: {
                    Label(L10n.text("Servers"), systemImage: "server.rack")
                }
                if Permissions.self != EmptyView.self {
                    NavigationLink { Form { permissions }.navigationTitle(L10n.text("Permissions")) } label: {
                        Label(L10n.text("Permissions"), systemImage: "hand.raised")
                    }
                }
                NavigationLink { AboutSettings(tailscaleStatus: tailscaleStatus).navigationTitle(L10n.text("About")) } label: {
                    Label(L10n.text("About"), systemImage: "info.circle")
                }
            }
            .navigationTitle(L10n.text("Settings"))
        }
        #else
        SidebarSettings(pages: pages) { page in
            switch page {
            case .general: GeneralSettings(manager: manager)
            case .keyboard: KeyboardSettings(manager: manager)
            case .gameController: GameControllerSettings(settings: manager.settings)
            case .display: DisplaySettings(manager: manager)
            case .statistics: StatisticsSettings(manager: manager)
            case .servers: ServerSettingsList(manager: manager)
            case .mcp:
                if let helper = mcpHelper, let mcpActions { MCPSettingsView(helper: helper, actions: mcpActions) }
            case .permissions: Form { permissions }.formStyle(.grouped)
            case .updates: updates
            case .about: AboutSettings(tailscaleStatus: tailscaleStatus)
            }
        }
        #endif
    }
}

extension ClientSettingsView where Permissions == EmptyView {
    public init(manager: ConnectionManager, mcp: MCPSettingsActions? = nil,
                tailscaleStatus: (@Sendable () async -> TailscaleProbeStatus)? = nil) {
        self.init(manager: manager, mcp: mcp, tailscaleStatus: tailscaleStatus) { EmptyView() }
    }
}

private struct GeneralSettings: View {
    let manager: ConnectionManager
    @Environment(\.showWelcome) private var showWelcome

    var body: some View {
        @Bindable var settings = manager.settings
        Form {
            Section {
                ThumbnailChoicePicker(title: L10n.text("Sound"), options: [
                    .init(value: AudioMode.off, title: L10n.text("No Sound"), thumbnail: .soundOff),
                    .init(value: AudioMode.viewedApps, title: L10n.text("Apps of Open Windows"), thumbnail: .soundViewedApps),
                    .init(value: AudioMode.entireMac, title: L10n.text("Entire Remote Machine"), thumbnail: .soundEntireMachine),
                ], selection: Binding(get: { settings.audioMode }, set: { manager.setAudioMode($0) }), identifierPrefix: "Sound")
            } footer: {
                Text(L10n.text("macOS separates sound by app, not by window: all windows of an app you have open are heard."))
            }
            Section {
                Toggle(L10n.text("Share Clipboard"), isOn: $settings.sharesClipboard)
            } footer: {
                Text(L10n.text("Text, rich text and images. Items that password managers mark as private are never shared."))
            }
            Section {
                Toggle(L10n.text("Transfer Files"), isOn: $settings.transfersFiles)
            } footer: {
                #if os(macOS)
                Text(L10n.text("Drop files on a remote window to send them, and drag files out of it. Files the app there does not take are saved in the remote machine's save folder."))
                #else
                Text(L10n.text("Drop files on a remote window to send them to the remote machine. If the app there takes none, they are saved in its Downloads folder."))
                #endif
            }
            Section {
                Toggle(L10n.text("Show Remote Notifications"),
                       isOn: Binding(get: { settings.showsRemoteNotifications }, set: { manager.setShowsRemoteNotifications($0) }))
            } footer: {
                Text(L10n.text("Notifications that appear on a remote machine are shown here. Click one to open the app that sent it."))
            }
            Section {
                ThumbnailChoicePicker(title: L10n.text("Close Button"), options: [
                    .init(value: CloseButtonAction.stopViewing, title: L10n.text("Stop Viewing"), thumbnail: .closeStopViewing),
                    .init(value: CloseButtonAction.closeRemote, title: L10n.text("Close on Remote Machine"), thumbnail: .closeOnRemote),
                ], selection: $settings.closeButtonAction, identifierPrefix: "CloseButton")
            } footer: {
                Text(L10n.text("Stop Viewing leaves the window open on the remote machine."))
            }
            Section {
                ThumbnailChoicePicker(title: L10n.text("Video Quality"), options: [
                    .init(value: StreamPriority.smoothness, title: L10n.text("Standard"), thumbnail: .qualityStandard),
                    .init(value: StreamPriority.sharpness, title: L10n.text("High"), thumbnail: .qualityHigh),
                    .init(value: StreamPriority.lowQuality, title: L10n.text("Low"), thumbnail: .qualityLow),
                ], selection: Binding(get: { settings.priority }, set: { manager.setPriority($0) }), identifierPrefix: "VideoQuality")
            } footer: {
                Text(L10n.text("Standard lowers the resolution of large windows when the server is busy; High keeps it. Low always uses 1x and half the data: faster on slow networks."))
            }
            Section {
                Toggle(L10n.text("Show Tutorial at Launch"), isOn: $settings.showsWelcomeOnLaunch)
                    .accessibilityIdentifier("ShowTutorialAtLaunch")
                if let showWelcome {
                    Button(L10n.text("Show Tutorial…"), action: showWelcome)
                        .accessibilityIdentifier("ShowTutorial")
                }
                Button(L10n.text("Show Hints Again")) { settings.seenHints = [] }
                    .disabled(settings.seenHints.isEmpty)
                    .accessibilityIdentifier("ShowHintsAgain")
            } footer: {
                Text(L10n.text("Hints explain a screen the first time it appears."))
            }
        }
        .formStyle(.grouped)
    }
}

#if os(iOS)
/// The kind of the keyboard drawn below the window: its layout and whose keys it has. In the settings and in the stage's menu.
public struct ScreenKeyboardPickers: View {
    let settings: ClientSettings

    public init(settings: ClientSettings) { self.settings = settings }

    public var body: some View {
        Picker(L10n.text("Keyboard Layout"), selection: Binding(get: { settings.screenKeyboardLayout }, set: { settings.screenKeyboardLayout = $0 })) {
            ForEach(KeyboardLayout.allCases, id: \.self) { Text($0.displayName).tag($0) }
        }
        .accessibilityIdentifier("ScreenKeyboardLayout")
        Picker(L10n.text("Key Arrangement"), selection: Binding(get: { settings.screenKeyboardStyle }, set: { settings.screenKeyboardStyle = $0 })) {
            // Names of products, not looked up: "Windows" is the word for windows in the catalogs.
            Text(verbatim: "Mac").tag(OnScreenKeyboardLayout.Style.mac)
            Text(verbatim: "Windows").tag(OnScreenKeyboardLayout.Style.windows)
        }
        .accessibilityIdentifier("ScreenKeyboardStyle")
    }
}
#endif

/// The right ⌘ as the Windows key on Windows servers (Mac and iPad keyboards).
private struct RightCommandToggle: View {
    let settings: ClientSettings

    var body: some View {
        Toggle(L10n.text("Right ⌘ Is the Windows Key"), isOn: Binding(get: { settings.rightCommandIsWindowsKey },
                                                                      set: { settings.rightCommandIsWindowsKey = $0 }))
        CommandKeysFigure(isRightCommandWindowsKey: settings.rightCommandIsWindowsKey)
    }
}

/// The keyboard: how text is typed (the local input method, the layout of the attached keyboard on an iPad), the keys
/// (key mapping, the right ⌘) and, on the Mac, where each system shortcut goes (G-66: one choice for a window and an
/// entire screen together).
private struct KeyboardSettings: View {
    let manager: ConnectionManager
    /// The Mac's Settings window has no navigation stack for a page to push onto: Key Mapping opens in a sheet.
    @State private var isKeyMappingShown = false

    var body: some View {
        let settings = manager.settings
        Form {
            #if os(macOS)
            Section {
                Toggle(L10n.text("Use This Mac's Input Method"), isOn: Binding(get: { settings.usesLocalInputMethod },
                                                                          set: { settings.usesLocalInputMethod = $0 }))
            } header: {
                Text(L10n.text("Input"))
            } footer: {
                Text(L10n.text("New windows type with this Mac's input method (live conversion, user dictionary, dictation) instead of the remote machine's, from the next window you open. Each window can be changed from DeskMelt (⌃⌥⌘J)."))
            }
            #else
            Section {
                Toggle(L10n.text("Use This Device's Input Method"), isOn: Binding(get: { settings.usesLocalInputMethod },
                                                                                 set: { settings.usesLocalInputMethod = $0 }))
            } header: {
                Text(L10n.text("Input"))
            } footer: {
                Text(L10n.text("A keyboard attached to this device types with this device's input method (live conversion, user dictionary) instead of the remote machine's, from the next time DeskMelt starts. The keyboard button of the window's bar changes it for now."))
            }
            Section {
                // Thumbnails of the four layouts (graphical settings): the choices are the same as the pop-up menu's.
                VStack(alignment: .leading, spacing: 10) {
                    Text(L10n.text("Keyboard Layout"))
                    KeyboardLayoutPicker(selection: Binding(get: { settings.keyboardLayout }, set: { settings.keyboardLayout = $0 }))
                }
                .padding(.vertical, 4)
                // The iPad cannot tell keyboards apart: one result, for the keyboard attached now.
                LabeledContent(L10n.text("Connected Keyboard")) {
                    Text(settings.identifiedKeyboard?.displayName ?? L10n.text("Not Identified"))
                }
                NavigationLink(L10n.text("Identify Keyboard…")) {
                    KeyboardIdentificationView(trigger: .manual) { record in
                        // Closing the page without a result leaves what was found.
                        if let record { settings.identifiedKeyboard = record }
                    }
                }
                // What was found, or that it was skipped, can be forgotten (G-98): the keyboard's next key asks again.
                if settings.identifiedKeyboard != nil {
                    Button(L10n.text("Forget Result"), role: .destructive) { settings.identifiedKeyboard = nil }
                }
            } header: {
                Text(L10n.text("Keyboard"))
            } footer: {
                Text(L10n.text("The layout of the keyboard attached to this device, so that the remote machine types the keys printed on it. Automatic recognises a Japanese keyboard by a key only it has, and otherwise uses the layout found by Identify Keyboard or the one the first symbol keys point to. A change applies from the next key."))
            }
            #endif
            Section {
                #if os(macOS)
                LabeledContent(L10n.text("Key Mapping")) {
                    Button(L10n.text("Edit…")) { isKeyMappingShown = true }
                }
                #else
                NavigationLink {
                    KeyRemapSettingsView(settings: settings)
                } label: {
                    Text(L10n.text("Key Mapping"))
                }
                #endif
                RightCommandToggle(settings: settings)
            } header: {
                Text(L10n.text("Keys"))
            } footer: {
                Text(L10n.text("When a Windows server's ⌘ is Ctrl, only the right ⌘ becomes the Windows key. This takes effect when you connect."))
            }
            #if os(macOS)
            Section {
                // Where the shortcut goes with a remote window (left of each picture) and an entire screen (right).
                ThumbnailLegend(entries: [
                    .init(title: L10n.text("This Mac"), thumbnail: .scopeLocal),
                    .init(title: L10n.text("Remote in Entire Screens"), thumbnail: .scopeEntireScreen),
                    .init(title: L10n.text("Always Remote"), thumbnail: .scopeAlways),
                ])
                scopePicker(.inputSource)
                scopePicker(.appSwitcher)
                scopePicker(.spotlight)
                scopePicker(.missionControl)
                scopePicker(.screenshot)
            } header: {
                Text(L10n.text("Shortcuts"))
            } footer: {
                Text(L10n.text("Shortcuts set to Remote go to the remote machine instead of working on this Mac. Every other key goes to the remote machine unless this Mac uses it as a shortcut. Shortcuts with ⌃⌥⌘ always stay with DeskMelt."))
            }
            #endif
        }
        #if os(macOS)
        .sheet(isPresented: $isKeyMappingShown) {
            NavigationStack {
                KeyRemapSettingsView(settings: settings)
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L10n.text("Done")) { isKeyMappingShown = false } } }
            }
            .frame(minWidth: 480, minHeight: 520)
        }
        #endif
        .formStyle(.grouped)
    }

    #if os(macOS)
    /// Where one system shortcut goes. Written as the two sets `ClientSettings` keeps (`setScope`).
    private func scopePicker(_ shortcut: SystemShortcut) -> some View {
        let settings = manager.settings
        return Picker(selection: Binding(get: { settings.scope(of: shortcut) },
                                         set: { settings.setScope($0, for: shortcut) })) {
            Text(L10n.text("This Mac")).tag(ShortcutScope.local)
            Text(L10n.text("Remote in Entire Screens")).tag(ShortcutScope.entireScreen)
            Text(L10n.text("Always Remote")).tag(ShortcutScope.always)
        } label: {
            ShortcutLabel(shortcut: shortcut, title: shortcut.title)
        }
    }
    #endif
}

/// The statistics overlay on its own page (the Display page had them first and they stood out): whether it is shown, how much it
/// shows, where it sits and the diagnostics.
private struct StatisticsSettings: View {
    let manager: ConnectionManager

    var body: some View {
        let settings = manager.settings
        Form {
            Section {
                Toggle(L10n.text("Show Statistics Overlay"), isOn: Binding(get: { settings.showsStatistics }, set: { manager.setStatisticsVisible($0) }))
                ThumbnailChoicePicker(title: L10n.text("Detail"), options: [
                    .init(value: StatisticsStyle.compact, title: L10n.text("Compact"), thumbnail: .statisticsCompact),
                    .init(value: StatisticsStyle.detailed, title: L10n.text("Detailed"), thumbnail: .statisticsDetailed),
                ], selection: Binding(get: { settings.statisticsStyle }, set: { manager.setStatisticsStyle($0) }), identifierPrefix: "StatisticsStyle")
                ThumbnailChoicePicker(title: L10n.text("Position"), options: [
                    .init(value: OverlayCorner.topLeading, title: L10n.text("Top Left"), thumbnail: .cornerTopLeading),
                    .init(value: OverlayCorner.topTrailing, title: L10n.text("Top Right"), thumbnail: .cornerTopTrailing),
                    .init(value: OverlayCorner.bottomLeading, title: L10n.text("Bottom Left"), thumbnail: .cornerBottomLeading),
                    .init(value: OverlayCorner.bottomTrailing, title: L10n.text("Bottom Right"), thumbnail: .cornerBottomTrailing),
                ], selection: Binding(get: { settings.statisticsCorner }, set: { manager.setStatisticsCorner($0) }), identifierPrefix: "StatisticsCorner")
                Toggle(L10n.text("Show Diagnostics"), isOn: Binding(get: { settings.showsDiagnostics }, set: { manager.setDiagnosticsVisible($0) }))
                    .disabled(!settings.showsStatistics || settings.statisticsStyle != .detailed)
            } footer: {
                Text(L10n.text("Compact shows frame rate and latency (⌃⌥⌘I). Detailed adds bandwidth, sound and server statistics. Diagnostics add capture details for troubleshooting."))
            }
        }
        .formStyle(.grouped)
    }
}

#if os(macOS)
/// The label of a shortcut row: its keys as key caps, then what it does (the part of the title after "Keys: ").
private struct ShortcutLabel: View {
    let shortcut: SystemShortcut
    let title: String

    var body: some View {
        let description = title.split(separator: ": ", maxSplits: 1).dropFirst().first.map(String.init) ?? title
        HStack(spacing: 6) {
            ForEach(Array(shortcut.keyCaps.enumerated()), id: \.offset) { _, caps in
                HStack(spacing: 2) {
                    ForEach(Array(caps.enumerated()), id: \.offset) { _, cap in
                        KeyCapView(title: cap, width: nil, isCompact: true)
                    }
                }
            }
            Text(description)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
    }
}

private extension SystemShortcut {
    var title: String {
        switch self {
        case .inputSource: L10n.text("⌃Space: Switch Input Sources")
        case .appSwitcher: L10n.text("⌘Tab: Switch Apps")
        case .spotlight: L10n.text("⌘Space: Spotlight")
        case .missionControl: L10n.text("⌃ Arrow Keys and ⌃1–9: Mission Control and Spaces")
        case .screenshot: L10n.text("⌘⇧3, ⌘⇧4, ⌘⇧5: Screenshots")
        }
    }
}
#endif

private struct DisplaySettings: View {
    let manager: ConnectionManager

    var body: some View {
        let settings = manager.settings
        Form {
            #if os(macOS)
            Section {
                ThumbnailChoicePicker(title: L10n.text("Window Border"), options: [
                    .init(value: WindowBorder.off, title: L10n.text("Off"), thumbnail: .borderOff),
                    .init(value: WindowBorder.accent, title: L10n.text("Accent Color"), thumbnail: .borderAccent),
                    .init(value: WindowBorder.server, title: L10n.text("Color per Server"), thumbnail: .borderServer),
                ], selection: Binding(get: { settings.windowBorder }, set: { manager.setWindowBorder($0) }), identifierPrefix: "WindowBorder")
            } footer: {
                Text(L10n.text("A thin inner border distinguishes remote windows. Color per Server matches the dot beside the server name."))
            }
            Section {
                LabeledContent(L10n.text("Faded Window Opacity")) {
                    HStack {
                        FadedWindowPreview(opacity: settings.ghostedWindowOpacity).frame(width: 64)
                        Slider(value: Binding(get: { settings.ghostedWindowOpacity }, set: { settings.ghostedWindowOpacity = $0 }),
                               in: ClientSettings.ghostedWindowOpacityRange, step: 0.05)
                            .frame(minWidth: 140)
                            .accessibilityLabel(L10n.text("Faded Window Opacity"))
                        Text(settings.ghostedWindowOpacity, format: .percent.precision(.fractionLength(0)))
                            .monospacedDigit()
                            .frame(width: 44, alignment: .trailing)
                    }
                }
            } footer: {
                Text(L10n.text("How visible a remote window stays while another window is active, when Fade Window While Inactive is on (DeskMelt). Open windows change at once."))
            }
            Section {
                ThumbnailChoicePicker(title: L10n.text("Windows Title Bar"), options: [
                    .init(value: WindowsTitleBar.mac, title: L10n.text("Mac Title Bar Above"), thumbnail: .titleBarMacAbove),
                    .init(value: WindowsTitleBar.windowsOnly, title: L10n.text("Windows Title Bar Only"), thumbnail: .titleBarWindowsOnly),
                ], selection: Binding(get: { settings.windowsTitleBar }, set: { settings.windowsTitleBar = $0 }), identifierPrefix: "WindowsTitleBar")
            } footer: {
                Text(L10n.text("For windows of Windows servers, from the next window you open. With Windows Title Bar Only, the window's own buttons minimize and maximize it on the remote machine, and its close button follows the Close Button setting; Stop Viewing Window (⌃⌥⌘W) closes it here only."))
            }
            Section {
                Toggle(L10n.text("Show Remote Apps in the Dock"), isOn: Binding(get: { settings.showsRemoteAppsInDock },
                                                                    set: { settings.showsRemoteAppsInDock = $0 }))
            } footer: {
                Text(L10n.text("Each remote app with open windows gets its own icon, marked as remote, in the Dock and the app switcher (⌘Tab). Choosing it brings its windows to the front. DeskMelt's own icon is hidden meanwhile."))
            }
            #else
            Section {
                ThumbnailChoicePicker(title: L10n.text("Window Size"), options: [
                    .init(value: WindowSizeMode.fit, title: L10n.text("Fit to Screen"), thumbnail: .windowSizeFit),
                    .init(value: WindowSizeMode.keep, title: L10n.text("Keep Remote Size"), thumbnail: .windowSizeKeep),
                ], selection: Binding(get: { settings.windowSizeMode }, set: { settings.windowSizeMode = $0 }), identifierPrefix: "WindowSize")
            } footer: {
                Text(L10n.text("Fit to Screen resizes the window on the remote machine to this screen while you view it, and puts it back afterwards. Keep Remote Size scales it down. Pinch to zoom in either. Window size can also be changed in the window options."))
            }
            if PictureInPictureSupport.isSupported {
                Section {
                    Toggle(L10n.text("Start When Leaving the App"),
                           isOn: Binding(get: { settings.startsPictureInPictureOnLeave }, set: { settings.startsPictureInPictureOnLeave = $0 }))
                        .accessibilityIdentifier("StartsPictureInPictureOnLeave")
                } header: {
                    Text(L10n.text("Picture in Picture"))
                } footer: {
                    Text(L10n.text("Start Picture in Picture from a window’s “…” menu to watch the window while you use other apps. It is only to watch, and its sound plays while it is shown. With this on, it also starts when you leave DeskMelt with a window on the screen."))
                }
            }
            #endif
        }
        .formStyle(.grouped)
    }
}

#if os(iOS)
/// Touch input and the on-screen keys: the default touch mode, edge scrolling, the long press time and the key palette
/// (the keyboard page keeps what belongs to a hardware keyboard).
private struct TouchSettings: View {
    let manager: ConnectionManager

    var body: some View {
        let settings = manager.settings
        Form {
            Section {
                ThumbnailChoicePicker(title: L10n.text("Default Touch"), options: [
                    .init(value: TouchMode.oneFingerScroll, title: L10n.text("Touch"), thumbnail: .touchDirect),
                    .init(value: TouchMode.trackpad, title: L10n.text("Trackpad"), thumbnail: .touchTrackpad),
                ], selection: Binding(get: { settings.touchMode }, set: { settings.touchMode = $0 }), identifierPrefix: "DefaultTouch")
                Toggle(L10n.text("Scroll at the Edges in Trackpad Mode"),
                       isOn: Binding(get: { settings.scrollsAtEdgesInTrackpadMode }, set: { settings.scrollsAtEdgesInTrackpadMode = $0 }))
                // What it does: the cursor in a band along the edge scrolls the window.
                SettingsThumbnailView(thumbnail: .edgeScroll)
                    .frame(width: 120)
                    .frame(maxWidth: .infinity)
                    .opacity(settings.scrollsAtEdgesInTrackpadMode ? 1 : 0.45)
            } footer: {
                Text(L10n.text("Touch points where your finger is: tap to click, drag with one finger to scroll, press and hold (the ring closes) and then move to drag, or lift to right-click; with two fingers, move the zoomed-in view. Trackpad moves a cursor: scroll with two fingers, and tap and then drag, or press and hold and then move, to drag. The default touch mode applies only to apps without their own touch setting. Use the Touch button in a window to switch its app’s mode."))
            }
            Section {
                LabeledContent(L10n.text("Long Press Time")) {
                    HStack {
                        LongPressRingView(duration: settings.longPressDuration)
                        Slider(value: Binding(get: { settings.longPressDuration }, set: { settings.longPressDuration = $0 }),
                               in: ClientSettings.longPressDurationRange, step: 0.1)
                            .frame(minWidth: 140)
                            .accessibilityLabel(L10n.text("Long Press Time"))
                        Text(L10n.format("%.1f s", settings.longPressDuration))
                            .monospacedDigit()
                            .frame(width: 52, alignment: .trailing)
                    }
                }
            } footer: {
                Text(L10n.text("How long a finger rests before it counts as a long press (the ring closes). A shorter time can fire by mistake while a finger rests; a longer one makes you wait. Open windows change at once."))
            }
            if UIDevice.current.userInterfaceIdiom == .pad {
                Section {
                    ScreenKeyboardPickers(settings: settings)
                } header: {
                    Text(L10n.text("On-Screen Keyboard"))
                } footer: {
                    Text(L10n.text("The keyboard in the lower half when the screen is split. Automatic follows the layout of the attached keyboard, or this device's language. Windows has the Win, Alt and Ctrl keys of a PC. Win is the Windows key on Windows servers from the next time you connect, and so is the right ⌘ of an attached keyboard; on a Mac it is ⌘."))
                }
            }
            Section {
                NavigationLink {
                    KeyPaletteSettingsView(settings: settings)
                } label: {
                    Label(L10n.text("Key Palette"), systemImage: "keyboard.badge.ellipsis")
                }
            } footer: {
                Text(L10n.text("Keys shown above the text field in text mode, or floating over the window. Tap a modifier once for the next key, twice to keep it held down. Each remote app remembers its preset and whether the palette floats."))
            }
        }
        .formStyle(.grouped)
    }
}
#endif

private struct ServerSettingsList: View {
    let manager: ConnectionManager

    var body: some View {
        Form {
            Section {
                if manager.servers.servers.isEmpty {
                    Text(L10n.text("No saved servers.")).foregroundStyle(.secondary)
                }
                ForEach(manager.servers.servers) { server in
                    HStack(spacing: 12) {
                        ServerIcon(size: 28, platform: server.serverPlatform)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(server.displayName)
                            Text(verbatim: "\(server.host):\(server.port) · \(server.lastConnected.formatted(date: .abbreviated, time: .shortened))")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button(L10n.text("Forget"), role: .destructive) { manager.forget(server) }
                    }
                }
            } footer: {
                Text(L10n.text("Forgetting a server disconnects it and deletes its pairing code from the keychain."))
            }
        }
        .formStyle(.grouped)
    }
}

private struct AboutSettings: View {
    let tailscaleStatus: (@Sendable () async -> TailscaleProbeStatus)?
    @State private var tailscale: TailscaleProbeStatus?

    var body: some View {
        let versionLine = L10n.text("Version \(version) · Protocol \(Int(ProtocolVersion.current))")
        AboutSystemInfoView(
            appName: "DeskMelt",
            versionLine: versionLine,
            tagline: L10n.text("Windows of your other computers, side by side with your own."),
            systemInfoTitle: L10n.text("System Information"),
            copyHelp: L10n.text("Copy System Information"),
            copiedHelp: L10n.text("Copied"),
            copyHeader: "DeskMelt \(version) (Protocol \(Int(ProtocolVersion.current)))",
            rows: systemInfoRows,
            links: links
        ) {
            AppIconView(size: 64)
        }
        .task {
            guard let tailscaleStatus else { return }
            tailscale = await tailscaleStatus()
        }
    }

    /// The App Store requires a link to the privacy policy inside the app; the other clients are not distributed there.
    private var links: [AboutLink] {
        #if os(iOS)
        // The address is part of the translation: each language has its own page.
        guard let url = URL(string: L10n.text("https://github.com/Nihondo/DeskMelt/blob/main/README.md#privacy")) else { return [] }
        return [AboutLink(title: L10n.text("Privacy Policy"), url: url)]
        #else
        return []
        #endif
    }

    private var systemInfoRows: [SystemInfoRow] {
        var rows: [SystemInfoRow] = [
            SystemInfoRow(id: "os", label: L10n.text("OS"), value: SystemInfoOS.current()),
            decodeRow(id: "hevc", label: L10n.text("HEVC Decode"), support: VideoHardwareCapabilities.decodeSupport(for: .hevc)),
            decodeRow(id: "h264", label: L10n.text("H.264 Decode"), support: VideoHardwareCapabilities.decodeSupport(for: .h264)),
        ]
        if tailscaleStatus != nil {
            rows.append(tailscaleRow(tailscale))
        }
        return rows
    }

    private func decodeRow(id: String, label: String, support: VideoDecodeSupport) -> SystemInfoRow {
        switch support {
        case .hardware: SystemInfoRow(id: id, label: label, value: L10n.text("Hardware"), tone: .success)
        case .software: SystemInfoRow(id: id, label: label, value: L10n.text("Software"), tone: .warning)
        }
    }

    private func tailscaleRow(_ status: TailscaleProbeStatus?) -> SystemInfoRow {
        switch status {
        case nil:
            SystemInfoRow(id: "tailscale", label: L10n.text("Tailscale"), value: L10n.text("Checking…"))
        case .connected(let address):
            SystemInfoRow(id: "tailscale", label: L10n.text("Tailscale"), value: L10n.text("Connected (\(address))"), tone: .success)
        case .notLoggedIn:
            SystemInfoRow(id: "tailscale", label: L10n.text("Tailscale"), value: L10n.text("Not Logged In"), tone: .warning)
        case .notRunning:
            SystemInfoRow(id: "tailscale", label: L10n.text("Tailscale"), value: L10n.text("Not Running"), tone: .warning)
        case .notInstalled:
            SystemInfoRow(id: "tailscale", label: L10n.text("Tailscale"), value: L10n.text("Not Installed"), tone: .warning)
        }
    }

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
    }
}

/// The app icon: the system's on the Mac, `BrandAppIcon` elsewhere (Settings › About, the tutorial's first page).
struct AppIconView: View {
    let size: CGFloat

    var body: some View {
        #if canImport(AppKit) && !targetEnvironment(macCatalyst)
        if let image = NSApp.applicationIconImage ?? NSImage(named: NSImage.applicationIconName) {
            Image(nsImage: image)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .frame(width: size, height: size)
        } else {
            BrandAppIcon(size: size)
        }
        #else
        BrandAppIcon(size: size)
        #endif
    }
}
