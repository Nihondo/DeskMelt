import DMProtocol
import Foundation
import Network

extension NWParameters {
    /// TCP without Nagle's algorithm (input and small control messages must not wait) and with keep-alive.
    public static var deskMelt: NWParameters {
        let tcp = NWProtocolTCP.Options()
        tcp.noDelay = true
        tcp.enableKeepalive = true
        tcp.keepaliveIdle = TCPKeepalive.idleSeconds
        tcp.keepaliveInterval = TCPKeepalive.intervalSeconds
        tcp.keepaliveCount = TCPKeepalive.probes
        return NWParameters(tls: nil, tcp: tcp)
    }
}

/// A framed, bidirectional DeskMelt connection over `NWConnection`.
/// All events are delivered on `queue`; internal state is confined to it.
public final class MessageConnection: @unchecked Sendable {
    public enum Event: Sendable {
        case ready
        case message(WireMessage)
        /// The connection is gone. `reason` is nil for an orderly close.
        case closed(reason: String?)
    }

    public let queue: DispatchQueue
    private let connection: NWConnection
    private var eventHandler: (@Sendable (Event) -> Void)?
    private var isClosed = false

    public init(connection: NWConnection, label: String = "DeskMelt.connection") {
        self.connection = connection
        queue = DispatchQueue(label: label)
    }

    public convenience init(host: String, port: UInt16) {
        let endpointPort = NWEndpoint.Port(rawValue: port) ?? .any
        self.init(connection: NWConnection(host: NWEndpoint.Host(host), port: endpointPort, using: .deskMelt))
    }

    public var remoteEndpoint: NWEndpoint { connection.endpoint }

    public func start(eventHandler: @escaping @Sendable (Event) -> Void) {
        queue.async { [self] in
            self.eventHandler = eventHandler
            connection.stateUpdateHandler = { [weak self] state in self?.handle(state) }
            connection.start(queue: queue)
            receiveHeader()
        }
    }

    /// Sends a message. `completion` runs on `queue` once the data has been handed to the network stack.
    public func send(_ message: WireMessage, completion: (@Sendable (Bool) -> Void)? = nil) {
        let data: Data
        do {
            data = try FrameCodec.encode(message)
        } catch {
            queue.async { completion?(false) }
            return
        }
        connection.send(content: data, completion: .contentProcessed { error in completion?(error == nil) })
    }

    public func cancel() {
        queue.async { [self] in close(reason: nil) }
    }

    private func handle(_ state: NWConnection.State) {
        switch state {
        case .ready:
            eventHandler?(.ready)
        case .waiting(let error), .failed(let error):
            // `waiting` means the peer is unreachable right now (e.g. connection refused); treat it as a failure.
            close(reason: error.localizedDescription)
        case .cancelled:
            close(reason: nil)
        default:
            break
        }
    }

    private func receiveHeader() {
        connection.receive(minimumIncompleteLength: FrameCodec.headerSize, maximumLength: FrameCodec.headerSize) {
            [weak self] data, _, isComplete, error in
            guard let self else { return }
            if let error {
                close(reason: error.localizedDescription)
                return
            }
            guard let data, data.count == FrameCodec.headerSize else {
                close(reason: isComplete ? nil : "incomplete frame header")
                return
            }
            do {
                let header = try FrameCodec.parseHeader(data)
                receivePayload(kind: header.kind, length: header.length)
            } catch {
                close(reason: "invalid frame header: \(error)")
            }
        }
    }

    private func receivePayload(kind: UInt8, length: Int) {
        guard length > 0 else {
            deliver(kind: kind, payload: Data())
            return
        }
        connection.receive(minimumIncompleteLength: length, maximumLength: length) { [weak self] data, _, _, error in
            guard let self else { return }
            if let error {
                close(reason: error.localizedDescription)
                return
            }
            guard let data, data.count == length else {
                close(reason: "incomplete frame payload")
                return
            }
            deliver(kind: kind, payload: data)
        }
    }

    private func deliver(kind: UInt8, payload: Data) {
        do {
            let message = try FrameCodec.decode(kind: kind, payload: payload)
            eventHandler?(.message(message))
            if !isClosed { receiveHeader() }
        } catch {
            close(reason: "invalid message: \(error)")
        }
    }

    private func close(reason: String?) {
        guard !isClosed else { return }
        isClosed = true
        connection.cancel()
        eventHandler?(.closed(reason: reason))
        eventHandler = nil
    }
}
