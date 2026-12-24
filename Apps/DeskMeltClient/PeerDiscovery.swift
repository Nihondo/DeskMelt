import DMClient
import DMLocalization
import DMTransport
import Foundation
import Network
import Observation
import os

/// Macs on the tailnet, from `tailscale status --json`, and whether DeskMelt Server answers on each.
/// Bonjour does not cross the tailnet, so the Tailscale CLI is the source of peers.
@MainActor @Observable
final class PeerDiscovery: PeerProvider {

    private enum DiscoveryError: LocalizedError {
        case notInstalled
        case notRunning
        case unexpectedOutput(String)

        var errorDescription: String? {
            switch self {
            case .notInstalled: L10n.text("Tailscale is not installed.")
            case .notRunning: L10n.text("Tailscale is not running.")
            case .unexpectedOutput(let firstLine): L10n.text("Unexpected output from tailscale: \(firstLine)")
            }
        }
    }

    private nonisolated static let probeTimeout: TimeInterval = 2

    private(set) var peers: [DiscoveredPeer] = []
    private(set) var message: String?
    private(set) var isRefreshing = false

    func refresh(port: UInt16) {
        guard !isRefreshing else { return }
        isRefreshing = true
        Task {
            defer { isRefreshing = false }
            do {
                let output = try await Self.status()
                let peers: [TailscalePeer]
                do {
                    peers = try TailscaleStatus.serverPeers(fromJSON: output)
                } catch {
                    let firstLine = String(decoding: output.prefix(200), as: UTF8.self).split(separator: "\n").first ?? ""
                    throw DiscoveryError.unexpectedOutput(String(firstLine))
                }
                self.peers = peers.map { DiscoveredPeer(dnsName: $0.dnsName, name: $0.name, serverState: $0.isOnline ? .checking : .offline) }
                message = peers.isEmpty ? L10n.text("No other Macs or Windows PCs on your tailnet.") : nil
                await withTaskGroup(of: (String, Bool).self) { group in
                    for peer in peers where peer.isOnline {
                        group.addTask { (peer.id, await Self.isListening(host: peer.dnsName, port: port)) }
                    }
                    for await (id, isListening) in group {
                        if let index = self.peers.firstIndex(where: { $0.id == id }) {
                            self.peers[index].serverState = isListening ? .available : .unavailable
                        }
                    }
                }
            } catch {
                self.peers = []
                message = error.localizedDescription
            }
        }
    }

    private nonisolated static func status() async throws -> Data {
        do {
            return try await TailscaleCLI.run(["status", "--json"])
        } catch TailscaleCLI.CLIError.notInstalled {
            throw DiscoveryError.notInstalled
        } catch {
            throw DiscoveryError.notRunning
        }
    }

    /// Whether something accepts TCP connections on the port. The server closes the connection once it sees no hello.
    private nonisolated static func isListening(host: String, port: UInt16) async -> Bool {
        await withCheckedContinuation { continuation in
            let connection = NWConnection(host: NWEndpoint.Host(host), port: NWEndpoint.Port(rawValue: port) ?? .any, using: .tcp)
            let isFinished = OSAllocatedUnfairLock(initialState: false)
            let finish: @Sendable (Bool) -> Void = { result in
                guard isFinished.withLock({ finished in
                    defer { finished = true }
                    return !finished
                }) else { return }
                connection.cancel()
                continuation.resume(returning: result)
            }
            connection.stateUpdateHandler = { state in
                switch state {
                case .ready: finish(true)
                case .failed, .waiting: finish(false)
                default: break
                }
            }
            connection.start(queue: .global())
            DispatchQueue.global().asyncAfter(deadline: .now() + probeTimeout) { finish(false) }
        }
    }
}
