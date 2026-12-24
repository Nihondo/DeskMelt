import DMProtocol
import Foundation
import OSLog

/// Recent lines of this server's own unified log, for `requestLogs` (protocol 23): the newest lines that match, under
/// hard limits so that one answer stays small. Only this process's entries of DeskMelt's subsystems are read, and
/// values logged as private stay redacted by the system.
enum ServerLogReader {
    static let defaultLines = 200
    static let maxLines = 1000
    /// Longer lines are cut (after this many Unicode scalars) and end with `…`.
    static let maxLineCharacters = 2000
    /// The whole answer; the oldest lines are dropped first.
    static let maxBytes = 256 * 1024
    private static let subsystemPrefix = "com.dmng.deskmelt"

    struct Entry: Equatable {
        var date: Date
        var text: String
    }

    struct Selection: Equatable {
        var lines: [String]
        /// Matching lines were left out (older ones, over a limit).
        var truncated: Bool
    }

    /// The lines to keep: not older than `sinceSeconds` before `now` and containing `contains` (case-insensitive).
    struct Filter {
        let cutoff: Date?
        let needle: String?
        let limit: Int

        init(query: LogQuery, now: Date) {
            let since = query.sinceSeconds.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil }
            cutoff = since.map { now.addingTimeInterval(-$0.rounded(.up)) }
            needle = query.contains.flatMap { $0.isEmpty ? nil : $0.lowercased() }
            limit = min(max(query.maxLines.map(Int.init) ?? ServerLogReader.defaultLines, 1), ServerLogReader.maxLines)
        }

        func matches(_ entry: Entry) -> Bool {
            if let cutoff, entry.date < cutoff { return false }
            if let needle, !entry.text.lowercased().contains(needle) { return false }
            return true
        }
    }

    /// `entries` oldest first. The newest `limit` matches, shortened and capped in size.
    // parity: P-log-query
    static func select(_ entries: [Entry], filter: Filter) -> Selection {
        let matching = entries.enumerated().sorted { ($0.element.date, $0.offset) < ($1.element.date, $1.offset) }
            .map(\.element).filter(filter.matches)
        var truncated = matching.count > filter.limit
        var lines = matching.suffix(filter.limit).map { shorten($0.text) }
        var bytes = lines.reduce(0) { $0 + $1.utf8.count + 1 }
        var drop = 0
        while bytes > maxBytes, drop < lines.count {
            bytes -= lines[drop].utf8.count + 1
            drop += 1
            truncated = true
        }
        lines.removeFirst(drop)
        return Selection(lines: lines, truncated: truncated)
    }

    /// Counts Unicode scalars, like the Windows server.
    private static func shorten(_ line: String) -> String {
        guard line.unicodeScalars.count > maxLineCharacters else { return line }
        return String(String.UnicodeScalarView(line.unicodeScalars.prefix(maxLineCharacters))) + "…"
    }

    /// How far back the first reads go when the query gives no time window; the last pass reads the whole run.
    private static let widening: [TimeInterval?] = [300, 3600, 86_400, nil]

    /// Reads forward from a date (the store seeks by date, which is much quicker than walking from the start). The
    /// store ignores `.reverse` for this process (it starts at the oldest entry whatever the options and position), so
    /// "the newest lines" is found by widening the window until enough matches are in it.
    static func read(query: LogQuery, now: Date = Date()) throws -> Selection {
        let filter = Filter(query: query, now: now)
        let store = try OSLogStore(scope: .currentProcessIdentifier)
        let predicate = NSPredicate(format: "subsystem BEGINSWITH %@", subsystemPrefix)
        func entries(since date: Date?) throws -> [Entry] {
            let position = date.map { store.position(date: $0) }
            var found: [Entry] = []
            for case let entry as OSLogEntryLog in try store.getEntries(at: position, matching: predicate) {
                found.append(Entry(date: entry.date, text: format(entry)))
            }
            return found
        }
        if let cutoff = filter.cutoff {
            return select(try entries(since: cutoff), filter: filter)
        }
        var found: [Entry] = []
        for seconds in widening {
            found = try entries(since: seconds.map { now.addingTimeInterval(-$0) })
            // One more than wanted: the extra one only says that older lines exist, so a wider pass is not needed.
            if found.filter(filter.matches).count > filter.limit { break }
        }
        return select(found, filter: filter)
    }

    private static func format(_ entry: OSLogEntryLog) -> String {
        let level: String
        switch entry.level {
        case .error: level = " ERROR"
        case .fault: level = " FAULT"
        default: level = ""
        }
        return "\(timestamp(entry.date))\(level) [\(entry.category)] \(entry.composedMessage)"
    }

    /// Local time like the Windows server's log: `YYYY-MM-DD HH:MM:SS.mmm`.
    static func timestamp(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss.SSS"
        return formatter.string(from: date)
    }
}
