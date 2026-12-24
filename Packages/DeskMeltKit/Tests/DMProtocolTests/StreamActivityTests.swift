import Foundation
import Testing
@testable import DMProtocol

@Suite struct StreamActivityTests {
    @Test func aMinimizedWindowIsSuspendedWhateverTheClientAsked() {
        for activity in StreamActivity.allCases {
            #expect(activity.effective(isMinimized: true) == .suspended)
            #expect(activity.effective(isMinimized: false) == activity)
        }
    }

    @Test func anActiveStreamNeverHoldsFrames() {
        #expect(!StreamActivity.active.holdsFrame(secondsSinceLastSent: 0, backgroundInterval: 0.5, needsKeyFrame: false))
    }

    @Test func aBackgroundStreamWaitsForItsInterval() {
        #expect(StreamActivity.background.holdsFrame(secondsSinceLastSent: 0.1, backgroundInterval: 0.5, needsKeyFrame: false))
        #expect(!StreamActivity.background.holdsFrame(secondsSinceLastSent: 0.5, backgroundInterval: 0.5, needsKeyFrame: false))
        #expect(!StreamActivity.background.holdsFrame(secondsSinceLastSent: 3, backgroundInterval: 0.5, needsKeyFrame: false))
    }

    @Test func aSuspendedStreamHoldsEverything() {
        #expect(StreamActivity.suspended.holdsFrame(secondsSinceLastSent: 100, backgroundInterval: 0.5, needsKeyFrame: false))
    }

    @Test func aKeyFrameThatIsDueGoesOutAtEveryLevel() {
        for activity in StreamActivity.allCases {
            #expect(!activity.holdsFrame(secondsSinceLastSent: 0, backgroundInterval: 0.5, needsKeyFrame: true))
        }
    }

    @Test func theActivityIsEncodedAsItsName() throws {
        let data = try JSONEncoder().encode(StreamActivity.background)
        #expect(String(decoding: data, as: UTF8.self) == "\"background\"")
    }
}
