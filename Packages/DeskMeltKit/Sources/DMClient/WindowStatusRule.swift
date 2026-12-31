import Foundation

// parity: P-window-status
/// The status shown over one remote window (`Tests/Fixtures/client/window-status.json`, the same rule as
/// `dm-client-core/src/window_status.rs`).
public enum WindowStatusRule {
    /// The connection's status (reconnecting, locked, another session) comes first: no input reaches any window then.
    /// Otherwise a window the server cannot send input to (`WindowInfo.isInputBlocked`, W-45) says so until the user
    /// dismisses the message. Where the PC lets clients control such windows (W-136), the message asks for the user's
    /// consent instead, and with it there is none. The OK of the one message says nothing about the other.
    public static func status(connection: WindowStatus?, isInputBlocked: Bool, isNoticeDismissed: Bool, isConsentPostponed: Bool,
                              elevated: ElevatedInput) -> WindowStatus? {
        if let connection { return connection }
        guard isInputBlocked else { return nil }
        return switch elevated {
        case .unavailable: isNoticeDismissed ? nil : .inputBlocked
        case .needsConsent: isConsentPostponed ? nil : .elevatedWindowConsent
        case .allowed: nil
        }
    }
}
