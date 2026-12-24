import AppKit
import DMProtocol

/// The server's launch list follows the Dock, then includes running apps not pinned there.
enum DockApps {
    @MainActor
    static func list() -> [LaunchableApp] {
        let workspace = NSWorkspace.shared
        let running = workspace.runningApplications
        let runningIDs = Set(running.compactMap(\.bundleIdentifier))
        var seen: Set<String> = []
        var apps: [LaunchableApp] = []

        func append(bundleID: String, name: String?, isInDock: Bool) {
            guard !OwnApp.isOwn(appID: bundleID), !seen.contains(bundleID),
                  let url = workspace.urlForApplication(withBundleIdentifier: bundleID) else { return }
            seen.insert(bundleID)
            let name = name.flatMap { $0.isEmpty ? nil : $0 }
                ?? FileManager.default.displayName(atPath: url.path)
            apps.append(LaunchableApp(bundleID: bundleID, name: name, isRunning: runningIDs.contains(bundleID), isInDock: isInDock,
                                      modifiedAt: modificationDate(of: url)))
        }

        append(bundleID: "com.apple.finder", name: "Finder", isInDock: true)
        for tile in persistentApps() {
            guard let data = tile["tile-data"] as? [String: Any], let bundleID = data["bundle-identifier"] as? String else { continue }
            append(bundleID: bundleID, name: data["file-label"] as? String, isInDock: true)
        }
        for app in running where app.activationPolicy == .regular {
            guard let bundleID = app.bundleIdentifier else { continue }
            append(bundleID: bundleID, name: app.localizedName, isInDock: false)
        }
        return apps
    }

    /// When the app was last changed, in seconds since 1970. The client keeps the icon with it and asks again only when
    /// it differs. `Info.plist` rather than the bundle's folder: the folder's date does not change when a file inside it
    /// is replaced. Nil when neither can be read.
    static func modificationDate(of app: URL) -> Int64? {
        for url in [app.appendingPathComponent("Contents/Info.plist"), app] {
            if let date = try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate {
                return Int64(date.timeIntervalSince1970)
            }
        }
        return nil
    }

    private static func persistentApps() -> [[String: Any]] {
        if let tiles = CFPreferencesCopyAppValue("persistent-apps" as CFString, "com.apple.dock" as CFString) as? [[String: Any]] {
            return tiles
        }
        // A non-sandboxed agent can also read the plist if cfprefsd cannot supply the Dock's domain.
        let url = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Preferences/com.apple.dock.plist")
        guard let data = try? Data(contentsOf: url),
              let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any] else { return [] }
        return plist["persistent-apps"] as? [[String: Any]] ?? []
    }
}
