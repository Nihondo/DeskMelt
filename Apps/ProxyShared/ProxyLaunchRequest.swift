import AppKit

/// Metadata shared by the generated bundle and its standalone bootstrap process.
struct ProxyLaunchRequest {
    static let keyName = "DMProxyLaunchKey"
    static let clientName = "DMProxyClientURL"
    static let clientBundleID = "com.dmng.deskmelt.DeskMeltClient"
    let key: UUID
    let clientURL: URL?

    init?(info: [String: Any]) {
        guard let value = info[Self.keyName] as? String, let key = UUID(uuidString: value) else { return nil }
        self.key = key
        clientURL = (info[Self.clientName] as? String).flatMap(URL.init(string:)).flatMap { $0.isFileURL ? $0 : nil }
    }

    var url: URL { URL(string: "deskmelt://launch/\(key.uuidString.lowercased())")! }

    @MainActor
    func forward(completion: @escaping @MainActor (Error?) -> Void) {
        // Prefer the copy that made this proxy; LaunchServices can find it again after a move.
        let saved = clientURL.flatMap { Bundle(url: $0)?.bundleIdentifier == Self.clientBundleID ? $0 : nil }
        guard let client = saved ?? NSWorkspace.shared.urlForApplication(withBundleIdentifier: Self.clientBundleID) else {
            completion(CocoaError(.fileNoSuchFile))
            return
        }
        NSWorkspace.shared.open([url], withApplicationAt: client, configuration: Self.openConfiguration()) { _, error in
            DispatchQueue.main.async { completion(error) }
        }
    }

    static func openConfiguration() -> NSWorkspace.OpenConfiguration {
        let configuration = NSWorkspace.OpenConfiguration()
        // The client orders/activates the launched remote window after it exists, not its server list now.
        configuration.activates = false
        configuration.addsToRecentItems = false
        return configuration
    }

}
