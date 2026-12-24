//! Sound for the clients (`AudioEncoder` on the Mac), without Windows APIs: mixing the captured apps and encoding
//! 10 ms Opus packets, as the Mac server does with its process tap (`AudioFormat.framesPerPacket` 480).
//!
//! Opus comes from `unsafe-libopus`, libopus translated to Rust, so that the server needs no C library.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use unsafe_libopus::{
    OPUS_APPLICATION_RESTRICTED_LOWDELAY, OPUS_SET_BITRATE_REQUEST, OpusEncoder, opus_encode_float,
    opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// 10 ms.
pub const FRAMES_PER_PACKET: usize = 480;
const SAMPLES_PER_PACKET: usize = FRAMES_PER_PACKET * CHANNELS;
const PACKET_NANOSECONDS: u64 = FRAMES_PER_PACKET as u64 * 1_000_000_000 / SAMPLE_RATE as u64;
/// A source that has sent nothing for this long is silent (WASAPI sends nothing while an app plays nothing).
const SILENT_AFTER_NANOSECONDS: u64 = 60_000_000;

/// Interleaved stereo float samples to Opus, 128 kbps, the low-delay mode (no speech coder look-ahead).
pub struct Opus {
    encoder: *mut OpusEncoder,
    output: Vec<u8>,
}

// The encoder state is only touched through `&mut self`.
unsafe impl Send for Opus {}

impl Opus {
    pub fn new() -> Result<Self, String> {
        let mut error = 0;
        let encoder = unsafe {
            opus_encoder_create(SAMPLE_RATE as i32, CHANNELS as i32, OPUS_APPLICATION_RESTRICTED_LOWDELAY, &mut error)
        };
        if encoder.is_null() || error != 0 {
            return Err(format!("cannot create an Opus encoder ({error})"));
        }
        unsafe { opus_encoder_ctl!(encoder, OPUS_SET_BITRATE_REQUEST, 128_000) };
        Ok(Self { encoder, output: vec![0; 4000] })
    }

    /// One packet from `FRAMES_PER_PACKET` frames.
    pub fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>, String> {
        assert_eq!(samples.len(), SAMPLES_PER_PACKET);
        let length = unsafe {
            opus_encode_float(
                self.encoder,
                samples.as_ptr(),
                FRAMES_PER_PACKET as i32,
                self.output.as_mut_ptr(),
                self.output.len() as i32,
            )
        };
        if length < 0 {
            return Err(format!("Opus encoding failed ({length})"));
        }
        Ok(self.output[..length as usize].to_vec())
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.encoder) };
    }
}

struct Source {
    samples: VecDeque<f32>,
    /// Capture time of the first queued sample.
    start: u64,
    last_push: u64,
}

/// Mixes the sound of several captured apps into 10 ms packets. A packet is mixed once every source that is playing
/// has 10 ms queued; sources that stopped sending are left out.
#[derive(Default)]
pub struct Mixer {
    sources: BTreeMap<u32, Source>,
}

impl Mixer {
    /// Interleaved stereo samples of `source` captured at `capture_time`, arriving at `now` (both nanoseconds).
    pub fn push(&mut self, source: u32, capture_time: u64, samples: &[f32], now: u64) {
        let entry = self.sources.entry(source).or_insert(Source {
            samples: VecDeque::new(),
            start: capture_time,
            last_push: now,
        });
        if entry.samples.is_empty() {
            entry.start = capture_time;
        }
        entry.samples.extend(samples);
        entry.last_push = now;
    }

    pub fn remove(&mut self, source: u32) {
        self.sources.remove(&source);
    }

    /// The next packet's capture time and samples, if every playing source has enough.
    pub fn pop(&mut self, now: u64) -> Option<(u64, Vec<f32>)> {
        self.sources.retain(|_, source| now.saturating_sub(source.last_push) < SILENT_AFTER_NANOSECONDS);
        if self.sources.is_empty() || self.sources.values().any(|source| source.samples.len() < SAMPLES_PER_PACKET) {
            return None;
        }
        let mut mixed = vec![0.0f32; SAMPLES_PER_PACKET];
        let mut capture_time = u64::MAX;
        for source in self.sources.values_mut() {
            capture_time = capture_time.min(source.start);
            for (mixed, sample) in mixed.iter_mut().zip(source.samples.drain(..SAMPLES_PER_PACKET)) {
                *mixed += sample;
            }
            source.start += PACKET_NANOSECONDS;
        }
        for sample in &mut mixed {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Some((capture_time, mixed))
    }
}

/// Live `(pid, parent_pid, started)` entry from a Windows process snapshot.
/// `started` is the process creation time (`GetProcessTimes`, 100 ns since 1601) when accessible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessNode {
    pub pid: u32,
    pub parent_pid: u32,
    pub started: Option<u64>,
}

/// How a capture root's PID identity was obtained and verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// An explicitly streamed top-level window (`Stream.process_id`), pinned to its creation time when accessible.
    Stream { started: Option<u64> },
    /// A `PseudoConsoleWindow` host still matching its observed live creation time.
    HostedLive { started: u64 },
    /// A `PseudoConsoleWindow` host known to have exited (`old_started` if previously observed alive).
    HostedExited { old_started: Option<u64> },
}

/// Candidate capture root passed to [`resolve_capture_targets`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureRoot {
    pub pid: u32,
    pub kind: RootKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostedGeneration {
    Alive(u64),
    Exited(Option<u64>),
}

/// Tracks `(pseudo_hwnd, pid)` generations across `PseudoConsoleWindow` polls so a recycled PID cannot pose
/// as a live console root once its original process exits or before the first observation.
#[derive(Default)]
pub struct HostedConsoleTracker {
    seen: HashMap<(usize, u32), HostedGeneration>,
}

impl HostedConsoleTracker {
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    pub fn observe(&mut self, hosts: &[(usize, u32)], snapshot: &[ProcessNode]) -> Vec<CaptureRoot> {
        let active: HashSet<(usize, u32)> = hosts.iter().copied().collect();
        self.seen.retain(|key, _| active.contains(key));

        let mut by_pid = HashMap::with_capacity(snapshot.len());
        for node in snapshot {
            if node.pid != 0 {
                by_pid.insert(node.pid, *node);
            }
        }

        let mut seen_hosts = HashSet::with_capacity(hosts.len());
        let mut roots = Vec::with_capacity(hosts.len());
        for &(hwnd, pid) in hosts {
            if pid == 0 || !seen_hosts.insert((hwnd, pid)) {
                continue;
            }
            let live = by_pid.get(&pid).copied();
            let has_older_child = live.and_then(|node| node.started).is_some_and(|live_started| {
                snapshot.iter().any(|child| {
                    child.pid != 0
                        && child.parent_pid == pid
                        && child.started.is_some_and(|child_started| child_started < live_started)
                })
            });
            let kind = match self.seen.get(&(hwnd, pid)).copied() {
                None => match live {
                    Some(node) => match node.started {
                        Some(started) if !has_older_child => {
                            self.seen.insert((hwnd, pid), HostedGeneration::Alive(started));
                            RootKind::HostedLive { started }
                        }
                        // Either PID was already reused after spawning older children, or start time is inaccessible.
                        _ => {
                            self.seen.insert((hwnd, pid), HostedGeneration::Exited(None));
                            RootKind::HostedExited { old_started: None }
                        }
                    },
                    None => {
                        self.seen.insert((hwnd, pid), HostedGeneration::Exited(None));
                        RootKind::HostedExited { old_started: None }
                    }
                },
                Some(HostedGeneration::Alive(expected)) => {
                    if live.is_some_and(|node| node.started == Some(expected)) && !has_older_child {
                        RootKind::HostedLive { started: expected }
                    } else {
                        self.seen.insert((hwnd, pid), HostedGeneration::Exited(Some(expected)));
                        RootKind::HostedExited { old_started: Some(expected) }
                    }
                }
                Some(HostedGeneration::Exited(old_started)) => RootKind::HostedExited { old_started },
            };
            roots.push(CaptureRoot { pid, kind });
        }
        roots
    }
}

/// Resolves raw capture roots (window PIDs plus attached `PseudoConsoleWindow` PIDs) into disjoint live
/// process-tree roots for `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`.
///
/// Process creation timestamps prevent recycled numeric PIDs from pruning unrelated explicit streams or masquerading
/// as live hosted consoles; when creation times cannot be compared, explicit streams are preserved rather than pruned.
pub fn resolve_capture_targets(roots: &[CaptureRoot], snapshot: &[ProcessNode]) -> BTreeSet<u32> {
    if roots.is_empty() {
        return BTreeSet::new();
    }
    if roots.iter().any(|root| root.pid == 0 && matches!(root.kind, RootKind::Stream { .. })) {
        return BTreeSet::from([0]);
    }
    if snapshot.is_empty() {
        return roots
            .iter()
            .filter_map(|root| match root.kind {
                RootKind::Stream { .. } | RootKind::HostedLive { .. } if root.pid != 0 => Some(root.pid),
                _ => None,
            })
            .collect();
    }

    let mut by_pid = HashMap::with_capacity(snapshot.len());
    for node in snapshot {
        if node.pid != 0 {
            by_pid.insert(node.pid, *node);
        }
    }

    let mut candidates = BTreeSet::new();
    for &root in roots {
        if root.pid == 0 {
            continue;
        }
        let live = by_pid.get(&root.pid).copied();
        match root.kind {
            RootKind::Stream { started } => {
                if let Some(node) = live {
                    let recycled = started.is_some_and(|s| node.started.is_some_and(|ls| ls != s));
                    if !recycled {
                        candidates.insert(root.pid);
                    }
                }
            }
            RootKind::HostedLive { started } => {
                let has_older_child = live.and_then(|node| node.started).is_some_and(|live_started| {
                    snapshot.iter().any(|child| {
                        child.pid != 0
                            && child.parent_pid == root.pid
                            && child.started.is_some_and(|cs| cs < live_started)
                    })
                });
                if live.is_some_and(|node| node.started == Some(started)) && !has_older_child {
                    candidates.insert(root.pid);
                } else {
                    expand_old_children(root.pid, Some(started), live, snapshot, &mut candidates);
                }
            }
            RootKind::HostedExited { old_started } => {
                expand_old_children(root.pid, old_started, live, snapshot, &mut candidates);
            }
        }
    }

    candidates
        .iter()
        .copied()
        .filter(|&pid| !has_candidate_ancestor(pid, &candidates, &by_pid))
        .collect()
}

fn expand_old_children(
    parent_pid: u32,
    old_started: Option<u64>,
    live_reuse: Option<ProcessNode>,
    snapshot: &[ProcessNode],
    candidates: &mut BTreeSet<u32>,
) {
    // If the numeric PID is currently occupied by another process, we can only separate old children from new children
    // of the recycled PID when both the reused process and candidate child expose comparable creation timestamps.
    if let Some(reused) = live_reuse
        && reused.started.is_none()
    {
        return;
    }
    let upper_bound = live_reuse.and_then(|reused| reused.started);
    for child in snapshot {
        if child.pid == 0 || child.parent_pid != parent_pid {
            continue;
        }
        let after_old_start = old_started.is_none_or(|t0| child.started.is_some_and(|cs| cs >= t0));
        let before_reuse = upper_bound.is_none_or(|t_new| child.started.is_some_and(|cs| cs < t_new));
        if after_old_start && before_reuse {
            candidates.insert(child.pid);
        }
    }
}

fn has_candidate_ancestor(pid: u32, candidates: &BTreeSet<u32>, by_pid: &HashMap<u32, ProcessNode>) -> bool {
    let mut visited = HashSet::new();
    let mut current = pid;
    for _ in 0..128 {
        let Some(curr_node) = by_pid.get(&current) else {
            return false;
        };
        let Some(curr_started) = curr_node.started else {
            return false;
        };
        let parent = curr_node.parent_pid;
        if parent == 0 || parent == current || !visited.insert(parent) {
            return false;
        }
        let Some(parent_node) = by_pid.get(&parent) else {
            return false;
        };
        let Some(parent_started) = parent_node.started else {
            return false;
        };
        if parent_started > curr_started {
            return false;
        }
        if candidates.contains(&parent) {
            return true;
        }
        current = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use unsafe_libopus::{opus_decode_float, opus_decoder_create, opus_decoder_destroy};

    fn tone(frames: usize, frequency: f32, start: usize) -> Vec<f32> {
        (start..start + frames)
            .flat_map(|frame| {
                let value = (frame as f32 * frequency * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.3;
                [value, value]
            })
            .collect()
    }

    #[test]
    fn opus_round_trip_keeps_the_tone() {
        let mut opus = Opus::new().unwrap();
        let mut error = 0;
        let decoder = unsafe { opus_decoder_create(SAMPLE_RATE as i32, CHANNELS as i32, &mut error) };
        assert_eq!(error, 0);
        let mut decoded = vec![0.0f32; SAMPLES_PER_PACKET];
        let mut energy = 0.0;
        for packet in 0..20 {
            let data = opus.encode(&tone(FRAMES_PER_PACKET, 440.0, packet * FRAMES_PER_PACKET)).unwrap();
            assert!(!data.is_empty() && data.len() < 400, "{} bytes", data.len());
            let frames = unsafe {
                opus_decode_float(
                    decoder,
                    data.as_ptr(),
                    data.len() as i32,
                    decoded.as_mut_ptr(),
                    FRAMES_PER_PACKET as i32,
                    0,
                )
            };
            assert_eq!(frames, FRAMES_PER_PACKET as i32);
            if packet >= 10 {
                energy += decoded.iter().map(|sample| sample * sample).sum::<f32>();
            }
        }
        unsafe { opus_decoder_destroy(decoder) };
        // A 0.3 sine has a mean square of 0.045 per sample; the decoded tone keeps most of it.
        let mean = energy / (10 * SAMPLES_PER_PACKET) as f32;
        assert!(mean > 0.03 && mean < 0.06, "mean square {mean}");
    }

    #[test]
    fn mixer_waits_for_every_playing_source() {
        let mut mixer = Mixer::default();
        mixer.push(1, 1_000, &[0.25; SAMPLES_PER_PACKET], 0);
        mixer.push(2, 2_000, &[0.5; SAMPLES_PER_PACKET / 2], 0);
        assert!(mixer.pop(0).is_none());
        mixer.push(2, 7_000_000, &[0.5; SAMPLES_PER_PACKET / 2], 1);
        let (time, samples) = mixer.pop(1).unwrap();
        assert_eq!(time, 1_000);
        assert!(samples.iter().all(|sample| (*sample - 0.75).abs() < 1e-6));
        assert!(mixer.pop(1).is_none());
    }

    #[test]
    fn silent_sources_are_left_out_and_peaks_clipped() {
        let mut mixer = Mixer::default();
        mixer.push(1, 0, &[0.8; SAMPLES_PER_PACKET * 2], 0);
        mixer.push(2, 0, &[0.8; SAMPLES_PER_PACKET], 0);
        let (_, samples) = mixer.pop(1).unwrap();
        assert!(samples.iter().all(|sample| *sample == 1.0));
        // Source 2 sent nothing more for 60 ms, source 1 did: source 1 goes on alone, 10 ms later.
        mixer.push(1, 20_000_000, &[0.8; SAMPLES_PER_PACKET], 65_000_000);
        let (time, samples) = mixer.pop(70_000_000).unwrap();
        assert_eq!(time, PACKET_NANOSECONDS);
        assert!(samples.iter().all(|sample| (*sample - 0.8).abs() < 1e-6));
    }

    fn stream_root(pid: u32, started: Option<u64>) -> CaptureRoot {
        CaptureRoot { pid, kind: RootKind::Stream { started } }
    }

    #[test]
    fn resolve_capture_targets_prunes_direct_wt_children_and_keeps_handed_off_consoles() {
        let snapshot = vec![
            ProcessNode { pid: 100, parent_pid: 4, started: Some(50) },     // explorer.exe
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) },  // WindowsTerminal.exe
            ProcessNode { pid: 201, parent_pid: 200, started: Some(105) },  // direct tab powershell.exe inside WT
            ProcessNode { pid: 300, parent_pid: 100, started: Some(110) },  // handed-off cmd.exe outside WT
            ProcessNode { pid: 301, parent_pid: 300, started: Some(115) },  // child powershell.exe inside handed-off cmd
        ];
        let mut tracker = HostedConsoleTracker::default();
        let mut roots = vec![stream_root(200, Some(100))];
        roots.extend(tracker.observe(&[(0x10, 201), (0x20, 300), (0x30, 301)], &snapshot));
        // Direct tab (201) collapses into WT (200); handed-off console root (300) and child (301) collapse to 300.
        assert_eq!(resolve_capture_targets(&roots, &snapshot), BTreeSet::from([200, 300]));
    }

    #[test]
    fn resolve_capture_targets_expands_dead_console_root_and_handles_displays_and_cycles() {
        let snapshot = vec![
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) }, // WindowsTerminal.exe
            ProcessNode { pid: 401, parent_pid: 400, started: Some(115) }, // surviving child of exited handed-off cmd (400)
            ProcessNode { pid: 402, parent_pid: 401, started: Some(120) }, // grandchild of 400
            ProcessNode { pid: 500, parent_pid: 501, started: Some(200) }, // synthetic cycle guard
            ProcessNode { pid: 501, parent_pid: 500, started: Some(200) },
        ];
        let mut tracker = HostedConsoleTracker::default();
        let mut roots = vec![stream_root(200, Some(100))];
        roots.extend(tracker.observe(&[(0x40, 400), (0x41, 402)], &snapshot));
        // Exited root 400 expands to live direct child 401; grandchild 402 is already covered by 401's tree.
        assert_eq!(resolve_capture_targets(&roots, &snapshot), BTreeSet::from([200, 401]));
        // Dead root with no surviving children (999) is dropped while WT remains.
        let dead_roots = vec![
            stream_root(200, Some(100)),
            CaptureRoot { pid: 999, kind: RootKind::HostedExited { old_started: None } },
        ];
        assert_eq!(resolve_capture_targets(&dead_roots, &snapshot), BTreeSet::from([200]));
        // Display root 0 always short-circuits to entire-PC mode.
        assert_eq!(
            resolve_capture_targets(&[stream_root(200, Some(100)), stream_root(0, None)], &snapshot),
            BTreeSet::from([0])
        );
        // Cycle does not loop forever; both nodes remain bounded.
        let _ = resolve_capture_targets(&[stream_root(500, Some(200))], &snapshot);
        // Empty snapshot falls back safely to explicit non-zero roots or display 0.
        assert_eq!(
            resolve_capture_targets(&[stream_root(200, Some(100)), stream_root(300, Some(110)), stream_root(0, None)], &[]),
            BTreeSet::from([0])
        );
        assert_eq!(
            resolve_capture_targets(&[stream_root(200, Some(100)), stream_root(300, Some(110))], &[]),
            BTreeSet::from([200, 300])
        );
    }

    #[test]
    fn reused_parent_pid_does_not_prune_unrelated_surviving_stream() {
        // Original process 10 exited and unrelated process A reused PID 10 at started=500; process B (20) has started=60.
        let snapshot = vec![
            ProcessNode { pid: 10, parent_pid: 4, started: Some(500) },
            ProcessNode { pid: 20, parent_pid: 10, started: Some(60) },
        ];
        let roots = [stream_root(10, Some(500)), stream_root(20, Some(60))];
        assert_eq!(resolve_capture_targets(&roots, &snapshot), BTreeSet::from([10, 20]));

        // Explicit stream root whose PID was recycled (started mismatch) is not captured.
        assert_eq!(resolve_capture_targets(&[stream_root(10, Some(100))], &snapshot), BTreeSet::new());

        // If either creation time is inaccessible, avoid falsely pruning an explicit viewed-process target.
        let unknown_times = [
            ProcessNode { pid: 10, parent_pid: 4, started: None },
            ProcessNode { pid: 20, parent_pid: 10, started: Some(60) },
        ];
        assert_eq!(
            resolve_capture_targets(&[stream_root(10, None), stream_root(20, Some(60))], &unknown_times),
            BTreeSet::from([10, 20])
        );
        // Unknown times still preserve both explicit targets and never drop elevated/protected streams.
        let both_unknown = [
            ProcessNode { pid: 10, parent_pid: 4, started: None },
            ProcessNode { pid: 20, parent_pid: 10, started: None },
        ];
        assert_eq!(
            resolve_capture_targets(&[stream_root(10, None), stream_root(20, None)], &both_unknown),
            BTreeSet::from([10, 20])
        );
    }

    #[test]
    fn reused_console_launcher_pid_keeps_surviving_console_child_and_rejects_unrelated_reuse() {
        // Case 1: Tracker observes old console launcher 400 alive at t=110, then 400 exits and unrelated process reuses PID 400 at t=500.
        let before_reuse = vec![
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) },
            ProcessNode { pid: 400, parent_pid: 100, started: Some(110) },
            ProcessNode { pid: 401, parent_pid: 400, started: Some(115) },
        ];
        let after_reuse = vec![
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) },
            ProcessNode { pid: 400, parent_pid: 100, started: Some(500) }, // unrelated reused PID 400
            ProcessNode { pid: 401, parent_pid: 400, started: Some(115) }, // surviving console child of old 400
            ProcessNode { pid: 409, parent_pid: 400, started: Some(510) }, // unrelated child of reused 400
        ];
        let mut tracker = HostedConsoleTracker::default();
        let hosts = [(0x40, 400)];
        let r1 = [vec![stream_root(200, Some(100))], tracker.observe(&hosts, &before_reuse)].concat();
        assert_eq!(resolve_capture_targets(&r1, &before_reuse), BTreeSet::from([200, 400]));

        let r2 = [vec![stream_root(200, Some(100))], tracker.observe(&hosts, &after_reuse)].concat();
        assert_eq!(resolve_capture_targets(&r2, &after_reuse), BTreeSet::from([200, 401]));

        // Case 2: PID 400 was ALREADY reused before the first poll while child 401 (< 500) survived.
        let mut fresh_tracker = HostedConsoleTracker::default();
        let r3 = [vec![stream_root(200, Some(100))], fresh_tracker.observe(&hosts, &after_reuse)].concat();
        assert_eq!(resolve_capture_targets(&r3, &after_reuse), BTreeSet::from([200, 401]));

        // Case 3: Launcher 400 was already dead at first poll (no live node), then unrelated PID 400 starts later without children of its own:
        // tracker retains Exited(None), so new unrelated 400 is never captured.
        let dead_only = vec![
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) },
            ProcessNode { pid: 401, parent_pid: 400, started: Some(115) },
        ];
        let mut dead_first_tracker = HostedConsoleTracker::default();
        let r4 = [vec![stream_root(200, Some(100))], dead_first_tracker.observe(&hosts, &dead_only)].concat();
        assert_eq!(resolve_capture_targets(&r4, &dead_only), BTreeSet::from([200, 401]));
        let r5 = [vec![stream_root(200, Some(100))], dead_first_tracker.observe(&hosts, &after_reuse)].concat();
        assert_eq!(resolve_capture_targets(&r5, &after_reuse), BTreeSet::from([200, 401]));

        // Case 4: Inaccessible live hosted root (started=None) is never captured as an unverified console target.
        let inaccessible = vec![
            ProcessNode { pid: 200, parent_pid: 100, started: Some(100) },
            ProcessNode { pid: 600, parent_pid: 100, started: None },
        ];
        let mut inaccessible_tracker = HostedConsoleTracker::default();
        let r6 = [vec![stream_root(200, Some(100))], inaccessible_tracker.observe(&[(0x60, 600)], &inaccessible)].concat();
        assert_eq!(resolve_capture_targets(&r6, &inaccessible), BTreeSet::from([200]));
    }
}
