#if os(iOS)
import DMClient
import DMInput
import DMLocalization
import DMSettingsPictures
import SwiftUI

/// What the stage does for the app input goes to besides remembering a choice (G-95): the bar comes or goes, the pad
/// changes its way at once. `AppControlsForm` uses it only for that app; for any other app it only remembers.
@MainActor
public struct AppControlsLive {
    public let canSendAsController: () -> Bool
    public let setFloating: (Bool) -> Void
    public let setSendsAsController: (Bool) -> Void
    public let chooseGamepadProfile: (UUID) -> Void

    public init(canSendAsController: @escaping () -> Bool, setFloating: @escaping (Bool) -> Void,
                setSendsAsController: @escaping (Bool) -> Void, chooseGamepadProfile: @escaping (UUID) -> Void) {
        self.canSendAsController = canSendAsController
        self.setFloating = setFloating
        self.setSendsAsController = setSendsAsController
        self.chooseGamepadProfile = chooseGamepadProfile
    }
}

extension EnvironmentValues {
    /// The live hooks of the app with this key (`KeyPaletteLibrary.appKey`) while input goes to it; nil otherwise.
    @Entry public var appControlsLive: ((String) -> AppControlsLive?)?
}

/// Everything remembered for one remote app (G-95, iPad and iPhone): its touch mode, key palette and game controller.
/// The stage's "App Controls…" sheet and Settings › App Settings show the same form.
public struct AppControlsForm: View {
    let settings: ClientSettings
    let appKey: String
    let appName: String
    @Environment(\.appControlsLive) private var appControlsLive

    public init(settings: ClientSettings, appKey: String, appName: String) {
        self.settings = settings
        self.appKey = appKey
        self.appName = appName
    }

    public var body: some View {
        let live = appControlsLive?(appKey)
        let library = settings.keyPaletteLibrary
        let canSendAsController = live?.canSendAsController() ?? true
        Form {
            Section(L10n.text("Touch")) {
                Picker(L10n.text("Touch"), selection: touchBinding) {
                    Label(L10n.text("Touch"), systemImage: "hand.point.up.left").tag(Optional(TouchMode.oneFingerScroll))
                    Label(L10n.text("Trackpad"), systemImage: "rectangle.and.hand.point.up.left").tag(Optional(TouchMode.trackpad))
                    Text(L10n.text("Use Default (\(Self.touchName(settings.touchMode)))")).tag(Optional<TouchMode>.none)
                }
                .pickerStyle(.inline)
                .labelsHidden()
                .accessibilityIdentifier("AppControls.touch")
            }
            Section(L10n.text("Key Palette")) {
                Picker(L10n.text("Key Presets"), selection: Binding(get: { library.preset(forApp: appKey).id },
                                                                    set: { settings.keyPaletteLibrary.assign($0, toApp: appKey, appName: appName) })) {
                    ForEach(library.presets) { preset in Text(KeyPaletteText.name(of: preset)).tag(preset.id) }
                }
                Toggle(L10n.text("Float Key Palette"), isOn: Binding(get: { library.isFloating(forApp: appKey) }, set: { isOn in
                    if let live { live.setFloating(isOn) } else { settings.keyPaletteLibrary.setFloating(isOn, forApp: appKey, appName: appName) }
                }))
            }
            Section {
                let sendsAsController = canSendAsController && library.sendsControllerDirectly(forApp: appKey)
                Toggle(L10n.text("Send as Game Controller"), isOn: Binding(get: { sendsAsController }, set: { isOn in
                    if let live { live.setSendsAsController(isOn) } else { settings.keyPaletteLibrary.setSendsControllerDirectly(isOn, forApp: appKey, appName: appName) }
                }))
                .disabled(!canSendAsController)
                // What the pad becomes: keys, or a game controller on the server.
                SettingsThumbnailView(thumbnail: sendsAsController ? .sendAsController : .sendAsKeys)
                    .frame(width: 120)
                    .frame(maxWidth: .infinity)
                Picker(L10n.text("Game Controller Profiles"), selection: Binding(get: { library.gamepadProfile(forApp: appKey).id }, set: { id in
                    if let live { live.chooseGamepadProfile(id) } else { settings.keyPaletteLibrary.assignGamepadProfile(id, toApp: appKey, appName: appName) }
                })) {
                    ForEach(library.gamepadProfiles) { profile in Text(KeyPaletteText.name(of: profile)).tag(profile.id) }
                }
                .pickerStyle(.menu)
                .accessibilityIdentifier("GamepadProfilePicker")
                Toggle(L10n.text("Show On-Screen Game Pad"), isOn: Binding(get: { library.showsVirtualGamepad(forApp: appKey) }, set: {
                    settings.keyPaletteLibrary.setShowsVirtualGamepad($0, forApp: appKey, appName: appName)
                }))
            } header: {
                Text(L10n.text("Game Controller"))
            } footer: {
                if live == nil {
                    Text(L10n.text("Send as Game Controller works with servers that can show a virtual game controller; the choice is used the next time the app is on the stage."))
                }
            }
            Section {
                NavigationLink(L10n.text("Manage Presets…")) { KeyPaletteSettingsView(settings: settings) }
            } footer: {
                Text(L10n.text("Presets are shared. Editing one changes it for every app that uses it."))
            }
        }
        .menuOrder(.fixed)
        .navigationTitle(appName)
        .navigationBarTitleDisplayMode(.inline)
    }

    private var touchBinding: Binding<TouchMode?> {
        Binding(get: { settings.keyPaletteLibrary.assignments[appKey]?.touchMode },
                set: { settings.keyPaletteLibrary.setTouchMode($0, forApp: appKey, appName: appName) })
    }

    static func touchName(_ mode: TouchMode) -> String {
        switch mode {
        case .oneFingerScroll: L10n.text("Touch")
        case .trackpad: L10n.text("Trackpad")
        }
    }
}

/// Settings › App Settings (iPad and iPhone, G-95): every app that remembers something, opened to change it.
struct AppSettingsList: View {
    let settings: ClientSettings

    var body: some View {
        Form {
            KeyPaletteAssignmentsSection(settings: settings)
        }
        .formStyle(.grouped)
    }
}
#endif
