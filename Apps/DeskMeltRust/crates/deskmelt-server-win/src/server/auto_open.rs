//! Windows the client's own operation brought up (W-126; the Mac's `OperationLedger` and
//! `ClientSession.appWindowEvent`, G-99 / G-100).
//!
//! The input thread records each operation (a press, a key, text, a menu item, an element action) against the app's
//! process, once the target is in front and right before the input goes in (a menu item or an element action that fails
//! is taken back). When a top-level window without an owner comes to the front, the connection whose operation on that
//! app was the latest one at that moment and recent tells its client to open it (`windowOpenedByInput`), decided by the
//! shared rule `dm_core::user_opened_window`. Owned dialogs keep the stream's own child path (`stream.rs` `follow`), and so do the
//! IME's candidates and Explorer's operation dialogs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use dm_core::user_opened_window::{self, Candidate, Decision, OperationKind, Trigger, WindowChain};
use dm_protocol::ControlMessage;

use super::Server;
use super::outbox::Outbox;
use super::stream::{self, StreamTable};
use crate::log;
use crate::win::catalog::Source;
use crate::win::{tracker, window};

/// One operation on an app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Operation {
    pub session: u64,
    /// The top-level stream the operation went to (the parent, for a dialog's stream).
    pub top_stream_id: u32,
    pub kind: OperationKind,
    pub time: Instant,
    /// Counts every operation, so that a window is announced once per operation.
    pub generation: u64,
}

/// How many operations are kept per app, and for how long (as the Mac's `OperationLedger.keptFor`): a window is matched
/// with the latest operation at the moment it came forward, which a later key typed into it must not replace (review
/// 88e8c73..c31532d, Codex R2). 10 s covers the rule's longest chain of windows (`user_opened_window::LONGEST_CHAIN`,
/// 6 s) and the waits for a window's title and the registry (review c31532d..09b174a, agy R9-1).
const KEPT_OPERATIONS: usize = 8;
const KEPT_FOR: Duration = Duration::from_secs(10);
/// How many operations taken back are remembered: told apart from operations only pushed out of `recent` by later ones
/// (review c31532d..09b174a, agy R9-2).
const KEPT_WITHDRAWN: usize = 64;
/// How many operations whose outcome is not known yet are kept at most (each is settled as soon as it ran).
const KEPT_UNSETTLED: usize = 64;
/// How long a window waits for its operation to tell whether it worked, as the Mac's `AutoOpenBook.unsettledWait`
/// (review c31532d..09b174a, Codex R11): past it the operation, still running, counts as one that worked.
pub const UNSETTLED_WAIT: Duration = Duration::from_secs(1);

/// The recent operations on each app, for the whole server: of two clients working on one app, only the later one's
/// operation counts.
#[derive(Default)]
pub struct OperationLedger {
    /// One lock for all three, as the Mac's `OperationLedger`: an operation taken back leaves `unsettled` and enters
    /// `withdrawn` at once, so a reader never sees it as neither (review 09b174a..aab214b, Codex R6 / agy R2).
    state: Mutex<LedgerState>,
    generation: AtomicU64,
}

#[derive(Default)]
struct LedgerState {
    recent: HashMap<u32, VecDeque<Operation>>,
    withdrawn: VecDeque<u64>,
    /// Operations recorded before they ran whose outcome is not known yet (`settle`), oldest first.
    unsettled: VecDeque<u64>,
}

impl LedgerState {
    fn withdraw(&mut self, process_id: u32, generation: u64) {
        self.unsettled.retain(|kept| *kept != generation);
        if let Some(list) = self.recent.get_mut(&process_id) {
            list.retain(|operation| operation.generation != generation);
            if list.is_empty() {
                self.recent.remove(&process_id);
            }
        }
        self.withdrawn.push_back(generation);
        while self.withdrawn.len() > KEPT_WITHDRAWN {
            self.withdrawn.pop_front();
        }
    }
}

/// What became of an operation, read under one lock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// It has not told yet whether it worked.
    Unsettled,
    /// It failed and was taken back.
    Withdrawn,
    /// It worked, or it never had an outcome to wait for.
    Settled,
}

impl OperationLedger {
    /// Records an operation about to go in; returns its generation, for `retract`.
    pub fn record(&self, process_id: u32, session: u64, top_stream_id: u32, kind: OperationKind, time: Instant) -> u64 {
        self.record_as(process_id, session, top_stream_id, kind, time, false)
    }

    /// Records an operation that tells whether it worked (a menu item, an element action) before it runs: a window it
    /// may bring up waits for `settle` (Codex R11).
    pub fn record_unsettled(&self, process_id: u32, session: u64, top_stream_id: u32, kind: OperationKind, time: Instant) -> u64 {
        self.record_as(process_id, session, top_stream_id, kind, time, true)
    }

    fn record_as(&self, process_id: u32, session: u64, top_stream_id: u32, kind: OperationKind, time: Instant, is_unsettled: bool) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut state = self.state.lock().unwrap();
        // Marked in the same lock as the operation enters `recent`: a window never finds it without its mark.
        if is_unsettled {
            state.unsettled.push_back(generation);
            while state.unsettled.len() > KEPT_UNSETTLED {
                state.unsettled.pop_front();
            }
        }
        let operation = Operation { session, top_stream_id, kind, time, generation };
        let list = state.recent.entry(process_id).or_default();
        list.retain(|kept| time.saturating_duration_since(kept.time) <= KEPT_FOR);
        list.push_back(operation);
        while list.len() > KEPT_OPERATIONS {
            list.pop_front();
        }
        generation
    }

    /// Takes back an operation that did not happen (a menu item or an element action that failed): only that one, an
    /// operation recorded after it stays (as the Mac's `OperationLedger.withdraw`).
    pub fn retract(&self, process_id: u32, generation: u64) {
        self.state.lock().unwrap().withdraw(process_id, generation);
    }

    /// The operation recorded with `record_unsettled` ran: it stays when it worked, and is taken back when it did not.
    pub fn settle(&self, process_id: u32, generation: u64, did_work: bool) {
        let mut state = self.state.lock().unwrap();
        if did_work {
            state.unsettled.retain(|kept| *kept != generation);
        } else {
            state.withdraw(process_id, generation);
        }
    }

    /// What became of the operation. An operation only pushed out of `recent` by later ones or by time still happened
    /// (`Settled`).
    pub fn outcome(&self, generation: u64) -> Outcome {
        let state = self.state.lock().unwrap();
        if state.unsettled.contains(&generation) {
            Outcome::Unsettled
        } else if state.withdrawn.contains(&generation) {
            Outcome::Withdrawn
        } else {
            Outcome::Settled
        }
    }

    /// Whether the operation has not told yet whether it worked.
    pub fn is_unsettled(&self, generation: u64) -> bool {
        self.outcome(generation) == Outcome::Unsettled
    }

    /// The latest operation on the app at `at` (recorded at or before it).
    pub fn latest_at(&self, process_id: u32, at: Instant) -> Option<Operation> {
        let state = self.state.lock().unwrap();
        state.recent.get(&process_id)?.iter().rev().find(|operation| operation.time <= at).copied()
    }

    /// Whether the operation was taken back (it failed).
    pub fn is_withdrawn(&self, generation: u64) -> bool {
        self.outcome(generation) == Outcome::Withdrawn
    }

    /// The connection closed the stream, or it ended: its operations bring up nothing more (agy R10-2).
    pub fn forget_stream(&self, session: u64, top_stream_id: u32) {
        let mut state = self.state.lock().unwrap();
        state.recent.retain(|_, list| {
            list.retain(|operation| operation.session != session || operation.top_stream_id != top_stream_id);
            !list.is_empty()
        });
    }

    pub fn forget(&self, session: u64) {
        let mut state = self.state.lock().unwrap();
        state.recent.retain(|_, list| {
            list.retain(|operation| operation.session != session);
            !list.is_empty()
        });
    }
}

static NEXT_SESSION: AtomicU64 = AtomicU64::new(0);

/// A number for a connection, as the ledger knows it.
pub fn new_session() -> u64 {
    NEXT_SESSION.fetch_add(1, Ordering::Relaxed) + 1
}

/// What the input thread needs to record a connection's operations.
#[derive(Clone)]
pub struct Recorder {
    pub server: Arc<Server>,
    pub session: u64,
}

/// An operation `Recorder::note_unsettled` recorded, to settle once it ran.
#[derive(Clone, Copy, Debug)]
pub struct Noted {
    process_id: u32,
    generation: u64,
}

impl Recorder {
    /// Records `kind` on the app of `stream_id`'s window. Called once the target is in front and right before the input
    /// goes in, so that a window the app brings up meanwhile comes after it. A display has no app.
    pub fn note(&self, table: &Weak<StreamTable>, stream_id: u32, kind: OperationKind) -> Option<Noted> {
        self.note_as(table, stream_id, kind, false)
    }

    /// As `note`, for an operation that tells whether it worked: `settle` follows once it ran (Codex R11).
    pub fn note_unsettled(&self, table: &Weak<StreamTable>, stream_id: u32, kind: OperationKind) -> Option<Noted> {
        self.note_as(table, stream_id, kind, true)
    }

    fn note_as(&self, table: &Weak<StreamTable>, stream_id: u32, kind: OperationKind, is_unsettled: bool) -> Option<Noted> {
        let table = table.upgrade()?;
        let (top_stream_id, process_id) = table.with(stream_id, |stream| {
            let is_window = matches!(stream.source(), Source::Window(_));
            (is_window && stream.process_id != 0).then_some((stream.parent.unwrap_or(stream.id), stream.process_id))
        })??;
        // An operation of a client without a picture is one of the client that shows the window: what it brings up opens
        // there (G-118).
        let shown = table
            .with(top_stream_id, |stream| stream.window_id)
            .and_then(|window_id| self.server.controls.operated_view(self.session, window_id));
        let (session, stream) = shown.map_or((self.session, top_stream_id), |viewed| (viewed.session, viewed.stream_id));
        let generation = self.server.operations.record_as(process_id, session, stream, kind, Instant::now(), is_unsettled);
        Some(Noted { process_id, generation })
    }

    /// The operation noted with `note_unsettled` ran; it is taken back when it did not work.
    pub fn settle(&self, noted: Option<Noted>, did_work: bool) {
        if let Some(noted) = noted {
            self.server.operations.settle(noted.process_id, noted.generation, did_work);
        }
    }

}

/// Per connection: the windows its client stopped viewing, the windows already announced for an operation, and the
/// windows of its operations that came in time (A-64). Keyed by the catalog's window ID, which is never given again, not
/// by the HWND, which Windows reuses (agy R16).
#[derive(Default)]
pub struct Book {
    declined: HashSet<u32>,
    announced: HashMap<u32, u64>,
    chain: WindowChain,
}

impl Book {
    /// The client closed the window's stream: a click alone does not open it again.
    pub fn decline(&mut self, window_id: u32) {
        self.declined.insert(window_id);
    }

    pub fn undecline(&mut self, window_id: u32) {
        self.declined.remove(&window_id);
    }

    pub fn is_declined(&self, window_id: u32) -> bool {
        self.declined.contains(&window_id)
    }

    /// True once for each window and operation: another operation that brings it forward again announces it again.
    pub fn should_announce(&mut self, window_id: u32, generation: u64) -> bool {
        self.announced.insert(window_id, generation) != Some(generation)
    }

    /// A window came to the front `since` seconds after the operation `generation`: the seconds from the operation's
    /// latest earlier window that came in time (`WindowChain::note`).
    pub fn note_window(&mut self, generation: u64, since: f64) -> Option<f64> {
        self.chain.note(generation, since)
    }
}

/// Watches the foreground for one connection until dropped.
pub struct Watcher {
    pub book: Arc<Mutex<Book>>,
    stop: Arc<AtomicBool>,
    ledger: Arc<OperationLedger>,
    session: u64,
}

impl Watcher {
    pub fn start(server: Arc<Server>, session: u64, table: Weak<StreamTable>, outbox: Outbox) -> Self {
        let book = Arc::new(Mutex::new(Book::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let ledger = server.operations.clone();
        let events = tracker::subscribe_foreground();
        let (watched, stopped) = (book.clone(), stop.clone());
        let _ = thread::Builder::new().name("foreground".into()).spawn(move || {
            let watch = Watch { server, session, table, outbox, book: watched };
            while !stopped.load(Ordering::Relaxed) {
                match events.recv_timeout(Duration::from_secs(1)) {
                    Ok((hwnd, at)) => watch.foreground(hwnd, at),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self { book, stop, ledger, session }
    }

    /// The stream was closed or ended: the operations on it no longer open windows.
    pub fn forget_stream(&self, stream_id: u32) {
        self.ledger.forget_stream(self.session, stream_id);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.ledger.forget(self.session);
    }
}

struct Watch {
    server: Arc<Server>,
    session: u64,
    table: Weak<StreamTable>,
    outbox: Outbox,
    book: Arc<Mutex<Book>>,
}

impl Watch {
    /// The latest operation on the app at `at`, if it is this connection's and its stream is still open.
    fn operation(&self, table: &StreamTable, process_id: u32, at: Instant) -> Option<Operation> {
        self.server.operations.latest_at(process_id, at).filter(|operation| {
            operation.session == self.session
                && table.with(operation.top_stream_id, |stream| !stream.is_ended()) == Some(true)
        })
    }

    /// `hwnd` came to the front at `at`.
    fn foreground(&self, hwnd: usize, at: Instant) {
        let Some(table) = self.table.upgrade() else { return };
        let summary = window::WindowSummary::of(window::hwnd(hwnd));
        // Owned dialogs, the IME's candidates and Explorer's operation dialogs are the streams' own children.
        if summary.owner != 0 || stream::is_child_of_its_app(hwnd) {
            return;
        }
        // A new UWP window's frame may not hold the app's CoreWindow yet: its process is ApplicationFrameHost's until
        // then, so the app is read again after the wait below (agy R16).
        let is_bare_frame = summary.class == "ApplicationFrameWindow" && summary.app_process_id() == summary.process_id;
        let mut process_id = summary.app_process_id();
        // The operation is the one that was the latest when the window came forward, also after the wait: a key typed
        // into the new window meanwhile is not what brought it up (review 88e8c73..c31532d, Codex R2).
        let mut operation = self.operation(&table, process_id, at);
        // Only windows of an app this client just worked on are this connection's concern.
        if (operation.is_none() && !is_bare_frame) || table.shows_live(hwnd) {
            return;
        }
        // The title may come a moment after the window comes forward; the registry offers only titled windows.
        thread::sleep(Duration::from_millis(150).saturating_sub(at.elapsed()));
        if is_bare_frame {
            process_id = window::WindowSummary::of(window::hwnd(hwnd)).app_process_id();
            operation = self.operation(&table, process_id, at);
        }
        let Some(operation) = operation else { return };
        // `latest_at` gives an operation at or before `at`: never a negative time.
        let since = at.saturating_duration_since(operation.time).as_secs_f64();
        // Every window of the operation counts for the chain, also one that does not open (A-64).
        let since_previous_window = self.book.lock().unwrap().note_window(operation.generation, since);
        let mut info = self.server.registry.lock().unwrap().offer(window::hwnd(hwnd));
        if info.is_none() {
            thread::sleep(Duration::from_millis(250));
            info = self.server.registry.lock().unwrap().offer(window::hwnd(hwnd));
        }
        let Some(info) = info else {
            log!("app window 0x{hwnd:X} came to the front after an operation but is not offered");
            return;
        };
        if table.shows_live(hwnd) {
            return;
        }
        // The stream the operation went to may have been closed during the waits (agy R10-2).
        if table.with(operation.top_stream_id, |stream| !stream.is_ended()) != Some(true) {
            return;
        }
        // A menu item or an element action still running: its outcome decides, waited for a while (Codex R11).
        let mut outcome = self.server.operations.outcome(operation.generation);
        while outcome == Outcome::Unsettled && at.elapsed() < UNSETTLED_WAIT {
            thread::sleep(Duration::from_millis(50));
            outcome = self.server.operations.outcome(operation.generation);
        }
        // A menu item or an element action that failed meanwhile brought nothing up (Codex R6).
        if outcome == Outcome::Withdrawn {
            log!("app window {} (0x{hwnd:X}) of {} focused after an operation that failed", info.window_id, info.app_name);
            return;
        }
        // The wait above can last a second: the stream may have been closed, or the window opened, meanwhile
        // (review 09b174a..aab214b, Codex R5).
        if table.shows_live(hwnd) || table.with(operation.top_stream_id, |stream| !stream.is_ended()) != Some(true) {
            return;
        }
        let is_declined = self.book.lock().unwrap().is_declined(info.window_id);
        let candidate = Candidate {
            trigger: Trigger::Focused,
            is_window_role: true,
            is_child_kind: false,
            reaches_outside: false,
            // Tabs (Explorer, Terminal) are parts of one window here.
            is_tab: false,
            is_focused: window::foreground_chain().first() == Some(&hwnd),
            since_operation: Some(since),
            operation_kind: Some(operation.kind),
            is_declined,
            since_previous_window,
        };
        let decision = user_opened_window::decide(&candidate);
        log!(
            "app window {} (0x{hwnd:X}) of {} focused: focused {}, operation {since:.2} s {:?}{} declined {is_declined} -> {decision:?}",
            info.window_id,
            info.app_name,
            candidate.is_focused,
            operation.kind,
            since_previous_window.map(|gap| format!(" after a window {gap:.2} s")).unwrap_or_default(),
        );
        if decision != Decision::Independent {
            return;
        }
        let mut book = self.book.lock().unwrap();
        if !book.should_announce(info.window_id, operation.generation) {
            return;
        }
        book.undecline(info.window_id);
        drop(book);
        log!("window {} came up by the client's operation: told the client to open it", info.window_id);
        self.outbox.send(ControlMessage::WindowOpenedByInput { window: info });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn the_latest_operation_on_an_app_wins() {
        let ledger = OperationLedger::default();
        let now = Instant::now();
        ledger.record(10, 1, 5, OperationKind::Click, now);
        ledger.record(10, 2, 7, OperationKind::Key, now);
        let other = ledger.record(11, 1, 6, OperationKind::Key, now);
        let latest = ledger.latest_at(10, now).unwrap();
        assert_eq!((latest.session, latest.top_stream_id, latest.kind), (2, 7, OperationKind::Key));
        assert!(other > latest.generation);
        ledger.forget(1);
        assert!(ledger.latest_at(11, now).is_none());
        assert_eq!(ledger.latest_at(10, now).map(|operation| operation.session), Some(2));
    }

    #[test]
    fn a_key_typed_into_the_new_window_does_not_replace_the_operation_that_opened_it() {
        // Codex R2: ⌘N / Ctrl+N at 10.00 s, the new window in front at 10.05 s, the next key at 10.10 s; the window is
        // matched at 10.20 s with the operation of 10.00 s, 0.05 s before it.
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let opened = ledger.record(10, 1, 5, OperationKind::Key, start);
        let focused = later(start, 50);
        ledger.record(10, 1, 5, OperationKind::Key, later(start, 100));
        let operation = ledger.latest_at(10, focused).unwrap();
        assert_eq!(operation.generation, opened);
        assert_eq!(focused.saturating_duration_since(operation.time), Duration::from_millis(50));
        // A window in front before any operation was recorded has none.
        if let Some(before) = start.checked_sub(Duration::from_millis(1)) {
            assert!(ledger.latest_at(10, before).is_none());
        }
    }

    #[test]
    fn a_failed_operation_is_taken_back_but_not_a_later_one() {
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let earlier = ledger.record(10, 1, 5, OperationKind::Click, start);
        let failed = ledger.record(10, 1, 5, OperationKind::Key, later(start, 10));
        ledger.retract(10, failed);
        assert!(ledger.is_withdrawn(failed) && !ledger.is_withdrawn(earlier));
        assert_eq!(ledger.latest_at(10, later(start, 20)).map(|operation| operation.generation), Some(earlier));
        // A later operation came in before the failure was known: it stays.
        let failed = ledger.record(10, 1, 5, OperationKind::Key, later(start, 30));
        let next = ledger.record(10, 2, 7, OperationKind::Click, later(start, 40));
        ledger.retract(10, failed);
        assert!(!ledger.is_withdrawn(next) && ledger.is_withdrawn(failed));
        assert_eq!(ledger.latest_at(10, later(start, 50)).map(|operation| operation.generation), Some(next));
        assert_eq!(ledger.latest_at(10, later(start, 35)).map(|operation| operation.generation), Some(earlier));
    }

    // Codex R11: an operation with an outcome is unsettled until it ran; one that failed is taken back.
    #[test]
    fn an_operation_with_an_outcome_is_unsettled_until_it_ran() {
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let worked = ledger.record_unsettled(10, 1, 5, OperationKind::Key, start);
        let failing = ledger.record_unsettled(10, 1, 5, OperationKind::Key, later(start, 1));
        let plain = ledger.record(10, 1, 5, OperationKind::Key, later(start, 2));
        assert!(ledger.is_unsettled(worked) && ledger.is_unsettled(failing) && !ledger.is_unsettled(plain));
        ledger.settle(10, worked, true);
        ledger.settle(10, failing, false);
        assert!(!ledger.is_unsettled(worked) && !ledger.is_withdrawn(worked));
        assert!(!ledger.is_unsettled(failing) && ledger.is_withdrawn(failing));
        assert_eq!(ledger.latest_at(10, later(start, 1)).map(|operation| operation.generation), Some(worked));
    }

    // Codex R6 / agy R2: an operation taken back while a window reads it is unsettled or withdrawn, never neither.
    #[test]
    fn a_failing_operation_is_never_read_as_neither_unsettled_nor_withdrawn() {
        let ledger = Arc::new(OperationLedger::default());
        let start = Instant::now();
        for round in 0..200u64 {
            let generation = ledger.record_unsettled(10, 1, 5, OperationKind::Key, later(start, round));
            let reader = {
                let ledger = ledger.clone();
                thread::spawn(move || {
                    loop {
                        match ledger.outcome(generation) {
                            Outcome::Unsettled => thread::yield_now(),
                            outcome => return outcome,
                        }
                    }
                })
            };
            ledger.settle(10, generation, false);
            assert_eq!(reader.join().unwrap(), Outcome::Withdrawn);
        }
        let worked = ledger.record_unsettled(10, 1, 5, OperationKind::Key, start);
        ledger.settle(10, worked, true);
        assert_eq!(ledger.outcome(worked), Outcome::Settled);
        assert_eq!(ledger.outcome(ledger.record(10, 1, 5, OperationKind::Key, start)), Outcome::Settled);
    }

    #[test]
    fn only_recent_operations_are_kept() {
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let kept_for = KEPT_FOR.as_millis() as u64;
        let old = ledger.record(10, 1, 5, OperationKind::Key, start);
        // Still kept for a whole chain of windows after it.
        let chain = (dm_core::user_opened_window::LONGEST_CHAIN * 1000.0) as u64 + 1_000;
        assert!(kept_for >= chain);
        ledger.record(10, 1, 5, OperationKind::Key, later(start, chain));
        assert_eq!(ledger.latest_at(10, later(start, 1)).map(|operation| operation.generation), Some(old));
        ledger.record(10, 1, 5, OperationKind::Key, later(start, kept_for + 500));
        assert!(ledger.latest_at(10, later(start, 1)).is_none());
        // Pushed out by time is not taken back: it happened.
        assert!(!ledger.is_withdrawn(old));
        let mut last = 0;
        for step in 0..20 {
            last = ledger.record(10, 1, 5, OperationKind::Key, later(start, kept_for + 1_000 + step));
        }
        assert_eq!(ledger.state.lock().unwrap().recent[&10].len(), KEPT_OPERATIONS);
        assert_eq!(ledger.latest_at(10, later(start, kept_for + 2_000)).map(|operation| operation.generation), Some(last));
    }

    #[test]
    fn only_recent_withdrawals_are_remembered() {
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let first = ledger.record(10, 1, 5, OperationKind::Key, start);
        ledger.retract(10, first);
        for step in 0..KEPT_WITHDRAWN as u64 {
            let generation = ledger.record(10, 1, 5, OperationKind::Key, later(start, step));
            ledger.retract(10, generation);
        }
        assert!(!ledger.is_withdrawn(first));
        let state = ledger.state.lock().unwrap();
        assert_eq!(state.withdrawn.len(), KEPT_WITHDRAWN);
        assert!(state.recent.is_empty());
    }

    #[test]
    fn a_closed_stream_forgets_its_operations() {
        let ledger = OperationLedger::default();
        let start = Instant::now();
        let on_other = ledger.record(10, 1, 6, OperationKind::Click, start);
        ledger.record(10, 1, 5, OperationKind::Click, later(start, 10));
        let of_other_session = ledger.record(11, 2, 5, OperationKind::Key, later(start, 20));
        ledger.forget_stream(1, 5);
        assert_eq!(ledger.latest_at(10, later(start, 30)).map(|operation| operation.generation), Some(on_other));
        assert_eq!(ledger.latest_at(11, later(start, 30)).map(|operation| operation.generation), Some(of_other_session));
        ledger.forget_stream(1, 6);
        assert!(ledger.latest_at(10, later(start, 30)).is_none());
    }

    #[test]
    fn a_window_is_announced_once_per_operation() {
        let mut book = Book::default();
        assert!(book.should_announce(10, 1));
        assert!(!book.should_announce(10, 1));
        assert!(book.should_announce(10, 2));
        assert!(book.should_announce(20, 2));
    }

    #[test]
    fn a_window_follows_an_earlier_window_of_its_operation() {
        let mut book = Book::default();
        assert_eq!(book.note_window(1, 2.68), None);
        let gap = book.note_window(1, 3.27).unwrap();
        assert!((gap - 0.59).abs() < 1e-9);
        assert_eq!(book.note_window(2, 3.27), None);
    }

    #[test]
    fn a_declined_window_is_open_again_after_undecline() {
        let mut book = Book::default();
        book.decline(10);
        assert!(book.is_declined(10));
        book.undecline(10);
        assert!(!book.is_declined(10));
    }
}
