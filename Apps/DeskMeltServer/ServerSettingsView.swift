import AppKit
import DMLocalization
import DMProtocol
import DMSettingsPictures
import DMTheme
import DMVideo
import SwiftUI

private enum ServerSettingsPage: String, CaseIterable, SidebarSettingsPage {
    case general, security, video, network, permissions, updates, about

    var id: String { rawValue }

    var title: String {
        switch self {
        case .general: L10n.text("General")
        case .security: L10n.text("Security")
        case .video: L10n.text("Video")
        case .network: L10n.text("Network")
        case .permissions: L10n.text("Permissions")
        case .updates: L10n.text("Updates")
        case .about: L10n.text("About")
        }
    }

    var systemImage: String {
        switch self {
        case .general: "gearshape"
        case .security: "lock.shield"
        case .video: "film"
        case .network: "network"
        case .permissions: "hand.raised"
        case .updates: "arrow.triangle.2.circlepath"
        case .about: "info.circle"
        }
    }
}

/// The server's Settings window.
struct ServerSettingsView: View {
    let controller: ServerController

    var body: some View {
        SidebarSettings(pages: ServerSettingsPage.allCases.filter { $0 != .updates || controller.config.updatesItself }) { page in
            switch page {
            case .general: GeneralTab(controller: controller)
            case .security: SecurityTab(controller: controller)
            case .video: VideoTab(settings: controller.settings)
            case .network: NetworkTab(controller: controller)
            case .permissions: PermissionsTab(controller: controller)
            case .updates: UpdateSettingsView()
            case .about: AboutTab()
            }
        }
        .onAppear(perform: controller.refreshPermissions)
    }
}

private struct GeneralTab: View {
    let controller: ServerController

    var body: some View {
        @Bindable var settings = controller.settings
        Form {
            Section {
                TextField(L10n.text("Name"), text: $settings.serverNameOverride, prompt: Text(ServerSettings.macName))
            } footer: {
                Text(L10n.text("How this Mac appears in DeskMelt on your other Macs. Clients show the new name when they connect again."))
            }
            Section {
                if controller.config.instanceName == nil {
                    Toggle(L10n.text("Launch at Login"), isOn: Binding(get: { controller.launchesAtLogin },
                                                            set: { controller.setLaunchesAtLogin($0) }))
                }
                Toggle(L10n.text("Keep Screen Unlocked"), isOn: $settings.keepsScreenUnlocked)
            } footer: {
                Text(L10n.text("While clients are connected, the screen stays awake and unlocked anyway. With this setting it also stays unlocked while nobody is connected, so anyone at this Mac can use it."))
            }
        }
        .formStyle(.grouped)
    }
}

private struct SecurityTab: View {
    let controller: ServerController
    @State private var isConfirmingNewCode = false
    /// "Copied" is shown on the Copy button for a moment, as it is in the Windows server's settings.
    @State private var isCodeCopied = false

    var body: some View {
        @Bindable var settings = controller.settings
        Form {
            Section {
                LabeledContent(L10n.text("Pairing Code")) {
                    Text(settings.pairingCode)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                }
                HStack {
                    Button(isCodeCopied ? L10n.text("Copied") : L10n.text("Copy")) {
                        controller.copyPairingCode()
                        isCodeCopied = true
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.5))
                            isCodeCopied = false
                        }
                    }
                    PairWithCodeButton { Text(L10n.text("Pair with Code…")) }
                    PairingQRButton(controller: controller) { Text(L10n.text("Show QR Code…")) }
                    Button(L10n.text("New Code…")) { isConfirmingNewCode = true }
                }
            } footer: {
                Text(L10n.text("Clients enter this code once, or the six digits Pair with Code shows; they keep the pairing code in their keychain."))
            }
            Section {
                Toggle(L10n.text("Allow Other Tailscale Users"), isOn: $settings.allowsOtherTailscaleUsers)
                // Who can connect: the devices of this Mac's own user, and the devices of other users when this is on.
                SettingsThumbnailView(thumbnail: settings.allowsOtherTailscaleUsers ? .tailscaleOtherUsers : .tailscaleOwnDevices)
                    .frame(width: 140)
                    .frame(maxWidth: .infinity)
            } footer: {
                Text(L10n.text("Normally only devices of this Mac's own Tailscale user can connect, even with the pairing code."))
            }
            Section {
                Toggle(L10n.text("Allow File Transfer"), isOn: $settings.allowsFileTransfer)
                LabeledContent(L10n.text("Save Folder")) {
                    HStack {
                        Text(saveFolderName(settings.fileSaveFolder))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Button(L10n.text("Choose…")) { chooseSaveFolder(settings) }
                        if !settings.fileSaveFolder.isEmpty {
                            Button(L10n.text("Use Downloads")) { settings.fileSaveFolder = "" }
                        }
                    }
                }
                .disabled(!settings.allowsFileTransfer)
            } footer: {
                Text(L10n.text("Clients can drop files on this Mac's windows. Files an app does not take are saved in the folder above. Only clients that have the pairing code can send files."))
            }
            Section {
                Toggle(L10n.text("Forward Notifications"), isOn: $settings.forwardsNotifications)
            } footer: {
                Text(L10n.text("Clients that ask get the notifications that appear on this Mac, with their text. Do Not Disturb hides them from the client too."))
            }
        }
        .formStyle(.grouped)
        .confirmationDialog(L10n.text("Create a new pairing code?"), isPresented: $isConfirmingNewCode) {
            Button(L10n.text("Create New Code"), role: .destructive) { settings.regeneratePairingCode() }
        } message: {
            Text(L10n.text("Connected clients stay connected. Next time, every client needs the new code."))
        }
    }
}

@MainActor
private func chooseSaveFolder(_ settings: ServerSettings) {
    let panel = NSOpenPanel()
    panel.canChooseFiles = false
    panel.canChooseDirectories = true
    panel.canCreateDirectories = true
    panel.allowsMultipleSelection = false
    panel.directoryURL = FileDelivery.saveFolder()
    if panel.runModal() == .OK, let url = panel.url { settings.fileSaveFolder = url.path }
}

private func saveFolderName(_ path: String) -> String {
    let name = path.isEmpty ? FileDelivery.saveFolder().path : path
    return FileManager.default.displayName(atPath: name)
}

private struct VideoTab: View {
    let settings: ServerSettings

    var body: some View {
        @Bindable var settings = settings
        Form {
            Section {
                Picker(L10n.text("Codec"), selection: $settings.codec) {
                    Text(L10n.text("Automatic")).tag(ServerSettings.CodecChoice.automatic)
                    Text("HEVC").tag(ServerSettings.CodecChoice.hevc)
                    Text("H.264").tag(ServerSettings.CodecChoice.h264)
                }
                ThumbnailChoicePicker(title: L10n.text("Maximum Resolution"), options: [
                    .init(value: ServerSettings.ResolutionChoice.automatic, title: L10n.text("Automatic"), thumbnail: .resolutionAutomatic),
                    .init(value: ServerSettings.ResolutionChoice.retina, title: "Retina", thumbnail: .resolutionRetina),
                    .init(value: ServerSettings.ResolutionChoice.oneX, title: "1x", thumbnail: .resolutionOneX),
                ], selection: $settings.resolution, identifierPrefix: "MaximumResolution")
                Picker(L10n.text("Maximum Frame Rate"), selection: $settings.maxFrameRate) {
                    Text("60 fps").tag(60)
                    Text("30 fps").tag(30)
                }
            } footer: {
                Text(L10n.text("Automatic uses HEVC at Retina resolution on Apple silicon and H.264 at 1x on Intel Macs, which keep up at 60 fps. Applies to windows opened after the change."))
            }
        }
        .formStyle(.grouped)
    }
}

private struct NetworkTab: View {
    let controller: ServerController
    /// The port as typed. It reaches the settings only while it is a port, so that a half-typed number is not saved.
    @State private var portText = ""

    var body: some View {
        @Bindable var settings = controller.settings
        let config = controller.config
        let enteredPort = Self.port(portText)
        Form {
            Section {
                TextField(L10n.text("Port"), text: $portText)
                    .disabled(config.isPortOverridden)
                    .onChange(of: portText) { _, text in
                        if let port = Self.port(text) { settings.port = port }
                    }
                LabeledContent(L10n.text("Status"), value: controller.statusText)
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(L10n.text("A new port takes effect after DeskMelt Server is restarted. Clients connect only through Tailscale or from this Mac."))
                    if config.isPortOverridden {
                        Text(L10n.text("This instance uses port \(String(config.port)), set at launch."))
                    } else if enteredPort == nil {
                        Text(L10n.text("Enter a port from 1 to 65535.")).foregroundStyle(DeskMeltTheme.danger)
                    } else if settings.port != Int(config.port) {
                        Text(L10n.text("A port change is saved. Restart the server to use it."))
                    }
                }
            }
        }
        .formStyle(.grouped)
        .onAppear { portText = String(config.isPortOverridden ? Int(config.port) : settings.port) }
    }

    /// `text` as a port number: 1 to 65535.
    private static func port(_ text: String) -> Int? {
        Int(text.trimmingCharacters(in: .whitespaces)).flatMap { (1...65535).contains($0) ? $0 : nil }
    }
}

private struct PermissionsTab: View {
    let controller: ServerController

    var body: some View {
        Form {
            Section {
                permission(L10n.text("Screen Recording"), isGranted: controller.hasScreenRecordingAccess,
                           note: L10n.text("Shows windows and plays their sound."), allow: controller.requestScreenRecordingAccess)
                permission(AccessibilityAccess.name, isGranted: controller.hasAccessibilityAccess,
                           note: controller.withAccessibilityGuidance(L10n.text("Types and clicks into windows, follows them, reads menus and notifications.")), allow: controller.requestAccessibilityAccess)
            } footer: {
                Text(L10n.text("Quit and reopen DeskMelt Server after allowing."))
            }
        }
        .formStyle(.grouped)
    }

    private func permission(_ title: String, isGranted: Bool, note: String, allow: @escaping () -> Void) -> some View {
        LabeledContent {
            if isGranted {
                Label(L10n.text("Allowed"), systemImage: "checkmark.circle.fill").foregroundStyle(DeskMeltTheme.success)
            } else {
                Button(L10n.text("Allow…"), action: allow)
            }
        } label: {
            Text(title)
            Text(note)
        }
    }
}

private struct AboutTab: View {
    @State private var hevcEncode: VideoEncodeSupport?
    @State private var h264Encode: VideoEncodeSupport?
    @State private var tailscale: TailscaleProbeStatus?

    var body: some View {
        let versionLine = L10n.text("Version \(version) · Protocol \(Int(ProtocolVersion.current))")
        AboutSystemInfoView(
            appName: "DeskMelt Server",
            versionLine: versionLine,
            tagline: L10n.text("Shares this Mac's windows with DeskMelt on your other devices."),
            systemInfoTitle: L10n.text("System Information"),
            copyHelp: L10n.text("Copy System Information"),
            copiedHelp: L10n.text("Copied"),
            copyHeader: "DeskMelt Server \(version) (Protocol \(Int(ProtocolVersion.current)))",
            rows: systemInfoRows
        ) {
            serverIcon
        }
        .task {
            async let hevc = Task.detached(priority: .utility) { VideoHardwareCapabilities.encodeSupport(for: .hevc) }.value
            async let h264 = Task.detached(priority: .utility) { VideoHardwareCapabilities.encodeSupport(for: .h264) }.value
            async let ts = TailscaleCLI.probeStatus()
            hevcEncode = await hevc
            h264Encode = await h264
            tailscale = await ts
        }
    }

    @ViewBuilder
    private var serverIcon: some View {
        if let image = NSApp.applicationIconImage ?? NSImage(named: NSImage.applicationIconName) {
            Image(nsImage: image)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .frame(width: 64, height: 64)
        } else {
            BrandAppIcon(size: 64)
        }
    }

    private var systemInfoRows: [SystemInfoRow] {
        [
            SystemInfoRow(id: "os", label: L10n.text("OS"), value: SystemInfoOS.current(virtualMachineLabel: L10n.text("Virtual Machine"))),
            encodeRow(id: "hevc", label: L10n.text("HEVC Encode"), support: hevcEncode),
            encodeRow(id: "h264", label: L10n.text("H.264 Encode"), support: h264Encode),
            tailscaleRow(tailscale),
        ]
    }

    private func encodeRow(id: String, label: String, support: VideoEncodeSupport?) -> SystemInfoRow {
        switch support {
        case nil:
            SystemInfoRow(id: id, label: label, value: L10n.text("Checking…"))
        case .hardwareLowLatency:
            SystemInfoRow(id: id, label: label, value: L10n.text("Hardware (Low Latency)"), tone: .success)
        case .hardware:
            SystemInfoRow(id: id, label: label, value: L10n.text("Hardware"), tone: .success)
        case .unavailable:
            SystemInfoRow(id: id, label: label, value: L10n.text("Unavailable"), tone: .danger)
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
