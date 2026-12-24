import DMProtocol
import Foundation
import Observation

/// The order of launchable apps, independently of the server's catalog.
public enum AppListSortOrder: String, CaseIterable, Codable, Sendable {
    case registered, appName, lastOpened

    public var title: String.LocalizationValue {
        switch self {
        case .registered: "Registered Order"
        case .appName: "App Name"
        case .lastOpened: "Last Opened"
        }
    }
}

/// A bounded, most-recent-first app launch history.
// parity: P-list-history
@MainActor @Observable
public final class AppListHistoryStore {
    struct Entry: Codable, Hashable {
        var hostKey: String
        var bundleID: String
    }

    static let key = "appListHistory"
    public static let perServerLimit = 100
    public static let totalLimit = 1_000
    private(set) var entries: [Entry]
    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let saved = defaults.data(forKey: Self.key).flatMap { try? JSONDecoder().decode([Entry].self, from: $0) } ?? []
        entries = Self.bounded(saved)
    }

    public func forget(hostKey: String) {
        entries.removeAll { $0.hostKey == hostKey }
        save()
    }

    public func record(bundleID: String, hostKey: String) {
        guard !bundleID.isEmpty else { return }
        let entry = Entry(hostKey: hostKey, bundleID: bundleID)
        entries.removeAll { $0 == entry }
        entries.insert(entry, at: 0)
        entries = Self.bounded(entries)
        save()
    }

    public func sorted(_ apps: [LaunchableApp], by order: AppListSortOrder, hostKey: String) -> [LaunchableApp] {
        switch order {
        case .registered:
            return apps
        case .appName:
            return apps.enumerated().sorted { a, b in
                let result = a.element.name.localizedCaseInsensitiveCompare(b.element.name)
                if result != .orderedSame {
                    return result == .orderedAscending
                }
                return a.offset < b.offset
            }.map(\.element)
        case .lastOpened:
            let ranks = Dictionary(uniqueKeysWithValues: entries
                .filter { $0.hostKey == hostKey }
                .enumerated()
                .map { ($0.element.bundleID, $0.offset) })
            func rank(_ app: LaunchableApp) -> Int {
                ranks[app.bundleID] ?? Int.max
            }
            return apps.enumerated().sorted { a, b in
                let rankA = rank(a.element)
                let rankB = rank(b.element)
                if rankA != rankB {
                    return rankA < rankB
                }
                return a.offset < b.offset
            }.map(\.element)
        }
    }

    private static func bounded(_ entries: [Entry]) -> [Entry] {
        var seen: Set<Entry> = []
        var counts: [String: Int] = [:]
        return Array(entries.filter { entry in
            guard seen.insert(entry).inserted, counts[entry.hostKey, default: 0] < perServerLimit else { return false }
            counts[entry.hostKey, default: 0] += 1
            return true
        }.prefix(totalLimit))
    }

    private func save() {
        if let data = try? JSONEncoder().encode(entries) {
            defaults.set(data, forKey: Self.key)
        }
    }
}
