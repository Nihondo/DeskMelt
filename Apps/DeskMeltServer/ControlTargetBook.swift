import DMInput
import DMProtocol
import Foundation
import Synchronization

/// What the server's connections tell each other for "Headless Mode" (G-118, `ControlTarget`): which window a client shows
/// (what a client without a picture works on) and who moved the pointer last. Any thread.
final class ControlTargetBook: Sendable {
    static let shared = ControlTargetBook()

    private struct Key: Hashable {
        var session: UUID
        var streamID: UInt32
    }

    private struct State {
        var rule = ControlTarget<UUID>()
        /// The windows of the streams chosen, as they were last told.
        var windows: [Key: WindowInfo] = [:]
        var listeners: [UUID: @Sendable () -> Void] = [:]

        var news: News {
            let target = rule.target
            return News(window: target.flatMap { windows[Key(session: $0.session, streamID: $0.streamID)] },
                        roles: listeners.keys.reduce(into: [:]) { $0[$1] = rule.pointerRole(of: $1) })
        }
    }

    /// What the connections are told about.
    private struct News: Equatable {
        var window: WindowInfo?
        var roles: [UUID: PointerRole]
    }

    private let state = Mutex(State())

    /// `onChange` is called (on any thread, outside the lock) whenever the target or a client's pointer role changed.
    func join(_ session: UUID, onChange: @escaping @Sendable () -> Void) {
        state.withLock { $0.listeners[session] = onChange }
    }

    func leave(_ session: UUID) {
        change { state in
            state.listeners[session] = nil
            state.rule.endSession(session)
            state.windows = state.windows.filter { $0.key.session != session }
        }
    }

    /// The client brought its window for the stream to the front.
    func choose(session: UUID, streamID: UInt32, window: WindowInfo, isActive: Bool) {
        change { state in
            state.rule.choose(session: session, streamID: streamID, windowID: window.windowID, isActive: isActive)
            state.windows[Key(session: session, streamID: streamID)] = window
        }
    }

    func setActive(session: UUID, streamID: UInt32, isActive: Bool) {
        change { $0.rule.setActive(session: session, streamID: streamID, isActive: isActive) }
    }

    /// The stream shows another window now (a native tab was switched).
    func follow(session: UUID, streamID: UInt32, window: WindowInfo) {
        change { state in
            let key = Key(session: session, streamID: streamID)
            guard state.windows[key] != nil else { return }
            state.windows[key] = window
            state.rule.follow(session: session, streamID: streamID, windowID: window.windowID)
        }
    }

    func endStream(session: UUID, streamID: UInt32) {
        change { state in
            state.rule.endStream(session: session, streamID: streamID)
            state.windows[Key(session: session, streamID: streamID)] = nil
        }
    }

    func setControlsOnly(session: UUID, isEnabled: Bool) {
        change { $0.rule.setControlsOnly(session: session, isEnabled: isEnabled) }
    }

    func notePointer(session: UUID) {
        change { $0.rule.notePointer(session: session) }
    }

    /// The window controls-only clients work on: the one another client shows.
    var targetWindow: WindowInfo? {
        state.withLock { $0.news.window }
    }

    func pointerRole(of session: UUID) -> PointerRole {
        state.withLock { $0.rule.pointerRole(of: session) }
    }

    func operatedView(session: UUID, windowID: UInt32) -> ControlTarget<UUID>.Viewed? {
        state.withLock { $0.rule.operatedView(session: session, windowID: windowID) }
    }

    private func change(_ body: (inout State) -> Void) {
        let listeners: [@Sendable () -> Void] = state.withLock { state in
            let before = state.news
            body(&state)
            return state.news == before ? [] : Array(state.listeners.values)
        }
        listeners.forEach { $0() }
    }
}
