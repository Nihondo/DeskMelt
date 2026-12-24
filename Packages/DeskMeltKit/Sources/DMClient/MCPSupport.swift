import Foundation

/// The texts a user pastes into an AI tool to register DeskMelt's MCP server (`deskmelt-mcp`, which the tool starts itself).
public enum MCPRegistration {
    /// `claude mcp add deskmelt -- <path>`, the path quoted for a POSIX shell only when it needs it.
    public static func claudeCodeCommand(helperPath: String) -> String {
        "claude mcp add deskmelt -- \(shellQuoted(helperPath))"
    }

    /// The `mcpServers` entry for Claude Desktop's configuration file.
    public static func claudeDesktopJSON(helperPath: String) -> String {
        let document: [String: Any] = ["mcpServers": ["deskmelt": ["command": helperPath]]]
        let data = try? JSONSerialization.data(withJSONObject: document,
                                               options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        return data.flatMap { String(data: $0, encoding: .utf8) } ?? ""
    }

    static func shellQuoted(_ text: String) -> String {
        let safe = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_@%+=:,./-")
        if !text.isEmpty, text.unicodeScalars.allSatisfy(safe.contains) { return text }
        return "'" + text.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}

#if os(macOS)
/// The result of `deskmelt-mcp --check`.
public struct MCPCheckResult: Equatable, Sendable {
    public let text: String
    public let isOK: Bool
}

public enum MCPHelperError: LocalizedError, Equatable {
    case failed(String)

    public var errorDescription: String? {
        switch self {
        case .failed(let text): text
        }
    }
}

/// The MCP server embedded in this app (`Contents/Helpers/deskmelt-mcp`). Its path and configuration file handling live in
/// the program itself, so the app asks it instead of repeating them.
public struct MCPHelper: Sendable {
    public let executableURL: URL

    public init(executableURL: URL) {
        self.executableURL = executableURL
    }

    /// The embedded helper, or nil for a build without one (Xcode builds and CI do not embed it).
    public static func bundled(in bundle: Bundle = .main) -> MCPHelper? {
        let url = bundle.bundleURL.appendingPathComponent("Contents/Helpers/deskmelt-mcp")
        return FileManager.default.isExecutableFile(atPath: url.path) ? MCPHelper(executableURL: url) : nil
    }

    public var path: String { executableURL.path }

    /// Where the configuration file is (or will be).
    public func configurationURL() async throws -> URL {
        let output = try await runChecked(["--print-config-path"])
        return URL(fileURLWithPath: output.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    /// Creates the template configuration unless a file exists, and returns its location. An existing file is never changed.
    public func prepareConfiguration() async throws -> URL {
        _ = try await runChecked(["--init-config"])
        return try await configurationURL()
    }

    public func check() async -> MCPCheckResult {
        let run = await Self.run(executableURL, ["--check"], timeout: 30)
        let text = [run.output, run.error].map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }.joined(separator: "\n")
        return MCPCheckResult(text: text, isOK: run.status == 0)
    }

    private func runChecked(_ arguments: [String]) async throws -> String {
        let run = await Self.run(executableURL, arguments, timeout: 15)
        guard run.status == 0 else {
            let message = run.error.trimmingCharacters(in: .whitespacesAndNewlines)
            throw MCPHelperError.failed(message.isEmpty ? "exit status \(run.status)" : message)
        }
        return run.output
    }

    private struct Run: Sendable {
        let status: Int32
        let output: String
        let error: String
    }

    private static func run(_ executable: URL, _ arguments: [String], timeout: TimeInterval) async -> Run {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let process = Process()
                process.executableURL = executable
                process.arguments = arguments
                let output = Pipe(), error = Pipe()
                process.standardOutput = output
                process.standardError = error
                process.standardInput = FileHandle.nullDevice
                do {
                    try process.run()
                } catch {
                    continuation.resume(returning: Run(status: -1, output: "", error: error.localizedDescription))
                    return
                }
                DispatchQueue.global().asyncAfter(deadline: .now() + timeout) {
                    if process.isRunning { process.terminate() }
                }
                // Both streams stay far below the pipe buffer, so reading after exit cannot block the helper.
                process.waitUntilExit()
                let out = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                let err = String(decoding: error.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                continuation.resume(returning: Run(status: process.terminationStatus, output: out, error: err))
            }
        }
    }
}
#endif
