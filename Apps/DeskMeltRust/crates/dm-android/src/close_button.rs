//! The close button's decision for Kotlin (P-window-close-action, `dm_client_core::window_close_action`).
use dm_client_core::settings::CloseButtonAction;
use dm_client_core::window_close_action;

/// Whether a window's close button closes the remote window (true) or only stops viewing it. `closes_remote_window` is
/// the Close Button setting, `reachable` false while the window is reconnecting or locked, `forced` a touch and hold or
/// "Close on Remote".
#[uniffi::export]
pub fn close_button_closes_remote(closes_remote_window: bool, reachable: bool, forced: bool) -> bool {
    let requested = if closes_remote_window { CloseButtonAction::CloseRemote } else { CloseButtonAction::StopViewing };
    window_close_action::resolve(requested, reachable, forced) == CloseButtonAction::CloseRemote
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_forced_and_unreachable_windows() {
        assert!(!close_button_closes_remote(false, true, false));
        assert!(close_button_closes_remote(true, true, false));
        assert!(close_button_closes_remote(false, true, true));
        assert!(!close_button_closes_remote(true, false, true));
    }
}
