import CoreGraphics
import DMProtocol
import Foundation
import Synchronization

/// The recent operations (a click, a key, a menu item, an element action) any client sent to each app (G-99). A window the
/// app brings up just after one opens for that client only (`UserOpenedWindowRule`): when two clients work on one app, the
/// one that acted last before the window came up gets it. Shared by all sessions of this server.
///
/// An operation is recorded on the input queue just before it is posted, once the app has been brought to the front: the
/// window it brings up is seen after it, never before (a record made after a menu item's press could come later than the
/// window that press opened). The few latest ones are kept, so a key typed after the window came up does not hide the
/// one that brought it up (`latest(processID:atOrBefore:)`).
final class OperationLedger: Sendable {
    static let shared = OperationLedger()

    struct Operation: Sendable, Equatable {
        let sessionID: UUID
        /// The stream the operation went to.
        let streamID: UInt32
        /// The stream of that window's top-level window (the stream itself, or the window of the dialog it went to).
        let topStreamID: UInt32
        let kind: UserOpenedWindowRule.OperationKind
        /// `ProcessInfo.systemUptime` when it was posted.
        let time: TimeInterval
        /// Counts up over all operations: tells two operations apart.
        let generation: UInt64
    }

    /// How many operations are kept per app, and for how long: longer than a chain of windows may follow an operation
    /// (`UserOpenedWindowRule.longestChain`, 6 s) with a window's lookups after its notification (`ClientSession`'s
    /// retries, about 0.9 s, and a tab's settling, 0.5 s).
    static let keptPerApp = 8
    static let keptFor: TimeInterval = 10
    /// How many withdrawn operations are remembered: a lookup that copied one before it was withdrawn learns it here.
    static let withdrawnKept = 64
    /// How many operations whose outcome is not known yet are kept at most (each is settled as soon as it ran).
    static let unsettledKept = 64

    private struct State {
        /// Oldest first.
        var recent: [pid_t: [Operation]] = [:]
        var nextGeneration: UInt64 = 1
        /// The latest withdrawn generations, oldest first.
        var withdrawn: [UInt64] = []
        /// Operations recorded before they ran whose outcome is not known yet (`settle`), oldest first.
        var unsettled: [UInt64] = []
    }

    private let state = Mutex(State())

    /// Records an operation and returns its generation, which `withdraw` takes if the operation fails. `isUnsettled`: an
    /// operation that tells whether it worked (a menu item, an element action), recorded before it runs; a window it may
    /// bring up waits for `settle` (review c31532d..09b174a, Codex R11).
    @discardableResult
    func record(processID: pid_t, sessionID: UUID, streamID: UInt32, topStreamID: UInt32,
                kind: UserOpenedWindowRule.OperationKind, at time: TimeInterval = ProcessInfo.processInfo.systemUptime,
                isUnsettled: Bool = false) -> UInt64 {
        state.withLock { state in
            let generation = state.nextGeneration
            state.nextGeneration += 1
            if isUnsettled {
                state.unsettled.append(generation)
                if state.unsettled.count > Self.unsettledKept { state.unsettled.removeFirst() }
            }
            var operations = state.recent[processID, default: []].filter { time - $0.time <= Self.keptFor }
            operations.append(Operation(sessionID: sessionID, streamID: streamID, topStreamID: topStreamID, kind: kind,
                                        time: time, generation: generation))
            state.recent[processID] = Array(operations.suffix(Self.keptPerApp))
            return generation
        }
    }

    /// The operation did not happen (a menu item that was not found, an element action that failed): it brings nothing up.
    /// Only that one is taken back; one recorded after it stays.
    func withdraw(processID: pid_t, generation: UInt64) {
        state.withLock { state in
            state.unsettled.removeAll { $0 == generation }
            state.recent[processID]?.removeAll { $0.generation == generation }
            if state.recent[processID]?.isEmpty == true { state.recent[processID] = nil }
            state.withdrawn.append(generation)
            if state.withdrawn.count > Self.withdrawnKept { state.withdrawn.removeFirst() }
        }
    }

    /// The operation recorded with `isUnsettled` ran: it stays when it worked, and is withdrawn when it did not.
    func settle(processID: pid_t, generation: UInt64, didWork: Bool) {
        if didWork {
            state.withLock { $0.unsettled.removeAll { $0 == generation } }
        } else {
            withdraw(processID: processID, generation: generation)
        }
    }

    /// Whether the operation `generation` has not told yet whether it worked.
    func isUnsettled(generation: UInt64) -> Bool {
        state.withLock { $0.unsettled.contains(generation) }
    }

    /// Whether the operation `generation` was withdrawn: a window lookup that copied it earlier does not use it (review
    /// c31532d..09b174a, agy R10).
    func isWithdrawn(generation: UInt64) -> Bool {
        state.withLock { $0.withdrawn.contains(generation) }
    }

    /// The latest operation on the app.
    func latest(processID: pid_t) -> Operation? {
        state.withLock { $0.recent[processID]?.last }
    }

    /// The latest operation on the app made at or before `time` (when a window came up): the one that may have brought it up.
    func latest(processID: pid_t, atOrBefore time: TimeInterval) -> Operation? {
        state.withLock { $0.recent[processID]?.last { $0.time <= time } }
    }

    /// The session ended: its operations bring nothing up any more.
    func forget(sessionID: UUID) {
        state.withLock { state in
            state.recent = state.recent.compactMapValues { operations in
                let kept = operations.filter { $0.sessionID != sessionID }
                return kept.isEmpty ? nil : kept
            }
        }
    }

    /// The stream ended. A top-level stream's operations go with it (and those of its dialogs): a window that comes up now
    /// has no stream to belong to. A dialog's (child stream's) stay while its window is streamed: what the dialog brings
    /// up comes after it closed (an Open panel's document, about 0.9 s after its Return on an Intel Mac, while the panel's
    /// stream ends 0.3 s after it closed; G-110), as on the Windows server (`OperationLedger::forget_stream`).
    func forget(sessionID: UUID, streamID: UInt32) {
        state.withLock { state in
            state.recent = state.recent.compactMapValues { operations in
                let kept = operations.filter { $0.sessionID != sessionID || $0.topStreamID != streamID }
                return kept.isEmpty ? nil : kept
            }
        }
    }
}

/// What one session keeps about the windows it may open by itself (G-99): those being looked up, those its client stopped
/// viewing, the windows of their own it already told its client about, and the window events of its operations that came
/// in time (A-64). Confined to the connection queue.
struct AutoOpenBook {
    private var pending: Set<CGWindowID> = []
    /// Windows being looked up whose focus event came meanwhile (its own lookup was not made): the lookup that runs
    /// counts the focus (review 09b174a..aab214b, Codex R4).
    private var focusedWhilePending: Set<CGWindowID> = []
    private var declined: Set<CGWindowID> = []
    private var announced: [CGWindowID: UInt64] = [:]
    private var chain = UserOpenedWindowRule.WindowChain()

    /// A window event came `sinceOperation` after the operation `generation`: the seconds from the operation's latest
    /// earlier window event that came in time (`UserOpenedWindowRule.WindowChain.note`).
    mutating func noteWindow(generation: UInt64, sinceOperation: TimeInterval) -> TimeInterval? {
        chain.note(generation: generation, sinceOperation: sinceOperation)
    }

    /// Reserves the window for one lookup; false while another lookup of it runs (the creation and the focus of one window,
    /// or the same notification seen by the trackers of two windows of the app). A focus event that finds the window
    /// reserved is remembered for the running lookup (`tookFocusWhileLookedUp`).
    mutating func reserve(_ windowID: CGWindowID, trigger: UserOpenedWindowRule.Trigger = .created) -> Bool {
        if pending.insert(windowID).inserted { return true }
        if trigger == .focused { focusedWhilePending.insert(windowID) }
        return false
    }

    mutating func release(_ windowID: CGWindowID) {
        pending.remove(windowID)
        focusedWhilePending.remove(windowID)
    }

    /// Whether the window's focus event came while it was being looked up for its creation: the focus may have moved on
    /// by the time it is decided (the first of two quick ⌘N windows), but the window had it.
    func tookFocusWhileLookedUp(_ windowID: CGWindowID) -> Bool {
        focusedWhilePending.contains(windowID)
    }

    /// The client closed its window of this one (stopped viewing it): a click on it does not open it again.
    mutating func decline(_ windowID: CGWindowID) {
        declined.insert(windowID)
    }

    /// The window is shown again (the client opened it, or a key or a menu item brought it up).
    mutating func undecline(_ windowID: CGWindowID) {
        declined.remove(windowID)
    }

    func isDeclined(_ windowID: CGWindowID) -> Bool {
        declined.contains(windowID)
    }

    /// The operation a window event may still owe its window to: one whose window is still streamed, that did not fail
    /// (withdrawn) and that the window came in time of (`UserOpenedWindowRule.isInOperationTime`). Otherwise the window
    /// belongs to the streamed window it overlaps most, not to an operation long past on another window of the app
    /// (review c31532d..09b174a, Codex R3).
    static func usableOperation(_ operation: OperationLedger.Operation?, sinceOperation: TimeInterval?,
                                sincePreviousWindow: TimeInterval?, isWithdrawn: Bool, hasStream: Bool) -> OperationLedger.Operation? {
        guard let operation, let sinceOperation, hasStream, !isWithdrawn,
              UserOpenedWindowRule.isInOperationTime(sinceOperation: sinceOperation, sincePreviousWindow: sincePreviousWindow)
        else { return nil }
        return operation
    }

    /// Whether a window's lookup is not ready to decide yet: the window is not on screen, or it took the focus (its own
    /// notification, or one that came while its creation was looked up) and is not yet among the app's windows in
    /// Accessibility, as Finder's ⌘N window for about 0.4 s (G-99). A window made that never took the focus and is no
    /// top-level window is a popup, a list or a popover, which never becomes one: it is decided at once (review
    /// c31532d..09b174a). The focus that came during the creation's lookup counts too (review aab214b..ccfcede, Codex R3).
    static func isNotReady(isFound: Bool, isTopLevel: Bool, trigger: UserOpenedWindowRule.Trigger,
                           tookFocusWhileLookedUp: Bool) -> Bool {
        guard isFound else { return true }
        return (trigger == .focused || tookFocusWhileLookedUp) && !isTopLevel
    }

    /// How long a window lookup waits for its operation to tell whether it worked (a menu item's press, an element's
    /// action): a window an operation that then fails brought up is not opened for the client (Codex R11). Past it the
    /// operation, still running, counts as one that worked (a press that runs a modal panel returns only when it ends).
    static let unsettledWait: TimeInterval = 1.0

    /// Whether a lookup made `sinceNotice` after its window's notification waits for its operation's outcome.
    static func waitsForOutcome(isUnsettled: Bool, sinceNotice: TimeInterval) -> Bool {
        isUnsettled && sinceNotice < unsettledWait
    }

    /// Whether to tell the client about a window of its own that this operation brought up: once per operation, so the
    /// creation and the focus of one window send one message, while another operation that brings it up again sends another.
    mutating func shouldAnnounce(_ windowID: CGWindowID, generation: UInt64) -> Bool {
        guard announced[windowID] != generation else { return false }
        announced[windowID] = generation
        return true
    }

    /// What sits at a window's place among the app's other streamed windows (±2 points, as `WindowTracker` compares places).
    enum SamePlace: Equatable {
        /// No streamed window there.
        case none
        /// A streamed window that left the screen: a native tab took its place, and the window's own stream follows it.
        case hiddenWindow
        /// A streamed window still on screen: a new tab whose old one has not left the screen yet, or a window the app
        /// put exactly over another one (Finder places a ⌘N window where an earlier one is once its cascade comes round,
        /// 2026-12-17). Told apart by waiting a little (`ClientSession.tabSettleTime`).
        case shownWindow
    }

    struct StreamedPlace {
        let frame: CGRect
        let isOnScreen: Bool
    }

    static func samePlace(_ frame: CGRect, streamed: [StreamedPlace]) -> SamePlace {
        let there = streamed.filter { other in
            abs(frame.minX - other.frame.minX) <= 2 && abs(frame.minY - other.frame.minY) <= 2
                && abs(frame.width - other.frame.width) <= 2 && abs(frame.height - other.frame.height) <= 2
        }
        if there.isEmpty { return .none }
        return there.contains { !$0.isOnScreen } ? .hiddenWindow : .shownWindow
    }
}
