import DMLocalization
import DMTransport
import Foundation
import Network
import os

/// Lets in only devices of the Tailscale user this Mac belongs to (`tailscale whois`), on top of the pairing code.
/// Devices shared from other tailnets, or other users of the same tailnet, are refused unless the server's
/// "Allow Other Tailscale Users" setting is on. Connections from this Mac itself are always allowed.
actor TailnetAuthorizer {
    static let shared = TailnetAuthorizer()
    private static let cacheLifetime: TimeInterval = 600
    /// How long a failed lookup is kept: a peer that sends hellos one after another (any peer the address policy lets
    /// connect can, before its code is checked) does not start a `tailscale` process for each (review 88e8c73..c31532d,
    /// agy R8). Short, so a Tailscale that was just started is seen soon.
    private static let failureLifetime: TimeInterval = 15
    /// How many peers' answers and failures are kept at most, as the Windows server's `KEPT_PEERS`: peers that come
    /// from many addresses do not make the caches grow for as long as the server runs (agy R20).
    static let keptPeers = 256

    enum Decision: Sendable {
        case allowed
        case refused(String)
    }

    private var selfUserID: (id: Int64, time: Date)?
    private var users: [String: (id: Int64, loginName: String, time: Date)] = [:]
    /// Lookups that failed lately, and those running now (two hellos at once wait for one lookup).
    private var failures: [String: (error: any Error, time: Date)] = [:]
    private var running: [String: Task<(id: Int64, loginName: String), any Error>] = [:]
    private static let ownKey = "self"

    func check(_ endpoint: NWEndpoint) async -> Decision {
        if RemoteAddressPolicy.isLoopback(endpoint) || ServerSettings.current.withLock({ $0.allowsOtherTailscaleUsers }) {
            return .allowed
        }
        guard let address = RemoteAddressPolicy.address(of: endpoint) else { return .refused(L10n.text("Unknown peer address.")) }
        do {
            let own = try await ownUserID()
            let peer = try await user(at: address)
            return peer.id == own
                ? .allowed
                : .refused(L10n.text("This Mac only accepts devices of its own Tailscale user (\(peer.loginName) is not allowed)."))
        } catch {
            // What tailscale printed stays in this server's log: the peer has not been let in.
            Self.logger.notice("could not verify the Tailscale user of \(address, privacy: .public): \(error.localizedDescription, privacy: .public)")
            return .refused(Self.publicReason(error))
        }
    }

    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "auth")

    private static func publicReason(_ error: any Error) -> String {
        switch error as? TailscaleCLI.CLIError {
        case .notInstalled?, .timedOut?:
            L10n.text("Could not verify the Tailscale user: \(error.localizedDescription)")
        default:
            L10n.text("Could not verify the Tailscale user.")
        }
    }

    private func ownUserID() async throws -> Int64 {
        if let cached = selfUserID, Date().timeIntervalSince(cached.time) < Self.cacheLifetime { return cached.id }
        return try await lookUp(Self.ownKey) {
            guard let id = try TailscaleStatus.selfUserID(fromJSON: try await TailscaleCLI.run(["status", "--json"])) else {
                throw TailscaleCLI.CLIError.failed("not logged in")
            }
            return (id, "")
        }.id
    }

    private func user(at address: String) async throws -> (id: Int64, loginName: String) {
        if let cached = users[address], Date().timeIntervalSince(cached.time) < Self.cacheLifetime {
            return (cached.id, cached.loginName)
        }
        return try await lookUp(address) {
            let user = try TailscaleStatus.whoisUser(fromJSON: try await TailscaleCLI.run(["whois", "--json", address]))
            return (user.id, user.loginName)
        }
    }

    /// Runs one lookup per key at a time, keeps a failure for `failureLifetime` and a result for `cacheLifetime`.
    private func lookUp(_ key: String,
                        _ work: @escaping @Sendable () async throws -> (id: Int64, loginName: String)) async throws
        -> (id: Int64, loginName: String) {
        if let failure = failures[key], Date().timeIntervalSince(failure.time) < Self.failureLifetime { throw failure.error }
        if let task = running[key] { return try await task.value }
        let task = Task { try await work() }
        running[key] = task
        defer { running[key] = nil }
        do {
            let result = try await task.value
            failures[key] = nil
            if key == Self.ownKey {
                selfUserID = (result.id, Date())
            } else {
                Self.makeRoom(in: &users, for: key, lifetime: Self.cacheLifetime, now: Date()) { $0.time }
                users[key] = (result.id, result.loginName, Date())
            }
            return result
        } catch {
            Self.makeRoom(in: &failures, for: key, lifetime: Self.failureLifetime, now: Date()) { $0.time }
            failures[key] = (error, Date())
            throw error
        }
    }

    /// Before `key` is added to a full `cache`: the entries older than `lifetime` go, then, if it is still full, the
    /// oldest ones, so that at most `keptPeers` stay.
    static func makeRoom<Value>(in cache: inout [String: Value], for key: String, lifetime: TimeInterval, now: Date,
                                time: (Value) -> Date) {
        guard cache[key] == nil, cache.count >= keptPeers else { return }
        cache = cache.filter { now.timeIntervalSince(time($0.value)) < lifetime }
        guard cache.count >= keptPeers else { return }
        let oldest = cache.sorted { time($0.value) < time($1.value) }.prefix(cache.count - keptPeers + 1)
        for (stale, _) in oldest { cache[stale] = nil }
    }
}
