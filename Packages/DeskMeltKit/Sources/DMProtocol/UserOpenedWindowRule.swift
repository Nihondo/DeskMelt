import DMInput
import Foundation

// parity: P-user-opened-window
/// Whether a server opens a new or newly focused window of a streamed app for a client (G-99 / G-100): as a dialog of the
/// streamed window (a child stream) or as a window of its own (`windowOpenedByInput`). Both servers decide with this rule
/// (the Windows server uses `dm_core::user_opened_window`); both pass the cases of
/// `Tests/Fixtures/server/user-opened-window.json`.
///
/// Two ways lead to a window:
/// - A dialog that reaches outside the window it belongs to, created at any time, opens for every client watching that
///   window (as before G-99): the window's picture cannot show it.
/// - A window the client's own operation brought up (a click, a key, a menu item, an element action within
///   `operationWindow` before the window was created or focused) opens for that client only: a settings window or a
///   dialog as a child even inside the window, a document window as a window of its own. Native tabs and sheets do not.
///   A window that comes within `followingWindow` of an earlier window of the same operation that came in time counts
///   too (`WindowChain`), up to `longestChain` after the operation.
public enum UserOpenedWindowRule {
    /// How long after an operation a window that appears still counts as its result, in seconds. Finder on an Intel Mac
    /// brought up a ⌘N window 2.01–2.04 s after the Windows client's key (2026-12-17), so 2 s missed it.
    public static let operationWindow: Double = 3.0

    /// How soon after an earlier window of the same operation that came in time a further window still counts as its
    /// result, in seconds. Finder on an Intel Mac brought up two ⌘N windows 2.68 s and 3.27 s after the keys
    /// (2026-12-17, A-64): the second one missed `operationWindow`.
    public static let followingWindow: Double = 1.0

    /// The latest a window that follows another may come after the operation, in seconds: a chain of windows ends here.
    public static let longestChain: Double = 6.0

    public enum Trigger: String, Codable, Sendable {
        /// The app made the window.
        case created
        /// The app's focus moved to the window (it may have existed already, such as a settings window shown again).
        case focused
    }

    public enum OperationKind: String, Codable, Sendable {
        /// A mouse button press.
        case click
        /// A key, typed text, a menu item or an element action.
        case key
    }

    public enum Decision: String, Codable, Sendable {
        case none
        /// A child stream of the window the operation went to (or, for a dialog reaching outside, of the window that saw it).
        case child
        /// The client is told to open the window as a window of its own.
        case independent
    }

    public struct Candidate: Codable, Equatable, Sendable {
        public var trigger: Trigger
        /// A top-level window, not a sheet.
        public var isWindowRole: Bool
        /// A dialog, panel, settings or about window (`WindowCatalog.isChildWindow` on the Mac); false for a document window.
        public var isChildKind: Bool
        /// Reaches outside the window it would belong to (`ChildDialogRule.reachesOutside`).
        public var reachesOutside: Bool
        /// At the place of a streamed window of the same app: a native tab.
        public var isTab: Bool
        /// The app's focused window when the server looked it up. A focus event's window had the focus at the event
        /// whatever this says: two quick ⌘N give the first window's focus to the second before the first is looked up.
        public var isFocused: Bool
        /// Seconds from this client's latest operation on the app to the event; nil when the latest operation on the app is
        /// not this client's or there is none.
        public var sinceOperation: Double?
        public var operationKind: OperationKind?
        /// The client stopped viewing this window and has not opened it again.
        public var isDeclined: Bool
        /// Seconds from the latest earlier window of the same operation that came in time (`WindowChain.note`); nil when
        /// there is none.
        public var sincePreviousWindow: Double?

        public init(trigger: Trigger, isWindowRole: Bool, isChildKind: Bool, reachesOutside: Bool, isTab: Bool, isFocused: Bool,
                    sinceOperation: Double?, operationKind: OperationKind?, isDeclined: Bool,
                    sincePreviousWindow: Double? = nil) {
            self.trigger = trigger
            self.isWindowRole = isWindowRole
            self.isChildKind = isChildKind
            self.reachesOutside = reachesOutside
            self.isTab = isTab
            self.isFocused = isFocused
            self.sinceOperation = sinceOperation
            self.operationKind = operationKind
            self.isDeclined = isDeclined
            self.sincePreviousWindow = sincePreviousWindow
        }
    }

    public static func decide(_ candidate: Candidate) -> Decision {
        if candidate.trigger == .created, candidate.isChildKind, candidate.reachesOutside { return .child }
        guard isUserOpened(candidate) else { return .none }
        return candidate.isChildKind ? .child : .independent
    }

    /// The window came from this client's operation: focused just after it (its focus event, or the app's focus when it
    /// was made), not a tab or a sheet, and not a window the client stopped viewing that was only clicked (a key or a
    /// menu item brings such a window back on purpose).
    public static func isUserOpened(_ candidate: Candidate) -> Bool {
        guard candidate.isWindowRole, !candidate.isTab, hadFocus(candidate), let since = candidate.sinceOperation,
              isInOperationTime(sinceOperation: since, sincePreviousWindow: candidate.sincePreviousWindow) else { return false }
        return !(candidate.isDeclined && candidate.operationKind == .click)
    }

    /// A focus event is the window taking the focus, also when the focus has moved on by the time the server looks the
    /// window up (the first of two quick ⌘N windows); a window made without the focus came up behind others.
    public static func hadFocus(_ candidate: Candidate) -> Bool {
        candidate.trigger == .focused || candidate.isFocused
    }

    /// Whether a window event `sinceOperation` after the operation comes in its time: within `operationWindow` of it, or
    /// within `followingWindow` of an earlier window of the operation that did, up to `longestChain`.
    public static func isInOperationTime(sinceOperation: Double, sincePreviousWindow: Double?) -> Bool {
        guard sinceOperation >= 0 else { return false }
        if sinceOperation <= operationWindow { return true }
        guard sinceOperation <= longestChain, let gap = sincePreviousWindow else { return false }
        return gap >= 0 && gap <= followingWindow
    }

    /// The window events of a session's recent operations that came in time (A-64): each window that comes in time,
    /// opened or not, lets the next one follow it. A server
    /// notes every window event of an operation as it comes, before looking the window up, so that the order is the
    /// order of the events.
    public struct WindowChain: Sendable {
        /// How many operations are remembered.
        static let kept = 8
        /// Operation generation → seconds from the operation to its latest window event that came in time.
        private var latest: [UInt64: Double] = [:]

        public init() {}

        /// A window event came `sinceOperation` after the operation `generation`. Returns the seconds from the latest
        /// earlier event of the operation that came in time (0 for one out of order; nil when there is none), and
        /// remembers this one when it comes in time.
        public mutating func note(generation: UInt64, sinceOperation: Double) -> Double? {
            let previous = latest[generation]
            let gap = previous.map { max(0, sinceOperation - $0) }
            if UserOpenedWindowRule.isInOperationTime(sinceOperation: sinceOperation, sincePreviousWindow: gap) {
                latest[generation] = max(previous ?? sinceOperation, sinceOperation)
                if latest.count > Self.kept, let oldest = latest.keys.min() { latest[oldest] = nil }
            }
            return gap
        }
    }

    /// The operation an input event is, if any: presses only. Moves, drags, releases, scrolling and modifier changes are
    /// not, as a pointer passing over a window or a held modifier must not open what another client brought up.
    public static func operationKind(of event: InputEvent) -> OperationKind? {
        switch event {
        case .mouseDown: .click
        case .key(_, let isDown, let isRepeat, _): isDown && !isRepeat ? .key : nil
        case .text: .key
        case .mouseMove, .mouseUp, .mouseDrag, .scroll, .flagsChanged: nil
        }
    }
}
