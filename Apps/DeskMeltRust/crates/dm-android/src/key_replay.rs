//! Replays a recording of the Android client's hardware keys (G-89 Phase 2, `dm_client_core::key_recording`) into the stage's
//! key handling: each Rust call the app made for a key, with what it passed, in order, against a fresh `StageKeys` and the
//! keyboard decision (`keyboard_identification::resolve`) made from the recording's context. Kotlin's own branches (an Esc
//! HyperOS turned into Back, the release of a stage shortcut, the text the device's input method typed) are not replayed: the
//! recording shows what came of them (`handled`, and which calls were made at all).

use std::collections::BTreeMap;
use std::sync::Arc;

use dm_client_core::hardware_keys::stage_shortcut;
use dm_client_core::key_recording::{AndroidCall, AndroidDid, AndroidRecording, observed_differences};
use dm_client_core::keyboard_identification::{KeyboardEvidence, resolve};

use crate::key_remap_store::KeyRemapStore;
use crate::keys::StageKeys;
use crate::palette_store::PaletteStore;

/// What the replay did for each key of the recording: the same calls with the replay's answers, and Kotlin's `handled` as
/// recorded.
pub fn replay_android(recording: &AndroidRecording) -> Vec<AndroidDid> {
    let context = &recording.context;
    let remap = KeyRemapStore::in_memory();
    for rule in &context.remap_rules {
        remap.add(context.server, *rule);
    }
    let mut keys = StageKeys::new(Arc::new(PaletteStore::in_memory()), Arc::new(remap));
    let mut evidence: BTreeMap<String, KeyboardEvidence> = context.evidence.clone();
    recording
        .events
        .iter()
        .map(|event| {
            let input = event.input.key_input();
            let Some(recorded) = &event.did else { return AndroidDid { calls: Vec::new(), handled: false } };
            // `Session::layout_for_key`: the key is noted as evidence of the keyboard, then the layout that applies is decided.
            let mut layout_for_key = || {
                let shown = evidence.entry(event.input.device.clone()).or_default();
                shown.note(&input, event.input.unicode_char);
                resolve(context.keyboard_layout, context.identified.get(&event.input.device).copied(), shown)
            };
            let calls = recorded
                .calls
                .iter()
                .map(|call| match call {
                    AndroidCall::LocalIme { composing, .. } => {
                        let resolved = layout_for_key();
                        let remote = keys.local_ime_key_is_remote(input, resolved.is_jis, context.server, *composing);
                        AndroidCall::LocalIme { composing: *composing, remote }
                    }
                    AndroidCall::StageShortcut { .. } => AndroidCall::StageShortcut { shortcut: stage_shortcut(input, keys.locked_flags()) },
                    AndroidCall::HardwareKey { local_input, .. } => {
                        let resolved = layout_for_key();
                        let events = keys.hardware_key(input, resolved.is_jis, context.server, *local_input);
                        AndroidCall::HardwareKey {
                            local_input: *local_input,
                            is_jis: resolved.is_jis,
                            keyboard_type: resolved.keyboard_type,
                            sent: events.is_some(),
                            out: events.unwrap_or_default(),
                        }
                    }
                })
                .collect();
            AndroidDid { calls, handled: recorded.handled }
        })
        .collect()
}

/// Replays the recording and compares it with what the device did (`did`) and what the server saw (`observed`): every
/// difference, or nothing when the replay gives what the device gave.
pub fn check_android(recording: &AndroidRecording) -> Vec<String> {
    let mut differences = Vec::new();
    if recording.context.locked_modifiers != 0 {
        // The bar's locked modifiers would have to be locked first; no recording needs it yet.
        differences.push(format!("the bar held modifiers {:#x}: the replay does not lock them", recording.context.locked_modifiers));
        return differences;
    }
    let replayed = replay_android(recording);
    for (index, (event, replay)) in recording.events.iter().zip(&replayed).enumerate() {
        if let Some(did) = &event.did
            && did != replay
        {
            differences.push(format!("event {index} (t={:.3}, {:?}): the device did {did:?}, the replay {replay:?}", event.t, event.input));
        }
    }
    if let Some(observed) = &recording.observed {
        let sent: Vec<_> = replayed
            .iter()
            .flat_map(|did| &did.calls)
            .flat_map(|call| match call {
                AndroidCall::HardwareKey { out, .. } => out.clone(),
                _ => Vec::new(),
            })
            .collect();
        differences.extend(observed_differences(recording.context.server, observed, &sent));
    }
    differences
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_client_core::key_recording::{
        AndroidContext, AndroidKeyAction, AndroidKeyIn, AndroidKeyPath, AndroidRecorderLine, FORMAT, RecordedEvent, Recording, read_android,
    };
    use dm_core::keymap::mac;
    use dm_protocol::{InputEvent, ServerPlatform};

    /// META_CTRL_ON | META_CTRL_LEFT_ON, META_ALT_ON | META_ALT_LEFT_ON, META_META_ON | META_META_LEFT_ON.
    const CTRL: i32 = 0x1000 | 0x2000;
    const ALT: i32 = 0x02 | 0x10;
    const META: i32 = 0x10000 | 0x20000;

    fn key(scan_code: i32, key_code: i32, meta_state: i32, is_down: bool) -> AndroidKeyIn {
        AndroidKeyIn {
            path: AndroidKeyPath::PreIme,
            key_code,
            scan_code,
            meta_state,
            action: if is_down { AndroidKeyAction::Down } else { AndroidKeyAction::Up },
            repeat_count: 0,
            flags: 8,
            source: 0x101,
            device: "kbd-1".into(),
            unicode_char: 0,
        }
    }

    fn context() -> AndroidContext {
        AndroidContext {
            server: ServerPlatform::MacOs,
            keyboard_layout: Default::default(),
            identified: Default::default(),
            evidence: Default::default(),
            locked_modifiers: 0,
            remap_rules: Vec::new(),
        }
    }

    fn sent(out: Vec<InputEvent>) -> AndroidDid {
        AndroidDid {
            calls: vec![
                AndroidCall::StageShortcut { shortcut: None },
                AndroidCall::HardwareKey { local_input: false, is_jis: false, keyboard_type: None, sent: true, out },
            ],
            handled: true,
        }
    }

    fn recording(events: Vec<(AndroidKeyIn, AndroidDid)>) -> AndroidRecording {
        Recording {
            format: FORMAT,
            client: "android".into(),
            row: "hand-written".into(),
            machine: "android-tablet".into(),
            os: "Android".into(),
            keyboard: "a USB keyboard".into(),
            recorded_at: "2026-12-12".into(),
            source: "hand-written from dm-android's key handling".into(),
            known_defect: None,
            note: None,
            context: context(),
            events: events
                .into_iter()
                .enumerate()
                .map(|(index, (input, did))| RecordedEvent { t: index as f64 * 0.1, input, did: Some(did) })
                .collect(),
            observed: None,
        }
    }

    fn key_event(key_code: u16, is_down: bool, modifiers: u64) -> InputEvent {
        InputEvent::Key { key_code, is_down, is_repeat: false, modifiers }
    }

    /// Ctrl+A on a Mac server: the Ctrl key goes as ⌃ (the default mapping, a change of the flags) and A with it.
    fn control_a() -> AndroidRecording {
        use dm_core::keymap::flags;
        let control = flags::CONTROL;
        recording(vec![
            (key(29, 113, CTRL, true), sent(vec![InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: control }])),
            (key(30, 29, CTRL, true), sent(vec![key_event(0x00, true, control)])),
            (key(30, 29, CTRL, false), sent(vec![key_event(0x00, false, control)])),
            (key(29, 113, 0, false), sent(vec![InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: 0 }])),
        ])
    }

    #[test]
    fn a_recording_replays_as_the_device_did_it() {
        let recording = control_a();
        let differences = check_android(&recording);
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[test]
    fn a_change_of_what_was_sent_is_a_difference() {
        let mut recording = control_a();
        if let Some(AndroidCall::HardwareKey { out, .. }) = recording.events[1].did.as_mut().unwrap().calls.get_mut(1) {
            out[0] = key_event(0x0B, true, 0);
        }
        assert_eq!(check_android(&recording).len(), 1);
    }

    #[test]
    fn a_stage_shortcut_is_replayed_as_one() {
        use dm_client_core::hardware_keys::StageShortcut;
        // ⌃⌥⌘→ (scan 106) is the next window: Kotlin acts on it and sends nothing.
        let chord = CTRL | ALT | META;
        let did = AndroidDid { calls: vec![AndroidCall::StageShortcut { shortcut: Some(StageShortcut::NextWindow) }], handled: true };
        let recording = recording(vec![(key(106, 22, chord, true), did)]);
        assert!(check_android(&recording).is_empty(), "{:#?}", check_android(&recording));
    }

    #[test]
    fn a_japanese_key_settles_the_layout_for_the_keys_after_it() {
        // 変換 (scan 92) on an automatic layout: the keyboard is then a Japanese one, for the replay as on the device.
        let recording = recording(vec![(key(92, 214, 0, true), AndroidDid { calls: vec![], handled: true })]);
        let replay = replay_android(&recording);
        assert_eq!(replay[0].calls, vec![]);
        let mut with_call = recording.clone();
        with_call.events[0].did = Some(AndroidDid {
            calls: vec![AndroidCall::HardwareKey {
                local_input: false,
                is_jis: true,
                keyboard_type: Some(42),
                sent: true,
                out: vec![key_event(0x100, true, 0)],
            }],
            handled: true,
        });
        assert!(check_android(&with_call).is_empty(), "{:#?}", check_android(&with_call));
    }

    #[test]
    fn the_recorder_lines_read_back() {
        let line = AndroidRecorderLine::Event { time: 12, input: key(30, 29, 0, true), did: sent(Vec::new()) }.to_line();
        let back: AndroidRecorderLine = serde_json::from_str(&line).unwrap();
        assert_eq!(back, AndroidRecorderLine::Event { time: 12, input: key(30, 29, 0, true), did: sent(Vec::new()) });
        assert!(line.contains(r#""call":"hardwareKey""#), "{line}");
        let text = serde_json::to_string(&control_a()).unwrap();
        assert_eq!(read_android(&text).unwrap(), control_a());
        assert!(read_android(&text.replace(r#""client":"android""#, r#""client":"windows""#)).is_err());
    }

    /// `Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/android`.
    fn android_recordings() -> Vec<(String, String)> {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/android");
        let entries = std::fs::read_dir(&directory).unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
        let mut files: Vec<_> = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
            .collect();
        files.sort();
        files
            .into_iter()
            .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap()))
            .collect()
    }

    #[test]
    fn every_android_recording_replays_as_the_device_did_it() {
        let recordings = android_recordings();
        assert!(!recordings.is_empty(), "no recording to replay");
        let mut failures = Vec::new();
        for (name, text) in recordings {
            match read_android(&text) {
                Ok(recording) => {
                    let differences = check_android(&recording);
                    if !differences.is_empty() {
                        failures.push(format!("{name}:\n  {}", differences.join("\n  ")));
                    }
                }
                Err(error) => failures.push(format!("{name}: {error}")),
            }
        }
        assert!(failures.is_empty(), "{} of the recordings differ:\n{}", failures.len(), failures.join("\n"));
    }
}
