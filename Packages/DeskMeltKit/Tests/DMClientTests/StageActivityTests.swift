import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// `Tests/Fixtures/stage/stage-activity.json` is read by `dm-client-core/src/stage_activity.rs` too (P-stage-activity).
/// `DM_UPDATE_FIXTURES=1` writes it: every combination of the rule's inputs.
@Suite struct StageActivityTests {
    private static var cases: [[String: Any]] {
        var cases: [[String: Any]] = []
        for viewing in StageActivity.Viewing.allCases {
            for place in StageActivity.Place.allCases {
                for isStageVisible in [true, false] {
                    for isControlsOnly in [false, true] {
                        let level = StageActivity.level(viewing: viewing, place: place, isStageVisible: isStageVisible,
                                                        isControlsOnly: isControlsOnly)
                        cases.append(["viewing": viewing.rawValue, "place": place.rawValue, "isStageVisible": isStageVisible,
                                      "isControlsOnly": isControlsOnly, "level": level.rawValue])
                    }
                }
            }
        }
        return cases
    }

    @Test func theFixtureSharedWithRustIsUnchanged() throws {
        let data = try JSONSerialization.data(withJSONObject: ["cases": Self.cases], options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/stage/stage-activity.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        let current = try JSONSerialization.jsonObject(with: data) as? NSDictionary
        #expect(stored == current, "run with DM_UPDATE_FIXTURES=1 after changing StageActivity")
    }

    private func level(_ viewing: StageActivity.Viewing, _ place: StageActivity.Place, visible: Bool = true,
                       controlsOnly: Bool = false) -> StreamActivity {
        StageActivity.level(viewing: viewing, place: place, isStageVisible: visible, isControlsOnly: controlsOnly)
    }

    @Test func inTheAppTheWindowOnTheStageAndItsDialogsAreShown() {
        #expect(level(.stage, .shown) == .active)
        #expect(level(.stage, .dialog) == .active)
        #expect(level(.stage, .other) == .background)
        #expect(level(.stage, .shown, visible: false) == .background)
    }

    @Test func pictureInPictureNeedsOnlyTheWindowItself() {
        #expect(level(.pictureInPicture, .shown) == .active)
        #expect(level(.pictureInPicture, .dialog) == .suspended)
        #expect(level(.pictureInPicture, .other) == .suspended)
    }

    @Test func pausedPictureInPictureIsNotWatchedInTheAppEither() {
        func viewing(_ isAppInBackground: Bool, _ pictureInPicture: StageActivity.PictureInPicture) -> StageActivity.Viewing {
            StageActivity.viewing(isAppInBackground: isAppInBackground, pictureInPicture: pictureInPicture)
        }
        #expect(StageActivity.PictureInPicture.allCases.map { viewing(false, $0) } == [.stage, .stage, .nothing])
        #expect(StageActivity.PictureInPicture.allCases.map { viewing(true, $0) } == [.nothing, .pictureInPicture, .nothing])
    }

    @Test func nothingIsSentForWhatNobodyLooksAt() {
        for place in StageActivity.Place.allCases {
            #expect(level(.nothing, place) == .suspended)
            for viewing in StageActivity.Viewing.allCases { #expect(level(viewing, place, controlsOnly: true) == .suspended) }
        }
    }
}
