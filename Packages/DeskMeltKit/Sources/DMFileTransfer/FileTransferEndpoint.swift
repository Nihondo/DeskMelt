import DMProtocol
import Foundation

/// What a transfer is doing, for the progress the user sees.
public struct FileTransferUpdate: Sendable, Equatable {
    public enum Direction: Sendable, Equatable { case sending, receiving }
    public enum Phase: Sendable, Equatable {
        /// Queued on this side behind earlier sends; the other side has not been told yet.
        case queued
        /// Offered; the other side has not answered yet.
        case waiting
        case transferring
        case finished(FileTransferOutcome)
        case failed(String)
    }

    public var transferID: UInt32
    /// The connection whose ID space `transferID` is in, set by the client that shows the report (an endpoint leaves it
    /// nil): transfers of two servers can have the same ID, and a window shows both.
    public var connection: ObjectIdentifier?
    public var direction: Direction
    public var purpose: FilePurpose
    /// The name of the first top-level item.
    public var name: String
    public var itemCount: Int
    public var totalBytes: UInt64
    public var doneBytes: UInt64
    public var phase: Phase

    public init(transferID: UInt32, direction: Direction, purpose: FilePurpose, name: String, itemCount: Int,
                totalBytes: UInt64, doneBytes: UInt64, phase: Phase) {
        self.transferID = transferID
        self.direction = direction
        self.purpose = purpose
        self.name = name
        self.itemCount = itemCount
        self.totalBytes = totalBytes
        self.doneBytes = doneBytes
        self.phase = phase
    }

    public var fraction: Double { totalBytes == 0 ? 1 : min(1, Double(doneBytes) / Double(totalBytes)) }
    public var isFinal: Bool {
        switch phase {
        case .finished, .failed: true
        case .queued, .waiting, .transferring: false
        }
    }
}

/// One side of file transfers over a connection: offers files, answers offers, paces what it sends and writes what
/// it receives. The owner supplies the connection (`send`, `sendPacket`) and decides what happens to received files.
/// Methods may be called from any thread; the work happens on a private queue.
public final class FileTransferEndpoint: @unchecked Sendable {
    public struct Configuration: Sendable {
        /// The range this side picks transfer IDs from.
        public var ids: ClosedRange<UInt32>
        /// Where received files wait (one folder per transfer).
        public var stagingRoot: URL
        /// Mark received top-level items as downloaded (`com.apple.quarantine`).
        public var quarantinesReceivedFiles: Bool
        /// A reason to refuse an incoming offer, or nil to accept it.
        public var refusal: @Sendable (FileOffer) -> String?
        /// Offers that may be out at once; later ones wait in the queue (`FileTransferUpdate.Phase.queued`). One at a
        /// time keeps the shared connection for one transfer, and the receiver drops one set of files before the next
        /// arrives. Only a side that shows its queued transfers to the user may use a limit: the Mac server's endpoint
        /// has no way to tell the client, and the client's wait for a dragged-out file (`DragOutSession`) would run out.
        public var maxOutgoingTransfers: Int

        public init(ids: ClosedRange<UInt32>, stagingRoot: URL, quarantinesReceivedFiles: Bool,
                    refusal: @escaping @Sendable (FileOffer) -> String? = { _ in nil },
                    maxOutgoingTransfers: Int = 1) {
            self.ids = ids
            self.stagingRoot = stagingRoot
            self.quarantinesReceivedFiles = quarantinesReceivedFiles
            self.refusal = refusal
            self.maxOutgoingTransfers = maxOutgoingTransfers
        }
    }

    public static let maxIncomingTransfers = 4
    /// Progress is reported at most this often, apart from the first and last report.
    private static let updateInterval: TimeInterval = 0.1

    private let configuration: Configuration
    private let queue = DispatchQueue(label: "com.dmng.deskmelt.file-endpoint", qos: .utility)
    private let send: @Sendable (ControlMessage) -> Void
    private let sendPacket: @Sendable (FilePacket) -> Void
    private let onUpdate: @Sendable (FileTransferUpdate) -> Void
    private let onReceived: @Sendable (FileOffer, [URL]) -> Void

    private final class OnceClosure: @unchecked Sendable {
        private let lock = NSLock()
        private var handler: (@Sendable () -> Void)?

        init(_ handler: (@Sendable () -> Void)?) {
            self.handler = handler
        }

        func invoke() {
            let work = lock.withLock {
                defer { handler = nil }
                return handler
            }
            work?()
        }

        deinit {
            invoke()
        }
    }

    private final class GenerationCounter: @unchecked Sendable {
        private let lock = NSLock()
        private var generation: UInt64 = 0

        var current: UInt64 { lock.withLock { generation } }
        func advance() { lock.withLock { generation &+= 1 } }
    }

    private final class Outgoing {
        var update: FileTransferUpdate
        var sender: FileTransferSender?
        var manifest: FileManifest
        /// The offer has gone to the peer (false while the transfer waits in `queuedOutgoing`).
        var isOffered = false
        let onFinished: OnceClosure
        init(update: FileTransferUpdate, manifest: FileManifest, onFinished: OnceClosure) {
            self.update = update
            self.manifest = manifest
            self.onFinished = onFinished
        }
    }

    private final class Incoming {
        var update: FileTransferUpdate
        let receiver: FileTransferReceiver
        init(update: FileTransferUpdate, receiver: FileTransferReceiver) {
            self.update = update
            self.receiver = receiver
        }
    }

    // Confined to `queue`.
    private var nextID: UInt32
    private var outgoing: [UInt32: Outgoing] = [:]
    /// IDs of `outgoing` transfers not offered yet, in the order they were made.
    private var queuedOutgoing: [UInt32] = []
    private var incoming: [UInt32: Incoming] = [:]
    private var lastUpdate: [UInt32: TimeInterval] = [:]
    private let cancelGeneration = GenerationCounter()

    /// `onReceived` runs on the endpoint's queue once all files of an offer are in `urls` (top-level items, in the
    /// staging folder); the owner then drops or saves them and calls `finishReceiving` — or keeps them until it does.
    public init(configuration: Configuration,
                send: @escaping @Sendable (ControlMessage) -> Void,
                sendPacket: @escaping @Sendable (FilePacket) -> Void,
                onUpdate: @escaping @Sendable (FileTransferUpdate) -> Void,
                onReceived: @escaping @Sendable (FileOffer, [URL]) -> Void) {
        self.configuration = configuration
        self.send = send
        self.sendPacket = sendPacket
        self.onUpdate = onUpdate
        self.onReceived = onReceived
        nextID = configuration.ids.lowerBound
    }

    // MARK: Sending

    /// Offers `urls` to the peer. Returns immediately; progress and the result come through `onUpdate`.
    /// `onFinished` runs once when this offer fails before entering the queue, finishes, fails, or is cancelled.
    public func offer(urls: [URL], purpose: FilePurpose, onFinished: (@Sendable () -> Void)? = nil) {
        let finished = OnceClosure(onFinished)
        let generation = cancelGeneration.current
        queue.async {
            guard generation == self.cancelGeneration.current else {
                finished.invoke()
                return
            }
            do {
                let manifest = try FileManifest.build(urls: urls)
                guard generation == self.cancelGeneration.current else {
                    finished.invoke()
                    return
                }
                let id = self.allocateID()
                let name = manifest.items.first?.relativePath.split(separator: "/").first.map(String.init) ?? ""
                let update = FileTransferUpdate(
                    transferID: id, direction: .sending, purpose: purpose, name: name, itemCount: manifest.items.count,
                    totalBytes: manifest.totalBytes, doneBytes: 0, phase: .queued)
                self.outgoing[id] = Outgoing(update: update, manifest: manifest, onFinished: finished)
                self.queuedOutgoing.append(id)
                self.report(update, force: true)
                self.offerNext()
            } catch {
                self.onUpdate(FileTransferUpdate(transferID: 0, direction: .sending, purpose: purpose,
                                                 name: urls.first?.lastPathComponent ?? "", itemCount: urls.count,
                                                 totalBytes: 0, doneBytes: 0, phase: .failed(Self.describe(error))))
                finished.invoke()
            }
        }
    }

    /// Offers queued transfers while fewer than `Configuration.maxOutgoingTransfers` are out.
    private func offerNext() {
        while outgoing.values.filter(\.isOffered).count < configuration.maxOutgoingTransfers, !queuedOutgoing.isEmpty {
            let id = queuedOutgoing.removeFirst()
            guard let transfer = outgoing[id] else { continue }
            transfer.isOffered = true
            transfer.update.phase = .waiting
            report(transfer.update, force: true)
            send(.offerFiles(FileOffer(transferID: id, items: transfer.manifest.items,
                                       totalBytes: transfer.manifest.totalBytes, purpose: transfer.update.purpose)))
        }
    }

    private func allocateID() -> UInt32 {
        let range = configuration.ids
        while outgoing[nextID] != nil { nextID = nextID == range.upperBound ? range.lowerBound : nextID + 1 }
        defer { nextID = nextID == range.upperBound ? range.lowerBound : nextID + 1 }
        return nextID
    }

    // MARK: Messages

    /// Handles a control message about transfers. Returns false for any other message.
    @discardableResult
    public func handle(_ message: ControlMessage) -> Bool {
        switch message {
        case .offerFiles(let offer):
            queue.async { self.accept(offer) }
        case .fileOfferAnswer(let id, let isAccepted, let reason):
            queue.async { self.answered(id, isAccepted: isAccepted, reason: reason) }
        case .fileAck(let id, let bytes):
            queue.async { self.outgoing[id]?.sender?.acknowledge(receivedBytes: bytes) }
        case .fileTransferEnded(let id, let outcome):
            queue.async { self.ended(id, outcome: outcome) }
        case .cancelFileTransfer(let id):
            queue.async { self.cancelledByPeer(id) }
        default:
            return false
        }
        return true
    }

    /// Handles a chunk of an incoming transfer.
    public func receive(_ packet: FilePacket) {
        queue.async {
            guard let transfer = self.incoming[packet.transferID] else { return }
            do {
                let isAcknowledgementDue = try transfer.receiver.receive(packet)
                transfer.update.doneBytes = transfer.receiver.receivedBytes
                transfer.update.phase = .transferring
                if isAcknowledgementDue {
                    self.send(.fileAck(transferID: packet.transferID, receivedBytes: transfer.receiver.receivedBytes))
                }
                if transfer.receiver.isComplete {
                    self.completeReception(packet.transferID, transfer)
                } else {
                    self.report(transfer.update)
                }
            } catch {
                self.failIncoming(packet.transferID, reason: Self.describe(error))
            }
        }
    }

    /// The owner is done with a received transfer (dropped, saved, …): tells the sender and forgets it.
    /// The files in the staging folder are not removed.
    public func finishReceiving(transferID: UInt32, outcome: FileTransferOutcome) {
        queue.async {
            guard let transfer = self.incoming.removeValue(forKey: transferID) else { return }
            self.send(.fileTransferEnded(transferID: transferID, outcome: outcome))
            transfer.update.phase = .finished(outcome)
            self.report(transfer.update, force: true)
        }
    }

    /// The user cancels a transfer (either direction).
    public func cancel(transferID: UInt32) {
        queue.async {
            // A transfer still in the queue is unknown to the peer.
            let isKnownToPeer = self.outgoing[transferID]?.isOffered == true || self.incoming[transferID] != nil
            if isKnownToPeer { self.send(.cancelFileTransfer(transferID: transferID)) }
            self.cancelledByPeer(transferID)
        }
    }

    /// The connection went away: nothing can continue.
    public func cancelAll() {
        cancelGeneration.advance()
        queue.async {
            // Emptied first, so that cancelling the one in flight does not offer the next.
            self.queuedOutgoing.removeAll()
            for id in Array(self.outgoing.keys) + Array(self.incoming.keys) { self.cancelledByPeer(id) }
        }
    }

    // MARK: Queue

    private func accept(_ offer: FileOffer) {
        let id = offer.transferID
        let name = offer.items.first?.relativePath.split(separator: "/").first.map(String.init) ?? ""
        var update = FileTransferUpdate(transferID: id, direction: .receiving, purpose: offer.purpose, name: name,
                                        itemCount: offer.items.count, totalBytes: offer.totalBytes, doneBytes: 0,
                                        phase: .transferring)
        func refuse(_ reason: String) {
            send(.fileOfferAnswer(transferID: id, isAccepted: false, reason: reason))
        }
        if configuration.ids.contains(id) || incoming[id] != nil { return refuse("Invalid transfer") }
        if incoming.count >= Self.maxIncomingTransfers { return refuse("Too many transfers") }
        if let reason = configuration.refusal(offer) { return refuse(reason) }
        // The offer is checked (names, sizes adding up to `totalBytes`) before its claimed size is used for anything.
        do { _ = try SafeFileName.validate(offer) } catch { return refuse(Self.describe(error)) }
        guard FileTransferReceiver.hasRoom(for: offer.totalBytes, at: configuration.stagingRoot) else {
            return refuse("Not enough space")
        }
        do {
            let directory = try FileStaging.makeDirectory(in: configuration.stagingRoot, name: "\(id)-\(UUID().uuidString)")
            do {
                let receiver = try FileTransferReceiver(offer: offer, directory: directory,
                                                        quarantine: configuration.quarantinesReceivedFiles)
                let transfer = Incoming(update: update, receiver: receiver)
                incoming[id] = transfer
                send(.fileOfferAnswer(transferID: id, isAccepted: true, reason: nil))
                report(update, force: true)
                if receiver.isComplete { completeReception(id, transfer) }
            } catch {
                try? FileManager.default.removeItem(at: directory)
                refuse(Self.describe(error))
            }
        } catch {
            update.phase = .failed(Self.describe(error))
            refuse(Self.describe(error))
        }
    }

    private func completeReception(_ id: UInt32, _ transfer: Incoming) {
        let urls = transfer.receiver.finish()
        transfer.update.doneBytes = transfer.update.totalBytes
        report(transfer.update, force: true)
        onReceived(transfer.receiver.offer, urls)
    }

    private func answered(_ id: UInt32, isAccepted: Bool, reason: String?) {
        // Only an offer the peer was sent and has not answered yet: an answer for one still queued here, or a second answer
        // (a transfer of nothing has no sender), is not taken.
        guard let transfer = outgoing[id], transfer.isOffered, transfer.update.phase == .waiting, transfer.sender == nil else { return }
        guard isAccepted else {
            let removed = outgoing.removeValue(forKey: id)
            transfer.update.phase = .failed(reason ?? "Refused")
            report(transfer.update, force: true)
            removed?.onFinished.invoke()
            offerNext()
            return
        }
        transfer.update.phase = .transferring
        report(transfer.update, force: true)
        if transfer.manifest.totalBytes == 0 { return } // nothing to send; the receiver finishes by itself
        let sender = FileTransferSender(
            transferID: id, manifest: transfer.manifest, send: sendPacket,
            onProgress: { [weak self] progress in
                guard let self else { return }
                self.queue.async {
                    guard let transfer = self.outgoing[id] else { return }
                    transfer.update.doneBytes = progress.acknowledgedBytes
                    self.report(transfer.update)
                }
            },
            onFailure: { [weak self] reason in
                guard let self else { return }
                self.queue.async { self.failOutgoing(id, reason: reason) }
            })
        transfer.sender = sender
        sender.start()
    }

    private func ended(_ id: UInt32, outcome: FileTransferOutcome) {
        guard let transfer = outgoing.removeValue(forKey: id) else { return }
        transfer.sender?.cancel()
        if case .failed(let reason) = outcome { transfer.update.phase = .failed(reason) } else {
            transfer.update.doneBytes = transfer.update.totalBytes
            transfer.update.phase = .finished(outcome)
        }
        report(transfer.update, force: true)
        transfer.onFinished.invoke()
        offerNext()
    }

    private func cancelledByPeer(_ id: UInt32) {
        if let transfer = outgoing.removeValue(forKey: id) {
            transfer.sender?.cancel()
            queuedOutgoing.removeAll { $0 == id }
            transfer.update.phase = .finished(.cancelled)
            report(transfer.update, force: true)
            transfer.onFinished.invoke()
            offerNext()
        }
        if let transfer = incoming.removeValue(forKey: id) {
            transfer.receiver.abort()
            transfer.update.phase = .finished(.cancelled)
            report(transfer.update, force: true)
        }
    }

    private func failIncoming(_ id: UInt32, reason: String) {
        guard let transfer = incoming.removeValue(forKey: id) else { return }
        transfer.receiver.abort()
        send(.fileTransferEnded(transferID: id, outcome: .failed(reason: reason)))
        transfer.update.phase = .failed(reason)
        report(transfer.update, force: true)
    }

    private func failOutgoing(_ id: UInt32, reason: String) {
        guard let transfer = outgoing.removeValue(forKey: id) else { return }
        send(.cancelFileTransfer(transferID: id))
        transfer.update.phase = .failed(reason)
        report(transfer.update, force: true)
        transfer.onFinished.invoke()
        offerNext()
    }

    private func report(_ update: FileTransferUpdate, force: Bool = false) {
        let now = Double(DispatchTime.now().uptimeNanoseconds) / 1e9
        if !force, let last = lastUpdate[update.transferID], now - last < Self.updateInterval { return }
        lastUpdate[update.transferID] = update.isFinal ? nil : now
        onUpdate(update)
    }

    private static func describe(_ error: Error) -> String {
        if let failure = error as? SafeFileName.Failure {
            switch failure {
            case .tooManyItems: return "Too many files"
            default: return "Invalid file list"
            }
        }
        return (error as NSError).localizedDescription
    }
}
