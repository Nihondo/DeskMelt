//! A connection's sound (`AudioPipeline` on the Mac): the apps of the windows shown (`viewedApps`) or the whole
//! computer without the server (`entireMac`), mixed and sent as 10 ms Opus packets. Nothing is captured while no
//! window is shown.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Weak;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_protocol::{AudioCodecKind, AudioFormat, AudioMode, AudioPacket, ControlMessage, WireMessage};

use super::outbox::Outbox;
use super::stream::StreamTable;
use crate::audio::{
    CHANNELS, CaptureRoot, FRAMES_PER_PACKET, HostedConsoleTracker, Mixer, Opus, ProcessNode, RootKind, SAMPLE_RATE,
    resolve_capture_targets,
};
use crate::log;
use crate::win::catalog::Source;
use crate::win::loopback::{Capture, Loopback, Target};
use crate::win::{clock, window};

/// How often `ViewedApps` re-resolves attached console subtrees (`PseudoConsoleWindow`) so terminals handed off
/// into an already streamed Windows Terminal window start playing without waiting for another client control message.
const PROCESS_REFRESH_INTERVAL: Duration = Duration::from_millis(250);

enum Command {
    Mode(AudioMode),
    /// Top-level streams changed (`OpenStream`, `CloseStream`, or self-ended streams); resolved on the audio thread
    /// according to the active `AudioMode`.
    StreamsChanged,
    Stop,
}

pub struct AudioPipeline {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl AudioPipeline {
    pub fn new(outbox: Outbox, streams: Weak<StreamTable>) -> Self {
        let (commands, receiver) = mpsc::channel();
        let thread = thread::Builder::new().name("audio".into()).spawn(move || run(receiver, outbox, streams)).ok();
        Self { commands, thread }
    }

    pub fn set_mode(&self, mode: AudioMode) {
        let _ = self.commands.send(Command::Mode(mode));
    }

    pub fn streams_changed(&self) {
        let _ = self.commands.send(Command::StreamsChanged);
    }
}

impl Drop for AudioPipeline {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

trait ProcessProbe {
    fn has_streams(&self) -> bool;
    fn top_level_streams(&self) -> Vec<(Source, u32, Option<u64>)>;
    fn hosted_console_processes(&self, targets: &[usize]) -> Vec<(usize, u32)>;
    fn process_creation_time(&self, pid: u32) -> Option<u64>;
    fn process_snapshot(&self) -> Vec<ProcessNode>;
}

struct TableProbe<'a>(&'a StreamTable);

impl ProcessProbe for TableProbe<'_> {
    fn has_streams(&self) -> bool {
        self.0.has_streams()
    }

    fn top_level_streams(&self) -> Vec<(Source, u32, Option<u64>)> {
        self.0.top_level_streams()
    }

    fn hosted_console_processes(&self, targets: &[usize]) -> Vec<(usize, u32)> {
        window::hosted_console_processes(targets)
    }

    fn process_creation_time(&self, pid: u32) -> Option<u64> {
        window::process_creation_time(pid)
    }

    fn process_snapshot(&self) -> Vec<ProcessNode> {
        window::process_snapshot()
    }
}

fn resolve_processes_for_mode(
    mode: AudioMode,
    probe: &impl ProcessProbe,
    tracker: &mut HostedConsoleTracker,
) -> BTreeSet<u32> {
    match mode {
        AudioMode::Off => {
            tracker.clear();
            BTreeSet::new()
        }
        AudioMode::EntireMac => {
            tracker.clear();
            if probe.has_streams() { BTreeSet::from([0]) } else { BTreeSet::new() }
        }
        AudioMode::ViewedApps => {
            let entries = probe.top_level_streams();
            if entries.is_empty() {
                tracker.clear();
                return BTreeSet::new();
            }
            if entries.iter().any(|(_, pid, _)| *pid == 0) {
                tracker.clear();
                return BTreeSet::from([0]);
            }
            let target_hwnds: Vec<usize> = entries
                .iter()
                .filter_map(|(source, _, _)| match source {
                    Source::Window(hwnd) => Some(*hwnd),
                    Source::Display(_) => None,
                })
                .collect();
            let hosted = probe.hosted_console_processes(&target_hwnds);
            if hosted.is_empty() && entries.len() == 1 {
                tracker.clear();
                let (_, pid, started) = entries[0];
                let live_matches = started.is_none_or(|s| probe.process_creation_time(pid) == Some(s));
                return if live_matches { BTreeSet::from([pid]) } else { BTreeSet::new() };
            }
            let snapshot = probe.process_snapshot();
            let mut roots: Vec<CaptureRoot> = entries
                .into_iter()
                .map(|(_, pid, started)| CaptureRoot { pid, kind: RootKind::Stream { started } })
                .collect();
            roots.extend(tracker.observe(&hosted, &snapshot));
            resolve_capture_targets(&roots, &snapshot)
        }
    }
}

struct State {
    outbox: Outbox,
    mode: AudioMode,
    processes: BTreeSet<u32>,
    hosted: HostedConsoleTracker,
    captures: BTreeMap<Target, (u32, Loopback)>,
    next_source: u32,
    sink: Sender<Capture>,
    mixer: Mixer,
    opus: Option<Opus>,
    sequence: u32,
    /// `audioStarted` sent for the captures running now.
    announced: bool,
    /// Capture failed in this mode: nothing more until the client chooses again.
    failed: bool,
}

impl State {
    fn refresh_from_table(&mut self, streams: &Weak<StreamTable>, apply_always: bool) {
        let processes = match streams.upgrade() {
            Some(table) => resolve_processes_for_mode(self.mode, &TableProbe(&table), &mut self.hosted),
            None => {
                self.hosted.clear();
                BTreeSet::new()
            }
        };
        if apply_always || processes != self.processes {
            self.processes = processes;
            self.apply();
        }
    }
}

fn run(commands: Receiver<Command>, outbox: Outbox, streams: Weak<StreamTable>) {
    let (sink, captured) = mpsc::channel();
    let mut state = State {
        outbox,
        mode: AudioMode::Off,
        processes: BTreeSet::new(),
        hosted: HostedConsoleTracker::default(),
        captures: BTreeMap::new(),
        next_source: 0,
        sink,
        mixer: Mixer::default(),
        opus: None,
        sequence: 0,
        announced: false,
        failed: false,
    };
    let mut last_refresh = Instant::now();
    loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Mode(mode)) => {
                    state.mode = mode;
                    state.failed = false;
                    state.refresh_from_table(&streams, true);
                    if mode == AudioMode::ViewedApps {
                        last_refresh = Instant::now();
                    }
                }
                Ok(Command::StreamsChanged) => {
                    state.refresh_from_table(&streams, false);
                    if state.mode == AudioMode::ViewedApps {
                        last_refresh = Instant::now();
                    }
                }
                Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        if state.mode == AudioMode::ViewedApps
            && !state.failed
            && last_refresh.elapsed() >= PROCESS_REFRESH_INTERVAL
        {
            last_refresh = Instant::now();
            state.refresh_from_table(&streams, false);
        }
        match captured.recv_timeout(Duration::from_millis(20)) {
            Ok(Capture::Samples(chunk)) => {
                let now = clock::now_ns();
                state.mixer.push(chunk.source, chunk.capture_time, &chunk.samples, now);
                while let Some((capture_time, samples)) = state.mixer.pop(now) {
                    state.send(capture_time, &samples);
                }
            }
            Ok(Capture::Failed { source, error }) => state.failed_source(source, &error),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
    }
}

impl State {
    /// The captures the mode and the windows shown call for.
    fn wanted(&self) -> BTreeSet<Target> {
        if self.failed || self.processes.is_empty() {
            return BTreeSet::new();
        }
        match self.mode {
            AudioMode::Off => BTreeSet::new(),
            // A display shown (process 0) plays the whole PC, as on the Mac.
            AudioMode::ViewedApps if !self.processes.contains(&0) => {
                self.processes.iter().map(|&process| Target::Process(process)).collect()
            }
            AudioMode::ViewedApps | AudioMode::EntireMac => BTreeSet::from([Target::AllBut(std::process::id())]),
        }
    }

    fn apply(&mut self) {
        let wanted = self.wanted();
        let stale: Vec<Target> = self.captures.keys().filter(|target| !wanted.contains(target)).copied().collect();
        for target in stale {
            if let Some((source, capture)) = self.captures.remove(&target) {
                drop(capture);
                self.mixer.remove(source);
            }
        }
        for target in wanted {
            if !self.captures.contains_key(&target) {
                self.next_source += 1;
                let capture = Loopback::start(self.next_source, target, self.sink.clone());
                self.captures.insert(target, (self.next_source, capture));
                log!("audio: capturing {target:?}");
            }
        }
        if self.captures.is_empty() {
            // The next capture announces its format again, as the Mac does for a new encoder.
            self.announced = false;
        }
    }

    fn failed_source(&mut self, source: u32, error: &str) {
        log!("audio: capture {source} failed: {error}");
        self.captures.retain(|_, (id, _)| *id != source);
        self.mixer.remove(source);
        if self.captures.is_empty() {
            self.failed = true;
            self.announced = false;
            self.outbox.send(ControlMessage::AudioEnded {
                reason: crate::localization::text("error.sound", &[("error", error.into())]),
            });
        }
    }

    fn send(&mut self, capture_time: u64, samples: &[f32]) {
        if self.opus.is_none() {
            match Opus::new() {
                Ok(opus) => self.opus = Some(opus),
                Err(error) => {
                    self.failed = true;
                    self.apply();
                    self.outbox.send(ControlMessage::AudioEnded { reason: error });
                    return;
                }
            }
        }
        let Some(opus) = &mut self.opus else { return };
        let data = match opus.encode(samples) {
            Ok(data) => data,
            Err(error) => {
                log!("audio: {error}");
                return;
            }
        };
        if !self.announced {
            self.announced = true;
            self.outbox.send(ControlMessage::AudioStarted {
                value: AudioFormat {
                    codec: AudioCodecKind::Opus,
                    sample_rate: i64::from(SAMPLE_RATE),
                    channel_count: CHANNELS as i64,
                    frames_per_packet: FRAMES_PER_PACKET as i64,
                },
            });
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.outbox.send_wire(&WireMessage::Audio(AudioPacket {
            sequence: self.sequence,
            capture_time,
            send_time: clock::now_ns(),
            codec: AudioCodecKind::Opus,
            frame_count: FRAMES_PER_PACKET as u16,
            data,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct CountingProbe {
        entries: Vec<(Source, u32, Option<u64>)>,
        hosted: Vec<(usize, u32)>,
        creation_time: Option<u64>,
        snapshot: Vec<ProcessNode>,
        has_streams_calls: Cell<usize>,
        hosted_calls: Cell<usize>,
        snapshot_calls: Cell<usize>,
    }

    impl ProcessProbe for CountingProbe {
        fn has_streams(&self) -> bool {
            self.has_streams_calls.set(self.has_streams_calls.get() + 1);
            !self.entries.is_empty()
        }

        fn top_level_streams(&self) -> Vec<(Source, u32, Option<u64>)> {
            self.entries.clone()
        }

        fn hosted_console_processes(&self, _targets: &[usize]) -> Vec<(usize, u32)> {
            self.hosted_calls.set(self.hosted_calls.get() + 1);
            self.hosted.clone()
        }

        fn process_creation_time(&self, _pid: u32) -> Option<u64> {
            self.creation_time
        }

        fn process_snapshot(&self) -> Vec<ProcessNode> {
            self.snapshot_calls.set(self.snapshot_calls.get() + 1);
            self.snapshot.clone()
        }
    }

    #[test]
    fn off_and_entire_mac_never_enumerate_console_windows_or_process_trees() {
        let probe = CountingProbe {
            entries: vec![(Source::Window(1), 200, Some(100)), (Source::Window(2), 300, Some(110))],
            hosted: vec![(0x10, 201)],
            creation_time: Some(100),
            snapshot: vec![ProcessNode { pid: 200, parent_pid: 100, started: Some(100) }],
            has_streams_calls: Cell::new(0),
            hosted_calls: Cell::new(0),
            snapshot_calls: Cell::new(0),
        };
        let mut tracker = HostedConsoleTracker::default();

        assert!(resolve_processes_for_mode(AudioMode::Off, &probe, &mut tracker).is_empty());
        assert_eq!(probe.has_streams_calls.get(), 0);
        assert_eq!(probe.hosted_calls.get(), 0);
        assert_eq!(probe.snapshot_calls.get(), 0);

        assert_eq!(resolve_processes_for_mode(AudioMode::EntireMac, &probe, &mut tracker), BTreeSet::from([0]));
        assert_eq!(probe.has_streams_calls.get(), 1);
        assert_eq!(probe.hosted_calls.get(), 0);
        assert_eq!(probe.snapshot_calls.get(), 0);
    }

    #[test]
    fn viewed_apps_verifies_single_stream_generation_without_snapshot() {
        let probe = CountingProbe {
            entries: vec![(Source::Window(1), 200, Some(100))],
            hosted: Vec::new(),
            creation_time: Some(500), // recycled PID!
            snapshot: Vec::new(),
            has_streams_calls: Cell::new(0),
            hosted_calls: Cell::new(0),
            snapshot_calls: Cell::new(0),
        };
        let mut tracker = HostedConsoleTracker::default();
        assert!(resolve_processes_for_mode(AudioMode::ViewedApps, &probe, &mut tracker).is_empty());
        assert_eq!(probe.hosted_calls.get(), 1);
        assert_eq!(probe.snapshot_calls.get(), 0);
    }
}
