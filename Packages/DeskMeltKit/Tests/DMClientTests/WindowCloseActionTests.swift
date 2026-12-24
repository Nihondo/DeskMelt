import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/window-close-action.json` (P-window-close-action), run by
/// `dm-client-core/src/window_close_action.rs` too.
@Suite struct WindowCloseActionTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/window-close-action.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(cases.count == 8)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let requested = try #require(CloseButtonAction(rawValue: item["requested"] as? String ?? ""), "\(name)")
            let expected = try #require(CloseButtonAction(rawValue: item["expected"] as? String ?? ""), "\(name)")
            let got = WindowCloseAction.resolve(requested: requested, isReachable: item["reachable"] as? Bool == true,
                                                isForced: item["forced"] as? Bool == true)
            #expect(got == expected, "\(name)")
        }
    }
}
