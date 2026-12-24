import Foundation

/// A local launcher contains an opaque key, never credentials or a remote window's temporary ID.
public struct AppLaunchTarget: Codable, Equatable, Sendable, Identifiable {
    public let id: UUID
    public let serverID: String
    public let bundleID: String
    public var name: String

    public var url: URL { URL(string: "deskmelt://launch/\(id.uuidString.lowercased())")! }

    public static func key(from url: URL) -> UUID? {
        guard url.scheme == "deskmelt", url.host == "launch", url.query == nil, url.fragment == nil,
              url.user == nil, url.password == nil, url.port == nil,
              url.pathComponents.count == 2 else { return nil }
        return UUID(uuidString: url.lastPathComponent)
    }
}

/// Saved per client, independently of the transient Dock/menu proxy processes.
@MainActor
public final class AppLaunchStore {
    private struct Document: Codable {
        var version = 1
        var targets: [AppLaunchTarget]
    }

    private static let defaultsKey = "appLaunchTargets"
    private let defaults: UserDefaults
    public private(set) var targets: [AppLaunchTarget]

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        if let data = defaults.data(forKey: Self.defaultsKey),
           let document = try? JSONDecoder().decode(Document.self, from: data), document.version == 1,
           Set(document.targets.map(\.id)).count == document.targets.count,
           Set(document.targets.map { [$0.serverID, $0.bundleID] }).count == document.targets.count,
           document.targets.allSatisfy({ !$0.serverID.isEmpty && !$0.bundleID.isEmpty }) {
            targets = document.targets
        } else {
            targets = []
        }
    }

    @discardableResult
    public func register(serverID: String, bundleID: String, name: String) -> AppLaunchTarget? {
        guard !serverID.isEmpty, !bundleID.isEmpty else { return nil }
        if let index = targets.firstIndex(where: { $0.serverID == serverID && $0.bundleID == bundleID }) {
            if targets[index].name != name {
                targets[index].name = name
                save()
            }
            return targets[index]
        }
        let target = AppLaunchTarget(id: UUID(), serverID: serverID, bundleID: bundleID, name: name)
        targets.append(target)
        save()
        return target
    }

    public func target(key: UUID) -> AppLaunchTarget? { targets.first { $0.id == key } }

    public func forget(serverID: String) {
        targets.removeAll { $0.serverID == serverID }
        save()
    }

    private func save() {
        if let data = try? JSONEncoder().encode(Document(targets: targets)) { defaults.set(data, forKey: Self.defaultsKey) }
    }
}
