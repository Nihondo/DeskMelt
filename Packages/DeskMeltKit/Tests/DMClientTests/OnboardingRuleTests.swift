import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/onboarding/cases.json` are run by `dm-client-core/src/onboarding.rs` too (P-onboarding).
@Suite struct OnboardingRuleTests {
    private struct Fixture: Decodable {
        struct Welcome: Decodable { var name: String; var showsWelcomeOnLaunch: Bool; var isSuppressed: Bool; var shows: Bool }
        struct LaunchOrder: Decodable { var name: String; var showsWelcome: Bool; var asksWhichKeyboard: Bool; var first: String? }
        struct Hint: Decodable { var name: String; var event: String; var seenHints: [String]; var hint: String? }
        struct Marking: Decodable { var name: String; var seenHints: [String]; var hint: String; var result: [String] }
        var welcome: [Welcome]
        var launchOrder: [LaunchOrder]
        var hints: [Hint]
        var marking: [Marking]
    }

    private static func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/onboarding/cases.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    @Test func theCasesSharedWithRustGiveTheSameAnswer() throws {
        let fixture = try Self.fixture()
        for item in fixture.welcome {
            #expect(OnboardingRule.showsWelcome(showsWelcomeOnLaunch: item.showsWelcomeOnLaunch, isSuppressed: item.isSuppressed) == item.shows,
                    "\(item.name)")
        }
        for item in fixture.launchOrder {
            #expect(OnboardingRule.firstLaunchSheet(showsWelcome: item.showsWelcome, asksWhichKeyboard: item.asksWhichKeyboard)?.rawValue == item.first,
                    "\(item.name)")
        }
        for item in fixture.hints {
            let event = try #require(OnboardingEvent(rawValue: item.event), "\(item.name)")
            #expect(OnboardingRule.hint(for: event, seenHints: item.seenHints)?.rawValue == item.hint, "\(item.name)")
        }
        for item in fixture.marking {
            let hint = try #require(OnboardingHint(rawValue: item.hint), "\(item.name)")
            #expect(OnboardingRule.marking(hint, seen: item.seenHints) == item.result, "\(item.name)")
        }
        #expect(Set(fixture.hints.map(\.event)) == Set(OnboardingEvent.allCases.map(\.rawValue)))
    }
}
