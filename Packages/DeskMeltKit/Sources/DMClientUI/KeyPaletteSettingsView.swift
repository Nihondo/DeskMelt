#if os(iOS)
import DMClient
import DMInput
import DMLocalization
import DMSettingsPictures
import SwiftUI

/// The presets of the key palette (iPad, iPhone): the built-in ones, which can be duplicated, and the user's, which can
/// be renamed, rearranged and deleted. Opened from Settings › Touch and from the key palette's menu. The game controller
/// profiles and what each app remembers have pages of their own (G-95: `GameControllerSettings`, `AppSettingsList`).
public struct KeyPaletteSettingsView: View {
    let settings: ClientSettings

    public init(settings: ClientSettings) {
        self.settings = settings
    }

    public var body: some View {
        Form {
            Section {
                ForEach(settings.keyPaletteLibrary.presets) { preset in
                    NavigationLink {
                        KeyPalettePresetEditor(settings: settings, presetID: preset.id)
                    } label: {
                        KeyPalettePresetRow(preset: preset)
                    }
                    .deleteDisabled(preset.isBuiltIn)
                }
                .onDelete(perform: deletePresets)
                Button(L10n.text("New Preset"), systemImage: "plus") {
                    settings.keyPaletteLibrary.duplicate(KeyPalettePreset.standardID, name: L10n.text("New Preset"))
                }
            } header: {
                Text(L10n.text("Presets"))
            } footer: {
                Text(L10n.text("Built-in presets cannot be changed; duplicate one to make your own."))
            }
            Section {
            } footer: {
                Text(L10n.text("With ⌃, ⌥ or ⌘ on, a character typed on the software keyboard is sent as a shortcut (⌃ then c is ⌃C). Characters an input method is still converting are sent as text."))
            }
        }
        .navigationTitle(L10n.text("Key Palette"))
    }

    private func deletePresets(at offsets: IndexSet) {
        let presets = settings.keyPaletteLibrary.presets
        for offset in offsets where !presets[offset].isBuiltIn {
            settings.keyPaletteLibrary.delete(presets[offset].id)
        }
    }
}

private struct KeyPalettePresetRow: View {
    let preset: KeyPalettePreset
    /// How many keys the row shows as caps; the rest is an ellipsis.
    private static let shownKeys = 8

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(KeyPaletteText.name(of: preset))
            // The keys as small key caps (the first few), as they are on the palette.
            HStack(spacing: 3) {
                ForEach(Array(preset.keys.prefix(Self.shownKeys).enumerated()), id: \.offset) { _, key in
                    KeyCapView(title: KeyPaletteText.capTitle(of: key), width: nil, isCompact: true)
                }
                if preset.keys.count > Self.shownKeys {
                    Text(verbatim: "…").font(.caption).foregroundStyle(.secondary)
                }
            }
            .padding(.top, 2)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(preset.keys.map(KeyPaletteText.capTitle(of:)).joined(separator: ", "))
        }
    }
}

/// What each remote app remembers (its preset, game controller and touch mode); a row opens `AppControlsForm` (G-95).
struct KeyPaletteAssignmentsSection: View {
    let settings: ClientSettings

    private var entries: [(app: String, assignment: KeyPaletteAssignment)] {
        settings.keyPaletteLibrary.assignments.map { (app: $0.key, assignment: $0.value) }
            .sorted { $0.assignment.appName.localizedCompare($1.assignment.appName) == .orderedAscending }
    }

    var body: some View {
        Section {
            if entries.isEmpty {
                Text(L10n.text("No app has settings of its own yet.")).foregroundStyle(.secondary)
            }
            ForEach(entries, id: \.app) { entry in
                NavigationLink {
                    AppControlsForm(settings: settings, appKey: entry.app, appName: entry.assignment.appName)
                } label: {
                    LabeledContent(entry.assignment.appName, value: summary(entry.assignment))
                }
            }
            .onDelete { offsets in
                let entries = entries
                for offset in offsets { settings.keyPaletteLibrary.removeAssignment(app: entries[offset].app) }
            }
        } header: {
            Text(L10n.text("Apps"))
        } footer: {
            Text(L10n.text("Each app’s key palette, game controller and touch settings. Tap an app to change them; swipe to remove its overrides and use the defaults."))
        }
    }

    private func summary(_ assignment: KeyPaletteAssignment) -> String {
        let library = settings.keyPaletteLibrary
        let name = KeyPaletteText.name(of: library.preset(id: assignment.presetID) ?? .standard)
        var summary = assignment.isFloating ? L10n.text("\(name), Floating") : name
        if let profileID = assignment.gamepadProfileID, let profile = library.gamepadProfile(id: profileID) {
            let profileName = KeyPaletteText.name(of: profile)
            summary = L10n.text("\(summary), Game Controller: \(profileName)")
        }
        if assignment.showsVirtualGamepad { summary = L10n.text("\(summary), On-Screen Game Pad") }
        if let mode = assignment.touchMode {
            let name: String = switch mode {
            case .oneFingerScroll: L10n.text("Touch")
            case .trackpad: L10n.text("Trackpad")
            }
            summary += " · " + name
        }
        return summary
    }
}

/// One preset: its keys, which the user's presets let change (tap a key), rearrange, delete and add to.
private struct KeyPalettePresetEditor: View {
    let settings: ClientSettings
    let presetID: UUID
    @State private var isAddingKey = false
    /// The key whose picker is open (one of the user's preset).
    @State private var editedKey: KeyPaletteKey?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        if let preset = settings.keyPaletteLibrary.preset(id: presetID) {
            form(preset)
                .navigationTitle(KeyPaletteText.name(of: preset))
                .toolbar {
                    if !preset.isBuiltIn { EditButton() }
                }
                .sheet(isPresented: $isAddingKey) {
                    NavigationStack {
                        KeyPaletteKeyPicker { key in change { $0.keys.append(key) } }
                    }
                }
                .sheet(item: $editedKey) { edited in
                    NavigationStack {
                        KeyPaletteKeyPicker(screenTitle: L10n.text("Edit Key"), initial: edited) { key in
                            change { $0.replaceKey(edited.id, with: key) }
                        }
                    }
                }
        }
    }

    private func form(_ preset: KeyPalettePreset) -> some View {
        Form {
            if !preset.isBuiltIn {
                Section {
                    TextField(L10n.text("Name"), text: nameBinding(preset))
                }
            }
            Section {
                ForEach(preset.keys) { key in
                    if preset.isBuiltIn {
                        KeyPaletteKeyRow(key: key)
                    } else {
                        Button { editedKey = key } label: { KeyPaletteKeyRow(key: key) }
                            .foregroundStyle(.primary)
                    }
                }
                .onMove(perform: preset.isBuiltIn ? nil : { from, to in change { $0.keys.move(fromOffsets: from, toOffset: to) } })
                .onDelete(perform: preset.isBuiltIn ? nil : { offsets in change { $0.keys.remove(atOffsets: offsets) } })
                if !preset.isBuiltIn {
                    Button(L10n.text("Add Key"), systemImage: "plus") { isAddingKey = true }
                }
            } header: {
                Text(L10n.text("Keys"))
            }
            Section {
                Button(L10n.text("Duplicate"), systemImage: "plus.square.on.square") {
                    settings.keyPaletteLibrary.duplicate(preset.id, name: L10n.text("Copy of \(KeyPaletteText.name(of: preset))"))
                }
                if !preset.isBuiltIn {
                    Button(L10n.text("Delete Preset"), systemImage: "trash", role: .destructive) {
                        settings.keyPaletteLibrary.delete(preset.id)
                        dismiss()
                    }
                }
            }
        }
    }

    private func nameBinding(_ preset: KeyPalettePreset) -> Binding<String> {
        Binding(get: { preset.name }, set: { name in change { $0.name = name } })
    }

    /// Changes the user's preset (a built-in one stays as it is).
    private func change(_ body: (inout KeyPalettePreset) -> Void) {
        guard var preset = settings.keyPaletteLibrary.preset(id: presetID), !preset.isBuiltIn else { return }
        body(&preset)
        settings.keyPaletteLibrary.update(preset)
    }
}
#endif
