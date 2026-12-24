//! Whether a Windows server's injected input reaches a window (W-45).
//!
//! Windows drops `SendInput` aimed at a process with a higher integrity level without an error (UIPI): a server that
//! does not run as administrator cannot type into or click an elevated window, although it can show and raise it.

/// True when the server cannot send the window input: one of its processes (the window's own and, for a UWP frame,
/// the app inside it) runs as administrator and the server does not. A process whose elevation could not be read
/// (`None`) is not reported, so that the client never warns without cause.
pub fn is_blocked(server_elevated: bool, window_processes_elevated: &[Option<bool>]) -> bool {
    !server_elevated && window_processes_elevated.contains(&Some(true))
}

#[cfg(test)]
mod tests {
    use super::is_blocked;

    #[test]
    fn an_elevated_window_is_blocked_for_a_server_that_is_not() {
        assert!(is_blocked(false, &[Some(true)]));
        assert!(is_blocked(false, &[Some(false), Some(true)]));
    }

    #[test]
    fn an_elevated_server_reaches_every_window() {
        assert!(!is_blocked(true, &[Some(true)]));
    }

    #[test]
    fn ordinary_and_unreadable_processes_are_not_reported() {
        assert!(!is_blocked(false, &[Some(false)]));
        assert!(!is_blocked(false, &[None]));
        assert!(!is_blocked(false, &[]));
    }
}
