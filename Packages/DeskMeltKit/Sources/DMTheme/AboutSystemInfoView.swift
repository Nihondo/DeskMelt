import SwiftUI
#if canImport(AppKit) && !targetEnvironment(macCatalyst)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// One row of the System Information section in Settings › About.
public struct SystemInfoRow: Identifiable, Equatable, Sendable {
    public enum Tone: Equatable, Sendable {
        case neutral
        case success
        case warning
        case danger
    }

    public let id: String
    public let label: String
    public let value: String
    public let tone: Tone

    public init(id: String? = nil, label: String, value: String, tone: Tone = .neutral) {
        self.id = id ?? label
        self.label = label
        self.value = value
        self.tone = tone
    }
}

/// Summary status of the local Tailscale CLI shown in Settings › About › System Information.
public enum TailscaleProbeStatus: Equatable, Sendable {
    case connected(String)
    case notLoggedIn
    case notRunning
    case notInstalled
}

/// Human-readable OS & architecture summary for Settings › About › System Information.
public enum SystemInfoOS {
    /// On the main actor: UIKit's `UIDevice` is read there (the About pages call it from their views).
    @MainActor
    public static func current(virtualMachineLabel: String? = nil) -> String {
        #if os(macOS)
        let version = ProcessInfo.processInfo.operatingSystemVersion
        let versionText = version.patchVersion == 0
            ? "\(version.majorVersion).\(version.minorVersion)"
            : "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)"
        #if arch(arm64)
        let arch = "Apple Silicon"
        #elseif arch(x86_64)
        let arch = "Intel"
        #else
        let arch = "Unknown"
        #endif
        if let virtualMachineLabel, isVirtualMachine {
            return "macOS \(versionText) (\(arch), \(virtualMachineLabel))"
        }
        return "macOS \(versionText) (\(arch))"
        #elseif canImport(UIKit)
        return "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)"
        #else
        return ProcessInfo.processInfo.operatingSystemVersionString
        #endif
    }

    #if os(macOS)
    public static var isVirtualMachine: Bool {
        var value: Int32 = 0
        var size = MemoryLayout<Int32>.size
        return sysctlbyname("kern.hv_vmm_present", &value, &size, nil, 0) == 0 && value == 1
    }
    #endif
}

/// Formats the About header and system information rows into plain text for copying.
public enum SystemInfoFormatter {
    public static func plainText(header: String, rows: [SystemInfoRow]) -> String {
        ([header] + rows.map { "\($0.label): \($0.value)" }).joined(separator: "\n")
    }
}

/// A web page the About page links to.
public struct AboutLink: Identifiable {
    public let title: String
    public let url: URL
    public var id: URL { url }

    public init(title: String, url: URL) {
        self.title = title
        self.url = url
    }
}

/// Shared About page with app identity header and a grouped System Information section with a compact copy icon button.
public struct AboutSystemInfoView<Icon: View>: View {
    private let icon: Icon
    private let appName: String
    private let versionLine: String
    private let tagline: String
    private let systemInfoTitle: String
    private let copyHelp: String
    private let copiedHelp: String
    private let copyHeader: String
    private let rows: [SystemInfoRow]
    private let links: [AboutLink]
    @State private var didCopy = false
    @State private var resetTask: Task<Void, Never>?

    public init(
        appName: String,
        versionLine: String,
        tagline: String,
        systemInfoTitle: String,
        copyHelp: String,
        copiedHelp: String,
        copyHeader: String,
        rows: [SystemInfoRow],
        links: [AboutLink] = [],
        @ViewBuilder icon: () -> Icon
    ) {
        self.icon = icon()
        self.appName = appName
        self.versionLine = versionLine
        self.tagline = tagline
        self.systemInfoTitle = systemInfoTitle
        self.copyHelp = copyHelp
        self.copiedHelp = copiedHelp
        self.copyHeader = copyHeader
        self.rows = rows
        self.links = links
    }

    public var body: some View {
        Form {
            Section {
                VStack(spacing: 10) {
                    icon
                    Text(appName).font(.title2.weight(.semibold))
                    Text(versionLine)
                        .foregroundStyle(.secondary)
                    Text(tagline)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .listRowBackground(Color.clear)
            }
            if !rows.isEmpty {
                Section {
                    ForEach(rows) { row in
                        LabeledContent(row.label) {
                            Text(row.value)
                                .foregroundStyle(color(for: row.tone))
                                .multilineTextAlignment(.trailing)
                                .textSelection(.enabled)
                        }
                    }
                } header: {
                    HStack(spacing: 6) {
                        Text(systemInfoTitle)
                        Spacer()
                        Button(action: copySystemInfo) {
                            Image(systemName: didCopy ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 12, weight: .medium))
                                .frame(width: 22, height: 22)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.borderless)
                        .foregroundStyle(didCopy ? DeskMeltTheme.success : .secondary)
                        .help(didCopy ? copiedHelp : copyHelp)
                        .accessibilityLabel(didCopy ? copiedHelp : copyHelp)
                        .accessibilityIdentifier("CopySystemInfo")
                    }
                }
            }
            if !links.isEmpty {
                Section {
                    ForEach(links) { Link($0.title, destination: $0.url) }
                }
            }
        }
        .formStyle(.grouped)
        .onDisappear { resetTask?.cancel() }
    }

    private func color(for tone: SystemInfoRow.Tone) -> Color {
        switch tone {
        case .neutral: .secondary
        case .success: DeskMeltTheme.success
        case .warning: DeskMeltTheme.warning
        case .danger: DeskMeltTheme.danger
        }
    }

    private func copySystemInfo() {
        let text = SystemInfoFormatter.plainText(header: copyHeader, rows: rows)
        #if canImport(AppKit) && !targetEnvironment(macCatalyst)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #elseif canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
        didCopy = true
        resetTask?.cancel()
        resetTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            guard !Task.isCancelled else { return }
            didCopy = false
        }
    }
}
