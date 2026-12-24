import CoreGraphics

/// What this device asked of a remote window's size in fit mode, and the size to give back when it stops. Pure state:
/// the iOS `RemoteSurface` sends what it returns. Android uses the Rust copy (`dm-client-core/src/size_ledger.rs`); both
/// pass `Tests/Fixtures/client/size-ledger.json`.
// parity: P-size-ledger
public struct RemoteSizeLedger: Sendable {
    /// A stage smaller than this asks for nothing: it is only briefly that small (a rotation, the app coming back), and
    /// the window must not be left too small to use.
    public static let minimumStage = CGSize(width: 200, height: 200)
    /// How long a stage's size must stay before it is asked for (a rotation or the keyboard changes it several times).
    public static let settleDelay: Duration = .milliseconds(150)

    /// Sizes closer than this are the same (points; the server works in whole pixels).
    private static let tolerance: CGFloat = 1
    /// A report matches a request within this (rounding of pixels to points).
    private static let reachTolerance: CGFloat = 2
    /// A request not answered by a report of its size within this long is taken as done: the server limited it (the
    /// screen or the app's minimum size), or merged it into a later one. A later report of another size is then a
    /// change of its own. A server busy with a modal dialog may answer later and be taken for such a change, which only
    /// means that leaving Fit does not give the size back.
    static let answerPeriod: Duration = .seconds(3)

    /// The size to restore: the window's own, from before this device first asked for another.
    public private(set) var original: CGSize
    private var current: CGSize
    /// The last size asked, which the window is on its way to.
    private var requested: CGSize?
    /// Everything asked (fits and restores) that the window has not been reported at yet, oldest first. Reports of the
    /// window's size come in the same order, so a report that matches one of them answers it (and those before it,
    /// which were overtaken); one that matches none while some are open is neither ours nor yet a change of its own.
    private var unanswered: [(size: CGSize, asked: ContinuousClock.Instant)] = []
    private var hasResized = false

    public init(initial: CGSize) {
        original = initial
        current = initial
    }

    /// The size to ask the server for so that the window fills `stage`, or nil when it is there or on its way (or the
    /// stage is smaller than `minimumStage`).
    public mutating func request(fitting stage: CGSize, now: ContinuousClock.Instant = .now) -> CGSize? {
        guard stage.width >= Self.minimumStage.width, stage.height >= Self.minimumStage.height else { return nil }
        let size = CGSize(width: stage.width.rounded(), height: stage.height.rounded())
        guard !Self.isSame(size, requested ?? current) else { return nil }
        asked(size, at: now)
        hasResized = true
        return size
    }

    /// The window's size as the server reports it (also with every title or position change, at the same size).
    /// - A report that answers something asked is ours.
    /// - Otherwise, with nothing asked and not answered, the app or the user changed the size: it is the one to restore
    ///   from now on, whether the window is kept (Keep mode) or was fitted before (an app launched through DeskMelt
    ///   opens as a small splash window and grows by itself, which must not become the "original").
    public mutating func remoteChanged(to size: CGSize, now: ContinuousClock.Instant = .now) {
        defer { current = size }
        forgetStaleRequests(now: now)
        if let index = unanswered.firstIndex(where: { Self.isSame($0.size, size, tolerance: Self.reachTolerance) }) {
            unanswered.removeFirst(index + 1)
            return
        }
        guard unanswered.isEmpty, !Self.isSame(size, current) else { return }
        original = size
        hasResized = false
        requested = nil
    }

    /// A new stream replaces the old one: the next fit is asked for again, and what was asked of the old one is not
    /// answered any more.
    public mutating func reconnected() {
        requested = nil
        unanswered.removeAll()
    }

    /// The size to give the window back, or nil when this device never changed it (or it is already there).
    public mutating func restore(now: ContinuousClock.Instant = .now) -> CGSize? {
        guard hasResized else { return nil }
        hasResized = false
        let heading = requested ?? current
        guard !Self.isSame(heading, original) else {
            requested = original
            return nil
        }
        asked(original, at: now)
        return original
    }

    private mutating func asked(_ size: CGSize, at now: ContinuousClock.Instant) {
        forgetStaleRequests(now: now)
        requested = size
        unanswered.append((size, now))
    }

    private mutating func forgetStaleRequests(now: ContinuousClock.Instant) {
        unanswered.removeAll { now - $0.asked > Self.answerPeriod }
    }

    private static func isSame(_ a: CGSize, _ b: CGSize, tolerance: CGFloat = RemoteSizeLedger.tolerance) -> Bool {
        abs(a.width - b.width) < tolerance && abs(a.height - b.height) < tolerance
    }
}
