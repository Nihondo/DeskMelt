import Foundation
import Synchronization

/// Finds the bundle identifier of an installed app from the name a notification banner shows.
///
/// A banner names the app, not its bundle, and in the language of the Mac ("スクリプトエディタ" for Script Editor).
/// `NotificationWatcher` first looks among the running apps and the Dock apps; an app that is neither (its notification
/// came from `osascript`, or the app quit at once) would have no identifier. The application folders are read for it
/// as a last step, so the client gets the identifier too (the icon, the allow list of the MCP helper, the loop guard
/// against the server's own apps). Only the identifier is learned here: launching still needs `DockApps` to offer the
/// app (`AppLauncher.launch`).
///
/// Reading the folders takes about a second on a Mac with many apps, which the main actor (the notification watcher)
/// must not wait for: `warmUp()` reads them in the background when the server starts.
final class InstalledAppIndex: Sendable {
    /// The folders apps are installed in, one level deep (the system apps first, so a user's copy cannot take over a
    /// system app's name).
    static var applicationFolders: [URL] {
        [
            URL(filePath: "/System/Applications"),
            URL(filePath: "/System/Applications/Utilities"),
            URL(filePath: "/Applications"),
            URL(filePath: "/Applications/Utilities"),
            FileManager.default.homeDirectoryForCurrentUser.appending(path: "Applications"),
        ]
    }

    private struct Reading {
        var idsByName: [String: String] = [:]
        var date: Date?
    }

    private let folders: [URL]
    private let refreshInterval: TimeInterval
    private let reading = Mutex(Reading())

    /// - Parameters:
    ///   - folders: Where the apps are.
    ///   - refreshInterval: How long a folder reading stays, in seconds; a name that is not found reads the folders
    ///     again only after this (an app installed since then is found then).
    init(folders: [URL] = InstalledAppIndex.applicationFolders, refreshInterval: TimeInterval = 300) {
        self.folders = folders
        self.refreshInterval = refreshInterval
    }

    /// Reads the folders in the background, so that the first lookup finds them read.
    func warmUp(now: Date = Date()) {
        DispatchQueue.global(qos: .utility).async { [self] in store(Self.read(folders), at: now) }
    }

    /// The identifier of the app named `name`. A name that is not found reads the folders again (on the calling
    /// thread) unless they were read less than `refreshInterval` ago.
    func bundleID(forAppNamed name: String, now: Date = Date()) -> String? {
        guard !name.isEmpty else { return nil }
        let (id, date) = reading.withLock { ($0.idsByName[name], $0.date) }
        if let id { return id }
        if let date, now.timeIntervalSince(date) < refreshInterval { return nil }
        let idsByName = Self.read(folders)
        store(idsByName, at: now)
        return idsByName[name]
    }

    private func store(_ idsByName: [String: String], at date: Date) {
        reading.withLock { $0 = Reading(idsByName: idsByName, date: date) }
    }

    /// Every name an app goes by (its folder name, the name the Finder shows, the display and bundle names of its
    /// `Info.plist` and of the language it is shown in) to its bundle identifier; the first app with a name keeps it.
    private static func read(_ folders: [URL]) -> [String: String] {
        let fileManager = FileManager.default
        var idsByName: [String: String] = [:]
        for folder in folders {
            let urls = (try? fileManager.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
            for url in urls where url.pathExtension == "app" {
                guard let bundle = Bundle(url: url), let id = bundle.bundleIdentifier else { continue }
                var names = [url.deletingPathExtension().lastPathComponent, displayName(of: url)]
                for dictionary in [bundle.localizedInfoDictionary, bundle.infoDictionary] {
                    for key in ["CFBundleDisplayName", "CFBundleName"] {
                        if let name = dictionary?[key] as? String { names.append(name) }
                    }
                }
                for name in names where !name.isEmpty && idsByName[name] == nil { idsByName[name] = id }
            }
        }
        return idsByName
    }

    /// The name the Finder shows, without the `.app` it may carry.
    private static func displayName(of url: URL) -> String {
        let name = FileManager.default.displayName(atPath: url.path)
        return name.hasSuffix(".app") ? String(name.dropLast(4)) : name
    }
}
