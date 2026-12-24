import DMProtocol
import Foundation
import os
import XCTest

final class ServerLogReaderTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_700_000_000)

    private func entries(_ ages: [(TimeInterval, String)]) -> [ServerLogReader.Entry] {
        ages.map { ServerLogReader.Entry(date: now.addingTimeInterval(-$0.0), text: $0.1) }
    }

    private func select(_ list: [ServerLogReader.Entry], _ query: LogQuery) -> ServerLogReader.Selection {
        ServerLogReader.select(list, filter: .init(query: query, now: now))
    }

    /// The cases of `Tests/Fixtures/server/log-query.json`, run by `dm-core/src/log_query.rs` too (P-log-query). The date
    /// of an entry is the timestamp its text starts with, as `ServerLogReader.format` writes it.
    func testTheCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Packages/DeskMeltKit/Tests/Fixtures/server/log-query.json")
        let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss.SSS"
        func entry(_ text: String) throws -> ServerLogReader.Entry {
            ServerLogReader.Entry(date: try XCTUnwrap(formatter.date(from: String(text.prefix(23)))), text: text)
        }
        let now = try XCTUnwrap(formatter.date(from: try XCTUnwrap(fixture["now"] as? String)))
        let cases = try XCTUnwrap(fixture["cases"] as? [[String: Any]])
        XCTAssertEqual(cases.count, 14)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let texts: [String]
            if let lines = item["lines"] as? [String] {
                texts = lines
            } else {
                let g = try XCTUnwrap(item["generate"] as? [String: Any])
                let fill = String(repeating: g["fill"] as? String ?? "", count: g["fillCount"] as? Int ?? 0)
                let withIndex = g["withIndex"] as? Bool ?? false
                texts = (0..<(g["count"] as? Int ?? 0)).map {
                    "\(g["at"] as? String ?? "") \(g["prefix"] as? String ?? "")\(withIndex ? String($0) : "")\(fill)"
                }
            }
            let query = item["query"] as? [String: Any] ?? [:]
            let logQuery = LogQuery(maxLines: (query["maxLines"] as? Int).map { UInt32($0) },
                                    sinceSeconds: query["sinceSeconds"] as? Double, contains: query["contains"] as? String)
            let picked = ServerLogReader.select(try texts.map(entry), filter: .init(query: logQuery, now: now))
            let want = try XCTUnwrap(item["expected"] as? [String: Any])
            XCTAssertEqual(picked.truncated, want["truncated"] as? Bool, name)
            if let lines = want["lines"] as? [String] { XCTAssertEqual(picked.lines, lines, name) }
            if let count = want["count"] as? Int { XCTAssertEqual(picked.lines.count, count, name) }
            if let last = want["last"] as? String { XCTAssertEqual(picked.lines.last, last, name) }
            if let scalars = want["firstScalars"] as? Int {
                XCTAssertEqual(picked.lines.first?.unicodeScalars.count, scalars, name)
                XCTAssertTrue(picked.lines.first?.hasSuffix(want["firstSuffix"] as? String ?? "") ?? false, name)
            }
        }
    }

    func testAnswerIsOldestFirstEvenWhenTheStoreGivesAnotherOrder() {
        let list = entries([(10, "newest"), (300, "oldest"), (100, "middle")])
        XCTAssertEqual(select(list, LogQuery()).lines, ["oldest", "middle", "newest"])
    }

    func testTimestampIsLocalTimeLikeTheWindowsLog() {
        let text = ServerLogReader.timestamp(Date())
        XCTAssertNotNil(text.range(of: #"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}$"#, options: .regularExpression))
    }

    /// The real log store: a line this process just logged under a DeskMelt subsystem comes back, formatted.
    func testReadsALineThisProcessJustLogged() throws {
        let marker = "log-reader-test-\(UUID().uuidString)"
        Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "logreadertest").notice("\(marker, privacy: .public)")
        let found = try ServerLogReader.read(query: LogQuery(maxLines: 50, sinceSeconds: 60, contains: marker))
        // Without a time window the NEWEST lines come back (the store reads from the oldest end), oldest first.
        let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "logreadertest")
        for i in 0..<3 { logger.notice("\(marker, privacy: .public) order \(i, privacy: .public)") }
        let tail = try ServerLogReader.read(query: LogQuery(maxLines: 2, contains: marker))
        XCTAssertEqual(tail.lines.count, 2, "\(tail.lines)")
        XCTAssertTrue(tail.lines[0].hasSuffix("order 1") && tail.lines[1].hasSuffix("order 2"), "\(tail.lines)")
        XCTAssertTrue(tail.truncated)
        XCTAssertEqual(found.lines.count, 1)
        XCTAssertTrue(found.lines.first?.contains("[logreadertest] \(marker)") ?? false, "\(found.lines)")
    }
}
