import Foundation

// parity: P-window-status
/// The status shown over one remote window (`Tests/Fixtures/client/window-status.json`, the same rule as
/// `dm-client-core/src/window_status.rs`).
public enum WindowStatusRule {
    /// The connection's status (reconnecting, locked, another session) comes first: no input reaches any window then.
    /// Otherwise a window the server cannot send input to (`WindowInfo.isInputBlocked`, W-45) says so until the user
    /// dismisses the message. Where the PC lets clients control such windows (W-136), the message asks for the user's
    /// consent instead, and with it there is none.
    public static func status(connection: WindowStatus?, isInputBlocked: Bool, isDismissed: Bool,
                              elevated: ElevatedInput) -> WindowStatus? {
        if let connection { return connection }
        guard isInputBlocked, !isDismissed else { return nil }
        return switch elevated {
        case .unavailable: .inputBlocked
        case .needsConsent: .elevatedWindowConsent
        case .allowed: nil
        }
    }
}
