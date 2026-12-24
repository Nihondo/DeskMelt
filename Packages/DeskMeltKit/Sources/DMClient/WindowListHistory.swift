import DMProtocol
import Foundation
import Observation

/// The order of window cards, independently of the server's catalog and app list.
public enum WindowListSortOrder: String, CaseIterable, Codable, Sendable {
    case appName, name, lastOpened

    public var title: String.LocalizationValue {
        switch self {
        case .appName: "App Name"
        case .name: "Window Name"
        case .lastOpened: "Last Opened"
        }
    }
}

/// A bounded, most-recent-first history. Unknown server generations live only in memory.
// parity: P-list-history
@MainActor @Observable
public final class WindowListHistoryStore {
    struct Entry: Codable, Hashable {
        var hostKey: String
        var instanceID: UUID?
        var windowID: UInt32
        var processID: Int32
    }

    static let key = "windowListHistory"
    public static let perServerLimit = 100
    public static let totalLimit = 1_000
    private(set) var entries: [Entry]
    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let saved = defaults.data(forKey: Self.key).flatMap { try? JSONDecoder().decode([Entry].self, from: $0) } ?? []
        entries = Self.bounded(saved.filter { $0.instanceID != nil })
    }

    /// Starts a connection epoch; a legacy server must never inherit a previous connection's IDs.
    public func begin(hostKey: String, instanceID: UUID?) {
        entries.removeAll { $0.hostKey == hostKey && (instanceID == nil || $0.instanceID != instanceID) }
        save()
    }

    public func forget(hostKey: String) {
        entries.removeAll { $0.hostKey == hostKey }
        save()
    }

    public func record(_ window: WindowInfo, hostKey: String, instanceID: UUID?) {
        guard !window.isDisplay else { return }
        let entry = Entry(hostKey: hostKey, instanceID: instanceID, windowID: window.windowID, processID: window.processID)
        entries.removeAll { $0 == entry }
        entries.insert(entry, at: 0)
        entries = Self.bounded(entries)
        save()
    }

    /// Displays retain their original order at the front; only regular windows are sorted.
    public func sorted(_ windows: [WindowInfo], by order: WindowListSortOrder,
                       hostKey: String, instanceID: UUID?) -> [WindowInfo] {
        let ranks = Dictionary(uniqueKeysWithValues: entries.enumerated().map { ($0.element, $0.offset) })
        func rank(_ window: WindowInfo) -> Int {
            ranks[Entry(hostKey: hostKey, instanceID: instanceID, windowID: window.windowID, processID: window.processID)] ?? Int.max
        }
        let regular = windows.filter { !$0.isDisplay }.sorted { a, b in
            switch order {
            case .appName: break
            case .name:
                let aName = a.title.isEmpty ? a.appName : a.title
                let bName = b.title.isEmpty ? b.appName : b.title
                if aName != bName { return aName < bName }
            case .lastOpened:
                if rank(a) != rank(b) { return rank(a) < rank(b) }
            }
            return (a.appName, a.title, a.windowID) < (b.appName, b.title, b.windowID)
        }
        return windows.filter(\.isDisplay) + regular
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
        if let data = try? JSONEncoder().encode(entries.filter { $0.instanceID != nil }) {
            defaults.set(data, forKey: Self.key)
        }
    }
}
