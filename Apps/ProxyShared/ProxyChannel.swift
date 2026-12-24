import DMProtocol
import Foundation
import Network

/// Which part of a proxy's menu bar a menu belongs to.
enum ProxyMenuSource: String, Codable, Sendable {
    /// The remote app's menus; paths are the server's (`refreshMenu`, `pressMenuItem`).
    case remote
    /// DeskMelt's own commands, built by DeskMelt.
    case deskMelt
    /// The first menu (named after the app) of an app whose server has no application menu (Windows), built by DeskMelt.
    case application
}

/// Messages between DeskMelt and its Dock proxies (Phase 10). A proxy owns the menu bar while DeskMelt is active
/// (DeskMelt is an accessory app then), so it shows the menus DeskMelt sends and reports what the user does with them.
enum ProxyMessage: Codable, Sendable, Equatable {
    /// An explicit click on the running proxy's Dock icon; activation/menu handoffs never send this.
    case launchApp
    /// First message of a proxy; `key` names its bundle (`--key` at launch).
    case hello(key: String)
    /// The current state of a menu, asked for when an empty menu opens and when a menu closes; DeskMelt answers with
    /// `updateMenu`.
    case refreshMenu(source: ProxyMenuSource, path: [MenuPathElement], clientMenuID: UUID? = nil)
    case choose(source: ProxyMenuSource, path: [MenuPathElement], clientMenuID: UUID? = nil)
    /// Only macOS has an application menu as its first remote menu. nil preserves the macOS default.
    case setMenus(remote: [RemoteMenuItem], deskMelt: [RemoteMenuItem], hasApplicationMenu: Bool? = nil, loadingTitle: String? = nil,
                  applicationMenu: [RemoteMenuItem]? = nil, clientMenuID: UUID? = nil)
    case updateMenu(source: ProxyMenuSource, path: [MenuPathElement], items: [RemoteMenuItem], clientMenuID: UUID? = nil,
                    replacesClientMenuID: UUID? = nil)
    /// Local IPC only: snapshots no longer referenced by rendered or pending menu items.
    case releaseClientMenus([UUID])
    /// The badged icon (PNG), when it arrived after the proxy's bundle was made.
    case setIcon(png: Data)
    /// The pointer is over the menu bar (true) or left it (false). While held, the proxy keeps activation, so that
    /// the menu bar's clicks reach the app that owns it; DeskMelt activates the proxy right after holding it.
    case holdActivation(Bool)
    /// A dialog of the app opened while DeskMelt was not the active app: the proxy bounces its Dock icon once (M-23).
    case requestAttention
}

enum ProxySocket {
    /// In the per-user temporary directory: short enough for a socket path and private to the user.
    static func path(processID: Int32) -> String {
        FileManager.default.temporaryDirectory.appendingPathComponent("DeskMelt-\(processID).sock").path
    }
}

/// A connection between DeskMelt and one proxy over a Unix domain socket: `length u32 | JSON`.
/// Events arrive on the main queue; both sides use it from the main actor.
@MainActor
final class ProxyChannel {
    enum Event {
        case ready
        case message(ProxyMessage)
        case closed
    }

    private static let maxLength = 8 << 20

    private let connection: NWConnection
    private var handler: ((Event) -> Void)?

    init(connection: NWConnection) {
        self.connection = connection
    }

    convenience init(socketPath: String) {
        self.init(connection: NWConnection(to: .unix(path: socketPath), using: .tcp))
    }

    func start(handler: @escaping (Event) -> Void) {
        self.handler = handler
        connection.stateUpdateHandler = { [weak self] state in
            MainActor.assumeIsolated {
                switch state {
                case .ready: self?.handler?(.ready)
                case .failed, .waiting, .cancelled: self?.close()
                default: break
                }
            }
        }
        connection.start(queue: .main)
        receiveLength()
    }

    func send(_ message: ProxyMessage) {
        guard let payload = try? JSONEncoder().encode(message) else { return }
        var length = UInt32(payload.count).bigEndian
        var data = Data(bytes: &length, count: 4)
        data.append(payload)
        connection.send(content: data, completion: .idempotent)
    }

    func close() {
        guard let handler else { return }
        self.handler = nil
        connection.cancel()
        handler(.closed)
    }

    private func receiveLength() {
        connection.receive(minimumIncompleteLength: 4, maximumLength: 4) { [weak self] data, _, _, error in
            MainActor.assumeIsolated {
                guard let self else { return }
                guard error == nil, let data, data.count == 4 else { return self.close() }
                let length = Int(data.reduce(0) { $0 << 8 | UInt32($1) })
                guard length > 0, length <= Self.maxLength else { return self.close() }
                self.receivePayload(length: length)
            }
        }
    }

    private func receivePayload(length: Int) {
        connection.receive(minimumIncompleteLength: length, maximumLength: length) { [weak self] data, _, _, error in
            MainActor.assumeIsolated {
                guard let self else { return }
                guard error == nil, let data, data.count == length,
                      let message = try? JSONDecoder().decode(ProxyMessage.self, from: data) else { return self.close() }
                self.handler?(.message(message))
                if self.handler != nil { self.receiveLength() }
            }
        }
    }
}

/// DeskMelt's end: accepts the proxies' connections.
@MainActor
final class ProxyListener {
    let path: String
    private var listener: NWListener?

    init(path: String) {
        self.path = path
    }

    func start(accept: @escaping @MainActor (ProxyChannel) -> Void) throws {
        unlink(path)
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .unix(path: path)
        let listener = try NWListener(using: parameters)
        listener.newConnectionHandler = { connection in
            MainActor.assumeIsolated { accept(ProxyChannel(connection: connection)) }
        }
        listener.start(queue: .main)
        self.listener = listener
    }

    func stop() {
        listener?.cancel()
        listener = nil
        unlink(path)
    }
}
