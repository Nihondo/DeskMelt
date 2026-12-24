//! `DMProtocol/UserOpenedWindowRule.swift` (G-99 / G-100): whether a server opens a new or newly focused window of a
//! streamed app for a client — as a dialog of the streamed window (a child stream) or as a window of its own
//! (`WindowOpenedByInput`).
//!
//! Two ways lead to a window:
//! - a dialog that reaches outside the window it belongs to, created at any time, opens for every client watching that
//!   window: the window's picture cannot show it;
//! - a window the client's own operation brought up (a click, a key, a menu item, an element action within
//!   [`OPERATION_WINDOW`] seconds before the window was created or focused) opens for that client only: a dialog as a
//!   child even inside the window, a document window as a window of its own. Native tabs and sheets do not.
//!   A window that comes within [`FOLLOWING_WINDOW`] of an earlier window of the same operation that came in time counts
//!   too ([`WindowChain`]), up to [`LONGEST_CHAIN`] after the operation.

use std::collections::HashMap;

use dm_protocol::InputEvent;
use serde::{Deserialize, Serialize};

/// How long after an operation a window that appears still counts as its result, in seconds. Finder on an Intel Mac
/// brought up a ⌘N window 2.01–2.04 s after the Windows client's key (2026-12-17), so 2 s missed it.
pub const OPERATION_WINDOW: f64 = 3.0;

/// How soon after an earlier window of the same operation that came in time a further window still counts as its
/// result, in seconds. Finder on an Intel Mac brought up two ⌘N windows 2.68 s and 3.27 s after the keys (2026-12-17,
/// A-64): the second one missed [`OPERATION_WINDOW`].
pub const FOLLOWING_WINDOW: f64 = 1.0;

/// The latest a window that follows another may come after the operation, in seconds: a chain of windows ends here.
pub const LONGEST_CHAIN: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    /// The app made the window.
    Created,
    /// The app's focus moved to the window (it may have existed already).
    Focused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    /// A mouse button press.
    Click,
    /// A key, typed text, a menu item or an element action.
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    None,
    /// A child stream of the window the operation went to (or, for a dialog reaching outside, of the window that saw it).
    Child,
    /// The client is told to open the window as a window of its own.
    Independent,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub trigger: Trigger,
    /// A top-level window, not a sheet or a part of another window.
    pub is_window_role: bool,
    /// A dialog, panel, settings or about window; false for a document window.
    pub is_child_kind: bool,
    /// Reaches outside the window it would belong to (`child_dialog::reaches_outside`).
    pub reaches_outside: bool,
    /// At the place of a streamed window of the same app: a native tab.
    pub is_tab: bool,
    /// The app's focused (foreground) window when the server looked it up. A focus event's window had the focus at the
    /// event whatever this says: two quick Ctrl+N give the first window's focus to the second before the first is looked up.
    pub is_focused: bool,
    /// Seconds from this client's latest operation on the app to the event; `None` when the latest operation on the
    /// app is not this client's or there is none.
    #[serde(default)]
    pub since_operation: Option<f64>,
    #[serde(default)]
    pub operation_kind: Option<OperationKind>,
    /// The client stopped viewing this window and has not opened it again.
    pub is_declined: bool,
    /// Seconds from the latest earlier window of the same operation that came in time ([`WindowChain::note`]); `None`
    /// when there is none.
    #[serde(default)]
    pub since_previous_window: Option<f64>,
}

// parity: P-user-opened-window
pub fn decide(candidate: &Candidate) -> Decision {
    if candidate.trigger == Trigger::Created && candidate.is_child_kind && candidate.reaches_outside {
        return Decision::Child;
    }
    if !is_user_opened(candidate) {
        return Decision::None;
    }
    if candidate.is_child_kind { Decision::Child } else { Decision::Independent }
}

// parity: P-user-opened-window
/// The window came from this client's operation: focused just after it (its focus event, or the app's focus when it was
/// made), not a tab or a sheet, and not a window the client stopped viewing that was only clicked (a key or a menu item
/// brings such a window back on purpose).
pub fn is_user_opened(candidate: &Candidate) -> bool {
    if !candidate.is_window_role || candidate.is_tab || !had_focus(candidate) {
        return false;
    }
    let Some(since) = candidate.since_operation else { return false };
    if !is_in_operation_time(since, candidate.since_previous_window) {
        return false;
    }
    !(candidate.is_declined && candidate.operation_kind == Some(OperationKind::Click))
}

// parity: P-user-opened-window
/// A focus event is the window taking the focus, also when the focus has moved on by the time the server looks the window
/// up (the first of two quick ⌘N windows); a window made without the focus came up behind others.
pub fn had_focus(candidate: &Candidate) -> bool {
    candidate.trigger == Trigger::Focused || candidate.is_focused
}

// parity: P-user-opened-window
/// Whether a window event `since_operation` after the operation comes in its time: within [`OPERATION_WINDOW`] of it, or
/// within [`FOLLOWING_WINDOW`] of an earlier window of the operation that did, up to [`LONGEST_CHAIN`].
pub fn is_in_operation_time(since_operation: f64, since_previous_window: Option<f64>) -> bool {
    if since_operation < 0.0 {
        return false;
    }
    if since_operation <= OPERATION_WINDOW {
        return true;
    }
    if since_operation > LONGEST_CHAIN {
        return false;
    }
    since_previous_window.is_some_and(|gap| (0.0..=FOLLOWING_WINDOW).contains(&gap))
}

// parity: P-user-opened-window
/// The window events of a connection's recent operations that came in time (A-64): each window that comes in time,
/// opened or not, lets the next one follow it. A server notes
/// every window event of an operation as it comes, before looking the window up, so that the order is the order of the
/// events.
#[derive(Clone, Debug, Default)]
pub struct WindowChain {
    /// Operation generation → seconds from the operation to its latest window event that came in time.
    latest: HashMap<u64, f64>,
}

impl WindowChain {
    /// How many operations are remembered.
    const KEPT: usize = 8;

    /// A window event came `since_operation` after the operation `generation`. Returns the seconds from the latest earlier
    /// event of the operation that came in time (0 for one out of order; `None` when there is none), and remembers this
    /// one when it comes in time.
    pub fn note(&mut self, generation: u64, since_operation: f64) -> Option<f64> {
        let previous = self.latest.get(&generation).copied();
        let gap = previous.map(|previous| (since_operation - previous).max(0.0));
        if is_in_operation_time(since_operation, gap) {
            self.latest.insert(generation, previous.map_or(since_operation, |previous| previous.max(since_operation)));
            if self.latest.len() > Self::KEPT
                && let Some(oldest) = self.latest.keys().min().copied()
            {
                self.latest.remove(&oldest);
            }
        }
        gap
    }
}

// parity: P-user-opened-window
/// The operation an input event is, if any: presses only. Moves, drags, releases, scrolling and modifier changes are not,
/// as a pointer passing over a window or a held modifier must not open what another client brought up.
pub fn operation_kind(event: &InputEvent) -> Option<OperationKind> {
    match event {
        InputEvent::MouseDown { .. } => Some(OperationKind::Click),
        InputEvent::Key { is_down, is_repeat, .. } => (*is_down && !*is_repeat).then_some(OperationKind::Key),
        InputEvent::Text { .. } => Some(OperationKind::Key),
        InputEvent::MouseMove { .. }
        | InputEvent::MouseUp { .. }
        | InputEvent::MouseDrag { .. }
        | InputEvent::Scroll { .. }
        | InputEvent::FlagsChanged { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::{MouseButton, NormalizedPoint};

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        operation_window: f64,
        following_window: f64,
        longest_chain: f64,
        cases: Vec<Case>,
        chains: Vec<Chain>,
    }

    #[derive(Deserialize)]
    struct Chain {
        name: String,
        events: Vec<ChainEvent>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ChainEvent {
        generation: u64,
        since_operation: f64,
        since_previous_window: Option<f64>,
        in_time: bool,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        candidate: Candidate,
        decision: Decision,
    }

    /// The cases of `Tests/Fixtures/server/user-opened-window.json`, run by the Swift `UserOpenedWindowRuleTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/user-opened-window.json");
        let fixture: Fixture = serde_json::from_str(text).unwrap();
        assert_eq!(fixture.operation_window, OPERATION_WINDOW);
        assert_eq!(fixture.following_window, FOLLOWING_WINDOW);
        assert_eq!(fixture.longest_chain, LONGEST_CHAIN);
        assert!(fixture.cases.len() >= 25);
        for case in &fixture.cases {
            assert_eq!(decide(&case.candidate), case.decision, "{}", case.name);
        }
        assert!(fixture.chains.len() >= 7);
        for chain in &fixture.chains {
            let mut windows = WindowChain::default();
            for (index, event) in chain.events.iter().enumerate() {
                let gap = windows.note(event.generation, event.since_operation);
                let label = format!("{} #{index}", chain.name);
                assert_eq!(gap.is_none(), event.since_previous_window.is_none(), "{label}");
                if let (Some(gap), Some(expected)) = (gap, event.since_previous_window) {
                    assert!((gap - expected).abs() < 1e-9, "{label}: {gap}");
                }
                assert_eq!(is_in_operation_time(event.since_operation, gap), event.in_time, "{label}");
            }
        }
    }

    #[test]
    fn only_presses_are_operations() {
        let position = NormalizedPoint { x: 0.5, y: 0.5 };
        let down = InputEvent::MouseDown { button: MouseButton::Left, position, click_count: 1, modifiers: 0 };
        assert_eq!(operation_kind(&down), Some(OperationKind::Click));
        let key = |is_down, is_repeat| InputEvent::Key { key_code: 43, is_down, is_repeat, modifiers: 0 };
        assert_eq!(operation_kind(&key(true, false)), Some(OperationKind::Key));
        assert_eq!(operation_kind(&key(false, false)), None);
        assert_eq!(operation_kind(&key(true, true)), None);
        assert_eq!(operation_kind(&InputEvent::Text { value: "a".into() }), Some(OperationKind::Key));
        assert_eq!(operation_kind(&InputEvent::MouseMove { position, modifiers: 0 }), None);
        assert_eq!(operation_kind(&InputEvent::MouseUp { button: MouseButton::Left, position, click_count: 1, modifiers: 0 }), None);
        assert_eq!(operation_kind(&InputEvent::FlagsChanged { key_code: 55, modifiers: 0 }), None);
    }
}
