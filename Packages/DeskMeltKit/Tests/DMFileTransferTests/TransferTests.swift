import DMProtocol
import Foundation
import Testing
@testable import DMFileTransfer

/// A clock that runs fast: 250 ms per reading.
private final class Ticker: @unchecked Sendable {
    private let lock = NSLock()
    private var time = 0.0
    func next() -> TimeInterval { lock.withLock { time += 0.25; return time } }
}

private final class Collected: @unchecked Sendable {
    private let lock = NSLock()
    private var packets: [FilePacket] = []
    private var failure: String?

    func add(_ packet: FilePacket) { lock.withLock { packets.append(packet) } }
    func fail(_ text: String) { lock.withLock { failure = text } }
    func take() -> [FilePacket] { lock.withLock { defer { packets = [] }; return packets } }
    var failureText: String? { lock.withLock { failure } }
}

@Suite struct TransferTests {
    private func makeTemporaryDirectory() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appending(path: "dm-transfer-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// A tree with a folder, nested folder, text, binary of several chunks, an empty file, an executable, a link that
    /// stays inside the tree and one that does not.
    private func makeSource(in root: URL) throws -> URL {
        let fm = FileManager.default
        let folder = root.appending(path: "資料", directoryHint: .isDirectory)
        try fm.createDirectory(at: folder.appending(path: "sub"), withIntermediateDirectories: true)
        try Data("こんにちは".utf8).write(to: folder.appending(path: "メモ.txt"))
        try Data((0..<300_000).map { UInt8($0 % 251) }).write(to: folder.appending(path: "sub/big.bin"))
        try Data().write(to: folder.appending(path: "empty"))
        try Data("#!/bin/sh\n".utf8).write(to: folder.appending(path: "run.sh"))
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder.appending(path: "run.sh").path)
        try fm.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1_700_000_000)],
                             ofItemAtPath: folder.appending(path: "メモ.txt").path)
        try fm.createSymbolicLink(atPath: folder.appending(path: "sub/inside").path, withDestinationPath: "big.bin")
        try fm.createSymbolicLink(atPath: folder.appending(path: "outside").path, withDestinationPath: "../../../etc/passwd")
        return folder
    }

    @Test func manifestListsTheTreeAndSkipsEscapingLinks() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let manifest = try FileManifest.build(urls: [try makeSource(in: root)])
        let paths = manifest.items.map(\.relativePath)
        #expect(paths.first == "資料")
        #expect(Set(paths) == ["資料", "資料/sub", "資料/sub/big.bin", "資料/sub/inside", "資料/メモ.txt", "資料/empty", "資料/run.sh"])
        #expect(!paths.contains("資料/outside"))
        #expect(manifest.totalBytes == UInt64(Data("こんにちは".utf8).count + 300_000 + "#!/bin/sh\n".count))
        let script = try #require(manifest.items.first { $0.relativePath == "資料/run.sh" })
        #expect(script.isExecutable)
        #expect(manifest.items.first { $0.relativePath == "資料/メモ.txt" }?.modifiedAt == 1_700_000_000)
        #expect(manifest.sources.map { manifest.items[$0.itemIndex].relativePath }.sorted() == ["資料/run.sh", "資料/sub/big.bin", "資料/メモ.txt"])
        #expect(throws: FileManifest.Failure.nothingToSend) { try FileManifest.build(urls: []) }
    }

    @Test func sameNamedTopLevelItemsGetDistinctNames() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let first = root.appending(path: "a"), second = root.appending(path: "b")
        for folder in [first, second] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data("x".utf8).write(to: folder.appending(path: "report.txt"))
        }
        let manifest = try FileManifest.build(urls: [first.appending(path: "report.txt"), second.appending(path: "report.txt")])
        #expect(manifest.items.map(\.relativePath) == ["report.txt", "report 2.txt"])
    }

    @Test func filesSurviveASenderToReceiverRun() async throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let source = try makeSource(in: root)
        let manifest = try FileManifest.build(urls: [source])
        let offer = FileOffer(transferID: 5, items: manifest.items, totalBytes: manifest.totalBytes, purpose: .save)
        let staging = try FileStaging.makeDirectory(in: root, name: "incoming")
        let receiver = try FileTransferReceiver(offer: offer, directory: staging, quarantine: false)

        let collected = Collected()
        let sender = FileTransferSender(transferID: 5, manifest: manifest, send: { collected.add($0) },
                                        onProgress: { _ in }, onFailure: { collected.fail($0) })
        sender.start()
        var acknowledgements = 0
        for _ in 0..<2000 where !receiver.isComplete {
            let packets = collected.take()
            if packets.isEmpty { try await Task.sleep(for: .milliseconds(2)); continue }
            for packet in packets where try receiver.receive(packet) {
                acknowledgements += 1
                sender.acknowledge(receivedBytes: receiver.receivedBytes)
            }
        }
        #expect(receiver.isComplete)
        #expect(collected.failureText == nil)
        #expect(acknowledgements >= 2) // 300 kB is more than one acknowledgement interval, plus the last one
        let tops = receiver.finish()
        #expect(tops.map(\.lastPathComponent) == ["資料"])

        let copy = staging.appending(path: "資料")
        let fm = FileManager.default
        for relative in ["メモ.txt", "sub/big.bin", "run.sh"] {
            #expect(try Data(contentsOf: copy.appending(path: relative)) == Data(contentsOf: source.appending(path: relative)), "\(relative)")
        }
        #expect(fm.fileExists(atPath: copy.appending(path: "empty").path))
        #expect(try fm.attributesOfItem(atPath: copy.appending(path: "empty").path)[.size] as? UInt64 == 0)
        #expect(fm.isExecutableFile(atPath: copy.appending(path: "run.sh").path))
        #expect(!fm.isExecutableFile(atPath: copy.appending(path: "メモ.txt").path))
        let modified = try fm.attributesOfItem(atPath: copy.appending(path: "メモ.txt").path)[.modificationDate] as? Date
        #expect(modified == Date(timeIntervalSince1970: 1_700_000_000))
        #expect(try fm.destinationOfSymbolicLink(atPath: copy.appending(path: "sub/inside").path) == "big.bin")
        #expect(!fm.fileExists(atPath: copy.appending(path: "outside").path))
    }

    /// A shrunken window must not stall the transfer: the receiver acknowledges at least as often as the sender's smallest
    /// window needs (found with a large app bundle on a slow link, where the window halved to its minimum).
    @Test func transferCompletesWithTheSmallestWindow() async throws {
        #expect(FileTransferReceiver.acknowledgementInterval <= UInt64(TransferWindow.minimumLimit))
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let file = root.appending(path: "big.bin")
        try Data((0..<2_000_000).map { UInt8($0 % 251) }).write(to: file)
        let manifest = try FileManifest.build(urls: [file])
        let offer = FileOffer(transferID: 5, items: manifest.items, totalBytes: manifest.totalBytes, purpose: .save)
        let receiver = try FileTransferReceiver(offer: offer, directory: try FileStaging.makeDirectory(in: root, name: "in"),
                                                quarantine: false)
        let collected = Collected()
        // Every round trip looks late, so the window keeps being halved to its minimum.
        let ticker = Ticker()
        let sender = FileTransferSender(transferID: 5, manifest: manifest, window: TransferWindow(limit: TransferWindow.minimumLimit),
                                        clock: { ticker.next() }, send: { collected.add($0) }, onProgress: { _ in },
                                        onFailure: { collected.fail($0) })
        sender.start()
        for _ in 0..<5000 where !receiver.isComplete {
            let packets = collected.take()
            if packets.isEmpty { try await Task.sleep(for: .milliseconds(1)); continue }
            for packet in packets where try receiver.receive(packet) { sender.acknowledge(receivedBytes: receiver.receivedBytes) }
        }
        #expect(receiver.isComplete)
        #expect(collected.failureText == nil)
    }

    @Test func linksOfABundleSurviveAndEscapingOnesAreLeftOut() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let fm = FileManager.default
        let framework = root.appending(path: "App.app/Contents/Frameworks/F.framework", directoryHint: .isDirectory)
        try fm.createDirectory(at: framework.appending(path: "Versions/A/Resources"), withIntermediateDirectories: true)
        try Data("x".utf8).write(to: framework.appending(path: "Versions/A/F"))
        try fm.createSymbolicLink(atPath: framework.appending(path: "Versions/Current").path, withDestinationPath: "A")
        try fm.createSymbolicLink(atPath: framework.appending(path: "Resources").path, withDestinationPath: "Versions/Current/Resources")
        try fm.createSymbolicLink(atPath: framework.appending(path: "Up").path, withDestinationPath: "../../../../../../..")
        try fm.createSymbolicLink(atPath: framework.appending(path: "Abs").path, withDestinationPath: "/usr/bin")
        let manifest = try FileManifest.build(urls: [root.appending(path: "App.app")])
        let paths = Set(manifest.items.map(\.relativePath))
        let base = "App.app/Contents/Frameworks/F.framework"
        #expect(paths.contains("\(base)/Resources"))
        #expect(paths.contains("\(base)/Versions/Current"))
        #expect(!paths.contains("\(base)/Up"))
        #expect(!paths.contains("\(base)/Abs"))
        let offer = FileOffer(transferID: 1, items: manifest.items, totalBytes: manifest.totalBytes, purpose: .save)
        #expect(throws: Never.self) { try SafeFileName.validate(offer) }
    }

    @Test func senderStopsAtItsWindowUntilAcknowledged() async throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let file = root.appending(path: "big.bin")
        try Data(count: 3 << 20).write(to: file)
        let collected = Collected()
        let sender = FileTransferSender(transferID: 1, manifest: try FileManifest.build(urls: [file]), send: { collected.add($0) },
                                        onProgress: { _ in }, onFailure: { _ in })
        sender.start()
        try await Task.sleep(for: .milliseconds(200))
        let sent = collected.take().reduce(0) { $0 + $1.data.count }
        #expect(sent == TransferWindow.initialLimit)
        #expect(collected.take().isEmpty)
        sender.acknowledge(receivedBytes: UInt64(sent))
        try await Task.sleep(for: .milliseconds(200))
        #expect(!collected.take().isEmpty)
        sender.cancel()
    }

    @Test func senderReportsAFileThatShrank() async throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let file = root.appending(path: "f.bin")
        try Data(count: 1000).write(to: file)
        let manifest = try FileManifest.build(urls: [file])
        try Data(count: 10).write(to: file)
        let collected = Collected()
        let sender = FileTransferSender(transferID: 1, manifest: manifest, send: { collected.add($0) },
                                        onProgress: { _ in }, onFailure: { collected.fail($0) })
        sender.start()
        try await Task.sleep(for: .milliseconds(200))
        #expect(collected.failureText?.contains("f.bin") == true)
    }

    @Test func receiverRefusesPacketsOutOfOrder() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let items = [FileItem(relativePath: "a", kind: .file, size: 10), FileItem(relativePath: "b", kind: .file, size: 10)]
        let offer = FileOffer(transferID: 1, items: items, totalBytes: 20, purpose: .save)
        let receiver = try FileTransferReceiver(offer: offer, directory: root.appending(path: "in"), quarantine: false)
        // (the receiver's folder is made by the init only for items; the root of it must exist for creating files)
        let data = Data(count: 5)
        #expect(throws: FileTransferReceiver.Failure.unexpectedPacket) {
            try receiver.receive(FilePacket(transferID: 1, itemIndex: 1, offset: 0, data: data)) // wrong item
        }
        #expect(throws: FileTransferReceiver.Failure.unexpectedPacket) {
            try receiver.receive(FilePacket(transferID: 1, itemIndex: 0, offset: 3, data: data)) // gap
        }
        #expect(throws: FileTransferReceiver.Failure.unexpectedPacket) {
            try receiver.receive(FilePacket(transferID: 2, itemIndex: 0, offset: 0, data: data)) // other transfer
        }
        #expect(throws: FileTransferReceiver.Failure.unexpectedPacket) {
            try receiver.receive(FilePacket(transferID: 1, itemIndex: 0, offset: 0, data: Data(count: 11))) // beyond the size
        }
        try receiver.receive(FilePacket(transferID: 1, itemIndex: 0, offset: 0, data: data))
        #expect(receiver.receivedBytes == 5)
    }

    @Test func receiverRefusesUnsafeOffersBeforeWritingAnything() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let staging = root.appending(path: "in")
        try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        let offer = FileOffer(transferID: 1, items: [FileItem(relativePath: "../evil", kind: .file, size: 0)], totalBytes: 0, purpose: .save)
        #expect(throws: SafeFileName.Failure.self) { try FileTransferReceiver(offer: offer, directory: staging, quarantine: false) }
        #expect(!FileManager.default.fileExists(atPath: root.appending(path: "evil").path))
        #expect(try FileManager.default.contentsOfDirectory(atPath: staging.path).isEmpty)
    }

    @Test func receiverWritesNothingOutsideItsFolderForChainedLinks() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let staging = root.appending(path: "in", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        let offer = FileOffer(transferID: 1, items: [
            FileItem(relativePath: "a", kind: .directory), FileItem(relativePath: "a/b", kind: .directory),
            FileItem(relativePath: "a/b/l1", kind: .symlink(target: "..")),
            FileItem(relativePath: "a/l2", kind: .symlink(target: "b/l1/..")),
            FileItem(relativePath: "a/l2/evil", kind: .file, size: 0),
        ], totalBytes: 0, purpose: .save)
        #expect(throws: SafeFileName.Failure.self) { try FileTransferReceiver(offer: offer, directory: staging, quarantine: false) }
        #expect(try FileManager.default.contentsOfDirectory(atPath: staging.path).isEmpty)
        #expect(!FileManager.default.fileExists(atPath: root.appending(path: "evil").path))
    }

    @Test func abortRemovesWhatCame() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let staging = try FileStaging.makeDirectory(in: root, name: "in")
        let offer = FileOffer(transferID: 1, items: [FileItem(relativePath: "a", kind: .file, size: 4)], totalBytes: 4, purpose: .save)
        let receiver = try FileTransferReceiver(offer: offer, directory: staging, quarantine: false)
        try receiver.receive(FilePacket(transferID: 1, itemIndex: 0, offset: 0, data: Data(count: 2)))
        receiver.abort()
        #expect(!FileManager.default.fileExists(atPath: staging.path))
    }

    @Test func quarantineMarksTopLevelItems() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let staging = try FileStaging.makeDirectory(in: root, name: "in")
        let offer = FileOffer(transferID: 1, items: [FileItem(relativePath: "a", kind: .file, size: 0)], totalBytes: 0, purpose: .save)
        let receiver = try FileTransferReceiver(offer: offer, directory: staging, quarantine: true)
        let url = try #require(receiver.finish().first)
        #expect(getxattr(url.path, "com.apple.quarantine", nil, 0, 0, 0) > 0)
    }

    @Test func movingKeepsExistingFiles() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let folder = root.appending(path: "Downloads")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("old".utf8).write(to: folder.appending(path: "a.txt"))
        let incoming = root.appending(path: "a.txt")
        try Data("new".utf8).write(to: incoming)
        let moved = try FileStaging.move([incoming], into: folder)
        #expect(moved.map(\.lastPathComponent) == ["a 2.txt"])
        #expect(try String(contentsOf: folder.appending(path: "a.txt"), encoding: .utf8) == "old")
        #expect(try String(contentsOf: moved[0], encoding: .utf8) == "new")
    }

    @Test func staleFoldersAreRemoved() throws {
        let root = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let old = try FileStaging.makeDirectory(in: root, name: "old")
        let fresh = try FileStaging.makeDirectory(in: root, name: "fresh")
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(-3 * 24 * 3600)], ofItemAtPath: old.path)
        FileStaging.removeStale(in: root)
        #expect(!FileManager.default.fileExists(atPath: old.path))
        #expect(FileManager.default.fileExists(atPath: fresh.path))
    }
}
