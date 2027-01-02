import CoreGraphics

// parity: P-control-follow
/// "Headless Mode" (G-118) on the client that has the keyboard, the trackpad and the game pad: which remote window its input
/// goes to, and which streams are opened and closed for that. The Rust side is `dm_client_core::control_follow`; both are
/// checked against `Tests/Fixtures/stage/control-follow.json`.
///
/// Automatic is the window another client shows, as the server tells it (`controlTarget`), or an entire screen while no
/// client shows any. Streams that were open before the mode stay open; those it opened go when it works on another one.
public struct ControlFollow: Equatable, Sendable {
    /// What the user chose. An entire screen is a window as well (`WindowInfo.isDisplay`).
    public enum Choice: Equatable, Sendable {
        case automatic
        case window(UInt32)
    }

    public enum Action: Equatable, Sendable {
        /// Ask the server for the window's stream.
        case open(UInt32)
        /// The window has a stream: input goes there from now on.
        case show(UInt32)
        /// End the stream; the remote window stays.
        case close(UInt32)
    }

    public private(set) var choice = Choice.automatic
    /// The window another client shows; nil while none does.
    public private(set) var target: UInt32?
    /// The window input goes to.
    public private(set) var shown: UInt32?
    private var open: [UInt32]
    /// The streams opened for the mode.
    private var owned: [UInt32] = []
    /// The windows whose streams were asked for and are on the way, the oldest first.
    private var requested: [UInt32] = []
    /// Windows that could not be opened, or closed, since the target or the choice last changed.
    private var refused: [UInt32] = []
    private var displays: [UInt32] = []
    private var frontmost: UInt32?
    private var hasList = false
    /// The server tells the target.
    private var followsOthers: Bool
    /// It has not yet: nothing is opened until then.
    private var isWaiting: Bool

    /// `open` are the windows that have a stream, `shown` the one on the stage. `followsOthers`: the server tells the target
    /// (`HelloAck.supportsControlsOnly`).
    public init(open: [UInt32], shown: UInt32?, followsOthers: Bool) {
        self.open = open
        self.shown = shown
        self.followsOthers = followsOthers
        isWaiting = followsOthers
    }

    /// The window input should go to; nil while that is not known.
    private var wanted: UInt32? {
        if case .window(let id) = choice, !refused.contains(id) { return id }
        if isWaiting || !hasList { return nil }
        if let target, !refused.contains(target) { return target }
        return displays.first { !refused.contains($0) } ?? frontmost.flatMap { refused.contains($0) ? nil : $0 }
    }

    private mutating func settle() -> [Action] {
        guard let wanted else { return [] }
        guard open.contains(wanted) else {
            guard !requested.contains(wanted) else { return [] }
            requested.append(wanted)
            return [.open(wanted)]
        }
        var actions: [Action] = []
        if shown != wanted {
            shown = wanted
            actions.append(.show(wanted))
        }
        let done = owned.filter { $0 != wanted }
        owned.removeAll { $0 != wanted }
        open.removeAll(where: done.contains)
        return actions + done.map(Action.close)
    }

    /// The server's windows: its entire screens, the main one first, and the window in front.
    public mutating func listed(displays: [UInt32], frontmost: UInt32?) -> [Action] {
        self.displays = displays
        self.frontmost = frontmost
        hasList = true
        return settle()
    }

    /// The server tells which window another client shows.
    public mutating func told(target: UInt32?) -> [Action] {
        self.target = target
        isWaiting = false
        refused.removeAll()
        return settle()
    }

    public mutating func choose(_ choice: Choice) -> [Action] {
        self.choice = choice
        refused.removeAll()
        return settle()
    }

    /// A window's stream has started, and the window is on the stage now.
    public mutating func opened(_ window: UInt32) -> [Action] {
        requested.removeAll { $0 == window }
        if !open.contains(window) {
            open.append(window)
            owned.append(window)
        }
        shown = window
        return settle()
    }

    /// The server sent an error: `window` is the one it could not open, nil when it does not say. A server that tells the target
    /// always says it, so its other errors are about something else; an older one answers in the order it was asked.
    public mutating func failed(_ window: UInt32?) -> [Action] {
        guard let lost = window ?? (followsOthers ? nil : requested.first), requested.contains(lost) else { return [] }
        requested.removeAll { $0 == lost }
        return lose(lost)
    }

    /// A window's stream ended: the window closed, or it did not come back after a reconnect.
    public mutating func ended(_ window: UInt32) -> [Action] {
        guard open.contains(window) else { return [] }
        open.removeAll { $0 == window }
        owned.removeAll { $0 == window }
        if shown == window { shown = nil }
        return lose(window)
    }

    private mutating func lose(_ window: UInt32) -> [Action] {
        if choice == .window(window) { choice = .automatic }
        refused.append(window)
        return settle()
    }

    /// The stream shows another window now (a native tab took the place of the one before).
    public mutating func renamed(_ old: UInt32, to new: UInt32) {
        func rename(_ list: inout [UInt32]) { list = list.map { $0 == old ? new : $0 } }
        rename(&open)
        rename(&owned)
        if shown == old { shown = new }
        if choice == .window(old) { choice = .window(new) }
        if target == old { target = new }
    }

    /// The user's own operation brought up a window, and no other client shows the one it was made in: a chosen window gives
    /// way to it, since the keys go there now. On an entire screen the new window is in what is worked on already.
    public mutating func openedByInput(_ window: UInt32) -> [Action] {
        guard case .window(let id) = choice, !displays.contains(id) else { return [] }
        return choose(.window(window))
    }

    /// The connection was lost; its windows wait for their streams.
    public mutating func disconnected() {
        requested.removeAll()
        hasList = false
    }

    /// The connection is back. `keepsWindows` is false when the server was restarted, which closes every window.
    public mutating func connected(followsOthers: Bool, keepsWindows: Bool) {
        self.followsOthers = followsOthers
        isWaiting = followsOthers
        target = nil
        refused.removeAll()
        guard !keepsWindows else { return }
        open.removeAll()
        owned.removeAll()
        shown = nil
        if case .window(let id) = choice, !displays.contains(id) { choice = .automatic }
    }

    /// The mode ends: the streams opened for it go.
    public mutating func finish() -> [Action] {
        defer { owned.removeAll() }
        return owned.map(Action.close)
    }

    /// How far the pointer goes for a slow finger, and a scroll for two: there is no picture here whose scale it could follow, and
    /// that of the small screen of a phone would make it too fast to aim with.
    public static let remotePointsPerFingerPoint = 2.0

    /// The other entire screens as shares of the one the pointer is on (outside 0…1): it goes on to them, as a mouse does.
    public static func neighbors(of display: CGRect, among displays: [CGRect]) -> [CGRect] {
        guard display.width > 0, display.height > 0 else { return [] }
        return displays.filter { $0 != display && $0.width > 0 && $0.height > 0 }.map {
            CGRect(x: ($0.minX - display.minX) / display.width, y: ($0.minY - display.minY) / display.height,
                   width: $0.width / display.width, height: $0.height / display.height)
        }
    }
}
