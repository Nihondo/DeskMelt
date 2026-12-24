import Foundation
import Testing
import DMProtocol

/// The cases of `Tests/Fixtures/server/own-app.json` are run by `dm-core/src/notification.rs` too (P-own-app): the
/// servers and clients of both stacks leave out the same DeskMelt apps.
@Suite struct OwnAppTests {
    @Test func theCasesSharedWithRustRecognizeTheSameApps() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/own-app.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count >= 15)
        for item in cases {
            let id = try #require(item["appID"] as? String)
            #expect(OwnApp.isOwn(appID: id) == (item["expected"] as? Bool), "\(id)")
        }
    }
}
