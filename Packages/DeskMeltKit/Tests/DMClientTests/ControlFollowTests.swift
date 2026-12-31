import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// `Tests/Fixtures/stage/control-follow.json` is walked by `dm-client-core/src/control_follow.rs` too (P-control-follow).
@Suite struct ControlFollowTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/stage/control-follow.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func id(_ value: Any?) -> UInt32? { (value as? NSNumber)?.uint32Value }
    private static func ids(_ value: Any?) -> [UInt32] { (value as? [NSNumber] ?? []).map(\.uint32Value) }

    private static func describe(_ action: ControlFollow.Action) -> [NSObject] {
        switch action {
        case .open(let id): ["open" as NSString, NSNumber(value: id)]
        case .show(let id): ["show" as NSString, NSNumber(value: id)]
        case .close(let id): ["close" as NSString, NSNumber(value: id)]
        }
    }

    @Test func theWalksSharedWithRust() throws {
        let walks = try #require(try Self.fixture()["walks"] as? [[String: Any]])
        #expect(walks.count >= 15)
        for walk in walks {
            var follow = ControlFollow(open: Self.ids(walk["open"]), shown: Self.id(walk["shown"]),
                                       followsOthers: walk["followsOthers"] as? Bool ?? false)
            for (index, step) in (walk["steps"] as? [[String: Any]] ?? []).enumerated() {
                let label = "\(walk["name"] ?? "") #\(index) \(step["op"] ?? "")"
                let window = Self.id(step["window"])
                var actions: [ControlFollow.Action] = []
                switch step["op"] as? String {
                case "listed": actions = follow.listed(displays: Self.ids(step["displays"]), frontmost: Self.id(step["frontmost"]))
                case "told": actions = follow.told(target: Self.id(step["target"]))
                case "choose": actions = follow.choose(window.map(ControlFollow.Choice.window) ?? .automatic)
                case "opened": actions = follow.opened(window ?? 0)
                case "failed": actions = follow.failed(window)
                case "ended": actions = follow.ended(window ?? 0)
                case "renamed": follow.renamed(window ?? 0, to: Self.id(step["to"]) ?? 0)
                case "openedByInput": actions = follow.openedByInput(window ?? 0)
                case "disconnected": follow.disconnected()
                case "connected": follow.connected(followsOthers: step["followsOthers"] as? Bool ?? false, keepsWindows: step["keepsWindows"] as? Bool ?? false)
                case "finish": actions = follow.finish()
                default: Issue.record("\(label): unknown step")
                }
                let expected = step["do"] as? [[NSObject]]
                #expect(actions.map(Self.describe) == expected, "\(label)")
                #expect(follow.shown == Self.id(step["shown"]), "\(label): shown")
                let choice: ControlFollow.Choice = Self.id(step["choice"]).map(ControlFollow.Choice.window) ?? .automatic
                #expect(follow.choice == choice, "\(label): choice")
            }
        }
    }

    @Test func theScreensBesideOne() throws {
        func rect(_ value: Any?) -> CGRect {
            let numbers = (value as? [NSNumber] ?? []).map(\.doubleValue)
            return CGRect(x: numbers[0], y: numbers[1], width: numbers[2], height: numbers[3])
        }
        for item in try #require(try Self.fixture()["neighbors"] as? [[String: Any]]) {
            let areas = ControlFollow.neighbors(of: rect(item["display"]), among: (item["displays"] as? [Any] ?? []).map(rect))
            #expect(areas == (item["areas"] as? [Any] ?? []).map(rect))
        }
        #expect(try ControlFollow.remotePointsPerFingerPoint == (Self.fixture()["remotePointsPerFingerPoint"] as? NSNumber)?.doubleValue)
    }
}
