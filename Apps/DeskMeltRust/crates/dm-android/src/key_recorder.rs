//! The hardware keys of the stage, recorded for the replay tests while a test asks for it (G-89 Phase 2,
//! `dm_client_core::key_recording`, `docs/plan/key-record-replay-20261212.md`).
//!
//! What a hardware key types is never logged (a password too), so this never records by default: only a debuggable build
//! allows it (`allow_key_recording`, called by the activity), and only while the test's trigger file `TRIGGER_FILE` in the
//! app's folder (put there with `adb shell run-as`, which only a debuggable app allows) gives an end time. The lines go to
//! `RECORD_FILE` next to it; the test takes the file and removes it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use dm_client_core::key_recording::{RECORD_FILE, TRIGGER_FILE, TriggerChange, TriggerState, read_trigger_file};

/// The trigger file is read again at most this often (a key handler must stay quick).
const CHECK_EVERY: Duration = Duration::from_secs(1);

struct Recorder {
    /// The app's folder: set only by a debuggable build.
    directory: Option<PathBuf>,
    checked_at: Option<Instant>,
    /// The trigger file as last read: its end is fixed when it is first read, and another text is another recording.
    trigger: TriggerState,
    /// How many recordings have started: a new one starts with a context line again.
    starts: u64,
    lines: Option<Sender<String>>,
    /// Device descriptors by the name the recordings give them (`kbd-1` …), in the order they were met.
    aliases: BTreeMap<String, String>,
}

static RECORDER: Mutex<Recorder> = Mutex::new(Recorder {
    directory: None,
    checked_at: None,
    trigger: TriggerState::new(),
    starts: 0,
    lines: None,
    aliases: BTreeMap::new(),
});

/// A debuggable build lets a test record the stage's hardware keys: `directory` is the app's folder (`Context.getFilesDir()`).
/// Nothing is recorded until the test's trigger file asks for it.
#[uniffi::export]
pub fn allow_key_recording(directory: String) {
    if let Ok(mut recorder) = RECORDER.lock() {
        recorder.directory = Some(PathBuf::from(directory));
    }
}

/// Which recording the keys go to now (it counts the triggers met, `TriggerState`), None when they are not recorded: the
/// trigger file is read again at most once a second, and the change is logged.
pub(crate) fn recording() -> Option<u64> {
    let Ok(mut recorder) = RECORDER.lock() else { return None };
    let directory = recorder.directory.clone()?;
    let now = Instant::now();
    if recorder.checked_at.is_none_or(|at| now.duration_since(at) >= CHECK_EVERY) {
        recorder.checked_at = Some(now);
        let trigger = directory.join(TRIGGER_FILE);
        // A file that cannot be read now changes nothing (`read_trigger_file`).
        let Some(text) = read_trigger_file(&trigger) else {
            return recorder.trigger.is_recording(SystemTime::now()).then_some(recorder.starts);
        };
        match recorder.trigger.read(text.as_deref(), SystemTime::now()) {
            TriggerChange::Started => {
                recorder.starts += 1;
                let until = recorder.trigger.until();
                let seconds = until.and_then(|until| until.duration_since(SystemTime::now()).ok()).unwrap_or_default().as_secs();
                log::info!("key recording on for {seconds} s: {}", directory.join(RECORD_FILE).display());
            }
            TriggerChange::Stopped => log::info!("key recording off"),
            TriggerChange::Same => {}
        }
    }
    recorder.trigger.is_recording(SystemTime::now()).then_some(recorder.starts)
}

/// The name a recording gives the keyboard `descriptor` (`none` for a key of no device).
pub(crate) fn alias(descriptor: &str) -> String {
    if descriptor.is_empty() {
        return "none".into();
    }
    let Ok(mut recorder) = RECORDER.lock() else { return "kbd-?".into() };
    let next = recorder.aliases.len() + 1;
    recorder.aliases.entry(descriptor.to_string()).or_insert_with(|| format!("kbd-{next}")).clone()
}

/// The descriptors the recordings have named so far, with their names.
pub(crate) fn aliases() -> Vec<(String, String)> {
    RECORDER.lock().map(|recorder| recorder.aliases.iter().map(|(raw, name)| (raw.clone(), name.clone())).collect()).unwrap_or_default()
}

/// Appends a line to the record file, on a thread of its own (the key handler does not wait for the file).
pub(crate) fn write(line: String) {
    let Ok(mut recorder) = RECORDER.lock() else { return };
    let Some(directory) = recorder.directory.clone() else { return };
    if recorder.lines.is_none() {
        let (sender, receiver) = channel();
        let path = directory.join(RECORD_FILE);
        std::thread::Builder::new().name("key recorder".into()).spawn(move || append(path, receiver)).ok();
        recorder.lines = Some(sender);
    }
    if let Some(lines) = &recorder.lines {
        let _ = lines.send(line);
    }
}

/// Writes what came, a batch at a time, opening the file for each batch (the test takes and removes it between runs).
fn append(path: PathBuf, receiver: Receiver<String>) {
    while let Ok(first) = receiver.recv() {
        let mut batch = vec![first];
        batch.extend(receiver.try_iter());
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
        match file {
            Ok(mut file) => {
                for line in batch {
                    let _ = writeln!(file, "{line}");
                }
            }
            Err(error) => log::warn!("key recording: {}: {error}", path.display()),
        }
    }
}
