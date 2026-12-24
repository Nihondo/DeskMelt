import DMProtocol
import DMTransport
import Foundation
import Observation
import Synchronization

/// A server this client has connected to; its pairing code is in the keychain.
// parity: P-saved-servers
public struct SavedServer: Codable, Sendable, Equatable, Identifiable {
    public var host: String
    public var port: UInt16
    /// The server's name from its last `helloAck`.
    public var name: String?
    public var serverID: UUID?
    public var lastConnected: Date
    public var serverPlatform: ServerPlatform?

    public var id: String { "\(host):\(port)" }
    public var displayName: String { name ?? host }

    public init(host: String, port: UInt16, name: String?, serverID: UUID?, lastConnected: Date, serverPlatform: ServerPlatform? = nil) {
        self.host = host
        self.port = port
        self.name = name
        self.serverID = serverID
        self.lastConnected = lastConnected
        self.serverPlatform = serverPlatform
    }
}

/// Where pairing codes are kept. The account is `host:port`.
public protocol PairingCodeStore: Sendable {
    func read(account: String) -> String?
    func write(_ code: String, account: String)
    func delete(account: String)
}

/// Generic passwords in the login keychain, one item per `host:port`.
public struct KeychainPairingCodeStore: PairingCodeStore {
    public let service: String

    public init(service: String = SavedServerStore.pairingCodeService) {
        self.service = service
    }

    public func read(account: String) -> String? {
        KeychainStore.read(service: service, account: account)
    }

    public func write(_ code: String, account: String) {
        KeychainStore.write(code, service: service, account: account)
    }

    public func delete(account: String) {
        KeychainStore.delete(service: service, account: account)
    }
}

/// A store in memory, for isolated/test server stores so they never write to the login keychain.
public final class MemoryPairingCodeStore: PairingCodeStore {
    private let codes = Mutex<[String: String]>([:])

    public init() {}

    public func read(account: String) -> String? {
        codes.withLock { $0[account] }
    }

    public func write(_ code: String, account: String) {
        codes.withLock { $0[account] = code }
    }

    public func delete(account: String) {
        codes.withLock { _ = $0.removeValue(forKey: account) }
    }
}

/// Servers this client has connected to, most recent first, kept in the user defaults.
/// Pairing codes stay in the keychain (one item per `host:port`).
@MainActor @Observable
public final class SavedServerStore {
    public static let shared = SavedServerStore()
    // parity: P-pairing-code-keychain
    public nonisolated static let pairingCodeService = "com.dmng.deskmelt.DeskMeltClient.pairingCode"
    private static let defaultsKey = "savedServers"

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let pairingCodes: any PairingCodeStore
    public private(set) var servers: [SavedServer]

    /// Uses the login keychain only for `.standard` defaults unless a `pairingCodes` store is given,
    /// so isolated test and demo stores never leave entries in the user's keychain.
    public init(defaults: UserDefaults = .standard, pairingCodes: (any PairingCodeStore)? = nil) {
        self.defaults = defaults
        self.pairingCodes = pairingCodes ?? (defaults === UserDefaults.standard
            ? KeychainPairingCodeStore()
            : MemoryPairingCodeStore())
        servers = defaults.data(forKey: Self.defaultsKey)
            .flatMap { try? JSONDecoder().decode([SavedServer].self, from: $0) } ?? []
    }

    /// Keeps isolated/test server stores and their launchers in the same preferences domain.
    func makeLaunchStore() -> AppLaunchStore { AppLaunchStore(defaults: defaults) }

    public func hasPairingCode(host: String, port: UInt16) -> Bool {
        pairingCode(host: host, port: port) != nil
    }

    func pairingCode(host: String, port: UInt16) -> String? {
        pairingCodes.read(account: "\(host):\(port)")
    }

    /// After a successful hello: keeps the pairing code and moves the server to the top.
    func record(host: String, port: UInt16, pairingCode: String, name: String, serverID: UUID, serverPlatform: ServerPlatform? = nil) {
        pairingCodes.write(pairingCode, account: "\(host):\(port)")
        servers.removeAll { $0.host == host && $0.port == port }
        servers.insert(SavedServer(host: host, port: port, name: name, serverID: serverID, lastConnected: Date(), serverPlatform: serverPlatform), at: 0)
        save()
    }

    /// Removes the server and its pairing code.
    public func forget(_ server: SavedServer) {
        pairingCodes.delete(account: server.id)
        servers.removeAll { $0.id == server.id }
        save()
    }

    private func save() {
        defaults.set(try? JSONEncoder().encode(servers), forKey: Self.defaultsKey)
    }
}
