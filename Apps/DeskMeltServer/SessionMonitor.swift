import Carbon.HIToolbox
import CoreGraphics
import DMProtocol
import Foundation

/// Tells clients when this Mac's screen locks or unlocks. While it is locked the video keeps coming (apps still draw),
/// but injected keys and clicks reach the lock screen instead of apps.
@MainActor
final class SessionMonitor {
    static let shared = SessionMonitor()
    private static let pollInterval: TimeInterval = 1

    private(set) var state: RemoteSessionState
    private var timer: Timer?
    /// Reads the state; the argument says whether clients are connected (only they are told about a system dialog).
    private let readState: (_ hasClients: Bool) -> RemoteSessionState

    init(readState: @escaping (_ hasClients: Bool) -> RemoteSessionState = { SessionMonitor.current(includesSystemDialog: $0) }) {
        self.readState = readState
        state = readState(false)
    }

    /// Reconciles every connected client's snapshot, even if its hello sampled a change between polls.
    /// `onChange` only updates the local menu when the state changes.
    func start(hasClients: @escaping @MainActor () -> Bool, send: @escaping @MainActor (RemoteSessionState) -> Void,
               onChange: @escaping @MainActor (RemoteSessionState) -> Void) {
        stop()
        onChange(state)
        let timer = Timer(timeInterval: Self.pollInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.refresh(hasClients: hasClients(), send: send, onChange: onChange)
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func stop() {
        timer?.invalidate()
        timer = nil
    }

    func refresh(hasClients: Bool, send: (RemoteSessionState) -> Void, onChange: (RemoteSessionState) -> Void) {
        let current = readState(hasClients)
        if current != state {
            state = current
            onChange(current)
        }
        if hasClients { send(current) }
    }

    /// `CGSSessionScreenIsLocked` is not a public constant but is present in the session dictionary
    /// (checked on macOS 26 with `ioreg -n Root -d1`). A system dialog that no window shows (M-21) rides on the same poll;
    /// it is looked for only when asked (callers that decide about input leave it out: it does not hold input back) and on
    /// an unlocked console session, since a lock or another session shows first (P-session-status, review P3).
    nonisolated static func current(includesSystemDialog: Bool = true) -> RemoteSessionState {
        let info = CGSessionCopyCurrentDictionary() as? [String: Any]
        let isScreenLocked = info?["CGSSessionScreenIsLocked"] as? Bool ?? false
        let isOnConsole = info?[kCGSessionOnConsoleKey as String] as? Bool ?? true
        let looksForDialog = includesSystemDialog && !isScreenLocked && isOnConsole
        return RemoteSessionState(isScreenLocked: isScreenLocked, isOnConsole: isOnConsole,
                                  isSecureInputActive: IsSecureEventInputEnabled(),
                                  systemDialog: looksForDialog ? SystemDialogDetector.current() : nil)
    }
}
