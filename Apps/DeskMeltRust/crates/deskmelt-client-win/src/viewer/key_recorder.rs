//! The key recorder for the replay tests (G-89 Phase 1, `docs/plan/key-record-replay-20261212.md`): while a test asks for it,
//! each key event of the remote window in front is written with what the hook did with it, so that the device's events can be
//! replayed into `KeyRouter` in unit tests (`dm_client_core::key_recording`).
//!
//! Off unless a test puts the trigger file (`key_recording::TRIGGER_FILE`, `{"until": <Unix seconds>}`) into the client's local
//! folder, and never for longer than `LONGEST_RECORDING`: recording is never on by default and does not outlive the test that
//! asked for it. Only the keys the hook routes for a viewer window are written (not the keys of other programs, a menu or the
//! key mapping page), to `key_recording::RECORD_FILE` next to the trigger, never to the log.

use std::cell::RefCell;
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use dm_client_core::key_recording::{RECORD_FILE, TRIGGER_FILE, TriggerChange, TriggerState, WindowsRecorderLine, read_trigger_file};

/// How often the trigger file is read again while keys come (a test that removes it stops the recording within this time).
const CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Recorder {
    checked_at: Option<Instant>,
    /// The trigger file as last read: its end is fixed when it is first read, and another text is another recording.
    trigger: TriggerState,
    /// How many recordings have started: a new one starts with a context line again.
    starts: u64,
    /// To the thread that appends the lines (the hook must not wait for the disk).
    lines: Option<Sender<String>>,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Which recording the key being handled goes to (it counts the triggers met, `TriggerState`), none when it is not to be
/// recorded: a test's trigger file asks for it and its time has not run out.
pub fn recording() -> Option<u64> {
    RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else { return None };
        let now = Instant::now();
        if recorder.checked_at.is_none_or(|at| now.duration_since(at) >= CHECK_INTERVAL) {
            recorder.checked_at = Some(now);
            // A file that cannot be read now changes nothing (`read_trigger_file`).
            let Some(text) = read_trigger_file(&crate::store::local().join(TRIGGER_FILE)) else {
                return recorder.trigger.is_recording(SystemTime::now()).then_some(recorder.starts);
            };
            match recorder.trigger.read(text.as_deref(), SystemTime::now()) {
                TriggerChange::Started => {
                    recorder.starts += 1;
                    let until = recorder.trigger.until();
                    let left = until.and_then(|until| until.duration_since(SystemTime::now()).ok()).unwrap_or_default().as_secs();
                    dm_win::log!("key recording on for {left} s: {}", record_path().display());
                }
                TriggerChange::Stopped => dm_win::log!("key recording off"),
                TriggerChange::Same => {}
            }
        }
        recorder.trigger.is_recording(SystemTime::now()).then_some(recorder.starts)
    })
}

/// Appends one line (only call it while `recording` gives one).
pub fn write(line: &WindowsRecorderLine) {
    RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else { return };
        let lines = recorder.lines.get_or_insert_with(|| {
            let (sender, receiver) = channel();
            std::thread::spawn(move || append(&receiver));
            sender
        });
        let _ = lines.send(line.to_line());
    });
}

fn record_path() -> std::path::PathBuf {
    crate::store::local().join(RECORD_FILE)
}

/// The file is opened for each batch of lines and closed again, so that a test can take it away between its runs.
fn append(lines: &Receiver<String>) {
    while let Ok(first) = lines.recv() {
        let mut text = first + "\n";
        while let Ok(more) = lines.try_recv() {
            text.push_str(&more);
            text.push('\n');
        }
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(record_path())
            .and_then(|mut file| file.write_all(text.as_bytes()));
        if let Err(error) = written {
            dm_win::log!("cannot write the key recording: {error}");
        }
    }
}
