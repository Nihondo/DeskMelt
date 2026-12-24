import DMInput
import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/user-opened-window.json` are run by `dm-core/src/user_opened_window.rs` too
/// (P-user-opened-window).
@Suite struct UserOpenedWindowRuleTests {
    private struct Fixture: Decodable {
        struct Case: Decodable {
            var name: String
            var candidate: UserOpenedWindowRule.Candidate
            var decision: UserOpenedWindowRule.Decision
        }
        struct Chain: Decodable {
            struct Event: Decodable {
                var generation: UInt64
                var sinceOperation: Double
                var sincePreviousWindow: Double?
                var inTime: Bool
            }
            var name: String
            var events: [Event]
        }
        var operationWindow: Double
        var followingWindow: Double
        var longestChain: Double
        var cases: [Case]
        var chains: [Chain]
    }

    private static func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/user-opened-window.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    @Test func theCasesSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(fixture.operationWindow == UserOpenedWindowRule.operationWindow)
        #expect(fixture.followingWindow == UserOpenedWindowRule.followingWindow)
        #expect(fixture.longestChain == UserOpenedWindowRule.longestChain)
        #expect(fixture.cases.count >= 25)
        for item in fixture.cases {
            #expect(UserOpenedWindowRule.decide(item.candidate) == item.decision, "\(item.name)")
        }
    }

    @Test func theWindowChainsSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(fixture.chains.count >= 7)
        for chain in fixture.chains {
            var windows = UserOpenedWindowRule.WindowChain()
            for (index, event) in chain.events.enumerated() {
                let gap = windows.note(generation: event.generation, sinceOperation: event.sinceOperation)
                let label = "\(chain.name) #\(index)"
                #expect((gap == nil) == (event.sincePreviousWindow == nil), "\(label)")
                if let gap, let expected = event.sincePreviousWindow { #expect(abs(gap - expected) < 1e-9, "\(label)") }
                #expect(UserOpenedWindowRule.isInOperationTime(sinceOperation: event.sinceOperation, sincePreviousWindow: gap)
                    == event.inTime, "\(label)")
            }
        }
    }

    @Test func onlyPressesAreOperations() {
        let point = NormalizedPoint(x: 0.5, y: 0.5)
        #expect(UserOpenedWindowRule.operationKind(of: .mouseDown(button: .left, position: point, clickCount: 1, modifiers: 0)) == .click)
        #expect(UserOpenedWindowRule.operationKind(of: .key(keyCode: 43, isDown: true, isRepeat: false, modifiers: 0)) == .key)
        #expect(UserOpenedWindowRule.operationKind(of: .text("a")) == .key)
        #expect(UserOpenedWindowRule.operationKind(of: .key(keyCode: 43, isDown: false, isRepeat: false, modifiers: 0)) == nil)
        #expect(UserOpenedWindowRule.operationKind(of: .key(keyCode: 43, isDown: true, isRepeat: true, modifiers: 0)) == nil)
        #expect(UserOpenedWindowRule.operationKind(of: .mouseMove(position: point, modifiers: 0)) == nil)
        #expect(UserOpenedWindowRule.operationKind(of: .mouseUp(button: .left, position: point, clickCount: 1, modifiers: 0)) == nil)
        #expect(UserOpenedWindowRule.operationKind(of: .mouseDrag(button: .left, position: point, modifiers: 0)) == nil)
        #expect(UserOpenedWindowRule.operationKind(of: .flagsChanged(keyCode: 55, modifiers: 0)) == nil)
    }
}
