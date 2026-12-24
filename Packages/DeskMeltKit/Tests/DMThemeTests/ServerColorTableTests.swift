import DMTheme
import Foundation
import Testing

/// The server colors of `Tests/Fixtures/client/server-color.json` (P-server-color), checked by
/// `dm-client-core/src/server_color.rs` too.
@Suite struct ServerColorTableTests {
    @Test func theColorsSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/server-color.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let colors = try #require(fixture["colors"] as? [[String: [Double]]])
        #expect(colors.count == DeskMeltTheme.serverColorComponents.count)
        #expect(DeskMeltTheme.serverColors.count == colors.count)
        for (index, (color, components)) in zip(colors, DeskMeltTheme.serverColorComponents).enumerated() {
            for (name, values) in [("light", components.light), ("dark", components.dark)] {
                let want = try #require(color[name])
                #expect(zip(values, want).allSatisfy { abs($0 - $1) < 0.001 } && values.count == 3, "\(index) \(name): \(values) vs \(want)")
            }
        }
    }
}
