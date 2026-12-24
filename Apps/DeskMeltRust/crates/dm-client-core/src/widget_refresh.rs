//! When a connection asks for the widget list and pictures (G-102), `DMClient/WidgetRefresh.swift`. While the widgets are
//! shown and the connection is up, the list is asked for once, then the pictures: every `INTERVAL` seconds for the
//! overlay, once for the picker, never for a picker that shows only titles. A request waits for the answer to the previous
//! one (or `ANSWER_TIMEOUT`); a list of more widgets than one request may name
//! (`WidgetPictureRequest::MOST_WINDOW_IDS`) is pictured in several requests, one after the other. Losing the connection
//! forgets the list (a server numbers its lists from 1 on each connection) but not that the widgets are shown, so
//! `connected` lists them again. Pictures of an older list are dropped, and a newer list ends the wait for them; an answer
//! that does not name the windows asked for asks for the list again at once. A failed picture lets the round go on (the
//! rest of a long list is still asked for, F10) and asks for the list again at its end; when that list wants the same
//! widgets, their pictures wait for the interval. The picker takes a failed round again once per show, then keeps what it
//! has. Each `show` takes a new token, and `hide` ends only the show it names.

use dm_protocol::WidgetPictureRequest;

pub const INTERVAL: f64 = 2.0;
pub const ANSWER_TIMEOUT: f64 = 10.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    List,
    Pictures { generation: u32, window_ids: Vec<u32> },
}

/// What the widgets on screen need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The overlay: the chosen widgets' pictures, kept fresh.
    #[default]
    Overlay,
    /// The picker with pictures: every widget pictured once (Codex R7: the plan's "once when it opens").
    Picker,
    /// A picker that shows only the titles (Windows): the list alone.
    Titles,
}

impl Mode {
    /// The fixture's name of the mode.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "overlay" => Some(Self::Overlay),
            "picker" => Some(Self::Picker),
            "titles" => Some(Self::Titles),
            _ => None,
        }
    }
}

// parity: P-widget-refresh
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetRefresh {
    is_shown: bool,
    mode: Mode,
    token: u64,
    is_connected: bool,
    generation: Option<u32>,
    wanted: Vec<u32>,
    /// The windows of the pictures request on its way.
    asked: Vec<u32>,
    list_asked_at: Option<f64>,
    pictures_asked_at: Option<f64>,
    /// The list the pictures request on its way belongs to.
    asked_generation: Option<u32>,
    /// The show the pictures request on its way was made for.
    asked_token: Option<u64>,
    last_pictures_at: Option<f64>,
    /// Where in `wanted` the next request of this round starts (0: a new round).
    next_index: usize,
    /// Every wanted widget of this list was pictured (what the picker needs).
    is_round_done: bool,
    /// The list is asked for again because a picture was missing.
    lists_after_failure: bool,
    /// A picture of this round was missing: the list is asked for again at the round's end.
    round_had_failure: bool,
    /// How many failed rounds the picker of this show still takes again.
    picker_retakes_left: u32,
}

impl WidgetRefresh {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The token of the latest `show`.
    pub fn token(&self) -> u64 {
        self.token
    }

    /// Whether the connection is up (after the hello's answer) and the server offers widgets.
    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    /// The generation of the last list, none before one came.
    pub fn generation(&self) -> Option<u32> {
        self.generation
    }

    /// The windows of the pictures request on its way.
    pub fn asked(&self) -> &[u32] {
        &self.asked
    }

    /// The widgets come on screen, under a new token: the list is asked for again (it may have changed while hidden).
    pub fn show(&mut self, now: f64, mode: Mode) -> Option<Request> {
        self.is_shown = true;
        self.mode = mode;
        self.token += 1;
        self.lists_after_failure = false;
        self.is_round_done = false;
        self.next_index = 0;
        self.round_had_failure = false;
        self.picker_retakes_left = 1;
        self.ask_list(now)
    }

    /// The widgets of the show `token` leave the screen; answers on their way still land. False when a later show has
    /// taken over, which goes on.
    pub fn hide(&mut self, token: u64) -> bool {
        if token != self.token {
            return false;
        }
        self.is_shown = false;
        true
    }

    /// The connection was lost: the list and the requests on their way are forgotten, whether the widgets are shown is not.
    pub fn disconnected(&mut self) {
        *self = Self {
            is_shown: self.is_shown,
            mode: self.mode,
            token: self.token,
            picker_retakes_left: self.picker_retakes_left,
            ..Self::default()
        };
    }

    /// The connection is up (or back): widgets still shown are listed again.
    pub fn connected(&mut self, now: f64) -> Option<Request> {
        self.is_connected = true;
        self.ask_list(now)
    }

    /// A list arrived; `wanted` are the widgets of it to picture.
    pub fn listed(&mut self, generation: u32, wanted: Vec<u32>, now: f64) -> Option<Request> {
        self.list_asked_at = None;
        let wanted = if self.mode == Mode::Titles { Vec::new() } else { wanted };
        let waits = self.lists_after_failure && wanted == self.wanted;
        self.lists_after_failure = false;
        // The pictures of an older list will be dropped: their answer is not waited for (Codex R6).
        if self.asked_generation != Some(generation) {
            self.pictures_asked_at = None;
            self.asked.clear();
        }
        if wanted != self.wanted || self.generation != Some(generation) {
            self.next_index = 0;
            self.is_round_done = false;
            self.round_had_failure = false;
        }
        self.generation = Some(generation);
        self.wanted = wanted;
        self.ask_pictures(now, waits)
    }

    /// Whether pictures answered for `generation` belong to the current list.
    pub fn accepts(&self, generation: u32) -> bool {
        self.generation == Some(generation)
    }

    /// Pictures arrived for `window_ids` (in the answer's order); `all_succeeded` is false when one of them is missing. An
    /// answer to an older list is dropped; one naming a newer list or other windows than asked asks for the list again.
    /// The rest of a long list is asked for at once, also after a missing picture, which asks for the list again at the
    /// round's end.
    pub fn pictured(&mut self, generation: u32, window_ids: &[u32], all_succeeded: bool, now: f64) -> Option<Request> {
        if self.generation.is_some_and(|current| generation < current) {
            return None;
        }
        let was_asked = std::mem::take(&mut self.asked);
        let was_asked_for = self.asked_token.take();
        self.pictures_asked_at = None;
        self.asked_generation = None;
        // The answer to a request of an earlier show: its pictures land, but this show's round and retakes are its own
        // (a failure there must not use up the picker's retake, review aab214b..ccfcede, Codex R2). This show asked for the
        // list, whose pictures come next; with the list already here, its round starts now.
        if was_asked_for != Some(self.token) {
            return self.ask_pictures(now, false);
        }
        if !self.accepts(generation) || window_ids != was_asked.as_slice() {
            // An answer of the current list naming other windows, not a newer list: its pictures then keep the interval.
            self.lists_after_failure = self.accepts(generation);
            self.next_index = 0;
            self.round_had_failure = false;
            return self.ask_list(now);
        }
        if was_asked != self.chunk(self.next_index) {
            // The wanted widgets changed while the request was on its way (another choice): a new round, at once.
            self.next_index = 0;
            self.is_round_done = false;
            self.round_had_failure = false;
            return self.ask_pictures(now, false);
        }
        if !all_succeeded {
            self.round_had_failure = true;
        }
        self.next_index += was_asked.len();
        if self.next_index < self.wanted.len() {
            return self.ask_pictures(now, false);
        }
        self.next_index = 0;
        if !self.round_had_failure {
            self.is_round_done = true;
            return None;
        }
        self.round_had_failure = false;
        if self.mode != Mode::Overlay {
            // The picker takes a failed round again once, then keeps what it has.
            if self.picker_retakes_left == 0 {
                self.is_round_done = true;
                return None;
            }
            self.picker_retakes_left -= 1;
        }
        // A missing picture of the current list: the list again, whose pictures then keep the interval.
        self.lists_after_failure = true;
        self.ask_list(now)
    }

    /// Called about every half second while shown.
    pub fn tick(&mut self, now: f64) -> Option<Request> {
        if !self.is_shown || !self.is_connected {
            return None;
        }
        if let Some(asked) = self.list_asked_at {
            if now - asked < ANSWER_TIMEOUT {
                return None;
            }
            self.list_asked_at = None;
            return self.ask_list(now);
        }
        self.ask_pictures(now, true)
    }

    fn ask_list(&mut self, now: f64) -> Option<Request> {
        if !self.is_shown || !self.is_connected {
            return None;
        }
        if self.list_asked_at.is_some_and(|asked| now - asked < ANSWER_TIMEOUT) {
            return None;
        }
        self.list_asked_at = Some(now);
        Some(Request::List)
    }

    fn ask_pictures(&mut self, now: f64, waits_for_interval: bool) -> Option<Request> {
        let generation = self.generation?;
        if !self.is_shown || self.list_asked_at.is_some() || self.wanted.is_empty() {
            return None;
        }
        if self.pictures_asked_at.is_some_and(|asked| now - asked < ANSWER_TIMEOUT) {
            return None;
        }
        // The picker's candidates are pictured once; the overlay's again after the interval.
        if self.mode != Mode::Overlay && self.is_round_done {
            return None;
        }
        if self.next_index == 0 {
            if waits_for_interval && self.last_pictures_at.is_some_and(|last| now - last < INTERVAL) {
                return None;
            }
            self.last_pictures_at = Some(now);
        }
        let window_ids = self.chunk(self.next_index);
        self.pictures_asked_at = Some(now);
        self.asked_generation = Some(generation);
        self.asked_token = Some(self.token);
        self.asked = window_ids.clone();
        Some(Request::Pictures { generation, window_ids })
    }

    /// The wanted widgets one request starting at `index` names.
    fn chunk(&self, index: usize) -> Vec<u32> {
        let end = self.wanted.len().min(index + WidgetPictureRequest::MOST_WINDOW_IDS);
        self.wanted.get(index..end).map(<[u32]>::to_vec).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn request(value: &Value) -> Option<Request> {
        if value.as_str() == Some("list") {
            return Some(Request::List);
        }
        let object = value.as_object()?;
        Some(Request::Pictures {
            generation: object["generation"].as_u64()? as u32,
            window_ids: object["windowIDs"].as_array()?.iter().map(|v| v.as_u64().unwrap() as u32).collect(),
        })
    }

    #[test]
    fn shared_walks() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/widgets/refresh.json")).unwrap();
        assert_eq!(fixture["interval"].as_f64(), Some(INTERVAL));
        assert_eq!(fixture["answerTimeout"].as_f64(), Some(ANSWER_TIMEOUT));
        assert_eq!(fixture["mostWindowIDs"].as_u64(), Some(WidgetPictureRequest::MOST_WINDOW_IDS as u64));
        for walk in fixture["walks"].as_array().unwrap() {
            let mut refresh = WidgetRefresh::new();
            for (index, step) in walk["steps"].as_array().unwrap().iter().enumerate() {
                let now = step["now"].as_f64().unwrap_or(0.0);
                let got = match step["do"].as_str().unwrap() {
                    "show" => {
                        let mode = step["mode"].as_str().map(|name| Mode::named(name).unwrap()).unwrap_or_default();
                        let got = refresh.show(now, mode);
                        if let Some(token) = step["token"].as_u64() {
                            assert_eq!(refresh.token(), token, "{} step {index}", walk["name"]);
                        }
                        got
                    }
                    "hide" => {
                        let token = step["token"].as_u64().unwrap_or(refresh.token());
                        let hidden = refresh.hide(token);
                        if let Some(expect) = step["hides"].as_bool() {
                            assert_eq!(hidden, expect, "{} step {index}", walk["name"]);
                        }
                        continue;
                    }
                    "connected" => refresh.connected(now),
                    "disconnected" => {
                        refresh.disconnected();
                        continue;
                    }
                    "tick" => refresh.tick(now),
                    "listed" => refresh.listed(
                        step["generation"].as_u64().unwrap() as u32,
                        step["wanted"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect(),
                        now,
                    ),
                    "pictured" => {
                        let generation = step["generation"].as_u64().unwrap() as u32;
                        if let Some(accepts) = step["accepts"].as_bool() {
                            assert_eq!(refresh.accepts(generation), accepts, "{} step {index}", walk["name"]);
                        }
                        // The answer names the windows asked for unless the step says otherwise.
                        let window_ids: Vec<u32> = match step["windowIDs"].as_array() {
                            Some(ids) => ids.iter().map(|v| v.as_u64().unwrap() as u32).collect(),
                            None => refresh.asked().to_vec(),
                        };
                        refresh.pictured(generation, &window_ids, step["allSucceeded"].as_bool().unwrap_or(true), now)
                    }
                    other => panic!("unknown step {other}"),
                };
                assert_eq!(got, request(&step["expect"]), "{} step {index}", walk["name"]);
            }
        }
    }
}
