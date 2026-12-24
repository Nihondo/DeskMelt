import DMClient
import DMInput
import DMLocalization
import DMSettingsPictures
import GameController
import SwiftUI

/// Settings › Game Controller (G-95 on iPad and iPhone, G-96 on the Mac): the connected controllers and the profiles.
struct GameControllerSettings: View {
    let settings: ClientSettings

    var body: some View {
        Form {
            ConnectedControllersSection()
            GamepadProfilesSection(settings: settings)
            Section {
            } footer: {
                #if os(macOS)
                Text(L10n.text("The profile each app uses and whether it gets the pad as a game controller are remembered per app: choose them in the DeskMelt menu › Game Controller while a window of the app is in front."))
                #else
                Text(L10n.text("The profile each app uses, whether it gets the pad as a game controller and whether the on-screen game pad is shown are remembered per app: choose them in the stage’s … menu › Game Controller, or in App Settings."))
                #endif
            }
        }
        .formStyle(.grouped)
    }
}

/// The game controllers the system recognizes now (those with the extended layout, which the pad reads), to check that
/// one was found.
private struct ConnectedControllersSection: View {
    @State private var controllers: [Controller] = []

    private struct Controller: Hashable {
        let name: String
        let kind: String
    }

    var body: some View {
        Section {
            if controllers.isEmpty {
                Text(L10n.text("No game controller is connected.")).foregroundStyle(.secondary)
            }
            ForEach(Array(controllers.enumerated()), id: \.offset) { _, controller in
                LabeledContent(controller.name, value: controller.kind)
            }
        } header: {
            Text(L10n.text("Connected Controllers"))
        }
        .onAppear(perform: refresh)
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidConnect)) { _ in refresh() }
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidDisconnect)) { _ in refresh() }
    }

    private func refresh() {
        controllers = GCController.controllers().filter { $0.extendedGamepad != nil }.map { controller in
            Controller(name: controller.vendorName ?? controller.productCategory, kind: controller.productCategory)
        }
    }
}

/// The game controller profiles: the built-in ones, which can be duplicated, and the user's, which can be changed and
/// deleted. On iPad and iPhone a row opens the editor in the navigation stack and a swipe deletes; the Mac's Settings
/// window has no stack, so a row's Edit… opens the editor as a sheet (as Keyboard › Key Mapping does), which also has
/// Delete.
struct GamepadProfilesSection: View {
    let settings: ClientSettings
    #if os(macOS)
    /// The profile whose editor is open.
    @State private var editedProfile: EditedProfile?

    private struct EditedProfile: Identifiable {
        /// The sheet's own identity: a duplicate made in it replaces the profile shown, in the same sheet.
        let id = UUID()
        var profileID: UUID
    }
    #endif

    var body: some View {
        Section {
            ForEach(settings.keyPaletteLibrary.gamepadProfiles) { profile in
                row(profile)
            }
            #if os(iOS)
            .onDelete { offsets in
                let profiles = settings.keyPaletteLibrary.gamepadProfiles
                for offset in offsets where !profiles[offset].isBuiltIn {
                    settings.keyPaletteLibrary.deleteGamepadProfile(profiles[offset].id)
                }
            }
            #endif
            Button(L10n.text("New Profile"), systemImage: "plus") {
                let copy = settings.keyPaletteLibrary.duplicateGamepadProfile(GamepadProfile.arrowKeysID, name: L10n.text("New Profile"))
                #if os(macOS)
                if let copy { editedProfile = EditedProfile(profileID: copy.id) }
                #else
                _ = copy
                #endif
            }
        } header: {
            Text(L10n.text("Profiles"))
        } footer: {
            Text(L10n.text("Each control of a game controller or the on-screen game pad is sent as the key chosen for it, held while the control is held. Built-in profiles cannot be changed; duplicate one to make your own."))
        }
        #if os(macOS)
        .sheet(item: $editedProfile) { edited in
            NavigationStack {
                // Duplicate shows the copy, as the Windows client's page does (review R21, 2026-12-17): the built-in
                // profile it was made from cannot be changed, and the copy would otherwise appear only behind the sheet.
                GamepadProfileEditor(settings: settings, profileID: edited.profileID) { copy in
                    editedProfile?.profileID = copy
                }
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(L10n.text("Done")) { editedProfile = nil }
                        }
                    }
            }
            .frame(minWidth: 480, minHeight: 560)
        }
        #endif
    }

    @ViewBuilder
    private func row(_ profile: GamepadProfile) -> some View {
        #if os(macOS)
        LabeledContent(KeyPaletteText.name(of: profile)) {
            Button(L10n.text("Edit…")) { editedProfile = EditedProfile(profileID: profile.id) }
        }
        .accessibilityIdentifier("GamepadProfileRow")
        #else
        NavigationLink {
            GamepadProfileEditor(settings: settings, profileID: profile.id)
        } label: {
            Text(KeyPaletteText.name(of: profile))
        }
        .deleteDisabled(profile.isBuiltIn)
        #endif
    }
}

/// One profile: the key of each control, which the user's profiles let change and clear.
struct GamepadProfileEditor: View {
    let settings: ClientSettings
    let profileID: UUID
    /// Called with a duplicate's ID (the Mac's sheet shows it); without it the editor stays on the profile.
    var onDuplicate: ((UUID) -> Void)? = nil
    @State private var editedControl: GamepadControl?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        if let profile = settings.keyPaletteLibrary.gamepadProfile(id: profileID) {
            form(profile)
                .navigationTitle(KeyPaletteText.name(of: profile))
                .sheet(item: $editedControl) { control in
                    NavigationStack {
                        KeyPaletteKeyPicker(screenTitle: KeyPaletteText.name(of: control),
                                            initial: settings.keyPaletteLibrary.gamepadProfile(id: profileID)?.bindings[control]) { key in
                            change { $0.bindings[control] = key }
                        }
                    }
                    #if os(macOS)
                    .frame(minWidth: 420, minHeight: 480)
                    #endif
                }
        }
    }

    private func form(_ profile: GamepadProfile) -> some View {
        Form {
            if !profile.isBuiltIn {
                Section {
                    TextField(L10n.text("Name"), text: Binding(get: { profile.name }, set: { name in change { $0.name = name } }))
                }
            }
            // A profile of the user's own: tap a control on the picture to choose its key (the rows below do the same).
            if !profile.isBuiltIn {
                Section {
                    GamepadPickerView(lit: editedControl) { control in editedControl = control }
                        .frame(maxWidth: 360)
                        .frame(maxWidth: .infinity)
                }
            }
            Section {
                ForEach(GamepadControl.allCases, id: \.self) { control in
                    row(control, key: profile.bindings[control], isEditable: !profile.isBuiltIn)
                }
            } header: {
                Text(L10n.text("Controls"))
            } footer: {
                if profile.isBuiltIn {
                    Text(L10n.text("Built-in profiles cannot be changed; duplicate one to make your own."))
                }
            }
            Section {
                Button(L10n.text("Duplicate"), systemImage: "plus.square.on.square") {
                    let copy = settings.keyPaletteLibrary.duplicateGamepadProfile(profile.id,
                                                                                name: L10n.text("Copy of \(KeyPaletteText.name(of: profile))"))
                    if let copy { onDuplicate?(copy.id) }
                }
                if !profile.isBuiltIn {
                    Button(L10n.text("Delete Profile"), systemImage: "trash", role: .destructive) {
                        settings.keyPaletteLibrary.deleteGamepadProfile(profile.id)
                        dismiss()
                    }
                }
            }
        }
        .formStyle(.grouped)
    }

    @ViewBuilder
    private func row(_ control: GamepadControl, key: KeyPaletteKey?, isEditable: Bool) -> some View {
        let content = LabeledContent {
            if let key {
                KeyPaletteCapContent(key: key)
                    .padding(.horizontal, 8)
                    .frame(minWidth: 40, minHeight: 30)
                    .keyCapBackground()
                    .accessibilityLabel(KeyPaletteText.spokenLabel(of: key))
            } else {
                Text(L10n.text("None")).foregroundStyle(.secondary)
            }
        } label: {
            // Where the control is on a game controller, then its name.
            HStack(spacing: 10) {
                GamepadLocatorView(control: control).frame(width: 64)
                Text(KeyPaletteText.name(of: control))
            }
        }
        if isEditable {
            #if os(macOS)
            // No swipe actions in a Mac form: the row is a button that opens the key's choice (so the keyboard and VoiceOver
            // reach it too), and a button beside the key clears it.
            HStack {
                Button { editedControl = control } label: {
                    content.contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                Button { change { $0.bindings[control] = nil } } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .help(L10n.text("Clear"))
                .accessibilityLabel(L10n.text("Clear"))
                .opacity(key == nil ? 0 : 1)
                .disabled(key == nil)
                .accessibilityHidden(key == nil)
            }
            #else
            Button { editedControl = control } label: { content }
                .foregroundStyle(.primary)
                .swipeActions {
                    if key != nil {
                        Button(L10n.text("Clear"), role: .destructive) { change { $0.bindings[control] = nil } }
                    }
                }
            #endif
        } else {
            content
        }
    }

    private func change(_ body: (inout GamepadProfile) -> Void) {
        guard var profile = settings.keyPaletteLibrary.gamepadProfile(id: profileID), !profile.isBuiltIn else { return }
        body(&profile)
        settings.keyPaletteLibrary.updateGamepadProfile(profile)
    }
}

extension View {
    /// The rounded fill behind a key's cap in the key lists.
    func keyCapBackground() -> some View {
        #if os(iOS)
        background(RoundedRectangle(cornerRadius: 6).fill(Color(.tertiarySystemFill)))
        #else
        background(RoundedRectangle(cornerRadius: 6).fill(.quaternary))
        #endif
    }

    /// A row of a list of choices: on the Mac a `Button` in a form is a push button, so it is drawn as the row itself.
    func choiceRowStyle() -> some View {
        #if os(macOS)
        buttonStyle(.plain).contentShape(Rectangle())
        #else
        self
        #endif
    }
}

struct KeyPaletteKeyRow: View {
    let key: KeyPaletteKey
    /// The key the picker opened on: a checkmark at the end of the row.
    var isCurrent = false

    var body: some View {
        HStack(spacing: 12) {
            KeyPaletteCapContent(key: key)
                .padding(.horizontal, 8)
                .frame(minWidth: 40, minHeight: 30)
                .keyCapBackground()
            Text(KeyPaletteText.spokenLabel(of: key))
                .foregroundStyle(.secondary)
            if isCurrent {
                Spacer()
                Image(systemName: "checkmark")
                    .foregroundStyle(Color.accentColor)
                    .accessibilityHidden(true)
            }
        }
        .accessibilityAddTraits(isCurrent ? .isSelected : [])
    }
}

/// Adds a key: a modifier, a special key, a combination of modifiers and a key, a mouse action, or text; with an
/// optional label.
struct KeyPaletteKeyPicker: View {
    /// The screen's title; "Add Key" when nil.
    let screenTitle: String?
    let add: (KeyPaletteKey) -> Void

    private typealias Kind = KeyPalettePickerSelection.Kind
    private typealias Target = KeyPalettePickerSelection.Target

    /// The key the picker opened on (a control's key), which the lists mark.
    private let opened: KeyPalettePickerSelection
    @State private var kind: Kind
    @State private var modifiers: Set<KeyPaletteModifier>
    @State private var target: Target
    @State private var text: String
    @State private var title: String
    @Environment(\.dismiss) private var dismiss

    /// Opens on `initial` (the key a control already has), else on ⌃C.
    init(screenTitle: String? = nil, initial: KeyPaletteKey? = nil, add: @escaping (KeyPaletteKey) -> Void) {
        self.screenTitle = screenTitle
        self.add = add
        let selection = KeyPalettePickerSelection(key: initial)
        opened = selection
        _kind = State(initialValue: selection.kind)
        _modifiers = State(initialValue: selection.modifiers)
        _target = State(initialValue: selection.target)
        _text = State(initialValue: selection.text)
        _title = State(initialValue: selection.title)
    }

    var body: some View {
        Form {
            Section {
                Picker(L10n.text("Kind"), selection: $kind) {
                    Text(L10n.text("Combination")).tag(Kind.combination)
                    Text(L10n.text("Special Key")).tag(Kind.special)
                    Text(L10n.text("Modifier")).tag(Kind.modifier)
                    Text(L10n.text("Mouse")).tag(Kind.mouse)
                    Text(L10n.text("Text")).tag(Kind.text)
                }
                // Five kinds do not fit side by side on an iPhone in portrait.
                .pickerStyle(.menu)
            }
            switch kind {
            case .modifier: modifierSection
            case .special: specialSection
            case .combination: combinationSection
            case .mouse: mouseSection
            case .text: textSection
            }
            Section {
                TextField(L10n.text("Label (Optional)"), text: $title)
            } footer: {
                Text(L10n.text("Shown on the key instead of its symbols."))
            }
        }
        .formStyle(.grouped)
        .navigationTitle(screenTitle ?? L10n.text("Add Key"))
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(L10n.text("Cancel")) { dismiss() }
            }
        }
    }

    private var modifierSection: some View {
        Section {
            ForEach(KeyPaletteModifier.allCases, id: \.self) { modifier in
                Button {
                    finish(.modifier(modifier))
                } label: {
                    KeyPaletteKeyRow(key: .modifier(modifier), isCurrent: opened.isCurrent(.modifier(modifier)))
                }
                .choiceRowStyle()
            }
        }
    }

    private var specialSection: some View {
        Section {
            ForEach(KeyPaletteSpecialKey.allCases, id: \.self) { key in
                Button {
                    finish(.special(key))
                } label: {
                    KeyPaletteKeyRow(key: .special(key), isCurrent: opened.isCurrent(.special(key)))
                }
                .choiceRowStyle()
            }
        }
    }

    private var mouseSection: some View {
        Section {
            ForEach(KeyPaletteMouseAction.allCases, id: \.self) { action in
                Button {
                    finish(.mouse(action))
                } label: {
                    KeyPaletteKeyRow(key: .mouse(action), isCurrent: opened.isCurrent(.mouse(action)))
                }
                .choiceRowStyle()
            }
        } footer: {
            #if os(macOS)
            // The Mac's pointer over the remote window (`RemoteContentView.gamepadPointerPosition`, G-97), as Windows.
            Text(L10n.text("Clicks and the wheel act where the pointer last was in the window, or in its middle."))
            #else
            Text(L10n.text("Clicks and the wheel act where you last touched the window (where the cursor is in trackpad mode), or in its middle."))
            #endif
        }
    }

    private var combinationSection: some View {
        Section {
            ForEach(KeyPaletteModifier.allCases, id: \.self) { modifier in
                Toggle(isOn: modifierBinding(modifier)) {
                    Text(verbatim: "\(modifier.symbol)  ") + Text(L10n.text(String.LocalizationValue(modifier.englishName)))
                }
            }
            Picker(L10n.text("Key"), selection: $target) {
                ForEach(ANSIKeyCharacters.offeredCharacters, id: \.self) { character in
                    Text(verbatim: String(character).uppercased()).tag(Target.character(character))
                }
                ForEach(KeyPaletteSpecialKey.allCases, id: \.self) { key in
                    Text(KeyPaletteText.spokenLabel(of: .special(key))).tag(Target.special(key))
                }
            }
            if let key = combination {
                Button(L10n.text("Add \(key.capTitle)")) { finish(key) }
            }
        }
    }

    private var textSection: some View {
        Section {
            TextField(L10n.text("Text to Send"), text: $text)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
                .autocorrectionDisabled()
            Button(L10n.text("Add")) { finish(.text(text)) }
                .disabled(text.isEmpty)
        }
    }

    private var combination: KeyPaletteKey? {
        let mask = modifiers.reduce(UInt64(0)) { $0 | $1.mask }
        switch target {
        case .character(let character): return KeyPaletteKey.combination(mask, character)
        case .special(let key): return .special(key, modifiers: mask)
        }
    }

    private func modifierBinding(_ modifier: KeyPaletteModifier) -> Binding<Bool> {
        Binding(get: { modifiers.contains(modifier) },
                set: { isOn in if isOn { modifiers.insert(modifier) } else { modifiers.remove(modifier) } })
    }

    private func finish(_ key: KeyPaletteKey) {
        var key = key
        let label = title.trimmingCharacters(in: .whitespaces)
        key.title = label.isEmpty ? nil : label
        add(key)
        dismiss()
    }
}
