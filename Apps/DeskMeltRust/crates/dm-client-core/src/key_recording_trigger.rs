//! When a client's key recorder runs (G-89): only while a test's trigger file asks for it, never longer than
//! `LONGEST_RECORDING` after the trigger was first read, and another trigger is another recording (`TriggerState`). The Windows and Android recorders use this, the iPad's
//! `KeyRecordingTrigger` (Swift) the same rule: both are tested against `Tests/Fixtures/input/key-recording-trigger.json`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

/// No recording lasts longer than this, whatever the trigger file says (one that a test left behind stops by itself).
// parity: P-key-recording-trigger
pub const LONGEST_RECORDING: Duration = Duration::from_secs(4 * 60 * 60);

/// Until when the trigger file's text asks the client to record: its `until`, but no later than `LONGEST_RECORDING` after `now`;
/// none when the text says nothing usable or the time has passed.
pub fn recording_until(trigger: &str, now: SystemTime) -> Option<SystemTime> {
    #[derive(Deserialize)]
    struct Trigger {
        until: u64,
    }
    let trigger: Trigger = serde_json::from_str(trigger).ok()?;
    let until = UNIX_EPOCH.checked_add(Duration::from_secs(trigger.until))?;
    (until > now).then(|| until.min(now + LONGEST_RECORDING))
}

/// What reading the trigger file again means for a recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerChange {
    Same,
    /// A recording starts: a trigger came, or another trigger took the place of the last one (a test removed it and put a new
    /// one with no key in between, so the recorder never read it gone). Its first key gets a context line again.
    Started,
    /// The recording ended: the trigger went, another one stops it, or its end came.
    Stopped,
}

/// The trigger file at `path`: `Some(Some(text))`, `Some(None)` when there is none, `None` when it could not be read now
/// (the reading is then skipped and nothing changes: a passing error must not stop a recording, nor give the same trigger
/// a new end when it is read again, review 2b84075..88e8c73, Codex R1).
pub fn read_trigger_file(path: &std::path::Path) -> Option<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// What a recorder knows of its trigger file between two readings. The end is fixed when a trigger is first read: reading the
/// same text again does not move it, so a trigger left behind stops after `LONGEST_RECORDING` and stays stopped until another
/// one (another text) comes (review 1e3d855..2b84075: the end moved on with each reading, so it never came).
// parity: P-key-recording-trigger
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriggerState {
    /// The trigger file's text at the last reading (none when there was no file).
    text: Option<String>,
    /// Until when that trigger asked to record, as it was when first read.
    until: Option<SystemTime>,
    /// Recording at the last reading.
    is_on: bool,
}

impl TriggerState {
    /// No trigger read yet.
    pub const fn new() -> Self {
        Self { text: None, until: None, is_on: false }
    }

    /// The trigger file read again at `now` (`text`, none when there is none): what that changes.
    pub fn read(&mut self, text: Option<&str>, now: SystemTime) -> TriggerChange {
        if text != self.text.as_deref() {
            self.text = text.map(str::to_string);
            self.until = text.and_then(|text| recording_until(text, now));
            if self.until.is_some() {
                self.is_on = true;
                return TriggerChange::Started;
            }
        }
        let is_on = self.is_recording(now);
        let was_on = std::mem::replace(&mut self.is_on, is_on);
        if was_on && !is_on {
            // Its end has come: this trigger never records again, even when the clock goes back (review 2b84075..88e8c73,
            // Codex R1). Another text starts another recording.
            self.until = None;
            TriggerChange::Stopped
        } else {
            TriggerChange::Same
        }
    }

    /// Whether keys are recorded at `now`.
    pub fn is_recording(&self, now: SystemTime) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    /// The end of the trigger in force.
    pub fn until(&self) -> Option<SystemTime> {
        self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Packages/DeskMeltKit/Tests/Fixtures/input/key-recording-trigger.json`, which the Swift tests read too.
    fn fixture() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../Packages/DeskMeltKit/Tests/Fixtures/input/key-recording-trigger.json");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))).unwrap()
    }

    #[test]
    fn the_ends_shared_with_swift() {
        let fixture = fixture();
        assert_eq!(fixture["longestSeconds"].as_u64(), Some(LONGEST_RECORDING.as_secs()));
        let cases = fixture["until"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let now = UNIX_EPOCH + Duration::from_secs(case["now"].as_u64().unwrap());
            let expected = case["expected"].as_u64().map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds));
            assert_eq!(recording_until(case["trigger"].as_str().unwrap(), now), expected, "{}", case["name"]);
        }
    }

    #[test]
    fn the_readings_shared_with_swift() {
        let fixture = fixture();
        let cases = fixture["readings"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mut state = TriggerState::default();
            for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                let now = UNIX_EPOCH + Duration::from_secs(step["now"].as_u64().unwrap());
                let expected = match step["change"].as_str().unwrap() {
                    "same" => TriggerChange::Same,
                    "started" => TriggerChange::Started,
                    "stopped" => TriggerChange::Stopped,
                    other => panic!("unknown change {other}"),
                };
                assert_eq!(state.read(step["trigger"].as_str(), now), expected, "{} step {index}", case["name"]);
                assert_eq!(state.is_recording(now), step["recording"].as_bool().unwrap(), "{} step {index}", case["name"]);
            }
        }
    }
}
