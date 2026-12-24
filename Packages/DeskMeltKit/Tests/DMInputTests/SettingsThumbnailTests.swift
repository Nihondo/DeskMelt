import Foundation
import Testing
@testable import DMInput

/// The small pictures of the settings: every shape stays inside the 160 × 100 grid, each picture draws something, the pictures of
/// one setting differ, and the table is the one Rust (Android, Windows) draws.
@Suite struct SettingsThumbnailTests {
    @Test(arguments: SettingsThumbnail.allCases)
    func shapesStayInsideTheGridAndSomethingIsDrawn(thumbnail: SettingsThumbnail) {
        let shapes = thumbnail.shapes
        #expect(!shapes.isEmpty, "\(thumbnail)")
        for shape in shapes {
            #expect(shape.x >= 0 && shape.y >= 0, "\(thumbnail)")
            #expect(shape.x + shape.width <= SettingsThumbnail.width + 1e-9, "\(thumbnail)")
            #expect(shape.y + shape.height <= SettingsThumbnail.height + 1e-9, "\(thumbnail)")
            #expect(shape.fill != nil || shape.stroke != nil, "\(thumbnail) draws nothing")
        }
    }

    @Test func theChoicesOfOneSettingLookDifferent() {
        let groups: [[SettingsThumbnail]] = [
            [.windowSizeFit, .windowSizeKeep], [.closeStopViewing, .closeOnRemote], [.titleBarMacAbove, .titleBarWindowsOnly],
            [.borderOff, .borderAccent, .borderServer],
            [.cornerTopLeading, .cornerTopTrailing, .cornerBottomLeading, .cornerBottomTrailing],
            [.statisticsCompact, .statisticsDetailed], [.touchDirect, .touchTrackpad],
            [.soundOff, .soundViewedApps, .soundEntireMachine], [.scopeLocal, .scopeEntireScreen, .scopeAlways],
            [.qualityStandard, .qualityHigh, .qualityLow], [.resolutionAutomatic, .resolutionRetina, .resolutionOneX],
            [.fadeScreen, .fadeInactiveWindow, .fadeActiveWindow], [.sendAsKeys, .sendAsController], [.tailscaleOwnDevices, .tailscaleOtherUsers],
        ]
        for group in groups {
            for (index, thumbnail) in group.enumerated() {
                for other in group[(index + 1)...] { #expect(thumbnail.shapes != other.shapes, "\(thumbnail) = \(other)") }
            }
        }
    }

    @Test func theFourCornersPutTheOverlayInThatCorner() {
        func overlay(_ thumbnail: SettingsThumbnail) -> SettingsThumbnail.Shape? {
            thumbnail.shapes.first { $0.fill == .accent }
        }
        let topLeading = overlay(.cornerTopLeading)!, bottomTrailing = overlay(.cornerBottomTrailing)!
        #expect(topLeading.x < 80 && topLeading.y < 50)
        #expect(bottomTrailing.x > 80 && bottomTrailing.y > 50)
        #expect(overlay(.cornerTopTrailing)!.x > 80 && overlay(.cornerTopTrailing)!.y < 50)
        #expect(overlay(.cornerBottomLeading)!.x < 80 && overlay(.cornerBottomLeading)!.y > 50)
    }

    /// The table Rust draws too (`dm-client-core/src/settings_thumbnail.rs`): `DM_UPDATE_FIXTURES=1` writes
    /// `Tests/Fixtures/settings-thumbnail/thumbnails.json`, otherwise it is compared.
    @Test func theTableSharedWithRustIsUnchanged() throws {
        var thumbnails: [String: Any] = [:]
        for thumbnail in SettingsThumbnail.allCases {
            thumbnails[thumbnail.rawValue] = thumbnail.shapes.map { shape -> [String: Any] in
                var entry: [String: Any] = [
                    "kind": shape.kind.rawValue, "x": shape.x, "y": shape.y, "width": shape.width, "height": shape.height,
                    "cornerRadius": shape.cornerRadius, "strokeWidth": shape.strokeWidth, "isDashed": shape.isDashed,
                ]
                if let fill = shape.fill { entry["fill"] = fill.rawValue }
                if let stroke = shape.stroke { entry["stroke"] = stroke.rawValue }
                return entry
            }
        }
        var colors: [String: Any] = [:]
        for role in SettingsThumbnail.Role.allCases {
            guard let light = role.components(isDark: false), let dark = role.components(isDark: true) else { continue }
            colors[role.rawValue] = ["light": light, "dark": dark]
        }
        let data = try JSONSerialization.data(withJSONObject: ["width": SettingsThumbnail.width, "height": SettingsThumbnail.height,
                                                               "thumbnails": thumbnails, "colors": colors],
                                              options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/settings-thumbnail/thumbnails.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        #expect(stored == (try JSONSerialization.jsonObject(with: data) as? NSDictionary), "run with DM_UPDATE_FIXTURES=1 after changing the table")
    }
}
