import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/session-state.json` are run by `dm-protocol/tests/session_state.rs` too
/// (P-accepts-input): both servers refuse injected input in the same session states.
@Suite struct SessionStateFixtureTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/session-state.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count == 5)
        for item in cases {
            let state = RemoteSessionState(isScreenLocked: item["isScreenLocked"] as? Bool ?? false,
                                           isOnConsole: item["isOnConsole"] as? Bool ?? false,
                                           isSecureInputActive: item["isSecureInputActive"] as? Bool)
            #expect(state.acceptsInput == item["acceptsInput"] as? Bool, "\(item)")
        }
    }
}
