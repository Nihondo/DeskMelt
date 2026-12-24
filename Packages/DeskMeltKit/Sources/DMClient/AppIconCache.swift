import Foundation

/// The app icons that servers sent, kept on disk so that a new connection shows them at once instead of waiting for the
/// app list and one request per app (G-46). The connection still asks for every icon afterwards: an icon that changed
/// replaces its copy here, and an app the server no longer has an icon for loses it.
///
/// `index.json` maps each server (`host:port`) and bundle ID to a PNG file named by a UUID. A bundle ID cannot be the
/// file name: on a Windows server it is a path or an AppUserModelID. The least recently used icons go first when there
/// are too many. Every file is written whole and then moved into place, so an interrupted write leaves the old copy
/// (or a stray file that the next launch removes). All state is confined to one serial queue.
public final class AppIconCache: @unchecked Sendable {
    struct Entry: Codable, Equatable {
        var file: String
        /// Seconds since 1970 of the last time the icon was stored or loaded.
        var lastUsed: Int
        /// The app's `LaunchableApp.modifiedAt` when the icon was kept: while the server lists the same date, the icon is
        /// still the app's and need not be asked for. Nil when the server did not say.
        var modifiedAt: Int64?
    }

    /// An icon kept on disk with the date of the app it belongs to.
    public struct Icon: Equatable, Sendable {
        public var png: Data
        public var modifiedAt: Int64?

        public init(png: Data, modifiedAt: Int64? = nil) {
            self.png = png
            self.modifiedAt = modifiedAt
        }
    }

    public static let perServerLimit = 256
    public static let totalLimit = 2_000
    /// A larger icon is not kept (a server's 512 px PNG is far below this).
    static let largestIcon = 2_000_000

    /// Under the caches folder, which is outside Dropbox and which the system may empty.
    public static var defaultRoot: URL {
        (FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory)
            .appending(path: "DeskMelt/AppIcons", directoryHint: .isDirectory)
    }

    private let root: URL
    private let clock: @Sendable () -> Date
    private let perServerLimit: Int
    private let totalLimit: Int
    private let queue = DispatchQueue(label: "com.dmng.deskmelt.AppIconCache", qos: .utility)
    private var index: [String: [String: Entry]] = [:]
    private var isLoaded = false

    public init(root: URL = AppIconCache.defaultRoot, clock: @escaping @Sendable () -> Date = { Date() },
                perServerLimit: Int = AppIconCache.perServerLimit, totalLimit: Int = AppIconCache.totalLimit) {
        self.root = root
        self.clock = clock
        self.perServerLimit = perServerLimit
        self.totalLimit = totalLimit
    }

    /// The icons kept for a server, by bundle ID. Empty when there are none (or the index cannot be read).
    public func load(hostKey: String) async -> [String: Icon] {
        await withCheckedContinuation { continuation in
            queue.async { continuation.resume(returning: self.loadIcons(hostKey: hostKey)) }
        }
    }

    /// Keeps the icon of an app, replacing an earlier one, with the date the server listed the app with. Returns at
    /// once; the file is written in the background.
    public func store(_ png: Data, bundleID: String, hostKey: String, modifiedAt: Int64? = nil) {
        guard !bundleID.isEmpty, !png.isEmpty, png.count <= Self.largestIcon else { return }
        queue.async { self.save(png, bundleID: bundleID, hostKey: hostKey, modifiedAt: modifiedAt) }
    }

    /// Drops the icon of an app (the server has none).
    public func remove(bundleID: String, hostKey: String) {
        queue.async { self.removeIcon(bundleID: bundleID, hostKey: hostKey) }
    }

    /// Drops every icon of a server (it is forgotten).
    public func forget(hostKey: String) {
        queue.async { self.forgetIcons(hostKey: hostKey) }
    }

    /// Returns when everything asked for before is done. For tests.
    func flush() async {
        await withCheckedContinuation { continuation in
            queue.async { continuation.resume() }
        }
    }

    // MARK: Queue

    private var indexURL: URL { root.appending(path: "index.json") }

    private func timestamp() -> Int { Int(clock().timeIntervalSince1970) }

    /// A file name from the index must stay inside the folder.
    private func isPlainName(_ name: String) -> Bool {
        !name.isEmpty && name != "." && name != ".." && !name.contains("/")
    }

    /// Reads the index the first time, and tidies up after an interrupted write: entries whose file is gone, and PNG
    /// files that no entry names.
    private func prepare() {
        guard !isLoaded else { return }
        isLoaded = true
        if let data = try? Data(contentsOf: indexURL),
           let saved = try? JSONDecoder().decode([String: [String: Entry]].self, from: data) {
            index = saved
        }
        let files = Set((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? [])
        for (hostKey, icons) in index {
            let present = icons.filter { isPlainName($0.value.file) && files.contains($0.value.file) }
            index[hostKey] = present.isEmpty ? nil : present
        }
        let named = Set(index.values.flatMap { $0.values.map(\.file) })
        for file in files where file.hasSuffix(".png") && !named.contains(file) { removeFile(file) }
    }

    private func loadIcons(hostKey: String) -> [String: Icon] {
        prepare()
        guard var icons = index[hostKey] else { return [:] }
        var loaded: [String: Icon] = [:]
        let now = timestamp()
        for (bundleID, entry) in icons {
            guard let data = try? Data(contentsOf: root.appending(path: entry.file)), !data.isEmpty else {
                icons[bundleID] = nil
                continue
            }
            loaded[bundleID] = Icon(png: data, modifiedAt: entry.modifiedAt)
            icons[bundleID]?.lastUsed = now
        }
        index[hostKey] = icons.isEmpty ? nil : icons
        writeIndex()
        return loaded
    }

    private func save(_ png: Data, bundleID: String, hostKey: String, modifiedAt: Int64?) {
        prepare()
        let file = UUID().uuidString + ".png"
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            try png.write(to: root.appending(path: file), options: .atomic)
        } catch {
            return
        }
        var obsolete = index[hostKey]?[bundleID].map { [$0.file] } ?? []
        index[hostKey, default: [:]][bundleID] = Entry(file: file, lastUsed: timestamp(), modifiedAt: modifiedAt)
        obsolete += pruneToLimits()
        writeIndex()
        obsolete.forEach(removeFile)
    }

    private func removeIcon(bundleID: String, hostKey: String) {
        prepare()
        guard let entry = index[hostKey]?[bundleID] else { return }
        index[hostKey]?[bundleID] = nil
        if index[hostKey]?.isEmpty == true { index[hostKey] = nil }
        writeIndex()
        removeFile(entry.file)
    }

    private func forgetIcons(hostKey: String) {
        prepare()
        guard let icons = index.removeValue(forKey: hostKey) else { return }
        writeIndex()
        icons.values.forEach { removeFile($0.file) }
    }

    /// Drops the least recently used icons of a server over `perServerLimit`, then of all over `totalLimit`. Returns the
    /// files to delete once the index no longer names them.
    private func pruneToLimits() -> [String] {
        var removed: [String] = []
        func drop(_ hostKey: String, _ bundleID: String) {
            if let entry = index[hostKey]?[bundleID] { removed.append(entry.file) }
            index[hostKey]?[bundleID] = nil
        }
        func isOlder(_ a: (host: String, id: String, entry: Entry), _ b: (host: String, id: String, entry: Entry)) -> Bool {
            (a.entry.lastUsed, a.host, a.id) < (b.entry.lastUsed, b.host, b.id)
        }
        for (hostKey, icons) in index where icons.count > perServerLimit {
            let ordered = icons.map { (host: hostKey, id: $0.key, entry: $0.value) }.sorted(by: isOlder)
            for old in ordered.prefix(icons.count - perServerLimit) { drop(old.host, old.id) }
        }
        let total = index.values.reduce(0) { $0 + $1.count }
        if total > totalLimit {
            let ordered = index.flatMap { hostKey, icons in icons.map { (host: hostKey, id: $0.key, entry: $0.value) } }.sorted(by: isOlder)
            for old in ordered.prefix(total - totalLimit) { drop(old.host, old.id) }
        }
        index = index.filter { !$0.value.isEmpty }
        return removed
    }

    private func writeIndex() {
        guard let data = try? JSONEncoder().encode(index) else { return }
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try? data.write(to: indexURL, options: .atomic)
    }

    private func removeFile(_ name: String) {
        guard isPlainName(name) else { return }
        try? FileManager.default.removeItem(at: root.appending(path: name))
    }
}
