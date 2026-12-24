//! `DMClient/RemoteSizeLedger.swift`: what this device asked of a remote window's size in fit mode, and the size to give
//! back when it stops. Pure state, with the time passed in: the caller sends what it returns.

use std::time::{Duration, Instant};

use dm_protocol::Size;

/// Sizes closer than this are the same (points; the server works in whole pixels).
const TOLERANCE: f64 = 1.0;
/// A report matches a request within this (rounding of pixels to points).
const REACH_TOLERANCE: f64 = 2.0;
/// A request not answered by a report of its size within this long is taken as done: the server limited it (the screen
/// or the app's minimum size), or merged it into a later one. A later report of another size is then a change of its
/// own. A server busy with a modal dialog may answer later and be taken for such a change, which only means that
/// leaving Fit does not give the size back.
const ANSWER_PERIOD: Duration = Duration::from_secs(3);

/// A stage smaller than this (points) asks for nothing: it is only briefly that small (a rotation, the app coming back),
/// and the window must not be left too small to use.
pub const MINIMUM_STAGE: Size = Size { width: 200.0, height: 200.0 };
/// How long a stage's size must stay before it is asked for (a rotation or the keyboard changes it several times); the
/// Android stage waits this long (`ClientViewModel.resizeStage`).
pub const SETTLE_DELAY: Duration = Duration::from_millis(150);

fn is_same(a: Size, b: Size, tolerance: f64) -> bool {
    (a.width - b.width).abs() < tolerance && (a.height - b.height).abs() < tolerance
}

// parity: P-size-ledger
#[derive(Clone, Debug)]
pub struct RemoteSizeLedger {
    /// The size to restore: the window's own, from before this device first asked for another.
    original: Size,
    current: Size,
    /// The last size asked, which the window is on its way to.
    requested: Option<Size>,
    /// Everything asked (fits and restores) that the window has not been reported at yet, oldest first. Reports of the
    /// window's size come in the same order, so a report that matches one of them answers it (and those before it,
    /// which were overtaken); one that matches none while some are open is neither ours nor yet a change of its own.
    unanswered: Vec<(Size, Instant)>,
    has_resized: bool,
}

impl RemoteSizeLedger {
    pub fn new(initial: Size) -> Self {
        Self { original: initial, current: initial, requested: None, unanswered: Vec::new(), has_resized: false }
    }

    pub fn original(&self) -> Size {
        self.original
    }

    /// The size to ask the server for so that the window fills `stage`, or `None` when it is there or on its way (or the
    /// stage is smaller than `MINIMUM_STAGE`).
    pub fn request(&mut self, stage: Size, now: Instant) -> Option<Size> {
        if stage.width < MINIMUM_STAGE.width || stage.height < MINIMUM_STAGE.height {
            return None;
        }
        let size = Size::new(stage.width.round(), stage.height.round());
        if is_same(size, self.requested.unwrap_or(self.current), TOLERANCE) {
            return None;
        }
        self.asked(size, now);
        self.has_resized = true;
        Some(size)
    }

    /// The window's size as the server reports it (also with every title or position change, at the same size).
    /// - A report that answers something asked is ours.
    /// - Otherwise, with nothing asked and not answered, the app or the user changed the size: it is the one to restore
    ///   from now on, whether the window is kept (Keep mode) or was fitted before (an app launched through DeskMelt
    ///   opens as a small splash window and grows by itself, which must not become the "original").
    pub fn remote_changed(&mut self, size: Size, now: Instant) {
        let previous = self.current;
        self.current = size;
        self.forget_stale_requests(now);
        if let Some(index) = self.unanswered.iter().position(|(asked, _)| is_same(*asked, size, REACH_TOLERANCE)) {
            self.unanswered.drain(..=index);
            return;
        }
        if !self.unanswered.is_empty() || is_same(size, previous, TOLERANCE) {
            return;
        }
        self.original = size;
        self.has_resized = false;
        self.requested = None;
    }

    /// A new stream replaces the old one: the next fit is asked for again, and what was asked of the old one is not
    /// answered any more.
    pub fn reconnected(&mut self) {
        self.requested = None;
        self.unanswered.clear();
    }

    /// The size to give the window back, or `None` when this device never changed it (or it is already there).
    pub fn restore(&mut self, now: Instant) -> Option<Size> {
        if !self.has_resized {
            return None;
        }
        self.has_resized = false;
        let heading = self.requested.unwrap_or(self.current);
        if is_same(heading, self.original, TOLERANCE) {
            self.requested = Some(self.original);
            return None;
        }
        self.asked(self.original, now);
        Some(self.original)
    }

    fn asked(&mut self, size: Size, now: Instant) {
        self.forget_stale_requests(now);
        self.requested = Some(size);
        self.unanswered.push((size, now));
    }

    fn forget_stale_requests(&mut self, now: Instant) {
        self.unanswered.retain(|(_, asked)| now.saturating_duration_since(*asked) <= ANSWER_PERIOD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scenarios of `Tests/Fixtures/client/size-ledger.json`, run by the Swift `RemoteSizeLedgerTests` too.
    #[test]
    fn shared_scenarios() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/size-ledger.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let size = |value: &serde_json::Value| value.as_array().map(|v| Size::new(v[0].as_f64().unwrap(), v[1].as_f64().unwrap()));
        let scenarios = fixture["scenarios"].as_array().unwrap();
        assert_eq!(scenarios.len(), 18);
        let start = Instant::now();
        for scenario in scenarios {
            let name = scenario["name"].as_str().unwrap();
            let mut ledger = RemoteSizeLedger::new(size(&scenario["initial"]).unwrap());
            for (index, op) in scenario["ops"].as_array().unwrap().iter().enumerate() {
                let now = start + Duration::from_millis(op["at"].as_u64().unwrap_or(0));
                if let Some(stage) = size(&op["request"]) {
                    assert_eq!(ledger.request(stage, now), size(&op["expected"]), "{name} #{index}");
                } else if let Some(reported) = size(&op["remote"]) {
                    ledger.remote_changed(reported, now);
                } else if op.get("reconnected").is_some() {
                    ledger.reconnected();
                } else if op.get("restore").is_some() {
                    assert_eq!(ledger.restore(now), size(&op["expected"]), "{name} #{index}");
                } else {
                    assert_eq!(Some(ledger.original()), size(&op["original"]), "{name} #{index}");
                }
            }
        }
    }
}
