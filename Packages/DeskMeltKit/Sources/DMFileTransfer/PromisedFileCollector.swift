import Foundation

/// Collects the files a drag source writes for `NSFilePromiseReceiver`s and says when the last one has been reported.
/// One receiver may report several files (the legacy format puts a list of files on one pasteboard item) and
/// `fileTypes.count` does not promise the number either, so the caller passes the number expected as of each report
/// (the sum of `max(fileNames.count, 1)` over its receivers: `fileNames` fills in once the promise is called in).
/// Reports come from the source's own queue.
public final class PromisedFileCollector: @unchecked Sendable {
    private let lock = NSLock()
    private var collected: [URL] = []
    private var reports = 0
    private var isFinished = false

    public init() {}

    /// One report of a receiver's reader: the file, or nil when that file failed. Returns the files exactly once, with
    /// the report that completes `expected`; reports after that (a source that wrote more than it announced) are
    /// ignored instead of unbalancing anything.
    public func record(_ url: URL?, expected: Int) -> [URL]? {
        lock.withLock {
            guard !isFinished else { return nil }
            if let url { collected.append(url) }
            reports += 1
            guard reports >= expected else { return nil }
            isFinished = true
            return collected
        }
    }
}
