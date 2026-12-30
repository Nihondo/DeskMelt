import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/session-status.json` are run by `dm-client-core/src/session_status.rs` too
/// (P-session-status): every client shows the same status for the server's session state.
@Suite struct SessionStatusRuleTests {
    private struct Fixture: Decodable {
        struct Case: Decodable {
            var name: String
            var state: RemoteSessionState?
            var supportsUnlock: Bool
            /// The entire screen the window shows, absent for a window.
            var displayWindowID: UInt32?
            /// The user agreed to control administrator windows and prompts (W-136), absent for no.
            var hasConsent: Bool?
            var status: String?
        }
        struct DisplayCase: Decodable {
            var name: String
            var status: String?
            var state: RemoteSessionState?
            var offered: [UInt32]
            var opens: UInt32?
        }
        var cases: [Case]
        var displayCases: [DisplayCase]
    }

    private static func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/session-status.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    private static func status(named name: String?) -> WindowStatus? {
        switch name {
        case "locked": .locked
        case "lockedAtServer": .lockedAtServer
        case "sessionInactive": .sessionInactive
        case "secureDesktopAtServer": .secureDesktopAtServer
        case "systemDialog": .systemDialog
        case "elevatedPromptConsent": .elevatedPromptConsent
        case "elevatedPromptOnDisplay": .elevatedPromptOnDisplay
        default: nil
        }
    }

    @Test func theCasesSharedWithRustGiveTheSameAnswer() throws {
        let fixture = try Self.fixture()
        #expect(fixture.cases.count >= 40)
        for item in fixture.cases {
            #expect(SessionStatusRule.status(state: item.state, supportsUnlock: item.supportsUnlock, displayWindowID: item.displayWindowID,
                                             hasConsent: item.hasConsent ?? false) == Self.status(named: item.status),
                    "\(item.name)")
        }
    }

    @Test func theDisplayCasesSharedWithRustOpenTheSameScreen() throws {
        let fixture = try Self.fixture()
        #expect(fixture.displayCases.count >= 10)
        for item in fixture.displayCases {
            let opens = SessionStatusRule.displayToOpen(status: Self.status(named: item.status), state: item.state,
                                                        offeredWindowIDs: Set(item.offered))
            #expect(opens == item.opens, "\(item.name)")
        }
    }
}
