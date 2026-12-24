// parity: P-window-close-action
/// What a window's close button does on every client: the Close Button setting, except that a forced close (the Option
/// key on the Mac, Alt on Windows, touch and hold on the iPad and Android, "Close on Remote" in a menu) always closes the
/// remote window, and a window that cannot be reached now (reconnecting, locked) only stops being viewed. The Rust clients
/// have the same rule (`dm-client-core/src/window_close_action.rs`); both pass `Tests/Fixtures/client/window-close-action.json`.
public enum WindowCloseAction {
    public static func resolve(requested: CloseButtonAction, isReachable: Bool, isForced: Bool) -> CloseButtonAction {
        guard isReachable else { return .stopViewing }
        return isForced ? .closeRemote : requested
    }
}
