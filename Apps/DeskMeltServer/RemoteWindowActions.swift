import AppKit
import DMLocalization
import DMProtocol

enum RemoteWindowActionError: LocalizedError {
    case windowUnavailable
    case appUnavailable

    var errorDescription: String? {
        switch self {
        case .windowUnavailable: L10n.text("The remote window cannot be closed. Check the server's \(AccessibilityAccess.name) permission.")
        case .appUnavailable: L10n.text("The remote app cannot be quit.")
        }
    }
}

/// List actions use the same shareability policy as streaming and normal app termination, never force quit.
enum RemoteWindowActions {
    @MainActor
    static func close(windowID: UInt32) async throws {
        let (window, _) = try await WindowCatalog.window(windowID)
        guard let processID = window.owningApplication?.processID,
              let element = AXWindowController.element(windowID: windowID, processID: processID, frameHint: window.frame) else {
            throw RemoteWindowActionError.windowUnavailable
        }
        AXWindowController.pressCloseButton(of: element)
        try await Task.sleep(for: .milliseconds(500))
    }

    @MainActor
    static func quit(bundleID: String) async throws {
        guard !bundleID.isEmpty, !OwnApp.isOwn(appID: bundleID) else {
            throw RemoteWindowActionError.appUnavailable
        }
        let apps = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
        guard !apps.isEmpty else { throw RemoteWindowActionError.appUnavailable }
        for app in apps { app.terminate() }
        try await Task.sleep(for: .seconds(1))
    }
}
