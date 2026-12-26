import AppKit
import ApplicationServices
import DMLocalization

/// The permission to control other apps, which both Mac apps need for every app.
///
/// macOS 27.3 moved it from Accessibility to "System & App Protection Override" (Accessibility lists only assistive apps
/// now), can limit it to chosen apps, and never prompts for it: the user adds the app in System Settings by hand.
enum AccessibilityAccess {
    enum Scope: Equatable {
        case none
        /// Only apps the user chose (macOS 27.3 and later). `AXIsProcessTrusted()` is true here too.
        case someApps
        case allApps
    }

    static var scope: Scope {
        scope(isTrusted: AXIsProcessTrusted(), isTrustedForAllApps: isTrustedForAllApps)
    }

    /// - Parameter isTrustedForAllApps: Nil when the system does not tell chosen apps from all apps.
    static func scope(isTrusted: Bool, isTrustedForAllApps: Bool?) -> Scope {
        if isTrustedForAllApps ?? isTrusted { return .allApps }
        return isTrusted ? .someApps : .none
    }

    /// Shows the system prompt, or opens the page of System Settings where macOS no longer prompts.
    @MainActor
    static func request() {
        if isProtectionOverride, let settingsURL {
            NSWorkspace.shared.open(settingsURL)
        } else {
            AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt": true] as CFDictionary)
        }
    }

    /// The permission's name in this Mac's System Settings.
    static var name: String {
        isProtectionOverride ? L10n.text("System & App Protection Override") : L10n.text("Accessibility")
    }

    /// What to do in System Settings after "Allow…". Nil when the system prompt explains it, or nothing is left to do.
    static func guidance(for scope: Scope) -> String? {
        guard isProtectionOverride else { return nil }
        // The name System Settings and its app picker show.
        let app = Bundle.main.bundleURL.deletingPathExtension().lastPathComponent
        return switch scope {
        case .none: L10n.text("In System Settings, click +, choose \(app), then choose Override System Protections, not Choose Apps. Click OK for each item and allow it.")
        case .someApps: L10n.text("\(app) can control only some apps. In System Settings, click ⓘ next to it and turn on Control Your Entire Mac and All Apps.")
        case .allApps: nil
        }
    }

    private static var isProtectionOverride: Bool {
        if #available(macOS 27.3, *) { true } else { false }
    }

    /// Opens System & App Protection Override on macOS 27.3; the new Accessibility page is `Privacy_AccessibilityApps`.
    private static let settingsURL = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")

    private static var isTrustedForAllApps: Bool? {
        guard let targetOption, let allApplications else { return nil }
        return AXIsProcessTrustedWithOptions([targetOption: allApplications] as CFDictionary)
    }

    // Looked up at run time, so that the apps still build with an SDK older than macOS 27.3.
    private static let targetOption = stringConstant("kAXTrustedCheckOptionTargetBundleIdentifier")
    private static let allApplications = stringConstant("kAXTrustedCheckTargetAllApplications")

    private static func stringConstant(_ symbol: String) -> String? {
        guard let address = dlsym(UnsafeMutableRawPointer(bitPattern: -2), symbol) else { return nil }
        return address.assumingMemoryBound(to: Unmanaged<CFString>.self).pointee.takeUnretainedValue() as String
    }
}
