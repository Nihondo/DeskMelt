import DMFileTransfer
import Foundation
import Observation

// parity: P-transfer-list (the Rust port is dm-client-core's transfer_list.rs)
/// The file transfers a window shows, one row each. A transfer's row is replaced by its next report; a row that has
/// ended stays for a few seconds. Rows are not shared between windows: the owner decides which window a report goes to.
@MainActor @Observable
public final class TransferList {
    public struct Entry: Identifiable {
        public let id: Int
        public var update: FileTransferUpdate
        public var cancel: () -> Void
    }

    /// How many rows are drawn; the rest are summarized.
    public static let visibleCount = 3

    public private(set) var entries: [Entry] = []

    @ObservationIgnored private let finalDisplayDuration: Duration
    @ObservationIgnored private var nextID = 0
    @ObservationIgnored private var hideTasks: [Int: Task<Void, Never>] = [:]

    public init(finalDisplayDuration: Duration = .seconds(4)) {
        self.finalDisplayDuration = finalDisplayDuration
    }

    /// Shows `update` in the row of its transfer (a new row for a new transfer; a transfer is its connection and ID).
    /// `cancel` stops that transfer. Reports with `transferID` 0 are failures that never became transfers: each gets a
    /// row of its own.
    public func show(_ update: FileTransferUpdate, cancel: @escaping () -> Void) {
        let index = update.transferID == 0 ? nil : entries.firstIndex { Self.isSameTransfer($0.update, update) }
        let id: Int
        if let index {
            id = entries[index].id
            entries[index].update = update
            entries[index].cancel = cancel
        } else {
            id = nextID
            nextID += 1
            entries.append(Entry(id: id, update: update, cancel: cancel))
        }
        hideTasks[id]?.cancel()
        hideTasks[id] = nil
        guard update.isFinal else { return }
        hideTasks[id] = Task { [finalDisplayDuration] in
            try? await Task.sleep(for: finalDisplayDuration)
            guard !Task.isCancelled else { return }
            self.remove(id: id)
        }
    }

    /// Takes out the row of the transfer `update` is about.
    public func remove(transferOf update: FileTransferUpdate) {
        guard update.transferID != 0 else { return }
        for entry in entries where Self.isSameTransfer(entry.update, update) { remove(id: entry.id) }
    }

    private static func isSameTransfer(_ a: FileTransferUpdate, _ b: FileTransferUpdate) -> Bool {
        a.transferID == b.transferID && a.connection == b.connection
    }

    public func removeAll() {
        hideTasks.values.forEach { $0.cancel() }
        hideTasks.removeAll()
        entries.removeAll()
    }

    private func remove(id: Int) {
        hideTasks.removeValue(forKey: id)?.cancel()
        entries.removeAll { $0.id == id }
    }

    /// Sending or receiving first, then those waiting in the queue, then those that ended; each group in the order the
    /// rows were made.
    public var ordered: [Entry] {
        func rank(_ entry: Entry) -> Int {
            switch entry.update.phase {
            case .waiting, .transferring: 0
            case .queued: 1
            case .finished, .failed: 2
            }
        }
        return entries.enumerated().sorted { a, b in
            let (rankA, rankB) = (rank(a.element), rank(b.element))
            return rankA != rankB ? rankA < rankB : a.offset < b.offset
        }.map(\.element)
    }

    public var visible: [Entry] { Array(ordered.prefix(Self.visibleCount)) }
    public var hidden: [Entry] { Array(ordered.dropFirst(Self.visibleCount)) }

    /// Stops every transfer that has no row of its own and has not ended.
    public func cancelHidden() {
        for entry in hidden where !entry.update.isFinal { entry.cancel() }
    }
}
