import CoreGraphics

/// What the pointer's place on the server means to a client (G-118).
public enum PointerRole: String, Codable, Sendable {
    /// Nothing: the client moves the pointer itself, or nobody works the server from elsewhere.
    case none
    /// It draws the pointer in its picture: a controls-only client moved it last.
    case display
    /// It works the server without a picture: its own idea of the place follows the real one.
    case controller
}

/// "Controls Only" (G-118): one client works the server without a picture while another one shows it. What the server
/// keeps about its connections for that, and what follows from it. The Windows server has the same rule
/// (`dm_core::control_target`).
///
/// A client that shows a window says so with `focusWindow`; the MCP helper never does, so it is never taken for one.
// parity: P-control-target
public struct ControlTarget<Session: Hashable & Sendable>: Sendable {
    /// A top-level stream of a client and the window (or display) it shows.
    public struct Viewed: Equatable, Sendable {
        public var session: Session
        public var streamID: UInt32
        public var windowID: UInt32
    }

    private struct Entry: Sendable {
        var viewed: Viewed
        var isActive: Bool
    }

    /// How long no client has to show a window before that is told, in seconds: one that goes from a window to another, or to a
    /// child of it, says that it left the one before it says what it shows.
    public static var goneTime: Double { 0.2 }

    /// The streams clients chose with `focusWindow`, the latest one last.
    private var chosen: [Entry] = []
    private var controllers: Set<Session> = []
    private var lastPointer: Session?

    public init() {}

    /// The client brought the stream's window to its front (`focusWindow`).
    public mutating func choose(session: Session, streamID: UInt32, windowID: UInt32, isActive: Bool) {
        chosen.removeAll { $0.viewed.session == session && $0.viewed.streamID == streamID }
        chosen.append(Entry(viewed: Viewed(session: session, streamID: streamID, windowID: windowID), isActive: isActive))
    }

    /// The client watches the stream, or no longer does (`setStreamActivity`). A window counts as watched while one of its children
    /// is: a client may show a settings window instead of it.
    public mutating func setActive(session: Session, streamID: UInt32, isActive: Bool) {
        for index in chosen.indices where chosen[index].viewed.session == session && chosen[index].viewed.streamID == streamID {
            chosen[index].isActive = isActive
        }
    }

    /// The stream shows another window now (a native tab took the place of the one before).
    public mutating func follow(session: Session, streamID: UInt32, windowID: UInt32) {
        for index in chosen.indices where chosen[index].viewed.session == session && chosen[index].viewed.streamID == streamID {
            chosen[index].viewed.windowID = windowID
        }
    }

    public mutating func endStream(session: Session, streamID: UInt32) {
        chosen.removeAll { $0.viewed.session == session && $0.viewed.streamID == streamID }
    }

    public mutating func setControlsOnly(session: Session, isEnabled: Bool) {
        if isEnabled { controllers.insert(session) } else { controllers.remove(session) }
    }

    public mutating func endSession(_ session: Session) {
        chosen.removeAll { $0.viewed.session == session }
        controllers.remove(session)
        if lastPointer == session { lastPointer = nil }
    }

    /// The client moved the pointer, pressed a button or turned the wheel.
    public mutating func notePointer(session: Session) {
        lastPointer = session
    }

    public func isControlsOnly(_ session: Session) -> Bool {
        controllers.contains(session)
    }

    /// What controls-only clients work on: the window chosen last on a client that shows one and is watched. Nil when no
    /// client shows any.
    public var target: Viewed? {
        chosen.last { $0.isActive && !controllers.contains($0.viewed.session) }?.viewed
    }

    /// Whose operation an input of `session` on the window counts as: what it brings up opens on the client that shows the
    /// window. Nil for the client itself (it shows its windows itself, or nobody else shows this one).
    public func operatedView(session: Session, windowID: UInt32) -> Viewed? {
        guard controllers.contains(session) else { return nil }
        return chosen.last { $0.isActive && $0.viewed.windowID == windowID && !controllers.contains($0.viewed.session) }?.viewed
    }

    public func pointerRole(of session: Session) -> PointerRole {
        if controllers.contains(session) { return .controller }
        return lastPointer.map(controllers.contains) == true ? .display : .none
    }
}

/// Where the server's pointer is in the streams of one client (`remotePointer`), told only when that changes. The Windows
/// server has the same rule (`dm_core::control_target::PointerReport`).
// parity: P-control-target
public struct PointerReport: Sendable {
    /// A stream the client watches and its place on the server's desktop.
    public struct Place: Equatable, Sendable {
        public var streamID: UInt32
        public var frame: CGRect
        /// A dialog of another stream, drawn over it.
        public var isDialog: Bool

        public init(streamID: UInt32, frame: CGRect, isDialog: Bool) {
            self.streamID = streamID
            self.frame = frame
            self.isDialog = isDialog
        }
    }

    public struct Message: Equatable, Sendable {
        public var streamID: UInt32
        /// Nil takes the pointer away from the stream's picture.
        public var position: NormalizedPoint?

        public init(streamID: UInt32, position: NormalizedPoint?) {
            self.streamID = streamID
            self.position = position
        }
    }

    /// How long after its own input a controls-only client's pointer is left alone, in seconds: what it sent has not all
    /// arrived yet, and a place told now would pull its pointer back.
    public static let ownInputTime = 0.15
    /// A place within this many points of the one the client knows is the same.
    public static let tolerance = 1.5

    private var last: Message?

    public init() {}

    /// The controls-only client moved the pointer to `position` itself: it knows that place.
    public mutating func noteOwnMove(streamID: UInt32, position: NormalizedPoint) {
        last = Message(streamID: streamID, position: position)
    }

    /// The messages for the pointer at `location`. `preferred` is the stream the client uses: for a controls-only client the
    /// only one asked about, also with the pointer outside it (it then is outside 0…1). `sinceOwnInput` is nil when the
    /// client has not moved the pointer.
    public mutating func messages(role: PointerRole, location: CGPoint, places: [Place],
                                  preferred: UInt32?, sinceOwnInput: Double?) -> [Message] {
        let place: Place?
        switch role {
        case .none:
            place = nil
        case .display:
            let here = places.filter { Self.contains($0.frame, location) }
            place = here.first(where: \.isDialog) ?? here.first { $0.streamID == preferred } ?? here.first
        case .controller:
            if let sinceOwnInput, sinceOwnInput < Self.ownInputTime { return [] }
            guard let used = places.first(where: { $0.streamID == preferred }) else { return [] }
            place = used
        }
        guard let place, place.frame.width > 0, place.frame.height > 0 else {
            guard let shown = last, shown.position != nil else { return [] }
            last = nil
            return [Message(streamID: shown.streamID, position: nil)]
        }
        let position = NormalizedPoint(x: (location.x - place.frame.minX) / place.frame.width,
                                       y: (location.y - place.frame.minY) / place.frame.height)
        var messages: [Message] = []
        if let shown = last, let known = shown.position {
            if shown.streamID == place.streamID {
                if role == .controller {
                    let isSame = abs(known.x - position.x) * place.frame.width <= Self.tolerance
                        && abs(known.y - position.y) * place.frame.height <= Self.tolerance
                    if isSame { return [] }
                } else if known == position {
                    return []
                }
            } else if role == .display {
                messages.append(Message(streamID: shown.streamID, position: nil))
            }
        }
        let message = Message(streamID: place.streamID, position: position)
        last = message
        messages.append(message)
        return messages
    }

    /// The client's stream ended: nothing is taken away from it any more.
    public mutating func endStream(_ streamID: UInt32) {
        if last?.streamID == streamID { last = nil }
    }

    /// Forgets what was told: the next place is told in any case.
    public mutating func reset() {
        last = nil
    }

    private static func contains(_ frame: CGRect, _ point: CGPoint) -> Bool {
        point.x >= frame.minX && point.x < frame.maxX && point.y >= frame.minY && point.y < frame.maxY
    }
}
