import CoreGraphics
import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The shared widget rules (G-102): `Tests/Fixtures/widgets/*.json`, run by `dm-client-core` too (P-widget-selection,
/// P-widget-overlay-layout, P-widget-refresh).
@Suite struct WidgetFixtureTests {
    private static func url(_ name: String) -> URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/widgets/\(name).json")
    }

    private static func load(_ name: String) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url(name))) as? [String: Any])
    }

    // MARK: Selection

    @Test func selection() throws {
        let fixture = try Self.load("selection")
        for item in try #require(fixture["cases"] as? [[String: Any]]) {
            let keys = try #require(item["keys"] as? [String])
            let widgets = try #require(item["widgets"] as? [[Any]]).map { pair in
                WidgetInfo(windowID: UInt32(pair[0] as? Int ?? 0), key: pair[1] as? String ?? "", title: "", appName: "",
                           bundleID: "", size: CGSize(width: 164, height: 164))
            }
            let name = item["name"] as? String ?? "?"
            #expect(WidgetSelection.resolve(keys: keys, in: widgets).map { Int($0.windowID) } == item["expected"] as? [Int], "\(name)")
            #expect(WidgetSelection.needsChoosing(keys: keys, in: widgets) == item["needsChoosing"] as? Bool, "\(name)")
        }
        for item in try #require(fixture["toggled"] as? [[String: Any]]) {
            let got = WidgetSelection.toggled(item["keys"] as? [String] ?? [], key: item["key"] as? String ?? "")
            #expect(got == item["expected"] as? [String])
        }
        for item in try #require(fixture["moved"] as? [[String: Any]]) {
            let got = WidgetSelection.moved(item["keys"] as? [String] ?? [], index: item["index"] as? Int ?? 0, by: item["by"] as? Int ?? 0)
            #expect(got == item["expected"] as? [String])
        }
    }

    // MARK: Refresh

    private static func request(_ value: Any?) -> WidgetRefresh.Request? {
        if let name = value as? String, name == "list" { return .list }
        guard let object = value as? [String: Any], let generation = object["generation"] as? Int,
              let ids = object["windowIDs"] as? [Int] else { return nil }
        return .pictures(generation: UInt32(generation), windowIDs: ids.map { UInt32($0) })
    }

    @Test func refresh() throws {
        let fixture = try Self.load("refresh")
        #expect(fixture["interval"] as? Double == WidgetRefresh.interval)
        #expect(fixture["answerTimeout"] as? Double == WidgetRefresh.answerTimeout)
        #expect(fixture["mostWindowIDs"] as? Int == WidgetPictureRequest.mostWindowIDs)
        for walk in try #require(fixture["walks"] as? [[String: Any]]) {
            var refresh = WidgetRefresh()
            let name = walk["name"] as? String ?? "?"
            for (index, step) in try #require(walk["steps"] as? [[String: Any]]).enumerated() {
                let now = step["now"] as? Double ?? 0
                let got: WidgetRefresh.Request?
                switch step["do"] as? String {
                case "show":
                    let mode = (step["mode"] as? String).map { WidgetRefresh.Mode(rawValue: $0)! } ?? .overlay
                    got = refresh.show(now: now, mode: mode)
                    if let token = step["token"] as? Int { #expect(refresh.token == UInt64(token), "\(name) step \(index)") }
                case "hide":
                    let hides = refresh.hide(token: (step["token"] as? Int).map { UInt64($0) } ?? refresh.token)
                    if let expect = step["hides"] as? Bool { #expect(hides == expect, "\(name) step \(index)") }
                    continue
                case "connected": got = refresh.connected(now: now)
                case "disconnected": refresh.disconnected(); continue
                case "tick": got = refresh.tick(now: now)
                case "listed":
                    got = refresh.listed(generation: UInt32(step["generation"] as? Int ?? 0),
                                         wanted: (step["wanted"] as? [Int] ?? []).map { UInt32($0) }, now: now)
                case "pictured":
                    let generation = UInt32(step["generation"] as? Int ?? 0)
                    if let accepts = step["accepts"] as? Bool {
                        #expect(refresh.accepts(generation: generation) == accepts, "\(name) step \(index)")
                    }
                    // The answer names the windows asked for unless the step says otherwise.
                    let windowIDs = (step["windowIDs"] as? [Int]).map { $0.map { UInt32($0) } } ?? refresh.asked
                    got = refresh.pictured(generation: generation, windowIDs: windowIDs,
                                           allSucceeded: step["allSucceeded"] as? Bool ?? true, now: now)
                default:
                    Issue.record("unknown step \(step)")
                    continue
                }
                #expect(got == Self.request(step["expect"]), "\(name) step \(index)")
            }
        }
    }

    // MARK: Layout

    private static func size(_ value: Any?) -> CGSize {
        let pair = value as? [Double] ?? [0, 0]
        return CGSize(width: pair[0], height: pair[1])
    }

    private static func rounded(_ value: Double) -> Double { (value * 1000).rounded() / 1000 }

    private static func encode(_ layout: WidgetOverlayLayout) -> [String: Any] {
        [
            "frames": layout.frames.map { [rounded($0.minX), rounded($0.minY), rounded($0.width), rounded($0.height)] },
            "scale": rounded(layout.scale),
            "contentSize": [rounded(layout.contentSize.width), rounded(layout.contentSize.height)],
            "cornerRadius": rounded(layout.cornerRadius),
        ]
    }

    @Test func layout() throws {
        let url = Self.url("layout")
        var fixture = try Self.load("layout")
        var cases = try #require(fixture["cases"] as? [[String: Any]])
        let updates = ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1"
        for index in cases.indices {
            let sizes = (cases[index]["sizes"] as? [Any] ?? []).map(Self.size)
            let got = Self.encode(WidgetOverlayLayout.make(sizes: sizes, in: Self.size(cases[index]["available"])))
            if updates {
                cases[index]["expected"] = got
            } else {
                let expected = try #require(cases[index]["expected"] as? [String: Any], "\(cases[index]["name"] ?? "?")")
                #expect(NSDictionary(dictionary: expected).isEqual(to: got), "\(cases[index]["name"] ?? "?")")
            }
        }
        if updates {
            fixture["cases"] = cases
            let data = try JSONSerialization.data(withJSONObject: fixture, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            try (data + Data("\n".utf8)).write(to: url)
        }
    }

    @Test func tilesKeepTheirProportionsAndStayInside() {
        let sizes = Array(repeating: CGSize(width: 344, height: 164), count: 5)
        let layout = WidgetOverlayLayout.make(sizes: sizes, in: CGSize(width: 700, height: 500))
        for frame in layout.frames {
            #expect(abs(frame.width / frame.height - 344.0 / 164.0) < 0.0001)
            #expect(frame.minX >= WidgetOverlayLayout.margin - 0.001)
            #expect(frame.maxX <= 700 - WidgetOverlayLayout.margin + 0.001)
        }
        #expect(layout.scale >= WidgetOverlayLayout.minimumScale)
    }
}
