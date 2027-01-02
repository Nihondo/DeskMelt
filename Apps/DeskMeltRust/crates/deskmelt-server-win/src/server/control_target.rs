//! "Headless Mode" (G-118, `ControlTargetBook` and the same part of `ClientSession` on the Mac): one client works this PC
//! without a picture while another one shows it. The shared rule is `dm_core::control_target`; here are the connections
//! that take part, and for each of them a thread that tells it the window another client shows and where the pointer is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use dm_core::control_target::{ControlTarget, GONE_TIME, Message, Place, PointerReport, PointerRole, Viewed};
use dm_protocol::{ControlMessage, NormalizedPoint, Point, Rect};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::Server;
use super::input;
use super::outbox::Outbox;
use super::stream::StreamTable;
use crate::log;

/// How often the pointer's place is read for a client that draws it (it moves there) and for one that works without a
/// picture (it only has to know where to go on from).
const DISPLAY_INTERVAL: Duration = Duration::from_millis(16);
const CONTROLLER_INTERVAL: Duration = Duration::from_millis(100);
/// The least time between two reads for a client that draws it, however fast another one moves it.
const LEAST_DISPLAY_INTERVAL: Duration = Duration::from_millis(8);
/// How long a connection the rule says nothing to waits at most: a change wakes it.
const IDLE_INTERVAL: Duration = Duration::from_secs(1);

/// What the server's connections tell each other, by the numbers of `auto_open::new_session`.
#[derive(Default)]
pub struct Controls {
    rule: Mutex<ControlTarget<u64>>,
    changed: Condvar,
    /// How many times a client's input moved the pointer. It wakes the threads that tell where it is: on their own they would
    /// look every 31 to 50 ms, not every 16 (measured; apparently Windows' coarse clock for a program without a window).
    moves: Mutex<u64>,
    moved: Condvar,
}

impl Controls {
    pub(super) fn change(&self, body: impl FnOnce(&mut ControlTarget<u64>)) {
        body(&mut self.rule.lock().unwrap());
        self.changed.notify_all();
    }

    /// Whose operation an input of `session` on the window counts as (`ControlTarget::operated_view`).
    pub fn operated_view(&self, session: u64, window_id: u32) -> Option<Viewed<u64>> {
        self.rule.lock().unwrap().operated_view(session, window_id)
    }

    /// An input that moves the pointer went in.
    pub fn note_moved(&self) {
        *self.moves.lock().unwrap() += 1;
        self.moved.notify_all();
    }

    fn note_pointer(&self, session: u64) {
        let mut rule = self.rule.lock().unwrap();
        let before = rule.clone();
        rule.note_pointer(session);
        // Every move comes here: only another role of the others is worth waking them.
        let is_news = PROBE_ROLES.iter().any(|&other| before.pointer_role(other) != rule.pointer_role(other));
        drop(rule);
        if is_news {
            self.changed.notify_all();
        }
    }
}

/// A session number nobody has (they start at 1): its role is that of any client that shows windows.
const PROBE_ROLES: [u64; 1] = [0];

/// What the connection's reader notes for its thread.
#[derive(Default)]
struct Own {
    /// The top-level stream the client last brought to its front or worked on.
    used_stream: Option<u32>,
    last_input: Option<Instant>,
    report: PointerReport,
    /// How many times the client turned the mode on: it knows nothing of what was told before.
    turns_on: u64,
}

/// One connection's part, from hello until dropped.
pub struct Participant {
    server: Arc<Server>,
    session: u64,
    table: Weak<StreamTable>,
    own: Arc<Mutex<Own>>,
    stop: Arc<AtomicBool>,
    is_controls_only: bool,
}

impl Participant {
    /// `draws_pointer`: the client takes `RemotePointer` (`Hello::draws_remote_pointer`).
    pub fn start(server: Arc<Server>, session: u64, table: Weak<StreamTable>, outbox: Outbox, draws_pointer: bool) -> Self {
        let (own, stop) = (Arc::<Mutex<Own>>::default(), Arc::new(AtomicBool::new(false)));
        let teller = Teller {
            server: server.clone(),
            session,
            table: table.clone(),
            outbox,
            draws_pointer,
            own: own.clone(),
            sent_target: None,
            seen_turns: 0,
            gone_since: None,
        };
        let stopped = stop.clone();
        let _ = thread::Builder::new().name("controls".into()).spawn(move || teller.run(&stopped));
        Self { server, session, table, own, stop, is_controls_only: false }
    }

    pub fn set_controls_only(&mut self, is_enabled: bool) {
        if is_enabled == self.is_controls_only {
            return;
        }
        self.is_controls_only = is_enabled;
        log!("controls only: {}", if is_enabled { "on" } else { "off" });
        {
            let mut own = self.own.lock().unwrap();
            own.last_input = None;
            if is_enabled {
                // Before the rule changes, which wakes the thread that looks at it.
                own.turns_on += 1;
                own.report.reset();
            }
        }
        self.server.controls.change(|rule| rule.set_controls_only(self.session, is_enabled));
    }

    /// The client brought its window for the stream (or for the window of this dialog) to the front.
    pub fn note_chosen(&self, stream_id: u32) {
        let Some(table) = self.table.upgrade() else { return };
        let Some(top) = table.with(stream_id, |stream| stream.parent.unwrap_or(stream.id)) else { return };
        let Some(window_id) = table.with(top, |stream| stream.window_id) else { return };
        let is_watched = table.is_family_watched(top);
        self.own.lock().unwrap().used_stream = Some(top);
        self.server.controls.change(|rule| rule.choose(self.session, top, window_id, is_watched));
    }

    /// How much the client watches changed for a stream, or a child stream ended: a window counts as watched while one of its
    /// children is, such as a settings window that a client shows instead of it. `top` is the window's own stream.
    pub fn update_active(&self, top: u32) {
        let Some(table) = self.table.upgrade() else { return };
        let is_active = table.is_family_watched(top);
        self.server.controls.change(|rule| rule.set_active(self.session, top, is_active));
    }

    pub fn end_stream(&self, stream_id: u32) {
        {
            let mut own = self.own.lock().unwrap();
            own.report.end_stream(stream_id);
            if own.used_stream == Some(stream_id) {
                own.used_stream = None;
            }
        }
        self.server.controls.change(|rule| rule.end_stream(self.session, stream_id));
    }

    /// The client moved the pointer, pressed a button or turned the wheel at `position` of the stream.
    pub fn note_pointer_input(&self, stream_id: u32, position: NormalizedPoint) {
        let Some(table) = self.table.upgrade() else { return };
        let Some((parent, source)) = table.with(stream_id, |stream| (stream.parent, stream.source())) else { return };
        let top = parent.unwrap_or(stream_id);
        self.server.controls.note_pointer(self.session);
        let mut own = self.own.lock().unwrap();
        own.used_stream = Some(top);
        if !self.is_controls_only {
            return;
        }
        own.last_input = Some(Instant::now());
        let position = if parent.is_none() {
            position
        } else {
            // A place in a dialog, in the window it belongs to: the client is told about that one only.
            let Some(top_source) = table.with(top, |stream| stream.source()) else { return };
            let (dialog, window) = (rect(input::source_frame(source)), rect(input::source_frame(top_source)));
            if window.size.width <= 0.0 || window.size.height <= 0.0 {
                return;
            }
            NormalizedPoint {
                x: (dialog.origin.x + position.x * dialog.size.width - window.origin.x) / window.size.width,
                y: (dialog.origin.y + position.y * dialog.size.height - window.origin.y) / window.size.height,
            }
        };
        own.report.note_own_move(top, position);
    }
}

impl Drop for Participant {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.server.controls.change(|rule| rule.end_session(self.session));
    }
}

/// The connection's thread. It sends by itself, so a client that takes nothing holds up only its own news.
struct Teller {
    server: Arc<Server>,
    session: u64,
    table: Weak<StreamTable>,
    outbox: Outbox,
    draws_pointer: bool,
    own: Arc<Mutex<Own>>,
    /// The window of the last `ControlTarget` sent to a client without a picture; the outer None means none was sent.
    sent_target: Option<Option<u32>>,
    /// `Own::turns_on` when that was sent.
    seen_turns: u64,
    /// Since when there is no target, while the client still knows the one before (`control_target::GONE_TIME`).
    gone_since: Option<Instant>,
}

impl Teller {
    fn run(mut self, stop: &AtomicBool) {
        while !stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            let moves = *self.server.controls.moves.lock().unwrap();
            let (role, is_controls_only, target) = {
                let rule = self.server.controls.rule.lock().unwrap();
                (rule.pointer_role(self.session), rule.is_controls_only(self.session), rule.target())
            };
            let turns = self.own.lock().unwrap().turns_on;
            if turns != self.seen_turns {
                // Off and on again between two looks.
                self.seen_turns = turns;
                self.sent_target = None;
            }
            self.tell_target(is_controls_only, target);
            let role = if self.draws_pointer { role } else { PointerRole::None };
            self.tell_pointer(role);
            match role {
                PointerRole::Display => self.wait_for_move(moves, started),
                PointerRole::Controller => self.wait(CONTROLLER_INTERVAL, (role, target)),
                PointerRole::None => {
                    let at_most = if self.gone_since.is_some() { CONTROLLER_INTERVAL } else { IDLE_INTERVAL };
                    self.wait(at_most, (role, target));
                }
            }
        }
    }

    /// Waits for a move after the `moves` first ones, or for as long as something else may have moved the pointer unseen.
    fn wait_for_move(&self, moves: u64, started: Instant) {
        let controls = &self.server.controls;
        let is_early = |count: &mut u64| *count == moves || started.elapsed() < LEAST_DISPLAY_INTERVAL;
        let _ = controls.moved.wait_timeout_while(controls.moves.lock().unwrap(), DISPLAY_INTERVAL, is_early);
    }

    /// Waits for a change, unless there was one since `seen` was read.
    fn wait(&self, at_most: Duration, seen: (PointerRole, Option<Viewed<u64>>)) {
        let rule = self.server.controls.rule.lock().unwrap();
        let role = if self.draws_pointer { rule.pointer_role(self.session) } else { PointerRole::None };
        if (role, rule.target()) == seen && self.own.lock().unwrap().turns_on == self.seen_turns {
            let _ = self.server.controls.changed.wait_timeout(rule, at_most);
        }
    }

    fn tell_target(&mut self, is_controls_only: bool, target: Option<Viewed<u64>>) {
        if !is_controls_only {
            self.sent_target = None;
            self.gone_since = None;
            return;
        }
        if self.sent_target == Some(target.map(|viewed| viewed.window_id)) {
            self.gone_since = None;
            return;
        }
        // A window that is not offered just now counts as none and is looked up again.
        let window = target.and_then(|viewed| self.server.registry.lock().unwrap().info(viewed.window_id));
        let window_id = window.as_ref().map(|window| window.window_id);
        if self.sent_target != Some(window_id) {
            if window_id.is_none() && self.sent_target.is_some() && self.gone_since.get_or_insert_with(Instant::now).elapsed().as_secs_f64() < GONE_TIME {
                return;
            }
            self.sent_target = Some(window_id);
            self.outbox.send(ControlMessage::ControlTarget { window });
        }
        self.gone_since = None;
    }

    fn tell_pointer(&self, role: PointerRole) {
        let Some(table) = self.table.upgrade() else { return };
        let mut at = POINT::default();
        // Not while the secure desktop is shown, which has a pointer of its own.
        if unsafe { GetCursorPos(&mut at) }.is_err() {
            return;
        }
        let places: Vec<Place> = if role == PointerRole::None {
            Vec::new()
        } else {
            table
                .sources(role == PointerRole::Display)
                .into_iter()
                .map(|(stream_id, source, is_dialog)| Place { stream_id, frame: rect(input::source_frame(source)), is_dialog })
                .collect()
        };
        let messages = {
            let mut own = self.own.lock().unwrap();
            let since_own_input = own.last_input.map(|input| input.elapsed().as_secs_f64());
            let used = own.used_stream;
            let location = Point { x: f64::from(at.x), y: f64::from(at.y) };
            own.report.messages(role, location, &places, used, since_own_input)
        };
        for Message { stream_id, position } in messages {
            self.outbox.send(ControlMessage::RemotePointer { stream_id, position });
        }
    }
}

fn rect(frame: RECT) -> Rect {
    Rect::new(
        f64::from(frame.left),
        f64::from(frame.top),
        f64::from(frame.right - frame.left),
        f64::from(frame.bottom - frame.top),
    )
}
