import DMFileTransfer
import DMProtocol
import Foundation
import Observation
import Testing
@testable import DMClient

@MainActor
@Suite struct TransferListTests {
    private func update(_ id: UInt32, _ phase: FileTransferUpdate.Phase = .transferring, done: UInt64 = 0,
                        connection: ObjectIdentifier? = nil) -> FileTransferUpdate {
        var update = FileTransferUpdate(transferID: id, direction: .sending, purpose: .save, name: "f\(id)", itemCount: 1,
                                        totalBytes: 100, doneBytes: done, phase: phase)
        update.connection = connection
        return update
    }

    @Test func aReportReplacesTheRowOfItsTransfer() {
        let list = TransferList()
        list.show(update(1), cancel: {})
        list.show(update(2), cancel: {})
        list.show(update(1, done: 50), cancel: {})
        #expect(list.entries.count == 2)
        #expect(list.entries.first { $0.update.transferID == 1 }?.update.doneBytes == 50)
    }

    @Test func failuresWithoutATransferEachGetARow() {
        let list = TransferList()
        list.show(update(0, .failed("off")), cancel: {})
        list.show(update(0, .failed("off")), cancel: {})
        #expect(list.entries.count == 2)
    }

    @Test func activeRowsComeBeforeQueuedBeforeEnded() {
        let list = TransferList()
        list.show(update(1, .finished(.saved(folderName: "Downloads"))), cancel: {})
        list.show(update(2, .queued), cancel: {})
        list.show(update(3, .transferring), cancel: {})
        list.show(update(4, .queued), cancel: {})
        #expect(list.ordered.map(\.update.transferID) == [3, 2, 4, 1])
    }

    @Test func rowsBeyondTheVisibleCountAreHiddenAndCancelledTogether() {
        let list = TransferList()
        let cancelled = Cancelled()
        for id in 1...5 { list.show(update(UInt32(id), id == 1 ? .transferring : .queued), cancel: { cancelled.add(id) }) }
        #expect(list.visible.map(\.update.transferID) == [1, 2, 3])
        #expect(list.hidden.map(\.update.transferID) == [4, 5])
        list.cancelHidden()
        #expect(cancelled.ids == [4, 5])
    }

    @Test(.timeLimit(.minutes(1))) func endedRowsDisappearAfterTheDisplayDuration() async {
        let list = TransferList(finalDisplayDuration: .milliseconds(20))
        list.show(update(1), cancel: {})
        list.show(update(2, .finished(.cancelled)), cancel: {})
        // The hide task may not start until a busy main actor becomes available. Wait for the observed removal,
        // rather than racing that task with an independent 200 ms sleep started by the test.
        let changes = AsyncStream<Void>.makeStream()
        defer { changes.continuation.finish() }
        var entriesChanged = changes.stream.makeAsyncIterator()
        while list.entries.contains(where: { $0.update.transferID == 2 }) {
            withObservationTracking { _ = list.entries } onChange: { changes.continuation.yield(()) }
            guard await entriesChanged.next(isolation: #isolation) != nil else {
                Issue.record("The finished transfer row was not removed")
                return
            }
        }
        #expect(list.entries.map(\.update.transferID) == [1])
    }

    @Test func aRowThatIsReportedAgainStaysUntilItsOwnEnd() async throws {
        let list = TransferList(finalDisplayDuration: .milliseconds(20))
        list.show(update(1, .failed("x")), cancel: {})
        list.show(update(1, .transferring), cancel: {}) // e.g. a new report arriving before the old one is gone
        try await Task.sleep(for: .milliseconds(100))
        #expect(list.entries.count == 1)
    }

    @Test func theSameIDFromTwoConnectionsKeepsTwoRows() {
        let list = TransferList()
        let (a, b) = (Cancelled(), Cancelled())
        let (hostA, hostB) = (ObjectIdentifier(a), ObjectIdentifier(b))
        list.show(update(0x8000_0000, connection: hostA), cancel: { a.add(1) })
        list.show(update(0x8000_0000, connection: hostB), cancel: { b.add(2) })
        #expect(list.entries.count == 2)
        // A report of the first one updates its own row and its own cancel.
        list.show(update(0x8000_0000, done: 40, connection: hostA), cancel: { a.add(1) })
        #expect(list.entries.count == 2)
        #expect(list.entries.map(\.update.doneBytes) == [40, 0])
        list.entries[1].cancel()
        #expect(a.ids.isEmpty && b.ids == [2])
        // Taking out one leaves the other.
        list.remove(transferOf: update(0x8000_0000, connection: hostA))
        #expect(list.entries.map(\.update.connection) == [hostB])
    }

    @Test func removeTakesOutOneTransfer() {
        let list = TransferList()
        list.show(update(1), cancel: {})
        list.show(update(2), cancel: {})
        list.remove(transferOf: update(1))
        #expect(list.entries.map(\.update.transferID) == [2])
        list.removeAll()
        #expect(list.entries.isEmpty)
    }
}

private final class Cancelled: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [Int] = []
    func add(_ id: Int) { lock.withLock { values.append(id) } }
    var ids: [Int] { lock.withLock { values } }
}
