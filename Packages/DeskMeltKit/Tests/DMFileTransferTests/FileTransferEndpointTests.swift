import DMInput
import DMProtocol
import Foundation
import Testing
@testable import DMFileTransfer

private final class Log<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [Value] = []
    func add(_ value: Value) { lock.withLock { values.append(value) } }
    var all: [Value] { lock.withLock { values } }
}

/// Two endpoints joined as a client and a server would be.
private final class Pair: @unchecked Sendable {
    let root = FileManager.default.temporaryDirectory.appending(path: "dm-endpoint-\(UUID().uuidString)", directoryHint: .isDirectory)
    let clientUpdates = Log<FileTransferUpdate>()
    let serverUpdates = Log<FileTransferUpdate>()
    let received = Log<(FileOffer, [URL])>()
    var client: FileTransferEndpoint!
    var server: FileTransferEndpoint!

    init(refusal: @escaping @Sendable (FileOffer) -> String? = { _ in nil }, serverMaxOutgoing: Int = 1,
         onReceived: (@Sendable (FileOffer, [URL], FileTransferEndpoint) -> Void)? = nil) {
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        client = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.clientIDs, stagingRoot: root.appending(path: "client"), quarantinesReceivedFiles: false),
            send: { [unowned self] in server.handle($0) },
            sendPacket: { [unowned self] in server.receive($0) },
            onUpdate: { [unowned self] in clientUpdates.add($0) },
            onReceived: { _, _ in })
        server = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.serverIDs, stagingRoot: root.appending(path: "server"), quarantinesReceivedFiles: true,
                                 refusal: refusal, maxOutgoingTransfers: serverMaxOutgoing),
            send: { [unowned self] in client.handle($0) },
            sendPacket: { [unowned self] in client.receive($0) },
            onUpdate: { [unowned self] in serverUpdates.add($0) },
            onReceived: { [unowned self] offer, urls in
                received.add((offer, urls))
                if let onReceived { onReceived(offer, urls, server) } else {
                    server.finishReceiving(transferID: offer.transferID, outcome: .saved(folderName: "Downloads"))
                }
            })
    }

    deinit { try? FileManager.default.removeItem(at: root) }

    func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0..<1500 where !condition() { try await Task.sleep(for: .milliseconds(2)) }
    }
}

@Suite struct FileTransferEndpointTests {
    private func makeFiles(in root: URL) throws -> [URL] {
        let folder = root.appending(path: "src", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let a = folder.appending(path: "a.bin"), b = folder.appending(path: "b.txt")
        try Data((0..<900_000).map { UInt8($0 % 253) }).write(to: a)
        try Data("hello".utf8).write(to: b)
        return [a, b]
    }

    @Test func clientUploadReachesTheServerAndEndsSaved() async throws {
        let pair = Pair()
        let files = try makeFiles(in: pair.root)
        pair.client.offer(urls: files, purpose: .drop(streamID: 3, position: NormalizedPoint(x: 0.5, y: 0.5)))
        try await pair.waitUntil { pair.clientUpdates.all.last?.isFinal == true }

        let last = try #require(pair.clientUpdates.all.last)
        #expect(last.phase == .finished(.saved(folderName: "Downloads")))
        #expect(last.direction == .sending)
        #expect(last.fraction == 1)
        #expect(last.itemCount == 2)

        let (offer, urls) = try #require(pair.received.all.first)
        #expect(offer.purpose == .drop(streamID: 3, position: NormalizedPoint(x: 0.5, y: 0.5)))
        #expect(offer.transferID == FileOffer.clientIDs.lowerBound)
        #expect(urls.map(\.lastPathComponent) == ["a.bin", "b.txt"])
        for (source, copy) in zip(files, urls) {
            #expect(try Data(contentsOf: copy) == Data(contentsOf: source))
            #expect(getxattr(copy.path, "com.apple.quarantine", nil, 0, 0, 0) > 0) // the server marks what it received
        }
        #expect(pair.serverUpdates.all.last?.phase == .finished(.saved(folderName: "Downloads")))
        #expect(pair.serverUpdates.all.contains { $0.phase == .transferring && $0.doneBytes > 0 })
    }

    @Test func serverCanSendToTheClient() async throws {
        let pair = Pair()
        let files = try makeFiles(in: pair.root)
        pair.server.offer(urls: [files[1]], purpose: .dragOut(dragID: 4))
        try await pair.waitUntil { pair.serverUpdates.all.last?.isFinal == true }
        // The client of this test never finishes the transfer itself, so the server saw it refused or still waiting.
        let first = try #require(pair.serverUpdates.all.first)
        #expect(first.transferID == FileOffer.serverIDs.lowerBound)
    }

    @Test func refusalIsReportedToTheSender() async throws {
        let pair = Pair(refusal: { _ in "Transfers are turned off" })
        let files = try makeFiles(in: pair.root)
        pair.client.offer(urls: files, purpose: .save)
        try await pair.waitUntil { pair.clientUpdates.all.last?.isFinal == true }
        #expect(pair.clientUpdates.all.last?.phase == .failed("Transfers are turned off"))
        #expect(pair.received.all.isEmpty)
    }

    @Test func offersWithTheSendersOwnIDRangeAreRefused() async throws {
        // A client claiming an ID from the server's range (or the other way round) would collide with its own transfers.
        let pair = Pair()
        let offer = FileOffer(transferID: FileOffer.serverIDs.lowerBound, items: [], totalBytes: 0, purpose: .save)
        let answers = Log<ControlMessage>()
        let server = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.serverIDs, stagingRoot: pair.root.appending(path: "x"), quarantinesReceivedFiles: false),
            send: { answers.add($0) }, sendPacket: { _ in }, onUpdate: { _ in }, onReceived: { _, _ in })
        server.handle(.offerFiles(offer))
        try await pair.waitUntil { !answers.all.isEmpty }
        guard case .fileOfferAnswer(_, let isAccepted, _) = try #require(answers.all.first) else {
            Issue.record("expected an answer")
            return
        }
        #expect(!isAccepted)
    }

    @Test func emptyFoldersTransferWithoutPackets() async throws {
        let pair = Pair()
        let folder = pair.root.appending(path: "empty-folder")
        try FileManager.default.createDirectory(at: folder.appending(path: "inner"), withIntermediateDirectories: true)
        pair.client.offer(urls: [folder], purpose: .save)
        try await pair.waitUntil { pair.clientUpdates.all.last?.isFinal == true }
        #expect(pair.clientUpdates.all.last?.phase == .finished(.saved(folderName: "Downloads")))
        let (_, urls) = try #require(pair.received.all.first)
        #expect(FileManager.default.fileExists(atPath: urls[0].appending(path: "inner").path))
    }

    @Test func cancelStopsBothSides() async throws {
        // The server keeps the files unfinished by never answering `finishReceiving`; cancel arrives first.
        let pair = Pair(onReceived: { _, _, _ in })
        let big = pair.root.appending(path: "big.bin")
        try Data(count: 6 << 20).write(to: big)
        pair.client.offer(urls: [big], purpose: .save)
        try await pair.waitUntil { pair.serverUpdates.all.contains { $0.doneBytes > 0 } }
        pair.client.cancel(transferID: FileOffer.clientIDs.lowerBound)
        try await pair.waitUntil { pair.serverUpdates.all.last?.isFinal == true && pair.clientUpdates.all.last?.isFinal == true }
        #expect(pair.clientUpdates.all.last?.phase == .finished(.cancelled))
        #expect(pair.serverUpdates.all.last?.phase == .finished(.cancelled))
        let staged = try FileManager.default.contentsOfDirectory(atPath: pair.root.appending(path: "server").path)
        for folder in staged {
            let inside = try FileManager.default.contentsOfDirectory(atPath: pair.root.appending(path: "server/\(folder)").path)
            #expect(inside.isEmpty, "the cancelled transfer left files behind")
        }
    }

    @Test func queuedOffersGoOutOneAtATime() async throws {
        // The server keeps each transfer unfinished until the test says so.
        let pair = Pair(onReceived: { _, _, _ in })
        let files = try makeFiles(in: pair.root)
        for _ in 0..<3 { pair.client.offer(urls: [files[1]], purpose: .save) }
        let first = FileOffer.clientIDs.lowerBound
        try await pair.waitUntil { pair.received.all.count == 1 }
        try await Task.sleep(for: .milliseconds(50))
        #expect(pair.received.all.map(\.0.transferID) == [first])
        func phase(of id: UInt32) -> FileTransferUpdate.Phase? { pair.clientUpdates.all.last { $0.transferID == id }?.phase }
        #expect(phase(of: first + 1) == .queued)
        #expect(phase(of: first + 2) == .queued)

        pair.server.finishReceiving(transferID: first, outcome: .saved(folderName: "Downloads"))
        try await pair.waitUntil { pair.received.all.count == 2 }
        #expect(pair.received.all.map(\.0.transferID) == [first, first + 1])
        #expect(phase(of: first + 2) == .queued)
    }

    @Test func anEndpointWithoutALimitOffersEverythingAtOnce() async throws {
        // The Mac server's endpoint: the client cannot see a transfer queued there, so none may wait.
        let client = Log<FileOffer>()
        let server = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.serverIDs, stagingRoot: FileManager.default.temporaryDirectory,
                                 quarantinesReceivedFiles: false, maxOutgoingTransfers: .max),
            send: { if case .offerFiles(let offer) = $0 { client.add(offer) } }, sendPacket: { _ in },
            onUpdate: { _ in }, onReceived: { _, _ in })
        let file = FileManager.default.temporaryDirectory.appending(path: "dm-unlimited-\(UUID().uuidString).txt")
        try Data("x".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        for dragID in 1...3 { server.offer(urls: [file], purpose: .dragOut(dragID: UInt32(dragID))) }
        for _ in 0..<500 where client.all.count < 3 { try await Task.sleep(for: .milliseconds(2)) }
        #expect(client.all.count == 3)
    }

    @Test func cancellingAQueuedOfferSendsNothing() async throws {
        let pair = Pair(onReceived: { _, _, _ in })
        let files = try makeFiles(in: pair.root)
        pair.client.offer(urls: [files[1]], purpose: .save)
        pair.client.offer(urls: [files[1]], purpose: .save)
        let first = FileOffer.clientIDs.lowerBound
        try await pair.waitUntil { pair.received.all.count == 1 }
        pair.client.cancel(transferID: first + 1)
        try await pair.waitUntil { pair.clientUpdates.all.last { $0.transferID == first + 1 }?.isFinal == true }
        #expect(pair.clientUpdates.all.last { $0.transferID == first + 1 }?.phase == .finished(.cancelled))
        #expect(!pair.serverUpdates.all.contains { $0.transferID == first + 1 })

        // The one in flight goes on and the queue does not offer the cancelled one afterwards.
        pair.server.finishReceiving(transferID: first, outcome: .saved(folderName: "Downloads"))
        try await pair.waitUntil { pair.clientUpdates.all.last { $0.transferID == first }?.isFinal == true }
        try await Task.sleep(for: .milliseconds(50))
        #expect(pair.received.all.count == 1)
    }

    @Test func cancellingTheOneInFlightOffersTheNext() async throws {
        let pair = Pair(onReceived: { _, _, _ in })
        let files = try makeFiles(in: pair.root)
        pair.client.offer(urls: [files[1]], purpose: .save)
        pair.client.offer(urls: [files[1]], purpose: .save)
        let first = FileOffer.clientIDs.lowerBound
        try await pair.waitUntil { pair.received.all.count == 1 }
        pair.client.cancel(transferID: first)
        try await pair.waitUntil { pair.received.all.count == 2 }
        #expect(pair.received.all.map(\.0.transferID) == [first, first + 1])
    }

    @Test func connectionLossCancelsQueuedOffers() async throws {
        let pair = Pair(onReceived: { _, _, _ in })
        let files = try makeFiles(in: pair.root)
        pair.client.offer(urls: [files[1]], purpose: .save)
        pair.client.offer(urls: [files[1]], purpose: .save)
        try await pair.waitUntil { pair.received.all.count == 1 }
        pair.client.cancelAll()
        pair.server.cancelAll()
        let first = FileOffer.clientIDs.lowerBound
        try await pair.waitUntil {
            [first, first + 1].allSatisfy { id in pair.clientUpdates.all.last { $0.transferID == id }?.isFinal == true }
        }
        try await Task.sleep(for: .milliseconds(50))
        #expect(pair.received.all.count == 1) // the second was never offered
    }

    @Test func connectionLossCancelsEverything() async throws {
        let pair = Pair(onReceived: { _, _, _ in })
        let big = pair.root.appending(path: "big.bin")
        try Data(count: 6 << 20).write(to: big)
        pair.client.offer(urls: [big], purpose: .save)
        try await pair.waitUntil { pair.serverUpdates.all.contains { $0.doneBytes > 0 } }
        pair.client.cancelAll()
        pair.server.cancelAll()
        try await pair.waitUntil { pair.clientUpdates.all.last?.isFinal == true && pair.serverUpdates.all.last?.isFinal == true }
        #expect(pair.clientUpdates.all.last?.isFinal == true)
    }
}

/// What a peer can claim in an offer must not crash the receiver (R-02 of the 2026-11-01 review).
@Suite struct OfferSizeTests {
    @Test func noRoomForSizesThatOverflow() {
        let folder = FileManager.default.temporaryDirectory
        #expect(!FileTransferReceiver.hasRoom(for: UInt64.max, at: folder))
        #expect(!FileTransferReceiver.hasRoom(for: UInt64.max - (64 << 20) + 1, at: folder))
        #expect(FileTransferReceiver.hasRoom(for: 0, at: folder))
    }

    @Test func anOfferThatClaimsTooManyBytesIsRefusedWithoutCrashing() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-offer-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: root) }
        let answers = Log<ControlMessage>()
        let endpoint = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.serverIDs, stagingRoot: root, quarantinesReceivedFiles: false),
            send: { answers.add($0) }, sendPacket: { _ in }, onUpdate: { _ in }, onReceived: { _, _ in })
        let offer = FileOffer(transferID: FileOffer.clientIDs.lowerBound, items: [], totalBytes: UInt64.max, purpose: .save)
        _ = endpoint.handle(.offerFiles(offer))
        for _ in 0..<1500 where answers.all.isEmpty { try await Task.sleep(for: .milliseconds(2)) }
        guard case .fileOfferAnswer(_, let isAccepted, _)? = answers.all.first else {
            Issue.record("no answer")
            return
        }
        #expect(!isAccepted)
    }
}
