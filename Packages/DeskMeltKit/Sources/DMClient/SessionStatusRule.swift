import DMProtocol
import Foundation

/// Whether administrator windows and User Account Control prompts of a Windows server take this connection's input (W-136).
public enum ElevatedInput: Sendable, Equatable {
    /// The PC does not allow it.
    case unavailable
    /// The PC allows it, and this connection's user has not agreed.
    case needsConsent
    case allowed

    public init(state: RemoteSessionState?, hasConsent: Bool) {
        guard state?.isElevatedInputAllowed == true else {
            self = .unavailable
            return
        }
        self = hasConsent ? .allowed : .needsConsent
    }
}

// parity: P-session-status
/// The status a window of a connection shows for the server's session state (`Tests/Fixtures/client/session-status.json`,
/// the same rule as `dm-client-core/src/session_status.rs`).
public enum SessionStatusRule {
    /// No input reaches the server's apps while its session is locked or not on the display. While Windows shows a secure
    /// desktop (a User Account Control prompt, W-104), the prompt can be answered only at the PC, unless the PC lets clients
    /// do it (W-136): then every window asks for the user's consent first (`hasConsent`), and with it the prompt is answered
    /// on the entire screen, which shows it. A system dialog that no
    /// window shows (M-21) is announced over every window but the entire screen it is on, which shows it (an entire screen
    /// of another display does not, P3-3). A Mac server's lock is not shown over an entire screen while the locked session
    /// is on the console (M-20): the lock screen is on it, and clicks and keys reach it.
    /// - Parameter displayWindowID: The entire screen the window shows (its window ID), nil for a window.
    public static func status(state: RemoteSessionState?, supportsUnlock: Bool, displayWindowID: UInt32?,
                              hasConsent: Bool) -> WindowStatus? {
        guard let state else { return nil }
        let isDisplay = displayWindowID != nil
        if !state.acceptsInput {
            guard state.isScreenLocked else { return .sessionInactive }
            if isDisplay && supportsUnlock && state.isOnConsole { return nil }
            return supportsUnlock ? .locked : .lockedAtServer
        }
        if state.isSecureDesktopActive == true {
            return switch ElevatedInput(state: state, hasConsent: hasConsent) {
            case .unavailable: .secureDesktopAtServer
            case .needsConsent: .elevatedPromptConsent
            case .allowed: isDisplay ? nil : .elevatedPromptOnDisplay
            }
        }
        guard let dialog = state.systemDialog, dialog.displayWindowID != displayWindowID else { return nil }
        return .systemDialog
    }

    /// The entire screen the button of a window's status opens, or nil for no such button: the screen with the system
    /// dialog (M-21), or the main display while the locked session is on the console and the server offers that display
    /// (M-20; the lock screen's password field is on the main display), or while a prompt waits there for an answer (W-136).
    public static func displayToOpen(status: WindowStatus?, state: RemoteSessionState?, offeredWindowIDs: Set<UInt32>) -> UInt32? {
        guard let state else { return nil }
        switch status {
        case .systemDialog:
            return state.systemDialog?.displayWindowID
        case .locked:
            let main = WindowInfo.displayWindowID(index: 0)
            return state.isScreenLocked && state.isOnConsole && offeredWindowIDs.contains(main) ? main : nil
        case .elevatedPromptOnDisplay:
            let main = WindowInfo.displayWindowID(index: 0)
            return offeredWindowIDs.contains(main) ? main : nil
        default:
            return nil
        }
    }
}
