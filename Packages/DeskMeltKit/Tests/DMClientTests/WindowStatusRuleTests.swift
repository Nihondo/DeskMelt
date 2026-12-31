import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/window-status.json` are run by `dm-client-core/src/window_status.rs` too
/// (P-window-status): every client shows the same status over a remote window.
@Suite struct WindowStatusRuleTests {
    private struct Fixture: Decodable {
        struct Case: Decodable {
            var name: String
            var connection: String?
            var isInputBlocked: Bool
            var isNoticeDismissed: Bool
            var isConsentPostponed: Bool?
            /// `ElevatedInput` (W-136), absent for unavailable.
            var elevatedInput: String?
            var status: String?
        }
        var cases: [Case]
    }

    private static func status(named name: String?) -> WindowStatus? {
        switch name {
        case "reconnecting": .reconnecting
        case "locked": .locked
        case "lockedAtServer": .lockedAtServer
        case "sessionInactive": .sessionInactive
        case "inputBlocked": .inputBlocked
        case "elevatedWindowConsent": .elevatedWindowConsent
        default: nil
        }
    }

    @Test func theCasesSharedWithRustGiveTheSameAnswer() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/window-status.json")
        let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
        #expect(fixture.cases.count >= 28)
        for item in fixture.cases {
            let elevated: ElevatedInput = switch item.elevatedInput {
            case "needsConsent": .needsConsent
            case "allowed": .allowed
            default: .unavailable
            }
            let result = WindowStatusRule.status(connection: Self.status(named: item.connection),
                                                 isInputBlocked: item.isInputBlocked, isNoticeDismissed: item.isNoticeDismissed,
                                                 isConsentPostponed: item.isConsentPostponed ?? false,
                                                 elevated: elevated)
            #expect(result == Self.status(named: item.status), "\(item.name)")
        }
    }
}
