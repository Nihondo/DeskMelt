import DMClient
import DMLocalization
import SwiftUI

/// What the MCP settings page asks the app to do with AppKit: the page itself stays free of it.
public struct MCPSettingsActions {
    public var open: @MainActor (URL) -> Void
    public var reveal: @MainActor (URL) -> Void
    public var copy: @MainActor (String) -> Void

    public init(open: @escaping @MainActor (URL) -> Void,
                reveal: @escaping @MainActor (URL) -> Void,
                copy: @escaping @MainActor (String) -> Void) {
        self.open = open
        self.reveal = reveal
        self.copy = copy
    }
}

#if os(macOS)
/// Registering DeskMelt's MCP server with AI tools. The tool starts the server itself when it needs it, so there is
/// nothing to start or stop here: this page only finds the program and its configuration file.
struct MCPSettingsView: View {
    let helper: MCPHelper
    let actions: MCPSettingsActions

    @State private var message: String?
    @State private var checkResult: MCPCheckResult?
    @State private var isBusy = false

    var body: some View {
        Form {
            Section {
                LabeledContent(L10n.text("MCP Server")) {
                    Text(verbatim: helper.path)
                        .textSelection(.enabled)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(.secondary)
                }
                Button(L10n.text("Copy Path")) { actions.copy(helper.path) }
            } footer: {
                Text(L10n.text("The MCP server lets AI tools such as Claude see and operate the windows you allow. The tool starts it when needed. Servers and allowed windows are set in the configuration file."))
            }
            Section {
                Button(L10n.text("Copy Claude Code Command")) {
                    actions.copy(MCPRegistration.claudeCodeCommand(helperPath: helper.path))
                }
                Button(L10n.text("Copy Claude Desktop JSON")) {
                    actions.copy(MCPRegistration.claudeDesktopJSON(helperPath: helper.path))
                }
            }
            Section {
                Button(L10n.text("Open Configuration File")) { Task { await openConfiguration(reveal: false) } }
                    .disabled(isBusy)
                Button(L10n.text("Show in Finder")) { Task { await openConfiguration(reveal: true) } }
                    .disabled(isBusy)
                Button(L10n.text("Check Configuration")) { Task { await check() } }
                    .disabled(isBusy)
                if let message {
                    Text(verbatim: message).foregroundStyle(.red)
                }
                if let checkResult {
                    Text(verbatim: checkResult.text)
                        .font(.callout.monospaced())
                        .textSelection(.enabled)
                        .foregroundStyle(checkResult.isOK ? Color.secondary : Color.red)
                }
            }
        }
        .formStyle(.grouped)
    }

    private func openConfiguration(reveal: Bool) async {
        isBusy = true
        defer { isBusy = false }
        message = nil
        do {
            let url = try await helper.prepareConfiguration()
            if reveal { actions.reveal(url) } else { actions.open(url) }
        } catch {
            message = L10n.text("The configuration file could not be prepared: \(error.localizedDescription)")
        }
    }

    private func check() async {
        isBusy = true
        defer { isBusy = false }
        message = nil
        checkResult = nil
        checkResult = await helper.check()
    }
}
#endif
