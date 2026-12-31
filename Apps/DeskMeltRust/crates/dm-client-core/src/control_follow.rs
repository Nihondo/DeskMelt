//! `DMClient/ControlFollow.swift` (G-118): "Controls Only" on the client that has the keyboard, the trackpad and the game
//! pad: which remote window its input goes to, and which streams are opened and closed for that. Both are checked against
//! `Packages/DeskMeltKit/Tests/Fixtures/stage/control-follow.json`.
//!
//! Automatic is the window another client shows, as the server tells it (`ControlTarget`), or an entire screen while no
//! client shows any. Streams that were open before the mode stay open; those it opened go when it works on another one.

use dm_protocol::Rect;

/// What the user chose. An entire screen is a window as well (`WindowInfo::is_display`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Automatic,
    Window(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Ask the server for the window's stream.
    Open(u32),
    /// The window has a stream: input goes there from now on.
    Show(u32),
    /// End the stream; the remote window stays.
    Close(u32),
}

// parity: P-control-follow
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlFollow {
    choice: Choice,
    /// The window another client shows; `None` while none does.
    target: Option<u32>,
    /// The window input goes to.
    shown: Option<u32>,
    open: Vec<u32>,
    /// The streams opened for the mode.
    owned: Vec<u32>,
    /// The windows whose streams were asked for and are on the way, the oldest first.
    requested: Vec<u32>,
    /// Windows that could not be opened, or closed, since the target or the choice last changed.
    refused: Vec<u32>,
    displays: Vec<u32>,
    frontmost: Option<u32>,
    has_list: bool,
    /// The server tells the target.
    follows_others: bool,
    /// It has not yet: nothing is opened until then.
    is_waiting: bool,
}

impl ControlFollow {
    /// How far the pointer goes for a slow finger, and a scroll for two: there is no picture here whose scale it could
    /// follow, and that of the small screen of a phone would make it too fast to aim with.
    pub const REMOTE_POINTS_PER_FINGER_POINT: f64 = 2.0;

    /// `open` are the windows that have a stream, `shown` the one on the stage. `follows_others`: the server tells the
    /// target (`HelloAck::supports_controls_only`).
    pub fn new(open: Vec<u32>, shown: Option<u32>, follows_others: bool) -> Self {
        Self { open, shown, follows_others, is_waiting: follows_others, ..Self::default() }
    }

    pub fn choice(&self) -> Choice {
        self.choice
    }

    pub fn target(&self) -> Option<u32> {
        self.target
    }

    pub fn shown(&self) -> Option<u32> {
        self.shown
    }

    fn is_refused(&self, window: u32) -> bool {
        self.refused.contains(&window)
    }

    /// The window input should go to; `None` while that is not known.
    fn wanted(&self) -> Option<u32> {
        if let Choice::Window(id) = self.choice
            && !self.is_refused(id)
        {
            return Some(id);
        }
        if self.is_waiting || !self.has_list {
            return None;
        }
        if let Some(target) = self.target.filter(|id| !self.is_refused(*id)) {
            return Some(target);
        }
        let display = self.displays.iter().copied().find(|id| !self.is_refused(*id));
        display.or(self.frontmost.filter(|id| !self.is_refused(*id)))
    }

    fn settle(&mut self) -> Vec<Action> {
        let Some(wanted) = self.wanted() else { return Vec::new() };
        if !self.open.contains(&wanted) {
            if self.requested.contains(&wanted) {
                return Vec::new();
            }
            self.requested.push(wanted);
            return vec![Action::Open(wanted)];
        }
        let mut actions = Vec::new();
        if self.shown != Some(wanted) {
            self.shown = Some(wanted);
            actions.push(Action::Show(wanted));
        }
        let done: Vec<u32> = self.owned.iter().copied().filter(|id| *id != wanted).collect();
        self.owned.retain(|id| *id == wanted);
        self.open.retain(|id| !done.contains(id));
        actions.extend(done.into_iter().map(Action::Close));
        actions
    }

    /// The server's windows: its entire screens, the main one first, and the window in front.
    pub fn listed(&mut self, displays: Vec<u32>, frontmost: Option<u32>) -> Vec<Action> {
        self.displays = displays;
        self.frontmost = frontmost;
        self.has_list = true;
        self.settle()
    }

    /// The server tells which window another client shows.
    pub fn told(&mut self, target: Option<u32>) -> Vec<Action> {
        self.target = target;
        self.is_waiting = false;
        self.refused.clear();
        self.settle()
    }

    pub fn choose(&mut self, choice: Choice) -> Vec<Action> {
        self.choice = choice;
        self.refused.clear();
        self.settle()
    }

    /// A window's stream has started, and the window is on the stage now.
    pub fn opened(&mut self, window: u32) -> Vec<Action> {
        self.requested.retain(|id| *id != window);
        if !self.open.contains(&window) {
            self.open.push(window);
            self.owned.push(window);
        }
        self.shown = Some(window);
        self.settle()
    }

    /// The server sent an error: `window` is the one it could not open, `None` when it does not say. A server that tells the
    /// target always says it, so its other errors are about something else; an older one answers in the order it was asked.
    pub fn failed(&mut self, window: Option<u32>) -> Vec<Action> {
        let oldest = if self.follows_others { None } else { self.requested.first().copied() };
        let Some(lost) = window.or(oldest).filter(|id| self.requested.contains(id)) else { return Vec::new() };
        self.requested.retain(|id| *id != lost);
        self.lose(lost)
    }

    /// A window's stream ended: the window closed, or it did not come back after a reconnect.
    pub fn ended(&mut self, window: u32) -> Vec<Action> {
        if !self.open.contains(&window) {
            return Vec::new();
        }
        self.open.retain(|id| *id != window);
        self.owned.retain(|id| *id != window);
        if self.shown == Some(window) {
            self.shown = None;
        }
        self.lose(window)
    }

    fn lose(&mut self, window: u32) -> Vec<Action> {
        if self.choice == Choice::Window(window) {
            self.choice = Choice::Automatic;
        }
        self.refused.push(window);
        self.settle()
    }

    /// The stream shows another window now (a native tab took the place of the one before).
    pub fn renamed(&mut self, old: u32, new: u32) {
        for id in self.open.iter_mut().chain(self.owned.iter_mut()).chain(self.shown.iter_mut()).chain(self.target.iter_mut()) {
            if *id == old {
                *id = new;
            }
        }
        if self.choice == Choice::Window(old) {
            self.choice = Choice::Window(new);
        }
    }

    /// The user's own operation brought up a window, and no other client shows the one it was made in: a chosen window gives
    /// way to it, since the keys go there now. On an entire screen the new window is in what is worked on already.
    pub fn opened_by_input(&mut self, window: u32) -> Vec<Action> {
        match self.choice {
            Choice::Window(id) if !self.displays.contains(&id) => self.choose(Choice::Window(window)),
            _ => Vec::new(),
        }
    }

    /// The connection was lost; its windows wait for their streams.
    pub fn disconnected(&mut self) {
        self.requested.clear();
        self.has_list = false;
    }

    /// The connection is back. `keeps_windows` is false when the server was restarted, which closes every window.
    pub fn connected(&mut self, follows_others: bool, keeps_windows: bool) {
        self.follows_others = follows_others;
        self.is_waiting = follows_others;
        self.target = None;
        self.refused.clear();
        if keeps_windows {
            return;
        }
        self.open.clear();
        self.owned.clear();
        self.shown = None;
        if matches!(self.choice, Choice::Window(id) if !self.displays.contains(&id)) {
            self.choice = Choice::Automatic;
        }
    }

    /// The mode ends: the streams opened for it go.
    pub fn finish(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.owned).into_iter().map(Action::Close).collect()
    }

    /// The other entire screens as shares of the one the pointer is on (outside 0…1): it goes on to them, as a mouse does.
    pub fn neighbors(display: Rect, displays: &[Rect]) -> Vec<Rect> {
        let (width, height) = (display.size.width, display.size.height);
        if width <= 0.0 || height <= 0.0 {
            return Vec::new();
        }
        displays
            .iter()
            .filter(|other| **other != display && other.size.width > 0.0 && other.size.height > 0.0)
            .map(|other| {
                Rect::new(
                    (other.origin.x - display.origin.x) / width,
                    (other.origin.y - display.origin.y) / height,
                    other.size.width / width,
                    other.size.height / height,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/control-follow.json")).unwrap()
    }

    fn id(value: &Value) -> Option<u32> {
        value.as_u64().map(|id| id as u32)
    }

    fn ids(value: &Value) -> Vec<u32> {
        value.as_array().map(|list| list.iter().filter_map(id).collect()).unwrap_or_default()
    }

    fn describe(action: Action) -> Value {
        match action {
            Action::Open(id) => serde_json::json!(["open", id]),
            Action::Show(id) => serde_json::json!(["show", id]),
            Action::Close(id) => serde_json::json!(["close", id]),
        }
    }

    #[test]
    fn the_walks_shared_with_swift() {
        let fixture = fixture();
        let walks = fixture["walks"].as_array().unwrap();
        assert!(walks.len() >= 15);
        for walk in walks {
            let mut follow = ControlFollow::new(ids(&walk["open"]), id(&walk["shown"]), walk["followsOthers"].as_bool().unwrap());
            for (index, step) in walk["steps"].as_array().unwrap().iter().enumerate() {
                let label = format!("{} #{index} {}", walk["name"], step["op"]);
                let window = id(&step["window"]);
                let flag = |name: &str| step[name].as_bool().unwrap();
                let actions = match step["op"].as_str().unwrap() {
                    "listed" => follow.listed(ids(&step["displays"]), id(&step["frontmost"])),
                    "told" => follow.told(id(&step["target"])),
                    "choose" => follow.choose(window.map_or(Choice::Automatic, Choice::Window)),
                    "opened" => follow.opened(window.unwrap()),
                    "failed" => follow.failed(window),
                    "ended" => follow.ended(window.unwrap()),
                    "renamed" => {
                        follow.renamed(window.unwrap(), id(&step["to"]).unwrap());
                        Vec::new()
                    }
                    "openedByInput" => follow.opened_by_input(window.unwrap()),
                    "disconnected" => {
                        follow.disconnected();
                        Vec::new()
                    }
                    "connected" => {
                        follow.connected(flag("followsOthers"), flag("keepsWindows"));
                        Vec::new()
                    }
                    "finish" => follow.finish(),
                    other => panic!("{label}: unknown step {other}"),
                };
                assert_eq!(Value::Array(actions.into_iter().map(describe).collect()), step["do"], "{label}");
                assert_eq!(follow.shown(), id(&step["shown"]), "{label}: shown");
                assert_eq!(follow.choice(), id(&step["choice"]).map_or(Choice::Automatic, Choice::Window), "{label}: choice");
            }
        }
    }

    #[test]
    fn the_screens_beside_one() {
        fn rect(value: &Value) -> Rect {
            let at = |index: usize| value[index].as_f64().unwrap();
            Rect::new(at(0), at(1), at(2), at(3))
        }
        for case in fixture()["neighbors"].as_array().unwrap() {
            let displays: Vec<Rect> = case["displays"].as_array().unwrap().iter().map(rect).collect();
            let areas: Vec<Rect> = case["areas"].as_array().unwrap().iter().map(rect).collect();
            assert_eq!(ControlFollow::neighbors(rect(&case["display"]), &displays), areas);
        }
        assert_eq!(Some(ControlFollow::REMOTE_POINTS_PER_FINGER_POINT), fixture()["remotePointsPerFingerPoint"].as_f64());
    }
}
