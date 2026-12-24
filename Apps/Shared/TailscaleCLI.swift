import DMLocalization
import DMTheme
import DMTransport
import Foundation
import os

/// Runs the Tailscale command-line interface (used by both apps).
enum TailscaleCLI {
    /// Probes `tailscale status --json` once without blocking the caller.
    static func probeStatus() async -> TailscaleProbeStatus {
        do {
            let data = try await run(["status", "--json"])
            // Output that is not the status JSON counts as not running, as on Windows (`dm_win::tailscale::probe_status`).
            if let address = try TailscaleStatus.selfAddress(fromJSON: data) {
                return .connected(address)
            }
            return .notLoggedIn
        } catch CLIError.notInstalled {
            return .notInstalled
        } catch {
            return .notRunning
        }
    }
    enum CLIError: LocalizedError {
        case notInstalled
        case failed(String)
        case timedOut

        var errorDescription: String? {
            switch self {
            case .notInstalled: L10n.text("Tailscale is not installed.")
            case .failed(let output): L10n.text("tailscale failed: \(output)")
            case .timedOut: L10n.text("Tailscale did not answer in time.")
            }
        }
    }

    private static let paths = [
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale",
    ]

    /// How long one run may take: a Tailscale service that does not answer must not hold a connection's hello or the
    /// discovery forever (G-75 L4; the Windows apps use the same limit, `dm_win::tailscale::TIMEOUT`).
    static let timeout: TimeInterval = 5

    /// Runs `tailscale <arguments>` off the calling thread and returns its standard output, stopping it after `timeout`.
    /// The blocking waits run on a queue of their own, not on Swift's cooperative threads (review R9, 2026-11-30).
    static func run(_ arguments: [String]) async throws -> Data {
        guard let path = paths.first(where: FileManager.default.isExecutableFile(atPath:)) else { throw CLIError.notInstalled }
        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .utility).async {
                continuation.resume(with: Result { try runBlocking(path: path, arguments: arguments) })
            }
        }
    }

    private static func runBlocking(path: String, arguments: [String]) throws -> Data {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = arguments
        // The app's binary starts its GUI unless it believes it runs in a terminal; apps have no TERM.
        process.environment = ProcessInfo.processInfo.environment.merging(["TAILSCALE_BE_CLI": "1"]) { _, new in new }
        let output = Pipe()
        process.standardOutput = output
        process.standardError = output
        // The output is read as it comes, so that a process that never closes its end (or leaves a child holding
        // it) cannot hold this thread; the end of the output and the exit are each waited for with a limit
        // (review R9, 2026-11-30).
        let collected = OSAllocatedUnfairLock(initialState: Data())
        let reachedEnd = DispatchSemaphore(value: 0)
        output.fileHandleForReading.readabilityHandler = { handle in
            let chunk = handle.availableData
            if chunk.isEmpty {
                handle.readabilityHandler = nil
                reachedEnd.signal()
            } else {
                collected.withLock { $0.append(chunk) }
            }
        }
        let exited = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in exited.signal() }
        do {
            try process.run()
        } catch {
            output.fileHandleForReading.readabilityHandler = nil
            throw error
        }
        if exited.wait(timeout: .now() + timeout) == .timedOut {
            process.terminate()
            if exited.wait(timeout: .now() + 1) == .timedOut {
                kill(process.processIdentifier, SIGKILL)
                _ = exited.wait(timeout: .now() + 1)
            }
            output.fileHandleForReading.readabilityHandler = nil
            throw CLIError.timedOut
        }
        _ = reachedEnd.wait(timeout: .now() + 1)
        output.fileHandleForReading.readabilityHandler = nil
        let data = collected.withLock { $0 }
        guard process.terminationStatus == 0 else {
            throw CLIError.failed(String(decoding: data.prefix(200), as: UTF8.self))
        }
        return data
    }
}
