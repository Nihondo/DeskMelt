import Foundation
import Testing
@testable import DMClient

struct MCPRegistrationTests {
    @Test func plainPathsAreNotQuoted() {
        #expect(MCPRegistration.claudeCodeCommand(helperPath: "/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp")
                == "claude mcp add deskmelt -- /Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp")
    }

    @Test func pathsWithSpacesQuotesAndNonASCIIAreQuotedForTheShell() {
        #expect(MCPRegistration.shellQuoted("/Users/a b/DeskMelt.app/x") == "'/Users/a b/DeskMelt.app/x'")
        #expect(MCPRegistration.shellQuoted("/Users/it's/x") == "'/Users/it'\\''s/x'")
        #expect(MCPRegistration.shellQuoted("/Users/日本/x") == "'/Users/日本/x'")
        #expect(MCPRegistration.shellQuoted("") == "''")
    }

    @Test func claudeDesktopJSONRoundTripsThePathUnchanged() throws {
        for path in ["/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp", "/Users/a \"b\"/日本 語/x\\y"] {
            let text = MCPRegistration.claudeDesktopJSON(helperPath: path)
            let object = try #require(JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: [String: [String: String]]])
            #expect(object["mcpServers"]?["deskmelt"]?["command"] == path)
        }
        #expect(!MCPRegistration.claudeDesktopJSON(helperPath: "/a/b").contains("\\/"))
    }

    #if os(macOS)
    @Test func helperIsFoundOnlyWhenEmbeddedAndExecutable() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("MCPHelperTests-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let app = root.appendingPathComponent("Test.app")
        let helpers = app.appendingPathComponent("Contents/Helpers")
        try FileManager.default.createDirectory(at: helpers, withIntermediateDirectories: true)
        let bundle = try #require(Bundle(url: app))
        #expect(MCPHelper.bundled(in: bundle) == nil)
        let helper = helpers.appendingPathComponent("deskmelt-mcp")
        try "#!/bin/sh\necho hi\n".write(to: helper, atomically: true, encoding: .utf8)
        #expect(MCPHelper.bundled(in: bundle) == nil)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: helper.path)
        #expect(MCPHelper.bundled(in: bundle)?.path == helper.path)
    }

    @Test func helperProcessResultsAndFailuresReachTheCaller() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("MCPHelperRun-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let script = root.appendingPathComponent("fake-mcp")
        try """
        #!/bin/sh
        case "$1" in
        --print-config-path) echo "/tmp/config.json" ;;
        --init-config) echo "created: /tmp/config.json" ;;
        --check) echo "warning: none"; echo "error: bad" >&2; exit 1 ;;
        esac
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        let helper = MCPHelper(executableURL: script)
        #expect(try await helper.configurationURL().path == "/tmp/config.json")
        #expect(try await helper.prepareConfiguration().path == "/tmp/config.json")
        let result = await helper.check()
        #expect(!result.isOK)
        #expect(result.text == "warning: none\nerror: bad")

        let missing = MCPHelper(executableURL: root.appendingPathComponent("missing"))
        await #expect(throws: MCPHelperError.self) { try await missing.configurationURL() }
    }
    #endif
}
