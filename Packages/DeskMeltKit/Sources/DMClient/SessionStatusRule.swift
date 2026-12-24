import DMProtocol
import Foundation

// parity: P-session-status
/// The status a window of a connection shows for the server's session state (`Tests/Fixtures/client/session-status.json`,
/// the same rule as `dm-client-core/src/session_status.rs`).
public enum SessionStatusRule {
    /// No input reaches the server's apps while its session is locked or not on the display; while Windows shows a secure
    /// desktop (a User Account Control prompt, W-104), the prompt can be answered only at the PC. A system dialog that no
    /// window shows (M-21) is announced over every window but the entire screen it is on, which shows it (an entire screen
    /// of another display does not, P3-3). A Mac server's lock is not shown over an entire screen while the locked session
    /// is on the console (M-20): the lock screen is on it, and clicks and keys reach it.
    /// - Parameter displayWindowID: The entire screen the window shows (its window ID), nil for a window.
    public static func status(state: RemoteSessionState?, supportsUnlock: Bool, displayWindowID: UInt32?) -> WindowStatus? {
        guard let state else { return nil }
        let isDisplay = displayWindowID != nil
        if !state.acceptsInput {
            guard state.isScreenLocked else { return .sessionInactive }
            if isDisplay && supportsUnlock && state.isOnConsole { return nil }
            return supportsUnlock ? .locked : .lockedAtServer
        }
        if state.isSecureDesktopActive == true { return .secureDesktopAtServer }
        guard let dialog = state.systemDialog, dialog.displayWindowID != displayWindowID else { return nil }
        return .systemDialog
    }

    /// The entire screen the button of a window's status opens, or nil for no such button: the screen with the system
    /// dialog (M-21), or the main display while the locked session is on the console and the server offers that display
    /// (M-20; the lock screen's password field is on the main display).
    public static func displayToOpen(status: WindowStatus?, state: RemoteSessionState?, offeredWindowIDs: Set<UInt32>) -> UInt32? {
        guard let state else { return nil }
        switch status {
        case .systemDialog:
            return state.systemDialog?.displayWindowID
        case .locked:
            let main = WindowInfo.displayWindowID(index: 0)
            return state.isScreenLocked && state.isOnConsole && offeredWindowIDs.contains(main) ? main : nil
        default:
            return nil
        }
    }
}
