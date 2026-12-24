import Dispatch
import os

/// Applies a blocking `transform` to every item at the same time (as many at once as the Mac has cores) and returns the
/// results in the order of the items. The work runs on Grand Central Dispatch's threads, so a transform that waits for
/// another process holds up neither the caller's thread nor the cooperative pool.
func concurrentMap<Item: Sendable, Result: Sendable>(
    _ items: [Item], _ transform: @escaping @Sendable (Item) -> Result
) async -> [Result] {
    guard !items.isEmpty else { return [] }
    return await withCheckedContinuation { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
            let results = OSAllocatedUnfairLock<[Result?]>(initialState: Array(repeating: nil, count: items.count))
            DispatchQueue.concurrentPerform(iterations: items.count) { index in
                let result = transform(items[index])
                results.withLock { $0[index] = result }
            }
            continuation.resume(returning: results.withLock { $0.compactMap { $0 } })
        }
    }
}
