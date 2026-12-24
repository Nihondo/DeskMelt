import DMProtocol
import Foundation
import Observation

// parity: P-widget-selection
/// Which of a server's desktop widgets to show (G-102): the user's choice is a list of widget keys, in the order chosen.
public enum WidgetSelection {
    /// The chosen widgets the server has now, in the chosen order. A key the list lacks is skipped, not forgotten: the
    /// widget may come back (another display, a restart of Notification Center).
    public static func resolve(keys: [String], in widgets: [WidgetInfo]) -> [WidgetInfo] {
        var byKey: [String: WidgetInfo] = [:]
        for widget in widgets where byKey[widget.key] == nil { byKey[widget.key] = widget }
        var seen = Set<String>()
        return keys.compactMap { key in
            guard seen.insert(key).inserted else { return nil }
            return byKey[key]
        }
    }

    /// Whether showing the widgets should ask the user to choose first: nothing is chosen, or none of the chosen widgets
    /// is on the server now.
    public static func needsChoosing(keys: [String], in widgets: [WidgetInfo]) -> Bool {
        resolve(keys: keys, in: widgets).isEmpty
    }

    /// The choice with `key` added at the end, or removed when it was chosen.
    public static func toggled(_ keys: [String], key: String) -> [String] {
        keys.contains(key) ? keys.filter { $0 != key } : keys + [key]
    }

    /// The choice with the key at `index` moved by `offset` places (−1 up, +1 down); unchanged when it cannot move.
    public static func moved(_ keys: [String], index: Int, by offset: Int) -> [String] {
        let target = index + offset
        guard keys.indices.contains(index), keys.indices.contains(target), offset != 0 else { return keys }
        var result = keys
        let key = result.remove(at: index)
        result.insert(key, at: target)
        return result
    }
}

/// The chosen widget keys per saved server (`host:port`), kept in the client's defaults.
@MainActor @Observable
public final class WidgetSelectionStore {
    private struct Document: Codable {
        var version = 1
        var servers: [String: [String]]
    }

    static let key = "widgetSelection"
    public private(set) var servers: [String: [String]]
    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        if let data = defaults.data(forKey: Self.key), let document = try? JSONDecoder().decode(Document.self, from: data),
           document.version == 1 {
            servers = document.servers.filter { !$0.key.isEmpty && !$0.value.isEmpty }
        } else {
            servers = [:]
        }
    }

    public func keys(hostKey: String) -> [String] { servers[hostKey] ?? [] }

    public func set(_ keys: [String], hostKey: String) {
        guard !hostKey.isEmpty else { return }
        var unique: [String] = []
        for key in keys where !key.isEmpty && !unique.contains(key) { unique.append(key) }
        servers[hostKey] = unique.isEmpty ? nil : unique
        save()
    }

    public func forget(hostKey: String) {
        guard servers.removeValue(forKey: hostKey) != nil else { return }
        save()
    }

    private func save() {
        if let data = try? JSONEncoder().encode(Document(servers: servers)) { defaults.set(data, forKey: Self.key) }
    }
}
