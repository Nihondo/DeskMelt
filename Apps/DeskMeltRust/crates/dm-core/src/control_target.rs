//! `DMInput/ControlTarget.swift` (G-118): "Headless Mode", where one client works the server without a picture while
//! another one shows it. What the server keeps about its connections for that, and what follows from it.
//!
//! A client that shows a window says so with `FocusWindow`; the MCP helper never does, so it is never taken for one.

use std::collections::HashSet;
use std::hash::Hash;

use dm_protocol::{NormalizedPoint, Point, Rect};
use serde::{Deserialize, Serialize};

/// What the pointer's place on the server means to a client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PointerRole {
    /// Nothing: the client moves the pointer itself, or nobody works the server from elsewhere.
    None,
    /// It draws the pointer in its picture: a controls-only client moved it last.
    Display,
    /// It works the server without a picture: its own idea of the place follows the real one.
    Controller,
}

/// A top-level stream of a client and the window (or display) it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewed<S> {
    pub session: S,
    pub stream_id: u32,
    pub window_id: u32,
}

#[derive(Clone, Debug)]
struct Entry<S> {
    viewed: Viewed<S>,
    is_active: bool,
}

// parity: P-control-target
#[derive(Clone, Debug)]
pub struct ControlTarget<S> {
    /// The streams clients chose with `FocusWindow`, the latest one last.
    chosen: Vec<Entry<S>>,
    controllers: HashSet<S>,
    last_pointer: Option<S>,
}

impl<S> Default for ControlTarget<S> {
    fn default() -> Self {
        Self { chosen: Vec::new(), controllers: HashSet::new(), last_pointer: None }
    }
}

impl<S: Copy + Eq + Hash> ControlTarget<S> {
    fn entry(&mut self, session: S, stream_id: u32) -> Option<&mut Entry<S>> {
        self.chosen.iter_mut().find(|entry| entry.viewed.session == session && entry.viewed.stream_id == stream_id)
    }

    /// The client brought the stream's window to its front (`FocusWindow`).
    pub fn choose(&mut self, session: S, stream_id: u32, window_id: u32, is_active: bool) {
        self.end_stream(session, stream_id);
        self.chosen.push(Entry { viewed: Viewed { session, stream_id, window_id }, is_active });
    }

    /// The client watches the stream, or no longer does (`SetStreamActivity`). A window counts as watched while one of its
    /// children is: a client may show a settings window instead of it.
    pub fn set_active(&mut self, session: S, stream_id: u32, is_active: bool) {
        if let Some(entry) = self.entry(session, stream_id) {
            entry.is_active = is_active;
        }
    }

    /// The stream shows another window now (on a Mac, a native tab took the place of the one before).
    pub fn follow(&mut self, session: S, stream_id: u32, window_id: u32) {
        if let Some(entry) = self.entry(session, stream_id) {
            entry.viewed.window_id = window_id;
        }
    }

    pub fn end_stream(&mut self, session: S, stream_id: u32) {
        self.chosen.retain(|entry| entry.viewed.session != session || entry.viewed.stream_id != stream_id);
    }

    pub fn set_controls_only(&mut self, session: S, is_enabled: bool) {
        if is_enabled {
            self.controllers.insert(session);
        } else {
            self.controllers.remove(&session);
        }
    }

    pub fn end_session(&mut self, session: S) {
        self.chosen.retain(|entry| entry.viewed.session != session);
        self.controllers.remove(&session);
        if self.last_pointer == Some(session) {
            self.last_pointer = None;
        }
    }

    /// The client moved the pointer, pressed a button or turned the wheel.
    pub fn note_pointer(&mut self, session: S) {
        self.last_pointer = Some(session);
    }

    pub fn is_controls_only(&self, session: S) -> bool {
        self.controllers.contains(&session)
    }

    fn last_shown(&self, is_wanted: impl Fn(&Viewed<S>) -> bool) -> Option<Viewed<S>> {
        self.chosen
            .iter()
            .rev()
            .find(|entry| entry.is_active && !self.controllers.contains(&entry.viewed.session) && is_wanted(&entry.viewed))
            .map(|entry| entry.viewed)
    }

    /// What controls-only clients work on: the window chosen last on a client that shows one and is watched. None when
    /// no client shows any.
    pub fn target(&self) -> Option<Viewed<S>> {
        self.last_shown(|_| true)
    }

    /// Whose operation an input of `session` on the window counts as: what it brings up opens on the client that shows
    /// the window. None for the client itself (it shows its windows itself, or nobody else shows this one).
    pub fn operated_view(&self, session: S, window_id: u32) -> Option<Viewed<S>> {
        if !self.controllers.contains(&session) {
            return None;
        }
        self.last_shown(|viewed| viewed.window_id == window_id)
    }

    pub fn pointer_role(&self, session: S) -> PointerRole {
        if self.controllers.contains(&session) {
            PointerRole::Controller
        } else if self.last_pointer.is_some_and(|last| self.controllers.contains(&last)) {
            PointerRole::Display
        } else {
            PointerRole::None
        }
    }
}

/// How long no client has to show a window before that is told, in seconds: one that goes from a window to another, or to a child
/// of it, says that it left the one before it says what it shows.
pub const GONE_TIME: f64 = 0.2;

/// How long after its own input a controls-only client's pointer is left alone, in seconds: what it sent has not all
/// arrived yet, and a place told now would pull its pointer back.
pub const OWN_INPUT_TIME: f64 = 0.15;
/// A place within this many points of the one the client knows is the same.
pub const TOLERANCE: f64 = 1.5;

/// A stream the client watches and its place on the server's desktop.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    #[serde(rename = "streamID")]
    pub stream_id: u32,
    pub frame: Rect,
    /// A dialog of another stream, drawn over it.
    pub is_dialog: bool,
}

/// `RemotePointer`: a None position takes the pointer away from the stream's picture.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Message {
    #[serde(rename = "streamID")]
    pub stream_id: u32,
    pub position: Option<NormalizedPoint>,
}

/// Where the server's pointer is in the streams of one client, told only when that changes.
// parity: P-control-target
#[derive(Clone, Debug, Default)]
pub struct PointerReport {
    last: Option<(u32, NormalizedPoint)>,
}

impl PointerReport {
    /// The controls-only client moved the pointer to `position` itself: it knows that place.
    pub fn note_own_move(&mut self, stream_id: u32, position: NormalizedPoint) {
        self.last = Some((stream_id, position));
    }

    /// The messages for the pointer at `location`. `preferred` is the stream the client uses: for a controls-only client
    /// the only one asked about, also with the pointer outside it (it then is outside 0…1). `since_own_input` is None when
    /// the client has not moved the pointer.
    pub fn messages(
        &mut self,
        role: PointerRole,
        location: Point,
        places: &[Place],
        preferred: Option<u32>,
        since_own_input: Option<f64>,
    ) -> Vec<Message> {
        let place = match role {
            PointerRole::None => None,
            PointerRole::Display => {
                let here = || places.iter().filter(|place| contains(&place.frame, location));
                here()
                    .find(|place| place.is_dialog)
                    .or_else(|| here().find(|place| Some(place.stream_id) == preferred))
                    .or_else(|| here().next())
            }
            PointerRole::Controller => {
                if since_own_input.is_some_and(|since| since < OWN_INPUT_TIME) {
                    return Vec::new();
                }
                let used = places.iter().find(|place| Some(place.stream_id) == preferred);
                if used.is_none() {
                    return Vec::new();
                }
                used
            }
        };
        let Some(place) = place.filter(|place| place.frame.size.width > 0.0 && place.frame.size.height > 0.0) else {
            return self.last.take().map(|(stream_id, _)| Message { stream_id, position: None }).into_iter().collect();
        };
        let frame = place.frame;
        let position =
            NormalizedPoint { x: (location.x - frame.origin.x) / frame.size.width, y: (location.y - frame.origin.y) / frame.size.height };
        let mut messages = Vec::new();
        if let Some((shown, known)) = self.last {
            if shown == place.stream_id {
                let is_same = if role == PointerRole::Controller {
                    (known.x - position.x).abs() * frame.size.width <= TOLERANCE
                        && (known.y - position.y).abs() * frame.size.height <= TOLERANCE
                } else {
                    known == position
                };
                if is_same {
                    return messages;
                }
            } else if role == PointerRole::Display {
                messages.push(Message { stream_id: shown, position: None });
            }
        }
        self.last = Some((place.stream_id, position));
        messages.push(Message { stream_id: place.stream_id, position: Some(position) });
        messages
    }

    /// The client's stream ended: nothing is taken away from it any more.
    pub fn end_stream(&mut self, stream_id: u32) {
        if self.last.is_some_and(|(shown, _)| shown == stream_id) {
            self.last = None;
        }
    }

    /// Forgets what was told: the next place is told in any case.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

fn contains(frame: &Rect, point: Point) -> bool {
    let (left, top) = (frame.origin.x, frame.origin.y);
    point.x >= left && point.x < left + frame.size.width && point.y >= top && point.y < top + frame.size.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Fixture {
        #[serde(rename = "goneTime")]
        gone_time: f64,
        #[serde(rename = "ownInputTime")]
        own_input_time: f64,
        tolerance: f64,
        targets: Vec<TargetCase>,
        pointers: Vec<PointerCase>,
    }

    #[derive(Deserialize)]
    struct TargetCase {
        name: String,
        steps: Vec<Step>,
    }

    /// One thing a client did, then what holds after it.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Step {
        action: String,
        session: u64,
        #[serde(default)]
        stream: u32,
        #[serde(default)]
        window: u32,
        #[serde(default)]
        is_on: bool,
        /// `[session, stream, window]`.
        target: Option<(u64, u32, u32)>,
        #[serde(default)]
        roles: Vec<(u64, PointerRole)>,
        /// `[session, window, session or 0, stream]`.
        #[serde(default)]
        operated: Vec<(u64, u32, u64, u32)>,
    }

    #[derive(Deserialize)]
    struct PointerCase {
        name: String,
        steps: Vec<PointerStep>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PointerStep {
        /// Set for a move of the client's own; nothing is asked then.
        own_move: Option<Message>,
        role: Option<PointerRole>,
        location: Option<(f64, f64)>,
        #[serde(default)]
        places: Vec<Place>,
        preferred: Option<u32>,
        since_own_input: Option<f64>,
        #[serde(default)]
        messages: Vec<Message>,
    }

    fn fixture() -> Fixture {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/control-target.json");
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn the_targets_shared_with_swift() {
        let fixture = fixture();
        assert!(fixture.targets.len() >= 7);
        for case in &fixture.targets {
            let mut book = ControlTarget::<u64>::default();
            for (index, step) in case.steps.iter().enumerate() {
                let label = format!("{} #{index}", case.name);
                match step.action.as_str() {
                    "choose" => book.choose(step.session, step.stream, step.window, step.is_on),
                    "active" => book.set_active(step.session, step.stream, step.is_on),
                    "follow" => book.follow(step.session, step.stream, step.window),
                    "endStream" => book.end_stream(step.session, step.stream),
                    "controlsOnly" => book.set_controls_only(step.session, step.is_on),
                    "endSession" => book.end_session(step.session),
                    "pointer" => book.note_pointer(step.session),
                    other => panic!("{label}: {other}"),
                }
                let as_tuple = |viewed: Viewed<u64>| (viewed.session, viewed.stream_id, viewed.window_id);
                assert_eq!(book.target().map(as_tuple), step.target, "{label}");
                for (session, role) in &step.roles {
                    assert_eq!(book.pointer_role(*session), *role, "{label}: role of {session}");
                }
                for (session, window, owner, stream) in &step.operated {
                    let found = book.operated_view(*session, *window).map_or((0, 0), |viewed| (viewed.session, viewed.stream_id));
                    assert_eq!(found, (*owner, *stream), "{label}: operated {session} {window}");
                }
            }
        }
    }

    #[test]
    fn the_pointer_reports_shared_with_swift() {
        let fixture = fixture();
        assert_eq!((fixture.gone_time, fixture.own_input_time, fixture.tolerance), (GONE_TIME, OWN_INPUT_TIME, TOLERANCE));
        assert!(fixture.pointers.len() >= 6);
        for case in &fixture.pointers {
            let mut report = PointerReport::default();
            for (index, step) in case.steps.iter().enumerate() {
                if let Some(own) = &step.own_move {
                    report.note_own_move(own.stream_id, own.position.unwrap());
                    continue;
                }
                let (x, y) = step.location.unwrap();
                let messages =
                    report.messages(step.role.unwrap(), Point { x, y }, &step.places, step.preferred, step.since_own_input);
                assert_eq!(messages, step.messages, "{} #{index}", case.name);
            }
        }
    }

    #[test]
    fn an_ended_stream_has_nothing_taken_away() {
        let mut report = PointerReport::default();
        let places = [Place { stream_id: 1, frame: Rect::new(0.0, 0.0, 100.0, 100.0), is_dialog: false }];
        let at = Point { x: 50.0, y: 50.0 };
        assert_eq!(report.messages(PointerRole::Display, at, &places, Some(1), None).len(), 1);
        report.end_stream(1);
        assert!(report.messages(PointerRole::None, at, &[], None, None).is_empty());
        assert_eq!(report.messages(PointerRole::Display, at, &places, Some(1), None).len(), 1);
        report.reset();
        assert_eq!(report.messages(PointerRole::Display, at, &places, Some(1), None).len(), 1);
    }
}
