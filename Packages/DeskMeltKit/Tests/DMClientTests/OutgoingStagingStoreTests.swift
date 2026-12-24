import AVFoundation
import DMFileTransfer
import DMInput
import DMProtocol
import Foundation
import Testing
@testable import DMClient

@MainActor
struct OutgoingStagingStoreTests {
    private func endpoint(stagingRoot: URL, onMessage: @escaping @Sendable (ControlMessage) -> Void,
                          onUpdate: @escaping @Sendable (FileTransferUpdate) -> Void) -> FileTransferEndpoint {
        FileTransferEndpoint(
            configuration: .init(ids: FileOffer.clientIDs, stagingRoot: stagingRoot, quarantinesReceivedFiles: false,
                                 refusal: { _ in nil }),
            send: onMessage,
            sendPacket: { _ in },
            onUpdate: onUpdate,
            onReceived: { _, _ in }
        )
    }

    @Test func batchesPersistWithoutTimerAndIsolatePerBatchCleanup() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-staging-store-\(UUID().uuidString)", directoryHint: .isDirectory)
        let batchA = root.appending(path: "batch-a", directoryHint: .isDirectory)
        let batchB = root.appending(path: "batch-b", directoryHint: .isDirectory)
        let fileA = batchA.appending(path: "one.txt")
        let fileB = batchB.appending(path: "two.txt")
        try FileManager.default.createDirectory(at: batchA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: batchB, withIntermediateDirectories: true)
        try Data("a".utf8).write(to: fileA)
        try Data("b".utf8).write(to: fileB)
        defer { try? FileManager.default.removeItem(at: root) }

        let store = OutgoingStagingStore()
        _ = store.register(folder: batchA, urls: [fileA])
        _ = store.register(folder: batchB, urls: [fileB])

        #expect(store.batches.count == 2)

        // Finishing batch A removes only batch A; batch B remains untouched.
        let removedA = store.finishBatch(containing: [fileA])
        #expect(removedA == [batchA.standardizedFileURL])
        #expect(!FileManager.default.fileExists(atPath: batchA.path))
        #expect(FileManager.default.fileExists(atPath: batchB.path))
        #expect(FileManager.default.fileExists(atPath: fileB.path))
        #expect(store.batches.map(\.folder) == [batchB.standardizedFileURL])

        // Surface teardown removes remaining batches.
        let removedAll = store.removeAll()
        #expect(removedAll == [batchB.standardizedFileURL])
        #expect(!FileManager.default.fileExists(atPath: batchB.path))
        #expect(store.batches.isEmpty)
    }

    @Test func delayedInitialOfferGreaterThanThreeSecondsStillPreservesInputAndCleansUpAfterFinishFailureCancelAndDisconnect() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-endpoint-staging-\(UUID().uuidString)", directoryHint: .isDirectory)
        let batchRoot = root.appending(path: "batches", directoryHint: .isDirectory)
        let incomingRoot = root.appending(path: "incoming", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: batchRoot, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: incomingRoot, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        @MainActor final class State {
            var queuedIDs: [UInt32] = []
            var resumed = false
        }
        let store = OutgoingStagingStore()
        let state = State()
        let ep = endpoint(
            stagingRoot: incomingRoot,
            onMessage: { message in
                if case .offerFiles(let offer) = message {
                    DispatchQueue.main.async { state.queuedIDs.append(offer.transferID) }
                }
            },
            onUpdate: { _ in }
        )

        // 1. Slow first offer or >3s delay before endpoint finishes build/offer: batch stays on disk past 3.2s.
        let batch1 = batchRoot.appending(path: "slow-batch", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: batch1, withIntermediateDirectories: true)
        let file1 = batch1.appending(path: "big.txt")
        try Data("hello".utf8).write(to: file1)
        store.register(folder: batch1, urls: [file1])

        try await Task.sleep(for: .milliseconds(3200))
        #expect(FileManager.default.fileExists(atPath: file1.path))

        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            ep.offer(urls: [file1], purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5))) {
                DispatchQueue.main.async {
                    store.finishBatch(containing: [file1])
                    if !state.resumed {
                        state.resumed = true
                        continuation.resume()
                    }
                }
            }
            Task { @MainActor in
                while state.queuedIDs.isEmpty { try? await Task.sleep(for: .milliseconds(10)) }
                #expect(FileManager.default.fileExists(atPath: file1.path))
                // Simulate refusal/failure on offer.
                ep.handle(.fileOfferAnswer(transferID: state.queuedIDs[0], isAccepted: false, reason: "Refused"))
            }
        }
        #expect(!FileManager.default.fileExists(atPath: batch1.path))

        // 2. Manifest build failure cleans up its batch immediately.
        let batch2 = batchRoot.appending(path: "bad-manifest", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: batch2, withIntermediateDirectories: true)
        let missing = batch2.appending(path: "missing.txt")
        store.register(folder: batch2, urls: [missing])
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            ep.offer(urls: [missing], purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5))) {
                DispatchQueue.main.async {
                    store.finishBatch(containing: [missing])
                    continuation.resume()
                }
            }
        }
        #expect(!FileManager.default.fileExists(atPath: batch2.path))

        // 3. Cancel & disconnect (cancelAll) while another batch is still open isolate and clean each batch.
        state.queuedIDs.removeAll()
        let batch3 = batchRoot.appending(path: "cancel-batch", directoryHint: .isDirectory)
        let batch4 = batchRoot.appending(path: "disconnect-batch", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: batch3, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: batch4, withIntermediateDirectories: true)
        let file3 = batch3.appending(path: "cancel.txt")
        let file4 = batch4.appending(path: "disconnect.txt")
        try Data("3".utf8).write(to: file3)
        try Data("4".utf8).write(to: file4)
        store.register(folder: batch3, urls: [file3])
        store.register(folder: batch4, urls: [file4])

        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            @MainActor final class Tracker {
                var remaining = 2
            }
            let tracker = Tracker()
            @Sendable func finish(_ url: URL) {
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        store.finishBatch(containing: [url])
                        tracker.remaining -= 1
                        if tracker.remaining == 0 { continuation.resume() }
                    }
                }
            }
            ep.offer(urls: [file3], purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5))) {
                finish(file3)
            }
            ep.offer(urls: [file4], purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5))) {
                finish(file4)
            }
            Task { @MainActor in
                while state.queuedIDs.isEmpty { try? await Task.sleep(for: .milliseconds(10)) }
                ep.cancel(transferID: state.queuedIDs[0])
                // Wait briefly for batch3 removal, verifying batch4 is still alive until cancelAll().
                try? await Task.sleep(for: .milliseconds(50))
                #expect(!FileManager.default.fileExists(atPath: batch3.path))
                #expect(FileManager.default.fileExists(atPath: batch4.path))
                ep.cancelAll()
            }
        }
        #expect(!FileManager.default.fileExists(atPath: batch4.path))
        #expect(store.batches.isEmpty)
    }

    @Test func childSessionDropForwardsCleanupToParentStoreEvenIfChildClosesBeforeTransferEnds() async throws {
        @MainActor
        final class MockSession: RemoteWindowSession {
            let streamID: UInt32
            let windowID: UInt32
            let parentStreamID: UInt32?
            var displayScale: Double = 1
            var isOpen: Bool = true
            var isKey: Bool = true
            var videoRenderer: AVSampleBufferVideoRenderer { fatalError("unused") }
            var onClose: (() -> Void)?
            var onFocus: (() -> Void)?
            var onInput: ((InputEvent) -> Void)?
            var onResize: ((CGSize) -> Void)?
            var onMinimize: ((Bool) -> Void)?
            var onCloseRemote: (() -> Void)?
            var onDisplayScaleChange: ((Double) -> Void)?
            var onUnlock: ((String) -> Void)?
            var onFileDrop: (([URL], NormalizedPoint) -> Void)?
            var onScreenshotRequest: ((@escaping (Result<URL, ScreenshotError>) -> Void) -> Void)?
            var onDragOutProbe: ((NormalizedPoint) -> Void)?
            var onDragOutRequest: ((UInt32) -> Void)?
            var onDragOutEnd: ((UInt32) -> Void)?
            let store: OutgoingStagingStore
            weak var parentSession: MockSession?

            init(windowID: UInt32, parent: MockSession?, store: OutgoingStagingStore) {
                self.streamID = windowID
                self.windowID = windowID
                self.parentStreamID = parent?.streamID
                self.parentSession = parent
                self.store = store
            }

            func present() {}
            func close() {}
            func attach(to parent: any RemoteWindowSession) {}
            func rebind(to started: StreamStarted) {}
            func apply(_ change: WindowChanged) {}
            func beginWindowDrag() {}
            func showStatus(_ status: WindowStatus?) {}
            func show(_ overlay: OverlayContent) {}
            func setCursor(_ cursor: CursorImage) {}
            func setStatisticsVisible(_ isVisible: Bool) {}
            func setStatisticsCorner(_ corner: OverlayCorner) {}
            func dragOutOffered(dragID: UInt32, items: [FileItem]?) {}
            func dragOutArrived(dragID: UInt32, urls: [URL]) {}
            func finishFileDrop(_ urls: [URL]) {
                (parentSession ?? self).store.finishBatch(containing: urls)
            }
        }

        let root = FileManager.default.temporaryDirectory.appending(path: "dm-child-staging-\(UUID().uuidString)", directoryHint: .isDirectory)
        let batchFolder = root.appending(path: "child-batch", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: batchFolder, withIntermediateDirectories: true)
        let childFile = batchFolder.appending(path: "dialog.txt")
        try Data("child".utf8).write(to: childFile)
        defer { try? FileManager.default.removeItem(at: root) }

        let parentStore = OutgoingStagingStore()
        let parent = MockSession(windowID: 1, parent: nil, store: parentStore)
        let childStore = OutgoingStagingStore()
        var child: MockSession? = MockSession(windowID: 2, parent: parent, store: childStore)

        let ep = endpoint(stagingRoot: root.appending(path: "in"), onMessage: { _ in }, onUpdate: { _ in })
        // Mirrors HostConnection.bind capturing stagingOwner (parent) alongside child session.
        let stagingOwner = parent
        child?.onFileDrop = { [weak child, weak stagingOwner] urls, position in
            let owner = stagingOwner ?? child
            ep.offer(urls: urls, purpose: .drop(streamID: 2, position: position)) {
                DispatchQueue.main.async { owner?.finishFileDrop(urls) }
            }
        }

        parentStore.register(folder: batchFolder, urls: [childFile])
        child?.onFileDrop?([childFile], NormalizedPoint(x: 0.5, y: 0.5))
        // Child dialog closes and deallocates before endpoint finishes.
        child = nil
        #expect(FileManager.default.fileExists(atPath: batchFolder.path))

        ep.cancelAll()
        for _ in 0..<100 where FileManager.default.fileExists(atPath: batchFolder.path) {
            try await Task.sleep(for: .milliseconds(20))
        }
        #expect(!FileManager.default.fileExists(atPath: batchFolder.path))
        #expect(parentStore.batches.isEmpty)
    }
}