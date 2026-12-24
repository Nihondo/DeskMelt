//! Key events recorded on a device and replayed into the client's key handling (G-89, `docs/plan/key-record-replay-20261212.md`).
//!
//! A physical keyboard is needed to see what the OS hands the client (lock-like JIS keys on Windows, Android's pre-IME path,
//! iPad HID usages: injection does not reproduce them). What the client then does with those events needs no keyboard: the
//! events are recorded once where the client receives them and replayed here, with their own times. A recording is one row of
//! the key matrix (`docs/ref/key-matrix.json`): a context (the client's settings), the events, and what the client did with
//! each one (`did`, from the client's own recorder) and/or what the server saw in the end (`observed`, e.g. the key probe's key
//! downs). A replay that gives the same as the device is a faithful one; after that a change of the result is a regression.
//!
//! The recordings are `Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/<client>/*.json`: the Windows client's
//! low-level hook events (`client: "windows"`, replayed here) and the Android client's hardware keys (`client: "android"`,
//! replayed in `dm-android`, which has the stage's key handling).
//!
//! The Windows client records its own hook events only while a test asks it to (`recording_until`): the test puts the trigger
//! file `TRIGGER_FILE` with an end time into the client's local folder, and the client appends one `WindowsRecorderLine` per
//! event of the remote window in front to `RECORD_FILE` until then (`scripts/key_record.py from-matrix-run` cuts it into rows).
//! The Android client does the same in its app folder (a debuggable build only), with `AndroidRecorderLine`s.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use dm_core::keymap::flags;
use dm_protocol::{InputEvent, ServerPlatform};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::hardware_keys::{KeyInput, StageShortcut};
use crate::key_remap::{KeyRemapRule, KeyRemapSet};
use crate::keyboard_identification::KeyboardEvidence;
use crate::keys::{KeyEvent, KeyPolicy, KeyRouter, KeyboardLayout, MacModifierMapping, Routing, SystemShortcut};
pub use crate::key_recording_trigger::{LONGEST_RECORDING, TriggerChange, TriggerState, read_trigger_file, recording_until};

/// The version of the recording format this code reads.
pub const FORMAT: u32 = 1;

/// `KBDLLHOOKSTRUCT.flags`: an extended key (the right-hand Ctrl and Alt, the arrows' own keys …).
const LLKHF_EXTENDED: u32 = 0x01;
/// `KBDLLHOOKSTRUCT.flags`: a key another program injected (the hook passes it by unless the client takes injected keys).
const LLKHF_INJECTED: u32 = 0x10;

/// One recorded row: where it was recorded, the client's settings, the events and what came of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording<C, I, D = Did> {
    pub format: u32,
    /// `windows`, `android` or `ipad`.
    pub client: String,
    /// The key matrix row (`docs/ref/key-matrix.json`), or a name of its own for a case outside the matrix.
    pub row: String,
    pub machine: String,
    pub os: String,
    pub keyboard: String,
    pub recorded_at: String,
    /// Where the events come from (the client's recorder, or a key logger that sees what the client's hook sees).
    pub source: String,
    /// What the client does wrong in this recording, when it is a known defect left as it is: the replay still has to give
    /// what the device gave (the recording pins the behaviour), and a fix changes the recording with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_defect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub context: C,
    pub events: Vec<RecordedEvent<I, D>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<Observed>,
}

/// One event as the client received it, `t` seconds after the recording's first event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "I: Deserialize<'de>, D: Deserialize<'de>"))]
pub struct RecordedEvent<I, D = Did> {
    pub t: f64,
    #[serde(rename = "in")]
    pub input: I,
    /// What the client did with it on the device, when its own recorder was on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did: Option<D>,
}

/// What the client did with one event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Did {
    /// The event was one of DeskMelt's own `Ctrl+Alt+Shift+<key>` shortcuts (or its repeat or release).
    #[serde(default)]
    pub reserved: bool,
    /// The event was kept from the system.
    pub swallow: bool,
    /// What was sent to the server, in order.
    pub out: Vec<InputEvent>,
}

/// What the server saw of the whole recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    /// Who saw it (e.g. "Key Probe on a Mac server"; a recording is tracked by Git, so no host name).
    pub by: String,
    /// Key downs not marked as a repeat, by Mac key code.
    pub presses: BTreeMap<u16, usize>,
    /// Key downs marked as a repeat, by Mac key code.
    #[serde(default)]
    pub repeats: BTreeMap<u16, usize>,
    /// The key downs that are not repeats, in order, with the modifiers they carried, when the observer reports them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<Vec<ObservedPress>>,
    /// The wire key codes the server turns into others before the observer sees them (a Mac server makes 変換 and ひらがな
    /// かな, 無変換 英数, and 半角/全角 the one of the two the input source in force calls for: `InputMethodKeyResolver.swift`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub server_translates: BTreeMap<u16, u16>,
}

impl Observed {
    /// The client's events as the server passes them on to the observer.
    pub fn as_served(&self, events: &[InputEvent]) -> Vec<InputEvent> {
        events
            .iter()
            .map(|event| match event {
                InputEvent::Key { key_code, is_down, is_repeat, modifiers } => InputEvent::Key {
                    key_code: self.server_translates.get(key_code).copied().unwrap_or(*key_code),
                    is_down: *is_down,
                    is_repeat: *is_repeat,
                    modifiers: *modifiers,
                },
                other => other.clone(),
            })
            .collect()
    }
}

/// One key down the server saw, with the modifiers among shift, ctrl, alt and meta (⌘) it carried, in that order (a Mac adds fn
/// to arrows and function keys itself, so fn is not compared).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedPress {
    pub key_code: u16,
    pub mods: Vec<String>,
}

/// The names `ObservedPress::mods` uses for a key event's `CGEventFlags`.
fn modifier_names(modifiers: u64) -> Vec<String> {
    [(flags::SHIFT, "shift"), (flags::CONTROL, "ctrl"), (flags::OPTION, "alt"), (flags::COMMAND, "meta")]
        .into_iter()
        .filter(|(flag, _)| modifiers & flag != 0)
        .map(|(_, name)| name.to_string())
        .collect()
}

/// The key downs that are not repeats, in order, as `Observed::sequence` writes them.
pub fn press_sequence<'a>(events: impl IntoIterator<Item = &'a InputEvent>) -> Vec<ObservedPress> {
    events
        .into_iter()
        .filter_map(|event| match event {
            InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers } => {
                Some(ObservedPress { key_code: *key_code, mods: modifier_names(*modifiers) })
            }
            _ => None,
        })
        .collect()
}

/// The Windows client's settings that decide what its key router does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsContext {
    pub server: ServerPlatform,
    #[serde(default)]
    pub mapping: MacModifierMapping,
    /// The layout the router starts with (`keyboard_identification::windows_layout`).
    pub layout_is_jis: bool,
    /// A key only a Japanese keyboard has settles the layout (the layout setting is Automatic).
    #[serde(default = "yes")]
    pub detects_japanese_keyboard: bool,
    /// The system shortcuts sent to the server; none given means the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_shortcuts: Option<BTreeSet<SystemShortcut>>,
    /// The window types with this PC's input method.
    #[serde(default)]
    pub local_input: bool,
    /// This PC's input method has text being composed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub composing: bool,
    /// The client takes injected keys (`DESKMELT_TEST_INJECTED_KEYS`).
    #[serde(default)]
    pub accepts_injected: bool,
    /// The window is a dialog shown inside its parent's window: DeskMelt's own shortcuts are fewer there
    /// (`ReservedShortcut::is_enabled_for`). An older recording without it is of an ordinary window.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_dialog: bool,
    /// The user's key remapping rules for this server's platform (W-87), as `key_remap.json` writes one platform's.
    #[serde(default, skip_serializing_if = "Vec::is_empty", serialize_with = "write_rules", deserialize_with = "read_rules")]
    pub remap_rules: Vec<KeyRemapRule>,
}

fn yes() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

fn write_rules<S: Serializer>(rules: &[KeyRemapRule], serializer: S) -> Result<S::Ok, S::Error> {
    let set = KeyRemapSet { mac_server: rules.to_vec(), windows_server: Vec::new() };
    let value: serde_json::Value = serde_json::from_str(&set.to_json()).map_err(serde::ser::Error::custom)?;
    value["macServer"].serialize(serializer)
}

fn read_rules<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<KeyRemapRule>, D::Error> {
    let items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let rules = KeyRemapSet::from_json(&serde_json::json!({ "macServer": items }).to_string()).mac_server;
    if rules.len() != items.len() {
        return Err(serde::de::Error::custom("a key remapping rule cannot be read"));
    }
    Ok(rules)
}

/// One low-level hook event (`KBDLLHOOKSTRUCT` and the message).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsKeyIn {
    pub vk: u16,
    pub scan: u16,
    pub flags: u32,
    pub message: WindowsKeyMessage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowsKeyMessage {
    KeyDown,
    KeyUp,
    SysKeyDown,
    SysKeyUp,
}

impl WindowsKeyIn {
    /// A hook event: `KBDLLHOOKSTRUCT`'s `vkCode`, `scanCode` and `flags`, and the hook's `wParam` (`WM_KEYDOWN` …); none for
    /// another message.
    pub fn from_hook(vk: u32, scan: u32, flags: u32, message: u32) -> Option<Self> {
        let message = match message {
            0x0100 => WindowsKeyMessage::KeyDown,
            0x0101 => WindowsKeyMessage::KeyUp,
            0x0104 => WindowsKeyMessage::SysKeyDown,
            0x0105 => WindowsKeyMessage::SysKeyUp,
            _ => return None,
        };
        Some(Self { vk: u16::try_from(vk).ok()?, scan: u16::try_from(scan).ok()?, flags, message })
    }

    /// The event as the hook hands it to the router (`viewer/hook.rs` `procedure`).
    pub fn key_event(self) -> KeyEvent {
        KeyEvent {
            vk: self.vk,
            scan_code: self.scan,
            extended: self.flags & LLKHF_EXTENDED != 0,
            is_down: matches!(self.message, WindowsKeyMessage::KeyDown | WindowsKeyMessage::SysKeyDown),
        }
    }

    pub fn is_injected(self) -> bool {
        self.flags & LLKHF_INJECTED != 0
    }
}

pub type WindowsRecording = Recording<WindowsContext, WindowsKeyIn>;

/// Reads a Windows recording, refusing another format or client.
pub fn read_windows(text: &str) -> Result<WindowsRecording, String> {
    let recording: WindowsRecording = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if recording.format != FORMAT {
        return Err(format!("format {} is not {FORMAT}", recording.format));
    }
    if recording.client != "windows" {
        return Err(format!("client {:?} is not \"windows\"", recording.client));
    }
    if recording.events.windows(2).any(|pair| pair[1].t < pair[0].t) {
        return Err("the events are not in time order".into());
    }
    comparable_against(recording.context.server, &recording.events)?;
    Ok(recording)
}

/// A recording made against a Windows server is compared by what the client did with each event (`did`): what that server
/// saw is compared only on the server itself (`observed_differences`, `scripts/live/key_replay_server.py`), so an event without
/// `did` would be compared with nothing anywhere (review 1e3d855..2b84075, P2).
fn comparable_against<I, D>(server: ServerPlatform, events: &[RecordedEvent<I, D>]) -> Result<(), String> {
    if server == ServerPlatform::Windows && events.iter().any(|event| event.did.is_none()) {
        return Err("a recording against a Windows server needs `did` on every event".into());
    }
    Ok(())
}

/// The trigger file in the client's local folder (`%LOCALAPPDATA%\DeskMelt\Client`): `{"until": <Unix seconds>}`.
pub const TRIGGER_FILE: &str = "key-record.json";
/// Where the client appends its recorder lines, next to the trigger file.
pub const RECORD_FILE: &str = "key-record.jsonl";
/// One line of the Windows client's recorder (`RECORD_FILE`). `time` is the hook's clock (`KBDLLHOOKSTRUCT.time`,
/// `GetTickCount` ms). A context line comes before the first event of a window that came to the front and before any event
/// the router's state changed for (the layout a Japanese key settled, the local input method, a composition).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WindowsRecorderLine {
    Context {
        time: u32,
        context: WindowsContext,
    },
    Event {
        time: u32,
        #[serde(rename = "in")]
        input: WindowsKeyIn,
        did: Did,
    },
}

impl WindowsRecorderLine {
    /// The line as the recorder writes it (no line break).
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("a recorder line is plain data")
    }
}

/// What the replay did with one event.
#[derive(Clone, Debug, PartialEq)]
pub enum Replayed {
    /// An injected key the client does not take: the hook passes it on.
    Passed,
    /// DeskMelt's own shortcut: nothing goes to the server.
    Reserved,
    Routed(Routing),
}

impl Replayed {
    /// The events sent to the server.
    pub fn out(&self) -> &[InputEvent] {
        match self {
            Self::Routed(routing) => &routing.events,
            Self::Passed | Self::Reserved => &[],
        }
    }

    /// What the device's recorder would have written for it.
    pub fn did(&self) -> Option<Did> {
        match self {
            Self::Passed => None,
            Self::Reserved => Some(Did { reserved: true, swallow: true, out: Vec::new() }),
            Self::Routed(routing) => Some(Did { reserved: false, swallow: routing.swallow, out: routing.events.clone() }),
        }
    }
}

/// Feeds the recording's events to a key router made from its context, at their recorded times, as the hook does (DeskMelt's own
/// shortcuts first, then the route). The F11 of an entire screen's window is not replayed (a recording is of an ordinary window).
pub fn replay_windows(recording: &WindowsRecording) -> Vec<Replayed> {
    let context = &recording.context;
    let sent = context.sent_shortcuts.clone().unwrap_or_else(KeyPolicy::default_sent_shortcuts);
    // A replay must not tell the running process that a Japanese keyboard was seen.
    let evidence: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
    let mut router = KeyRouter::new(context.server, context.mapping, context.layout_is_jis, KeyPolicy::new(context.server, sent))
        .with_evidence(evidence);
    router.set_detects_japanese_keyboard(context.detects_japanese_keyboard);
    router.set_remap_rules(&context.remap_rules);
    router.set_local_input(context.local_input);
    router.set_composing(context.composing);
    let start = Instant::now();
    recording
        .events
        .iter()
        .map(|recorded| {
            let input = recorded.input;
            if input.is_injected() && !context.accepts_injected {
                return Replayed::Passed;
            }
            let event = input.key_event();
            // As `Viewer::accepts_reserved_shortcut`: an ordinary window of a Windows server has the pop-up controls (the
            // client's menu on Ctrl+Alt+Shift+D), a dialog none of the window's own commands.
            let popup_controls = context.server == ServerPlatform::Windows && !context.is_dialog;
            if router.claim_reserved_shortcut(event, |shortcut| shortcut.is_enabled_for(context.is_dialog, popup_controls)).is_some() {
                return Replayed::Reserved;
            }
            let now = start + Duration::from_secs_f64(recorded.t.max(0.0));
            Replayed::Routed(router.route_at(event, now))
        })
        .collect()
}

/// Key downs by Mac key code: (not repeats, repeats).
pub fn count_key_downs<'a>(events: impl IntoIterator<Item = &'a InputEvent>) -> (BTreeMap<u16, usize>, BTreeMap<u16, usize>) {
    let mut presses = BTreeMap::new();
    let mut repeats = BTreeMap::new();
    for event in events {
        if let InputEvent::Key { key_code, is_down: true, is_repeat, .. } = event {
            *if *is_repeat { &mut repeats } else { &mut presses }.entry(*key_code).or_insert(0) += 1;
        }
    }
    (presses, repeats)
}

/// Replays the recording and compares it with what the device did (`did`) and what the server saw (`observed`): every
/// difference, or nothing when the replay gives what the device gave.
pub fn check_windows(recording: &WindowsRecording) -> Vec<String> {
    let replayed = replay_windows(recording);
    let mut differences = Vec::new();
    for (index, (recorded, replay)) in recording.events.iter().zip(&replayed).enumerate() {
        if let Some(did) = &recorded.did
            && replay.did().as_ref() != Some(did)
        {
            differences.push(format!("event {index} (t={:.3}, {:?}): the device did {did:?}, the replay {:?}", recorded.t, recorded.input, replay.did()));
        }
    }
    if let Some(observed) = &recording.observed {
        differences.extend(observed_differences(
            recording.context.server,
            observed,
            &replayed.iter().flat_map(Replayed::out).cloned().collect::<Vec<_>>(),
        ));
    }
    differences
}

/// How what the replay sends differs from what the server saw (`observed`): nothing when the server would see the same.
///
/// Only a Mac server's Key Probe is compared here: it reports the key codes the client sent (after the server's own
/// translation, `serverTranslates`). A Windows server types most keys by scan code, so the virtual keys its Key Probe reports
/// come from the Windows keyboard layout; a recording against a Windows server is compared with that server itself, by
/// sending what the client sent (`scripts/live/key_replay_server.py`, G-89 Phase 3).
pub fn observed_differences(server: ServerPlatform, observed: &Observed, sent: &[InputEvent]) -> Vec<String> {
    let mut differences = Vec::new();
    if server == ServerPlatform::Windows {
        return differences;
    }
    let served = observed.as_served(sent);
    let (presses, repeats) = count_key_downs(&served);
    if presses != observed.presses || repeats != observed.repeats {
        differences.push(format!(
            "{} saw presses {:?} and repeats {:?}; the replay sends presses {presses:?} and repeats {repeats:?}",
            observed.by, observed.presses, observed.repeats
        ));
    }
    if let Some(sequence) = &observed.sequence {
        let replayed_sequence = press_sequence(&served);
        if &replayed_sequence != sequence {
            differences.push(format!("{} saw the presses {sequence:?}; the replay sends {replayed_sequence:?}", observed.by));
        }
    }
    differences
}

// MARK: Android (G-89 Phase 2)

/// The Android client's settings that decide what its hardware keys do (`dm-android` `Session::hardware_key` and the calls
/// before it). The keyboards are named `kbd-1`, `kbd-2` … in the order the recorder met them (a recording is tracked by Git:
/// no device descriptor).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidContext {
    pub server: ServerPlatform,
    /// The keyboard layout setting (`keyboard_identification::resolve`).
    #[serde(default)]
    pub keyboard_layout: KeyboardLayout,
    /// What "Identify Keyboard" found, by keyboard: 40, 41 or 42.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub identified: BTreeMap<String, u32>,
    /// What each keyboard had shown when the line was written; the keys after it add to it, in the replay too.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub evidence: BTreeMap<String, KeyboardEvidence>,
    /// The modifiers the key bar holds locked, as event flags.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub locked_modifiers: u64,
    /// The user's key remapping rules for this server's platform (A-44), as `key_remap.json` writes one platform's.
    #[serde(default, skip_serializing_if = "Vec::is_empty", serialize_with = "write_rules", deserialize_with = "read_rules")]
    pub remap_rules: Vec<KeyRemapRule>,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// Where a hardware key reached the app: the stage's view before the input method (`dispatchKeyEventPreIme`), or the activity
/// after it (`dispatchKeyEvent`, a key the input method left).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AndroidKeyPath {
    PreIme,
    Activity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AndroidKeyAction {
    Down,
    Up,
}

/// One `KeyEvent` as `ClientViewModel.dispatchHardwareKey` got it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidKeyIn {
    pub path: AndroidKeyPath,
    pub key_code: i32,
    pub scan_code: i32,
    pub meta_state: i32,
    pub action: AndroidKeyAction,
    pub repeat_count: i32,
    pub flags: i32,
    pub source: i32,
    /// The keyboard (`kbd-1` …; `none` for a key of no device).
    pub device: String,
    /// `KeyEvent.getUnicodeChar(0)`.
    pub unicode_char: i32,
}

impl AndroidKeyIn {
    /// The key as Kotlin hands it to the Rust side.
    pub fn key_input(&self) -> KeyInput {
        KeyInput {
            scan_code: self.scan_code,
            key_code: self.key_code,
            meta_state: self.meta_state,
            is_down: self.action == AndroidKeyAction::Down,
            is_repeat: self.repeat_count > 0,
        }
    }
}

/// What the app did with one hardware key: the Rust calls Kotlin made for it, in order, and whether Kotlin said it was handled
/// (the key then goes no further: neither to the input method nor to the system).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDid {
    pub calls: Vec<AndroidCall>,
    pub handled: bool,
}

/// One call of the Rust side for a hardware key, with its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "camelCase")]
pub enum AndroidCall {
    /// `Session::local_ime_key_is_remote` (the window types with the device's input method).
    #[serde(rename_all = "camelCase")]
    LocalIme { composing: bool, remote: bool },
    /// `Session::stage_shortcut`.
    #[serde(rename_all = "camelCase")]
    StageShortcut {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shortcut: Option<StageShortcut>,
    },
    /// `Session::hardware_key`: the layout that applied, whether the key was sent and what was sent.
    #[serde(rename_all = "camelCase")]
    HardwareKey {
        local_input: bool,
        is_jis: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keyboard_type: Option<u32>,
        sent: bool,
        out: Vec<InputEvent>,
    },
}

pub type AndroidRecording = Recording<AndroidContext, AndroidKeyIn, AndroidDid>;

/// Reads an Android recording, refusing another format or client.
pub fn read_android(text: &str) -> Result<AndroidRecording, String> {
    let recording: AndroidRecording = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if recording.format != FORMAT {
        return Err(format!("format {} is not {FORMAT}", recording.format));
    }
    if recording.client != "android" {
        return Err(format!("client {:?} is not \"android\"", recording.client));
    }
    if recording.events.windows(2).any(|pair| pair[1].t < pair[0].t) {
        return Err("the events are not in time order".into());
    }
    comparable_against(recording.context.server, &recording.events)?;
    Ok(recording)
}

/// One line of the Android client's recorder (`RECORD_FILE` in the app's folder). `time` is the key's `KeyEvent.getEventTime()`
/// (ms of `SystemClock.uptimeMillis`). A context line comes before the first key and before any key whose context changed
/// (a setting, or what the keyboards had shown).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AndroidRecorderLine {
    Context {
        time: i64,
        context: AndroidContext,
    },
    Event {
        time: i64,
        #[serde(rename = "in")]
        input: AndroidKeyIn,
        did: AndroidDid,
    },
}

impl AndroidRecorderLine {
    /// The line as the recorder writes it (no line break).
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("a recorder line is plain data")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/windows`.
    fn windows_recordings() -> Vec<(String, String)> {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/windows");
        let mut files: Vec<_> = std::fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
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
    fn every_windows_recording_replays_as_the_device_did() {
        let recordings = windows_recordings();
        assert!(!recordings.is_empty(), "no recording to replay");
        let mut failures = Vec::new();
        for (name, text) in &recordings {
            let recording = read_windows(text).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(
                recording.observed.is_some() || recording.events.iter().any(|event| event.did.is_some()),
                "{name}: nothing to compare the replay with"
            );
            let differences = check_windows(&recording);
            if !differences.is_empty() {
                let defect = recording.known_defect.as_deref().map(|text| format!(" (known defect: {text})")).unwrap_or_default();
                failures.push(format!("{name}{defect}:\n  {}", differences.join("\n  ")));
            }
        }
        assert!(failures.is_empty(), "{} of {} recordings differ:\n{}", failures.len(), recordings.len(), failures.join("\n"));
    }

    #[test]
    fn a_recording_that_differs_from_the_replay_is_caught() {
        let (name, text) = windows_recordings().into_iter().next().unwrap();
        let mut recording = read_windows(&text).unwrap();
        // One more press than the device made, then a different thing done with the first event.
        let observed = recording.observed.get_or_insert_with(|| Observed {
            by: "test".into(),
            presses: BTreeMap::new(),
            repeats: BTreeMap::new(),
            sequence: None,
            server_translates: BTreeMap::new(),
        });
        *observed.presses.entry(0).or_insert(0) += 1;
        assert_eq!(check_windows(&recording).len(), 1, "{name}");
        recording.observed = None;
        recording.events[0].did = Some(Did { reserved: false, swallow: false, out: vec![InputEvent::Key { key_code: 0, is_down: true, is_repeat: false, modifiers: 0 }] });
        assert_eq!(check_windows(&recording).len(), 1, "{name}");
    }

    #[test]
    fn the_sequence_compares_the_order_and_the_modifiers_but_not_fn() {
        let key = |key_code, modifiers| InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers };
        let events = [
            key(0, flags::SHIFT | flags::DEVICE_LEFT_CONTROL),
            InputEvent::Key { key_code: 0, is_down: true, is_repeat: true, modifiers: 0 },
            key(0x7B, flags::COMMAND | flags::FUNCTION),
            InputEvent::FlagsChanged { key_code: 0x38, modifiers: flags::SHIFT },
        ];
        let press = |key_code, mods: &[&str]| ObservedPress { key_code, mods: mods.iter().map(|name| name.to_string()).collect() };
        assert_eq!(press_sequence(&events), [press(0, &["shift"]), press(0x7B, &["meta"])]);
    }

    #[test]
    fn the_servers_translation_applies_before_the_comparison() {
        let observed = Observed {
            by: "test".into(),
            presses: BTreeMap::new(),
            repeats: BTreeMap::new(),
            sequence: None,
            server_translates: BTreeMap::from([(0x100, 0x68)]),
        };
        let key = |key_code| InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers: 0 };
        assert_eq!(observed.as_served(&[key(0x100), key(0x101)]), [key(0x68), key(0x101)]);
    }

    #[test]
    fn a_recording_against_a_windows_server_needs_what_the_client_did_with_every_event() {
        let (name, text) = windows_recordings().into_iter().find(|(_, text)| text.contains("\"did\"")).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["context"]["server"] = "windows".into();
        assert!(read_windows(&value.to_string()).is_ok(), "{name}");
        value["events"][0].as_object_mut().unwrap().remove("did");
        assert!(read_windows(&value.to_string()).unwrap_err().contains("Windows server"), "{name}: one event without it");
        for event in value["events"].as_array_mut().unwrap() {
            event.as_object_mut().unwrap().remove("did");
        }
        assert!(read_windows(&value.to_string()).is_err(), "{name}: none with it");
        value["context"]["server"] = "macOS".into();
        assert!(read_windows(&value.to_string()).is_ok(), "{name}: a Mac server's observed is compared here");
    }

    #[test]
    fn another_format_or_client_is_refused() {
        let (_, text) = windows_recordings().into_iter().next().unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["format"] = 2.into();
        assert!(read_windows(&value.to_string()).unwrap_err().contains("format 2"));
        value["format"] = FORMAT.into();
        value["client"] = "android".into();
        assert!(read_windows(&value.to_string()).unwrap_err().contains("android"));
    }

    #[test]
    fn a_hook_event_becomes_the_routers_key_event() {
        let input = WindowsKeyIn { vk: 0x25, scan: 0x4B, flags: 0x81, message: WindowsKeyMessage::KeyUp };
        assert_eq!(input.key_event(), KeyEvent { vk: 0x25, scan_code: 0x4B, extended: true, is_down: false });
        let system = WindowsKeyIn { vk: 0x41, scan: 0x1E, flags: 0x20, message: WindowsKeyMessage::SysKeyDown };
        assert!(system.key_event().is_down && !system.is_injected());
        assert!(WindowsKeyIn { flags: 0x10, ..system }.is_injected());
    }

    #[test]
    fn an_injected_key_is_passed_on_unless_the_client_takes_them() {
        let event = |flags| RecordedEvent { t: 0.0, input: WindowsKeyIn { vk: 0x41, scan: 0x1E, flags, message: WindowsKeyMessage::KeyDown }, did: None };
        let mut recording = WindowsRecording {
            format: FORMAT,
            client: "windows".into(),
            row: "a".into(),
            machine: "test".into(),
            os: "test".into(),
            keyboard: "test".into(),
            recorded_at: "2026-12-12".into(),
            source: "test".into(),
            known_defect: None,
            note: None,
            context: WindowsContext {
                server: ServerPlatform::MacOs,
                mapping: MacModifierMapping::CtrlIsCommand,
                layout_is_jis: false,
                detects_japanese_keyboard: true,
                sent_shortcuts: None,
                local_input: false,
                composing: false,
                accepts_injected: false,
                is_dialog: false,
                remap_rules: Vec::new(),
            },
            events: vec![event(0x10), event(0)],
            observed: None,
        };
        let replayed = replay_windows(&recording);
        assert_eq!(replayed[0], Replayed::Passed);
        assert_eq!(count_key_downs(replayed[1].out()).0, BTreeMap::from([(0, 1)]));
        recording.context.accepts_injected = true;
        assert_eq!(count_key_downs(replay_windows(&recording).iter().flat_map(Replayed::out)).0, BTreeMap::from([(0, 1)]));
        // A rule of the user's that sends `a` (0) as `b` (11) is replayed too.
        recording.context.remap_rules = vec![KeyRemapRule { from: 0, to: crate::key_remap::KeyChord { key_code: 11, modifiers: 0 } }];
        assert_eq!(count_key_downs(replay_windows(&recording).iter().flat_map(Replayed::out)).0, BTreeMap::from([(11, 1)]));
    }

    fn context() -> WindowsContext {
        WindowsContext {
            server: ServerPlatform::MacOs,
            mapping: MacModifierMapping::Physical,
            layout_is_jis: true,
            detects_japanese_keyboard: true,
            sent_shortcuts: None,
            local_input: false,
            composing: false,
            accepts_injected: false,
            is_dialog: false,
            remap_rules: Vec::new(),
        }
    }

    /// Ctrl, Alt and Shift held, then `vk` pressed and let go of.
    fn reserved_chord(context: WindowsContext, vk: u16, scan: u16) -> WindowsRecording {
        let key = |t, vk, scan, message| RecordedEvent { t, input: WindowsKeyIn { vk, scan, flags: 0, message }, did: None };
        WindowsRecording {
            format: FORMAT,
            client: "windows".into(),
            row: "reserved".into(),
            machine: "test".into(),
            os: "test".into(),
            keyboard: "test".into(),
            recorded_at: "2026-12-12".into(),
            source: "test".into(),
            known_defect: None,
            note: None,
            context,
            events: vec![
                key(0.0, 0xA2, 0x1D, WindowsKeyMessage::KeyDown),
                key(0.1, 0xA4, 0x38, WindowsKeyMessage::SysKeyDown),
                key(0.2, 0xA0, 0x2A, WindowsKeyMessage::SysKeyDown),
                key(0.3, vk, scan, WindowsKeyMessage::SysKeyDown),
                key(0.4, vk, scan, WindowsKeyMessage::SysKeyUp),
            ],
            observed: None,
        }
    }

    #[test]
    fn a_reserved_shortcut_is_replayed_only_where_the_window_takes_it() {
        let is_reserved = |context: WindowsContext, vk, scan| {
            let replayed = replay_windows(&reserved_chord(context, vk, scan));
            assert_eq!(replayed[3] == Replayed::Reserved, replayed[4] == Replayed::Reserved, "the release goes with the press");
            replayed[3] == Replayed::Reserved
        };
        let (d, w) = ((0x44, 0x20), (0x57, 0x11));
        let windows = WindowsContext { server: ServerPlatform::Windows, ..context() };
        let dialog = |context: WindowsContext| WindowsContext { is_dialog: true, ..context };
        // The client's menu (D) is a pop-up only on a Windows server's ordinary window (review 1e3d855..2b84075, P2).
        assert!(!is_reserved(context(), d.0, d.1));
        assert!(is_reserved(windows.clone(), d.0, d.1));
        assert!(!is_reserved(dialog(windows.clone()), d.0, d.1));
        // Stop Viewing (W) is the window's own command: not in a dialog.
        assert!(is_reserved(context(), w.0, w.1));
        assert!(!is_reserved(dialog(context()), w.0, w.1));
        assert!(is_reserved(windows, w.0, w.1));
    }

    #[test]
    fn only_a_mac_servers_observer_is_compared_with_the_events_sent() {
        let observed = Observed {
            by: "Key Probe".into(),
            presses: BTreeMap::from([(0x2D, 1)]), // a Windows server's probe reports virtual keys: VK_INSERT here, not a Mac code
            repeats: BTreeMap::new(),
            sequence: None,
            server_translates: BTreeMap::new(),
        };
        let sent = [InputEvent::Key { key_code: 0x1B, is_down: true, is_repeat: false, modifiers: 0 }];
        assert!(!observed_differences(ServerPlatform::MacOs, &observed, &sent).is_empty());
        assert!(observed_differences(ServerPlatform::Windows, &observed, &sent).is_empty(), "compared with the server itself (Phase 3)");
    }

    #[test]
    fn a_hook_message_becomes_the_recorded_input() {
        let input = WindowsKeyIn::from_hook(0xF3, 0x29, 0x00, 0x0100).unwrap();
        assert_eq!(input, WindowsKeyIn { vk: 0xF3, scan: 0x29, flags: 0, message: WindowsKeyMessage::KeyDown });
        assert_eq!(WindowsKeyIn::from_hook(0x12, 0x38, 0x20, 0x0105).unwrap().message, WindowsKeyMessage::SysKeyUp);
        assert_eq!(WindowsKeyIn::from_hook(0x41, 0x1E, 0, 0x0102), None, "WM_CHAR is not a hook message");
    }

    #[test]
    fn recorder_lines_are_written_and_read_back() {
        let mut with_rules = context();
        with_rules.composing = true;
        with_rules.remap_rules = vec![KeyRemapRule {
            from: 0x101,
            to: crate::key_remap::KeyChord { key_code: 0x66, modifiers: flags::COMMAND | flags::SHIFT },
        }];
        let lines = [
            WindowsRecorderLine::Context { time: 7, context: with_rules },
            WindowsRecorderLine::Event {
                time: 9,
                input: WindowsKeyIn { vk: 0x41, scan: 0x1E, flags: 0, message: WindowsKeyMessage::KeyDown },
                did: Did { reserved: false, swallow: true, out: vec![InputEvent::Key { key_code: 0, is_down: true, is_repeat: false, modifiers: 0 }] },
            },
        ];
        for line in lines {
            let text = line.to_line();
            assert!(!text.contains('\n'));
            assert_eq!(serde_json::from_str::<WindowsRecorderLine>(&text).unwrap(), line, "{text}");
        }
        let text = WindowsRecorderLine::Context { time: 7, context: context() }.to_line();
        assert!(text.starts_with(r#"{"kind":"context","time":7,"context":{"server":"macOS""#), "{text}");
        assert!(!text.contains("remapRules") && !text.contains("composing"), "{text}");
        let event = WindowsRecorderLine::Event {
            time: 9,
            input: WindowsKeyIn { vk: 0x41, scan: 0x1E, flags: 0, message: WindowsKeyMessage::KeyUp },
            did: Did { reserved: true, swallow: true, out: Vec::new() },
        }
        .to_line();
        assert_eq!(event, r#"{"kind":"event","time":9,"in":{"vk":65,"scan":30,"flags":0,"message":"keyUp"},"did":{"reserved":true,"swallow":true,"out":[]}}"#);
    }

    #[test]
    fn a_remapping_rule_that_cannot_be_read_is_refused() {
        let mut value = serde_json::to_value(context()).unwrap();
        value["remapRules"] = serde_json::json!([{"from": 0x38, "to": {"keyCode": 0, "modifiers": []}}]);
        assert!(serde_json::from_value::<WindowsContext>(value).is_err(), "Shift cannot be a rule's key");
    }

    #[test]
    fn the_recording_context_follows_the_routers_state() {
        let base = context();
        let mut router = KeyRouter::new(base.server, base.mapping, false, KeyPolicy::new(base.server, KeyPolicy::default_sent_shortcuts()))
            .with_evidence(Box::leak(Box::new(AtomicBool::new(false))));
        let base = WindowsContext { layout_is_jis: false, ..base };
        assert_eq!(router.recording_context(&base), base);
        router.set_local_input(true);
        router.set_composing(true);
        // 変換 (vk 0x1C, scan 0x79) shows a Japanese keyboard.
        router.route(KeyEvent { vk: 0x1C, scan_code: 0x79, extended: false, is_down: true });
        let now = router.recording_context(&base);
        assert!(now.layout_is_jis && now.local_input && now.composing);
        assert_eq!(WindowsContext { layout_is_jis: false, local_input: false, composing: false, ..now }, base);
    }
}
