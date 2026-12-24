import CryptoKit
import Foundation
import OSLog

/// Makes the app bundle of a Dock proxy: a copy of `DeskMeltProxy.app` (embedded in DeskMelt) with the remote app's
/// name, its badged icon and a bundle ID of its own. The name in the Dock and the app switcher comes from the bundle
/// and cannot be changed at run time, hence one bundle per remote app. Changing Info.plist breaks the copied
/// signature, so the copy is signed again ad hoc; the proxy needs no permissions (S10). The Dock shows the bundle's
/// file name, so each bundle is `<key>/<name>.app`.
enum ProxyBundleBuilder {
    static let bundleIDPrefix = "com.dmng.deskmelt.proxy."
    /// `.noindex` keeps the bundles out of Spotlight (S10-7).
    static let directory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("DeskMelt/Proxies.noindex", isDirectory: true)
    private static let hashKey = "DMProxyHash"
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "DockProxy")

    struct Request: Sendable {
        /// Names the bundle (file name and bundle ID).
        let key: String
        let displayName: String
        /// Nil uses the generic app icon.
        let iconPNG: Data?
        var launchKey: UUID? = nil
        var clientURL: URL? = nil
    }

    static var template: URL {
        Bundle.main.bundleURL.appendingPathComponent("Contents/Library/Helpers/DeskMeltProxy.app", isDirectory: true)
    }

    static func key(for stableKey: String) -> String {
        SHA256.hash(data: Data(stableKey.utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    /// `/` and `:` cannot be in a file name (Finder shows `:` as `/`).
    static func bundleURL(key: String, displayName: String) -> URL {
        let name = displayName.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
        return directory.appendingPathComponent(key, isDirectory: true).appendingPathComponent("\(name).app", isDirectory: true)
    }

    /// Whether a bundle for `key` exists, whatever its icon; used while the icon has not arrived yet.
    static func exists(key: String, displayName: String) -> Bool {
        FileManager.default.fileExists(atPath: bundleURL(key: key, displayName: displayName)
            .appendingPathComponent("Contents/Info.plist").path)
    }

    /// Returns the bundle, made again only when its name, icon or the template changed. Slow (copies and signs):
    /// call it off the main thread.
    static func build(_ request: Request) -> URL? {
        let bundle = bundleURL(key: request.key, displayName: request.displayName)
        let infoURL = bundle.appendingPathComponent("Contents/Info.plist")
        let hash = contentHash(request)
        if let info = NSDictionary(contentsOf: infoURL), info[hashKey] as? String == hash { return bundle }

        let fileManager = FileManager.default
        do {
            // Also drops a bundle with an earlier name (the server was renamed).
            let folder = bundle.deletingLastPathComponent()
            remove(folder)
            try fileManager.createDirectory(at: folder, withIntermediateDirectories: true)
            try fileManager.copyItem(at: template, to: bundle)
            guard let info = NSMutableDictionary(contentsOf: infoURL) else { return nil }
            info["CFBundleIdentifier"] = bundleIDPrefix + request.key
            info["CFBundleName"] = request.displayName
            info["CFBundleDisplayName"] = request.displayName
            info["CFBundleIconFile"] = "AppIcon"
            info.removeObject(forKey: "CFBundleIconName")
            info[ProxyLaunchRequest.keyName] = request.launchKey?.uuidString
            info[ProxyLaunchRequest.clientName] = request.clientURL?.absoluteString
            info[hashKey] = hash
            try info.write(to: infoURL)
        } catch {
            logger.error("proxy bundle \(request.displayName, privacy: .public): \(error.localizedDescription, privacy: .public)")
            return nil
        }
        let resources = bundle.appendingPathComponent("Contents/Resources", isDirectory: true)
        try? fileManager.createDirectory(at: resources, withIntermediateDirectories: true)
        guard ProxyIconRenderer.writeICNS(appIconPNG: request.iconPNG, to: resources.appendingPathComponent("AppIcon.icns")) else {
            logger.error("proxy icon \(request.displayName, privacy: .public) failed")
            return nil
        }
        run("/usr/bin/xattr", ["-cr", bundle.path])
        guard run("/usr/bin/codesign", ["--force", "--sign", "-", "--options", "runtime", bundle.path]) else { return nil }
        return bundle
    }

    /// Removes all bundles (the setting was turned off).
    static func removeAll() {
        guard let folders = try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) else { return }
        folders.forEach(remove)
    }

    /// Unregisters the bundles in a key's folder (or a bundle) from LaunchServices and deletes it.
    private static func remove(_ url: URL) {
        let fileManager = FileManager.default
        guard fileManager.fileExists(atPath: url.path) else { return }
        let bundles = url.pathExtension == "app" ? [url]
            : (try? fileManager.contentsOfDirectory(at: url, includingPropertiesForKeys: nil))?.filter { $0.pathExtension == "app" } ?? []
        for bundle in bundles {
            run("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
                ["-u", bundle.path])
        }
        try? fileManager.removeItem(at: url)
    }

    /// Changes with the name, the icon, its drawing and the template (a new DeskMelt build).
    private static func contentHash(_ request: Request) -> String {
        var data = Data(request.displayName.utf8)
        data.append(request.iconPNG ?? Data())
        data.append(Data("icon \(ProxyIconRenderer.version)".utf8))
        data.append(Data("|launch:\(request.launchKey?.uuidString ?? "")|client:\(request.clientURL?.absoluteString ?? "")".utf8))
        let executable = template.appendingPathComponent("Contents/MacOS/DeskMeltProxy")
        if let attributes = try? FileManager.default.attributesOfItem(atPath: executable.path) {
            data.append(Data("\(attributes[.modificationDate] ?? "")|\(attributes[.size] ?? "")".utf8))
        }
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    @discardableResult
    private static func run(_ path: String, _ arguments: [String]) -> Bool {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = arguments
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        do {
            try process.run()
        } catch {
            logger.error("\(path, privacy: .public): \(error.localizedDescription, privacy: .public)")
            return false
        }
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            let output = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            logger.error("\(path, privacy: .public) failed: \(output, privacy: .public)")
            return false
        }
        return true
    }
}
