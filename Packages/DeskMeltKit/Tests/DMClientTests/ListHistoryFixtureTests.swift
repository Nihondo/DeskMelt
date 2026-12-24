import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The scenarios of `Tests/Fixtures/client/list-history.json` (P-list-history), run by `dm-client-core/src/window_list.rs`
/// and `app_list.rs` too: the window and app list histories keep, forget and order the same way on every client. Every
/// record saves the whole history, so the long ranges yield the main actor between records: other suites wait on it.
@MainActor @Suite struct ListHistoryFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/list-history.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func freshDefaults() -> UserDefaults {
        let name = "list-history-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    private static func instance(_ value: Any?) -> UUID? {
        (value as? Int).flatMap { UUID(uuidString: String(format: "00000000-0000-0000-0000-%012llx", $0)) }
    }

    @Test func theWindowScenariosSharedWithRust() async throws {
        let scenarios = try #require(try Self.fixture()["window"] as? [[String: Any]])
        #expect(scenarios.count == 8)
        for scenario in scenarios {
            let name = scenario["name"] as? String ?? "?"
            let defaults = Self.freshDefaults()
            var history = WindowListHistoryStore(defaults: defaults)
            for op in try #require(scenario["ops"] as? [[String: Any]]) {
                if let r = op["record"] as? [String: Any] {
                    history.record(Self.window(r["window"] as? Int ?? 0, process: r["process"] as? Int ?? 0),
                                   hostKey: r["host"] as? String ?? "", instanceID: Self.instance(r["instance"]))
                } else if let r = op["recordRange"] as? [String: Any] {
                    for id in (r["from"] as? Int ?? 0)...(r["to"] as? Int ?? 0) {
                        history.record(Self.window(id), hostKey: r["host"] as? String ?? "", instanceID: Self.instance(r["instance"]))
                        await Task.yield()
                    }
                } else if let r = op["begin"] as? [String: Any] {
                    history.begin(hostKey: r["host"] as? String ?? "", instanceID: Self.instance(r["instance"]))
                } else if let host = op["forget"] as? String {
                    history.forget(hostKey: host)
                } else if op["reload"] != nil {
                    history = WindowListHistoryStore(defaults: defaults)
                } else {
                    let sort = try #require(op["sort"] as? [String: Any])
                    let order = try #require(WindowListSortOrder(rawValue: sort["order"] as? String ?? ""))
                    let windows = try #require(sort["windows"] as? [[Any]]).map { w in
                        Self.window(w[0] as? Int ?? 0, app: w[1] as? String ?? "", title: w[2] as? String ?? "",
                                    isDisplay: w[3] as? Bool ?? false)
                    }
                    let sorted = history.sorted(windows, by: order, hostKey: sort["host"] as? String ?? "",
                                                instanceID: Self.instance(sort["instance"]))
                    #expect(sorted.map { Int($0.windowID) } == op["expected"] as? [Int], "\(name)")
                }
            }
        }
    }

    @Test func theAppScenariosSharedWithRust() async throws {
        let scenarios = try #require(try Self.fixture()["app"] as? [[String: Any]])
        #expect(scenarios.count == 5)
        for scenario in scenarios {
            let name = scenario["name"] as? String ?? "?"
            let defaults = Self.freshDefaults()
            var history = AppListHistoryStore(defaults: defaults)
            for op in try #require(scenario["ops"] as? [[String: Any]]) {
                if let r = op["record"] as? [String: Any] {
                    history.record(bundleID: r["bundle"] as? String ?? "", hostKey: r["host"] as? String ?? "")
                } else if let r = op["recordRange"] as? [String: Any] {
                    for n in (r["from"] as? Int ?? 0)...(r["to"] as? Int ?? 0) {
                        history.record(bundleID: "\(r["prefix"] as? String ?? "")\(n)", hostKey: r["host"] as? String ?? "")
                        await Task.yield()
                    }
                } else if let host = op["forget"] as? String {
                    history.forget(hostKey: host)
                } else if op["reload"] != nil {
                    history = AppListHistoryStore(defaults: defaults)
                } else {
                    let sort = try #require(op["sort"] as? [String: Any])
                    let order = try #require(AppListSortOrder(rawValue: sort["order"] as? String ?? ""))
                    let apps = try #require(sort["apps"] as? [[String]]).map {
                        LaunchableApp(bundleID: $0[0], name: $0[1], isRunning: false, isInDock: true)
                    }
                    let sorted = history.sorted(apps, by: order, hostKey: sort["host"] as? String ?? "")
                    #expect(sorted.map(\.bundleID) == op["expected"] as? [String], "\(name)")
                }
            }
        }
    }

    private static func window(_ id: Int, process: Int = 1, app: String = "A", title: String = "x",
                               isDisplay: Bool = false) -> WindowInfo {
        WindowInfo(windowID: UInt32(id), processID: Int32(process), bundleID: nil, appName: app, title: title,
                   frame: CGRect(x: 0, y: 0, width: 100, height: 100), displayID: isDisplay ? 1 : nil)
    }
}
