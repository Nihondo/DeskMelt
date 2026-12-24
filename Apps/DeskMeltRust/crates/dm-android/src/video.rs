//! Video on Android (A-01, S-A3): the decoder (NDK `AMediaCodec`) that draws into the app's `Surface`, with the
//! acknowledgements and the recovery of the Windows client (`dm_client_core::decode_recovery`).
//!
//! The driver's thread hands each `VideoPacket` to [`VideoSink::packet`], which only queues it: a thread of its own
//! converts the frame to Annex B (`dm_core::annexb::to_annex_b`), feeds the codec and releases its output buffers to the
//! surface. The surface comes from Kotlin as an `ANativeWindow` pointer (`native_bridge`), so no frame crosses JNI.
//!
//! One decoder for one stream: the probe opens one window. Several streams (dialogs on top of a window) come with the
//! stage in Phase 2.

use std::time::Duration;

use dm_protocol::VideoPacket;

/// What the decoder did, for the probe screen.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DecoderSummary {
    /// The codec the device picked (for example `c2.mtk.hevc.decoder`), once one is running.
    pub decoder_name: Option<String>,
    pub has_surface: bool,
    /// Frames put into the decoder.
    pub queued: u64,
    /// Frames released to the surface.
    pub rendered: u64,
    /// Times the decoder was flushed or replaced.
    pub resets: u64,
    pub key_frame_requests: u64,
    /// Times a new surface was given the picture again from the cached frames (not from the server).
    pub replays: u64,
    /// Key frames asked for only to push a held-back frame out of the decoder (see `Worker::flush_held_frame`).
    pub idle_flushes: u64,
    /// From the request to open the window to its first picture released to the surface (A-01 acceptance: within a
    /// second), for the latest window opened.
    pub first_picture_ms: Option<f64>,
    /// From a frame's arrival at the decoder thread to its release to the surface, averaged and the worst.
    pub average_decode_ms: f64,
    pub max_decode_ms: f64,
    pub last_error: Option<String>,
}

/// The latest key frame and the frames after it, kept so that a new surface can show the picture again without the
/// server (A-06): a still window sends no frame for a requested key frame, and a surface that comes back after the app
/// was in the background, or after a rotation, would stay black. The newest key frame starts the cache over; a gap in
/// the frames, or a cache too large to be worth replaying, makes it unusable until the next key frame.
// Only the Android decoder uses it; the Mac builds it for the tests.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Default)]
pub(crate) struct GopCache {
    packets: Vec<VideoPacket>,
    bytes: usize,
    is_complete: bool,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl GopCache {
    /// Frames beyond these are not kept: a long run of deltas replays slowly, and a key frame is near anyway.
    pub(crate) const MAX_FRAMES: usize = 240;
    pub(crate) const MAX_BYTES: usize = 12 * 1024 * 1024;

    pub(crate) fn remember(&mut self, packet: VideoPacket) {
        if packet.is_key_frame {
            self.clear();
            self.is_complete = true;
        }
        if !self.is_complete {
            return;
        }
        if self.packets.len() >= Self::MAX_FRAMES || self.bytes + packet.data.len() > Self::MAX_BYTES {
            self.clear();
            return;
        }
        self.bytes += packet.data.len();
        self.packets.push(packet);
    }

    /// Forgets everything; nothing is kept until the next key frame.
    pub(crate) fn clear(&mut self) {
        self.packets.clear();
        self.bytes = 0;
        self.is_complete = false;
    }

    /// Hands the frames over for a replay (put back with [`restore_frames`](Self::restore_frames)).
    pub(crate) fn take_frames(&mut self) -> Vec<VideoPacket> {
        std::mem::take(&mut self.packets)
    }

    pub(crate) fn restore_frames(&mut self, packets: Vec<VideoPacket>) {
        self.packets = packets;
    }

    /// The frames to decode again, from the key frame, or none when the cache cannot show a picture.
    pub(crate) fn frames(&self) -> &[VideoPacket] {
        if self.is_complete { &self.packets } else { &[] }
    }
}

#[cfg(test)]
mod gop_tests {
    use dm_protocol::VideoCodec;

    use super::*;

    fn packet(sequence: u32, is_key_frame: bool, size: usize) -> VideoPacket {
        VideoPacket {
            stream_id: 1,
            frame_sequence: sequence,
            capture_time: u64::from(sequence),
            codec: VideoCodec::Hevc,
            is_key_frame,
            nal_unit_header_length: 4,
            parameter_sets: Vec::new(),
            data: vec![0; size],
        }
    }

    fn sequences(cache: &GopCache) -> Vec<u32> {
        cache.frames().iter().map(|packet| packet.frame_sequence).collect()
    }

    #[test]
    fn deltas_before_any_key_frame_are_not_kept() {
        let mut cache = GopCache::default();
        cache.remember(packet(0, false, 10));
        assert!(cache.frames().is_empty());
    }

    #[test]
    fn a_key_frame_and_the_deltas_after_it_are_kept_in_order() {
        let mut cache = GopCache::default();
        for (sequence, is_key) in [(4, true), (5, false), (6, false)] {
            cache.remember(packet(sequence, is_key, 10));
        }
        assert_eq!(sequences(&cache), [4, 5, 6]);
    }

    #[test]
    fn a_new_key_frame_starts_the_cache_over() {
        let mut cache = GopCache::default();
        for (sequence, is_key) in [(1, true), (2, false), (3, true), (4, false)] {
            cache.remember(packet(sequence, is_key, 10));
        }
        assert_eq!(sequences(&cache), [3, 4]);
    }

    #[test]
    fn too_many_frames_empty_the_cache_until_the_next_key_frame() {
        let mut cache = GopCache::default();
        cache.remember(packet(0, true, 1));
        for sequence in 1..=GopCache::MAX_FRAMES as u32 {
            cache.remember(packet(sequence, false, 1));
        }
        assert!(cache.frames().is_empty(), "a cache that overflowed cannot be replayed from its start");
        cache.remember(packet(1000, false, 1));
        assert!(cache.frames().is_empty(), "deltas do not refill it");
        cache.remember(packet(1001, true, 1));
        assert_eq!(sequences(&cache), [1001]);
    }

    #[test]
    fn too_many_bytes_empty_the_cache_too() {
        let mut cache = GopCache::default();
        cache.remember(packet(0, true, GopCache::MAX_BYTES / 2 + 1));
        cache.remember(packet(1, false, GopCache::MAX_BYTES / 2 + 1));
        assert!(cache.frames().is_empty());
    }

    #[test]
    fn clearing_forgets_everything() {
        let mut cache = GopCache::default();
        cache.remember(packet(0, true, 10));
        cache.clear();
        assert!(cache.frames().is_empty());
        cache.remember(packet(1, false, 10));
        assert!(cache.frames().is_empty(), "a gap: nothing is kept until a key frame");
    }
}

/// `VideoSink::show_stream` with this puts no stream on the stage (stream numbers start at 1).
pub(crate) const NO_STREAM: u32 = 0;

/// The sizes to try for `AMediaCodec::configure`, best first. The size of the stream is a guess at that point (the window's
/// points times the display scale; the real one is in the stream's parameter sets, and a codec accepts any picture up to the
/// size it was configured with), and a guess a device's decoder refuses made the whole stage black: a Qualcomm SM6225 decoder
/// takes 96x96 to 1920x1088 in steps of 2, so `2048x1111` failed with `BAD_VALUE` while the stream itself was 1754x952. So
/// the guess is made even first, and then, for a decoder that still refuses it, shrunk (same shape) into the sizes the usual
/// decoders cover: Full HD, then HD. A decoder that takes more than these is opened with the first size anyway.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn decoder_size_candidates(width: i32, height: i32) -> Vec<(i32, i32)> {
    const FALLBACK_LIMITS: [(f64, f64); 2] = [(1920.0, 1088.0), (1280.0, 720.0)];
    // Even, and at least 2 (a size that is not positive is a stream whose size is not known: the codec has the SPS).
    let even = |value: f64| ((value / 2.0).round() as i32).max(1) * 2;
    let (width, height) = (f64::from(width.max(2)), f64::from(height.max(2)));
    let mut sizes = vec![(even(width), even(height))];
    for (limit_width, limit_height) in FALLBACK_LIMITS {
        let scale = (limit_width / width).min(limit_height / height).min(1.0);
        let size = (even(width * scale), even(height * scale));
        if size.0 * size.1 < sizes.last().map_or(i32::MAX, |last| last.0 * last.1) {
            sizes.push(size);
        }
    }
    sizes
}

#[cfg(test)]
mod size_tests {
    use super::decoder_size_candidates;

    #[test]
    fn the_guess_is_made_even_and_a_smaller_size_follows_when_it_is_over_full_hd() {
        // The sizes the SM6225 refused: an odd height, and more than 1920x1088.
        assert_eq!(decoder_size_candidates(2048, 1111), vec![(2048, 1112), (1920, 1042), (1280, 694)]);
        assert_eq!(decoder_size_candidates(2240, 1400), vec![(2240, 1400), (1740, 1088), (1152, 720)]);
        assert_eq!(decoder_size_candidates(2240, 1260), vec![(2240, 1260), (1920, 1080), (1280, 720)]);
    }

    #[test]
    fn a_size_within_hd_has_no_smaller_fallback() {
        assert_eq!(decoder_size_candidates(1280, 720), vec![(1280, 720)]);
        // Odd values are made even: 762 x 333 points, which decoded fine on the device, at 1x.
        assert_eq!(decoder_size_candidates(763, 333), vec![(764, 334)]);
        // The size between HD and Full HD gets the Full HD step only when it is over it.
        assert_eq!(decoder_size_candidates(1600, 900), vec![(1600, 900), (1280, 720)]);
    }

    #[test]
    fn a_size_that_is_not_known_still_gives_a_size_to_try() {
        assert_eq!(decoder_size_candidates(0, 0), vec![(2, 2)]);
        assert_eq!(decoder_size_candidates(-5, 7), vec![(2, 8)]);
    }
}

/// A frame still inside the decoder this long after it went in is held back (a decoder that shows a frame only when the next
/// one goes in), so a picture would stay unseen until the screen changes again: a key frame request pushes it out.
pub(crate) const HOLD_FLUSH_AFTER: Duration = Duration::from_millis(30);
/// Changes that come this close together are a moving picture (a video, an animation, a progress bar)...
pub(crate) const MOTION_GAP: Duration = Duration::from_millis(100);
/// ...whose next frame pushes the held one out anyway: only a frame that waits this long, the motion having stopped, is
/// flushed. Asking at once made the REDMI Pad 2's decoder (60 ms a frame) ask for a key frame every 150 ms while a Finder
/// window changed 20 times a second, a fifth of the frames key frames (2026-12-17).
pub(crate) const MOTION_HOLD_FLUSH_AFTER: Duration = Duration::from_millis(200);

/// How long the last change may stay inside the decoder before it counts as held back, given how long before it the change
/// before it went in (`None`: it is the first one).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn held_frame_wait(gap_before: Option<Duration>) -> Duration {
    if gap_before.is_some_and(|gap| gap <= MOTION_GAP) { MOTION_HOLD_FLUSH_AFTER } else { HOLD_FLUSH_AFTER }
}

#[cfg(test)]
mod held_frame_tests {
    use super::*;

    #[test]
    fn a_change_after_a_pause_is_flushed_soon() {
        assert_eq!(held_frame_wait(None), HOLD_FLUSH_AFTER);
        // Typing: a key a few times a second.
        assert_eq!(held_frame_wait(Some(Duration::from_millis(150))), HOLD_FLUSH_AFTER);
    }

    #[test]
    fn a_moving_picture_waits_for_the_motion_to_stop() {
        // 20 frames a second: the next frame comes within the wait, and no key frame is asked for.
        assert_eq!(held_frame_wait(Some(Duration::from_millis(50))), MOTION_HOLD_FLUSH_AFTER);
        assert_eq!(held_frame_wait(Some(MOTION_GAP)), MOTION_HOLD_FLUSH_AFTER);
        assert!(MOTION_HOLD_FLUSH_AFTER >= MOTION_GAP * 2, "room for a frame that comes a little late");
    }
}

/// MediaFormat keys a Qualcomm decoder needs to show each frame as soon as it is decoded: by default it keeps one frame to
/// put the frames in display order, so the last frame of a change stayed inside it until the next one went in. With them the
/// REDMI Pad 2's `c2.qti.avc.decoder` asked for no key frame while a Finder list scrolled for 30 s (63 ms → 24.5 ms a
/// frame; 2026-12-17, A-64).
pub(crate) const QUALCOMM_DECODER_KEYS: &[(&str, i32)] =
    &[("vendor.qti-ext-dec-picture-order.enable", 1), ("vendor.qti-ext-dec-low-latency.enable", 1)];

/// The vendor keys for the decoder of this name (`AMediaCodec_getName`): Qualcomm's (`c2.qti.…`, `OMX.qcom.…`), none for
/// the others (the Retroid's MediaTek decoder is quick without them).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn vendor_decoder_keys(name: &str) -> &'static [(&'static str, i32)] {
    let is_qualcomm = name.starts_with("c2.qti.") || name.starts_with("OMX.qcom.");
    if is_qualcomm { QUALCOMM_DECODER_KEYS } else { &[] }
}

#[cfg(test)]
mod vendor_key_tests {
    use super::*;

    #[test]
    fn only_a_qualcomm_decoder_gets_its_keys() {
        assert_eq!(vendor_decoder_keys("c2.qti.avc.decoder"), QUALCOMM_DECODER_KEYS);
        assert_eq!(vendor_decoder_keys("c2.qti.hevc.decoder"), QUALCOMM_DECODER_KEYS);
        assert_eq!(vendor_decoder_keys("OMX.qcom.video.decoder.avc"), QUALCOMM_DECODER_KEYS);
        assert!(vendor_decoder_keys("c2.mtk.avc.decoder").is_empty());
        assert!(vendor_decoder_keys("c2.android.avc.decoder").is_empty());
        assert!(vendor_decoder_keys("?").is_empty());
    }
}

/// What the decoder keeps of one stream: the recovery state, the frames of the latest key frame onwards, and the size the
/// codec starts with. The stream on the stage has its state in the worker; every other open stream's is parked.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) struct StreamState {
    pub(crate) recovery: dm_client_core::decode_recovery::StreamRecovery,
    pub(crate) gop: GopCache,
    pub(crate) size: (i32, i32),
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl StreamState {
    pub(crate) fn new(size: (i32, i32)) -> Self {
        Self { recovery: dm_client_core::decode_recovery::StreamRecovery::new(), gop: GopCache::default(), size }
    }
}

/// The streams that are open but not on the stage (several windows stay open at once, as on the iPad): their frames are
/// acknowledged and kept from the latest key frame on, but not decoded, so that showing one is at once a picture.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Default)]
pub(crate) struct ParkedStreams {
    states: std::collections::HashMap<u32, StreamState>,
    /// The size a stream's codec starts with, for a stream that is shown before its `register`.
    default_size: (i32, i32),
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl ParkedStreams {
    pub(crate) fn new(default_size: (i32, i32)) -> Self {
        Self { states: std::collections::HashMap::new(), default_size }
    }

    /// A stream started: it waits for the stage, with the size its codec starts with.
    pub(crate) fn register(&mut self, stream_id: u32, size: (i32, i32)) {
        self.states.insert(stream_id, StreamState::new(size));
    }

    /// Puts the shown stream's state away under its id and takes the state of `stream_id` (a new one when it was never
    /// registered).
    pub(crate) fn switch(&mut self, shown: Option<(u32, StreamState)>, stream_id: u32) -> StreamState {
        if let Some((old_id, state)) = shown {
            self.states.insert(old_id, state);
        }
        self.states.remove(&stream_id).unwrap_or_else(|| StreamState::new(self.default_size))
    }

    pub(crate) fn forget(&mut self, stream_id: u32) {
        self.states.remove(&stream_id);
    }

    pub(crate) fn get_mut(&mut self, stream_id: u32) -> &mut StreamState {
        let size = self.default_size;
        self.states.entry(stream_id).or_insert_with(|| StreamState::new(size))
    }

    pub(crate) fn contains(&self, stream_id: u32) -> bool {
        self.states.contains_key(&stream_id)
    }
}

#[cfg(test)]
mod parked_tests {
    use dm_protocol::VideoCodec;

    use super::*;

    fn key_frame(stream_id: u32, sequence: u32) -> VideoPacket {
        VideoPacket {
            stream_id,
            frame_sequence: sequence,
            capture_time: u64::from(sequence),
            codec: VideoCodec::H264,
            is_key_frame: true,
            nal_unit_header_length: 4,
            parameter_sets: Vec::new(),
            data: vec![0; 10],
        }
    }

    #[test]
    fn switching_keeps_each_streams_frames_and_size() {
        let mut parked = ParkedStreams::new((1920, 1080));
        parked.register(1, (800, 600));
        parked.register(2, (400, 300));
        // Stream 1 is shown and gets a key frame; then stream 2 is shown, and stream 1 is put away with its frame.
        let mut one = parked.switch(None, 1);
        assert_eq!(one.size, (800, 600));
        one.gop.remember(key_frame(1, 5));
        let two = parked.switch(Some((1, one)), 2);
        assert_eq!(two.size, (400, 300));
        assert!(two.gop.frames().is_empty());
        let one_again = parked.switch(Some((2, two)), 1);
        assert_eq!(one_again.gop.frames().len(), 1);
        assert_eq!(one_again.size, (800, 600));
        assert!(parked.contains(2), "the stream put away is still there");
        assert!(!parked.contains(1), "the shown stream's state is out of the parked set");
    }

    #[test]
    fn a_stream_never_registered_starts_with_the_default_size() {
        let mut parked = ParkedStreams::new((1920, 1080));
        assert_eq!(parked.switch(None, 9).size, (1920, 1080));
        assert_eq!(parked.get_mut(7).size, (1920, 1080));
    }

    #[test]
    fn forgetting_drops_the_state() {
        let mut parked = ParkedStreams::new((1, 1));
        parked.register(3, (10, 10));
        parked.forget(3);
        assert!(!parked.contains(3));
    }
}

/// A Surface can have only one decoder. The old worker acknowledges after dropping its decoder and native window;
/// enqueueing the detach alone does not order it against another session's worker.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn wait_for_surface_release(send: impl FnOnce(std::sync::mpsc::Sender<()>) -> bool) {
    let (released, answer) = std::sync::mpsc::channel();
    if send(released) {
        let _ = answer.recv();
    }
}

#[cfg(test)]
mod surface_release_tests {
    use super::wait_for_surface_release;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn another_decoder_cannot_attach_until_the_old_worker_acknowledges_release() {
        let (requests, worker) = mpsc::channel();
        let (attached, observation) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            wait_for_surface_release(|released| requests.send(released).is_ok());
            attached.send(()).unwrap();
        });
        let release = worker.recv_timeout(Duration::from_secs(2)).unwrap();
        // The detach was queued, but the old worker has not released its decoder/Surface yet.
        assert!(matches!(observation.recv_timeout(Duration::from_millis(30)), Err(mpsc::RecvTimeoutError::Timeout)));
        release.send(()).unwrap();
        observation.recv_timeout(Duration::from_secs(2)).unwrap();
        thread.join().unwrap();
    }

    #[test]
    fn a_stopped_or_failed_worker_does_not_leave_the_handoff_waiting() {
        wait_for_surface_release(|_| false);
        wait_for_surface_release(|released| { drop(released); true });
    }
}

#[cfg(target_os = "android")]
pub use imp::VideoSink;

#[cfg(not(target_os = "android"))]
pub use stub::VideoSink;

#[cfg(not(target_os = "android"))]
mod stub {
    use std::sync::{Arc, OnceLock};

    use dm_client_core::driver::Handle;
    use dm_protocol::VideoPacket;

    use super::DecoderSummary;

    /// There is no decoder off Android (the Mac only builds and tests the rest).
    pub struct VideoSink;

    impl VideoSink {
        pub fn new(_handle: Arc<OnceLock<Handle>>) -> Arc<Self> {
            Arc::new(Self)
        }
        pub fn packet(&self, _packet: VideoPacket) {}
        pub fn stream_started(&self, _stream_id: u32, _width: i32, _height: i32) {}
        pub fn stream_ended(&self, _stream_id: u32) {}
        pub fn show_stream(&self, _stream_id: u32) {}
        pub fn opening(&self) {}
        pub fn attach_window(&self, _pointer: u64) -> bool {
            false
        }
        pub fn detach_window(&self) {}
        pub fn summary(&self) -> DecoderSummary {
            DecoderSummary::default()
        }
        pub fn stop(&self) {}
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::collections::{HashMap, VecDeque};
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use dm_client_core::driver::Handle;
    use dm_core::annexb::to_annex_b;
    use dm_protocol::{ControlMessage, VideoCodec, VideoPacket};
    use ndk::media::media_codec::{DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
    use ndk::media::media_format::MediaFormat;
    use ndk::native_window::NativeWindow;

    use super::DecoderSummary;

    const START_CODE: [u8; 4] = [0, 0, 0, 1];
    /// How long the thread waits for an input buffer before it gives the frame up (a gap, so a key frame is asked for).
    const INPUT_WAIT: Duration = Duration::from_millis(20);
    /// While the frames kept for a stream are played into a new decoder (`replay`): the decoder takes a few hundred
    /// milliseconds to start and holds only a few input buffers, so with the usual wait the 46 or 124 frames kept ran it
    /// out of buffers (a decoding error, and a still window never answers the key frame request that follows: black).
    const REPLAY_INPUT_WAIT: Duration = Duration::from_millis(250);
    /// How long it waits for a picture after a frame went in: a decoder with no delay answers within a few ms.
    const OUTPUT_WAIT: Duration = Duration::from_millis(8);
    /// The thread also looks at the decoder's output this often when no packet arrives.
    const IDLE_POLL: Duration = Duration::from_millis(16);
    /// Arrival times are kept for this many frames in flight (a decoder that holds more has dropped the rest).
    const MAX_IN_FLIGHT: usize = 64;
    /// At most one flushing key frame request per this long.
    const IDLE_FLUSH_INTERVAL: Duration = Duration::from_millis(150);
    /// A still window may never answer: give up on one held frame after this many requests (the next frame resets it).
    const MAX_IDLE_FLUSHES_PER_FRAME: u32 = 3;
    /// A size to start the codec with when the stream's own is not known; the stream's parameter sets decide.
    const DEFAULT_SIZE: (i32, i32) = (1920, 1080);

    enum Message {
        Opening(Instant),
        Packet(VideoPacket),
        Stream { stream_id: u32, width: i32, height: i32 },
        StreamEnded { stream_id: u32 },
        /// The stream on the stage (the others are only acknowledged and kept).
        Show { stream_id: u32 },
        Window(Option<NativeWindow>),
        DetachWindow(Sender<()>),
        Stop,
    }

    pub struct VideoSink {
        sender: Sender<Message>,
        thread: Mutex<Option<JoinHandle<()>>>,
        summary: Arc<Mutex<DecoderSummary>>,
    }

    impl VideoSink {
        /// `handle` is filled in once the driver has started: acknowledgements and key frame requests go through it.
        pub fn new(handle: Arc<OnceLock<Handle>>) -> Arc<Self> {
            let (sender, receiver) = mpsc::channel();
            let summary = Arc::new(Mutex::new(DecoderSummary::default()));
            let worker_summary = Arc::clone(&summary);
            // The worker holds a `MediaCodec`, which cannot move between threads: it is made on the decoder's own thread.
            let thread = thread::Builder::new()
                .name("deskmelt-decoder".into())
                .spawn(move || Worker::new(handle, worker_summary).run(receiver))
                .expect("the decoder thread starts");
            Arc::new(Self { sender, thread: Mutex::new(Some(thread)), summary })
        }

        /// Called on the driver's thread: only queues.
        pub fn packet(&self, packet: VideoPacket) {
            let _ = self.sender.send(Message::Packet(packet));
        }

        /// A window is being opened now: the time to its first picture is measured from here.
        pub fn opening(&self) {
            let _ = self.sender.send(Message::Opening(Instant::now()));
        }

        /// A stream was started: `width` × `height` pixels are what the codec starts with.
        pub fn stream_started(&self, stream_id: u32, width: i32, height: i32) {
            let _ = self.sender.send(Message::Stream { stream_id, width, height });
        }

        /// The window is no longer viewed: drops the cached frames of the stream (and the decoder if it was shown).
        pub fn stream_ended(&self, stream_id: u32) {
            let _ = self.sender.send(Message::StreamEnded { stream_id });
        }

        /// Puts the stream on the stage: its cached frames are shown at once on the surface.
        pub fn show_stream(&self, stream_id: u32) {
            let _ = self.sender.send(Message::Show { stream_id });
        }

        /// Takes over the `ANativeWindow` reference that `native_bridge` acquired (it is released with the window).
        pub fn attach_window(&self, pointer: u64) -> bool {
            let Some(pointer) = NonNull::new(pointer as usize as *mut _) else { return false };
            // SAFETY: `native_bridge::windowFromSurface` returned this pointer with a reference acquired for us.
            let window = unsafe { NativeWindow::from_ptr(pointer) };
            self.sender.send(Message::Window(Some(window))).is_ok()
        }

        pub fn detach_window(&self) {
            super::wait_for_surface_release(|released| self.sender.send(Message::DetachWindow(released)).is_ok());
        }

        pub fn summary(&self) -> DecoderSummary {
            self.summary.lock().map(|summary| summary.clone()).unwrap_or_default()
        }

        /// Ends the thread (it drops the decoder and the window first). Safe to call twice.
        pub fn stop(&self) {
            let _ = self.sender.send(Message::Stop);
            if let Some(thread) = self.thread.lock().ok().and_then(|mut thread| thread.take()) {
                let _ = thread.join();
            }
        }
    }

    /// `key=value` pairs (integers) from the system property `debug.deskmelt.keys`, comma separated. Debug builds read
    /// them; an unset property gives none.
    fn tuning_keys() -> Vec<(String, i32)> {
        use std::ffi::{CString, c_char, c_int};
        unsafe extern "C" {
            fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
        }
        let name = CString::new("debug.deskmelt.keys").expect("no NUL in the name");
        // PROP_VALUE_MAX is 92 (including the NUL).
        let mut value = [0 as c_char; 92];
        // SAFETY: `name` is NUL terminated and `value` has the room bionic documents for a property value.
        let length = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
        if length <= 0 {
            return Vec::new();
        }
        // SAFETY: bionic wrote a NUL terminated string into `value` (the buffer is zeroed, so it is terminated).
        let text = unsafe { std::ffi::CStr::from_ptr(value.as_ptr()) }.to_string_lossy().into_owned();
        text.split(',')
            .filter_map(|pair| {
                let (key, number) = pair.trim().split_once('=')?;
                Some((key.trim().to_string(), number.trim().parse().ok()?))
            })
            .collect()
    }

    struct Decoder {
        codec: MediaCodec,
        kind: VideoCodec,
    }

    struct Worker {
        handle: Arc<OnceLock<Handle>>,
        summary: Arc<Mutex<DecoderSummary>>,
        window: Option<NativeWindow>,
        decoder: Option<Decoder>,
        /// The stream on the stage: its recovery state, cached frames and codec size. The other open streams are in `parked`.
        shown: super::StreamState,
        parked: super::ParkedStreams,
        stream_id: Option<u32>,
        /// How long `queue` waits for an input buffer: `INPUT_WAIT`, longer while a replay runs.
        input_wait: Duration,
        /// When each frame in the decoder arrived, by presentation time (µs).
        arrivals: HashMap<i64, Instant>,
        arrival_order: VecDeque<i64>,
        decode_ms_total: f64,
        /// `trace=1` in `debug.deskmelt.keys`: one log line per frame going in and coming out.
        traces: bool,
        started: Instant,
        /// `idleflush=0` turns the flushing key frame request off.
        flushes_held_frame: bool,
        last_queued_at: Option<Instant>,
        last_queued_was_key_frame: bool,
        /// The capture time of the last frame queued. The server's quality refinement after a still period (a delta frame as
        /// big as a key frame, or bigger) carries the capture time of the frame before it and looks the same as what is
        /// shown, so it is not worth a flush; a real change, however big (a selection, a scrolled page), has a new one.
        last_queued_pts: Option<i64>,
        last_queued_was_refinement: bool,
        /// When the last real change went in, and how long after the one before it: a moving picture waits longer before
        /// its last frame counts as held back (`super::held_frame_wait`).
        last_change_queued_at: Option<Instant>,
        change_gap: Option<Duration>,
        rendered_since_open: u64,
        last_idle_flush: Option<Instant>,
        idle_flushes_for_frame: u32,
        /// When the window being opened was asked for, until its first picture is out.
        opening_since: Option<Instant>,
    }

    impl Worker {
        fn new(handle: Arc<OnceLock<Handle>>, summary: Arc<Mutex<DecoderSummary>>) -> Self {
            Self {
                handle,
                summary,
                window: None,
                decoder: None,
                shown: super::StreamState::new(DEFAULT_SIZE),
                parked: super::ParkedStreams::new(DEFAULT_SIZE),
                stream_id: None,
                input_wait: INPUT_WAIT,
                arrivals: HashMap::new(),
                arrival_order: VecDeque::new(),
                decode_ms_total: 0.0,
                traces: false,
                started: Instant::now(),
                flushes_held_frame: true,
                last_queued_at: None,
                last_queued_was_key_frame: false,
                last_queued_pts: None,
                last_queued_was_refinement: false,
                last_change_queued_at: None,
                change_gap: None,
                rendered_since_open: 0,
                last_idle_flush: None,
                idle_flushes_for_frame: 0,
                opening_since: None,
            }
        }

        fn run(mut self, receiver: Receiver<Message>) {
            loop {
                match receiver.recv_timeout(IDLE_POLL) {
                    Ok(Message::Opening(at)) => {
                        // A window is being asked for: the time to its first picture is counted from now. The stream on the
                        // stage stays as it is (another window opening does not touch it).
                        self.opening_since = Some(at);
                        self.update(|summary| summary.first_picture_ms = None);
                    }
                    Ok(Message::Packet(packet)) => self.packet(packet),
                    Ok(Message::Stream { stream_id, width, height }) => {
                        let size = (width.max(16), height.max(16));
                        if self.stream_id == Some(stream_id) {
                            // The shown stream started over (the same number again): its frames start over.
                            self.shown = super::StreamState::new(size);
                            self.close_decoder();
                        } else {
                            // A new stream waits for the stage.
                            self.parked.register(stream_id, size);
                        }
                    }
                    Ok(Message::StreamEnded { stream_id }) => {
                        if self.stream_id == Some(stream_id) {
                            self.stream_id = None;
                            self.shown = super::StreamState::new(DEFAULT_SIZE);
                            self.close_decoder();
                        } else {
                            self.parked.forget(stream_id);
                        }
                    }
                    Ok(Message::Show { stream_id }) => self.show(stream_id),
                    Ok(Message::Window(window)) => self.set_window(window),
                    Ok(Message::DetachWindow(released)) => {
                        self.set_window(None);
                        let _ = released.send(());
                    }
                    Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                self.drain(Duration::ZERO);
                self.flush_held_frame();
            }
            self.close_decoder();
            self.window = None;
        }

        fn update(&self, change: impl FnOnce(&mut DecoderSummary)) {
            if let Ok(mut summary) = self.summary.lock() {
                change(&mut summary);
            }
        }

        fn send(&self, message: ControlMessage) {
            if let Some(handle) = self.handle.get() {
                handle.send_control(message);
            }
        }

        fn request_key_frame(&self, stream_id: u32, why: &str) {
            log::info!("stream {stream_id} asks for a key frame: {why}");
            self.update(|summary| summary.key_frame_requests += 1);
            self.send(ControlMessage::RequestKeyFrame { stream_id });
        }

        fn set_window(&mut self, window: Option<NativeWindow>) {
            self.close_decoder();
            self.update(|summary| summary.has_surface = window.is_some());
            self.window = window;
            self.start_showing("a surface was attached");
        }

        /// Puts the stream on the stage: the one that was shown is put away with its frames, the new one's frames go into a
        /// new decoder at once (a window that does not change sends nothing), or a key frame is asked for.
        fn show(&mut self, stream_id: u32) {
            if stream_id == super::NO_STREAM {
                // The stage waits for a window whose stream is not up yet: the picture of the one that was shown must not
                // come back on the new surface meanwhile. It is put away with its frames.
                if let Some(old) = self.stream_id.take() {
                    let fresh = super::StreamState::new(DEFAULT_SIZE);
                    let state = std::mem::replace(&mut self.shown, fresh);
                    self.parked.switch(Some((old, state)), super::NO_STREAM);
                    self.parked.forget(super::NO_STREAM);
                }
                self.close_decoder();
                return;
            }
            if self.stream_id == Some(stream_id) {
                return;
            }
            let fresh = super::StreamState::new(DEFAULT_SIZE);
            let old = self.stream_id.map(|id| (id, std::mem::replace(&mut self.shown, fresh)));
            self.shown = self.parked.switch(old, stream_id);
            self.stream_id = Some(stream_id);
            self.close_decoder();
            self.update(|summary| summary.first_picture_ms = None);
            self.start_showing("the stream was put on the stage");
        }

        /// The shown stream needs a picture to start from (a new surface or another stream): from the frames kept, else from
        /// a key frame the server is asked for.
        fn start_showing(&mut self, why: &str) {
            // Without a surface nothing is decoded: the recovery state stays as it is, so that the frames keep being kept
            // from the key frame on and the server is not asked for a key frame that nobody could show (the stage hidden,
            // the app in the background). The decoder that comes with the next surface starts from the cache.
            if self.window.is_none() {
                return;
            }
            self.shown.recovery.rebind();
            if !self.shown.gop.frames().is_empty() {
                // From the frames kept: the server sends nothing for a window that does not change.
                self.replay();
            } else if let Some(stream_id) = self.stream_id {
                self.request_key_frame(stream_id, why);
            }
        }

        /// Decodes the cached key frame and the frames after it into the new decoder.
        fn replay(&mut self) {
            let packets = self.shown.gop.take_frames();
            log::info!("replaying {} cached frames on the new surface", packets.len());
            self.update(|summary| summary.replays += 1);
            // Catching up may take a moment longer than the usual wait for an input buffer (see `REPLAY_INPUT_WAIT`).
            self.input_wait = REPLAY_INPUT_WAIT;
            for packet in &packets {
                // Each frame at its own time (agy R22): one time for all made two cached changes look 0 ms apart.
                let now = Instant::now();
                let decision = self.shown.recovery.packet(packet.frame_sequence, packet.is_key_frame, now);
                if decision.decodes {
                    self.decode(packet, now);
                }
            }
            self.input_wait = INPUT_WAIT;
            // Cached frames going in one after another are no moving picture: the next held frame waits the usual time.
            self.last_change_queued_at = None;
            self.change_gap = None;
            self.shown.gop.restore_frames(packets);
        }

        fn close_decoder(&mut self) {
            if let Some(decoder) = self.decoder.take() {
                let _ = decoder.codec.stop();
            }
            self.arrivals.clear();
            self.arrival_order.clear();
            self.rendered_since_open = 0;
            self.forget_motion();
            self.update(|summary| summary.decoder_name = None);
        }

        /// What the frames queued so far told about the picture's motion and the frame held back: a new or flushed
        /// decoder starts without it (agy R22), so that a stream put on the stage is not taken as a moving one.
        fn forget_motion(&mut self) {
            self.last_queued_at = None;
            self.last_queued_was_key_frame = false;
            self.last_queued_pts = None;
            self.last_queued_was_refinement = false;
            self.last_change_queued_at = None;
            self.change_gap = None;
            self.idle_flushes_for_frame = 0;
        }

        fn flush(&mut self) {
            if let Some(decoder) = &self.decoder {
                let _ = decoder.codec.flush();
            }
            self.arrivals.clear();
            self.arrival_order.clear();
            self.rendered_since_open = 0;
            self.forget_motion();
            self.update(|summary| summary.resets += 1);
        }

        /// A frame of a stream that is not on the stage: acknowledged (the server limits the frames in flight) and kept from
        /// the latest key frame on, not decoded.
        fn packet_parked(&mut self, packet: VideoPacket) {
            let now = Instant::now();
            let stream_id = packet.stream_id;
            let frame_sequence = packet.frame_sequence;
            let state = self.parked.get_mut(stream_id);
            let decision = state.recovery.packet(frame_sequence, packet.is_key_frame, now);
            if decision.resets_decoder {
                state.gop.clear();
            }
            if decision.decodes {
                state.gop.remember(packet);
            }
            self.send(ControlMessage::FrameAck { stream_id, frame_sequence });
            if let Some(why) = decision.requests_key_frame {
                self.request_key_frame(stream_id, why);
            }
        }

        fn packet(&mut self, packet: VideoPacket) {
            if self.stream_id != Some(packet.stream_id) {
                self.packet_parked(packet);
                return;
            }
            let now = Instant::now();
            let stream_id = packet.stream_id;
            let decision = self.shown.recovery.packet(packet.frame_sequence, packet.is_key_frame, now);
            // Every frame is acknowledged, decoded or not: the server limits the frames in flight.
            self.send(ControlMessage::FrameAck { stream_id, frame_sequence: packet.frame_sequence });
            if let Some(why) = decision.requests_key_frame {
                self.request_key_frame(stream_id, why);
            }
            if decision.resets_decoder {
                self.flush();
                // A frame is missing: the frames kept would replay a broken picture.
                self.shown.gop.clear();
            }
            if !decision.decodes {
                return;
            }
            // Without a surface the frames are only kept, for the next one.
            if self.window.is_some() {
                self.decode(&packet, now);
            }
            self.shown.gop.remember(packet);
        }

        /// Puts one frame into the decoder (opening it first when needed) and releases what comes out.
        fn decode(&mut self, packet: &VideoPacket, now: Instant) {
            let stream_id = packet.stream_id;
            if self.decoder.as_ref().is_some_and(|decoder| decoder.kind != packet.codec) {
                self.close_decoder();
            }
            if self.decoder.is_none()
                && let Err(error) = self.open_decoder(packet)
            {
                log::warn!("stream {stream_id}: no decoder for {:?}: {error}", packet.codec);
                self.update(|summary| summary.last_error = Some(error));
                if let Some(why) = self.shown.recovery.decoding_failed(now) {
                    self.request_key_frame(stream_id, why);
                }
                return;
            }
            let Some(stream) = to_annex_b(&packet.parameter_sets, packet.nal_unit_header_length, &packet.data) else {
                if let Some(why) = self.shown.recovery.unreadable(now) {
                    self.request_key_frame(stream_id, why);
                }
                return;
            };
            let presentation_time = (packet.capture_time / 1000) as i64;
            if self.traces && packet.is_key_frame {
                for set in &packet.parameter_sets {
                    let hex: String = set.iter().map(|byte| format!("{byte:02x}")).collect();
                    log::info!("parameter set ({} bytes) {hex}", set.len());
                }
            }
            if self.traces {
                log::info!(
                    "in  seq={} key={} bytes={} pts={presentation_time} t={}ms",
                    packet.frame_sequence,
                    packet.is_key_frame,
                    stream.len(),
                    self.started.elapsed().as_millis()
                );
            }
            match self.queue(&stream, presentation_time, packet.is_key_frame) {
                Ok(()) => {
                    if packet.is_key_frame {
                        self.shown.recovery.decoded_key_frame();
                    }
                    self.arrivals.insert(presentation_time, now);
                    self.arrival_order.push_back(presentation_time);
                    while self.arrival_order.len() > MAX_IN_FLIGHT {
                        if let Some(oldest) = self.arrival_order.pop_front() {
                            self.arrivals.remove(&oldest);
                        }
                    }
                    self.last_queued_at = Some(now);
                    self.idle_flushes_for_frame = 0;
                    self.last_queued_was_key_frame = packet.is_key_frame;
                    self.last_queued_was_refinement = self.last_queued_pts == Some(presentation_time);
                    self.last_queued_pts = Some(presentation_time);
                    if !packet.is_key_frame && !self.last_queued_was_refinement {
                        self.change_gap = self.last_change_queued_at.map(|at| now.saturating_duration_since(at));
                        self.last_change_queued_at = Some(now);
                    }
                    self.update(|summary| summary.queued += 1);
                    self.drain(OUTPUT_WAIT);
                }
                Err(error) => {
                    log::warn!("stream {stream_id} cannot decode: {error}");
                    self.update(|summary| summary.last_error = Some(error));
                    self.flush();
                    if let Some(why) = self.shown.recovery.decoding_failed(now) {
                        self.request_key_frame(stream_id, why);
                    }
                }
            }
        }

        fn open_decoder(&mut self, packet: &VideoPacket) -> Result<(), String> {
            let window = self.window.as_ref().ok_or("no surface")?;
            let mime = match packet.codec {
                VideoCodec::Hevc => "video/hevc",
                VideoCodec::H264 => "video/avc",
            };
            let mut format = MediaFormat::new();
            format.set_str("mime", mime);
            // Show a picture as soon as it is decoded, and give this codec the CPU's attention (Android 11+, ignored before).
            format.set_i32("low-latency", 1);
            format.set_i32("priority", 0);
            // Tuning for a device: `adb shell setprop debug.deskmelt.keys "latency=0,operating-rate=120"` adds integer
            // MediaFormat keys (and overrides the ones above), so that a decoder that holds frames back can be probed.
            self.traces = false;
            self.flushes_held_frame = true;
            let mut tuned = Vec::new();
            for (key, value) in tuning_keys() {
                if key == "idleflush" {
                    self.flushes_held_frame = value != 0;
                    continue;
                }
                if key == "trace" {
                    self.traces = value != 0;
                    continue;
                }
                log::info!("decoder key {key}={value}");
                format.set_i32(&key, value);
                tuned.push((key, value));
            }
            match (packet.codec, packet.parameter_sets.as_slice()) {
                (VideoCodec::H264, [sps, pps, ..]) => {
                    format.set_buffer("csd-0", &[&START_CODE[..], sps].concat());
                    format.set_buffer("csd-1", &[&START_CODE[..], pps].concat());
                }
                (VideoCodec::Hevc, sets) if !sets.is_empty() => {
                    let all: Vec<u8> = sets.iter().flat_map(|set| START_CODE.iter().chain(set.iter()).copied()).collect();
                    format.set_buffer("csd-0", &all);
                }
                _ => {}
            }
            // The size is a guess (see `decoder_size_candidates`): the first a decoder accepts is the one it starts with.
            let mut opened = None;
            let mut failure = String::new();
            for (width, height) in super::decoder_size_candidates(self.shown.size.0, self.shown.size.1) {
                let codec = MediaCodec::from_decoder_type(mime).ok_or_else(|| format!("the device has no {mime} decoder"))?;
                let name = codec.name().unwrap_or_default();
                for &(key, value) in super::vendor_decoder_keys(&name) {
                    if !tuned.iter().any(|(tuned_key, _)| tuned_key == key) {
                        log::info!("decoder key {key}={value} for {name}");
                        format.set_i32(key, value);
                    }
                }
                format.set_i32("width", width);
                format.set_i32("height", height);
                match codec.configure(&format, Some(window), MediaCodecDirection::Decoder) {
                    Ok(()) => {
                        opened = Some((codec, width, height));
                        break;
                    }
                    Err(error) => {
                        log::warn!("decoder for {mime} {width}x{height} refused to configure: {error:?}");
                        failure = format!("configure {width}x{height}: {error:?}");
                    }
                }
            }
            let Some((codec, width, height)) = opened else { return Err(failure) };
            codec.start().map_err(|error| format!("start: {error:?}"))?;
            let name = codec.name().unwrap_or_else(|_| "?".into());
            log::info!("decoder {name} for {mime} {width}x{height} (the stream's size guessed as {}x{})", self.shown.size.0, self.shown.size.1);
            self.update(|summary| {
                summary.decoder_name = Some(name);
                summary.last_error = None;
            });
            self.decoder = Some(Decoder { codec, kind: packet.codec });
            Ok(())
        }

        fn queue(&self, stream: &[u8], presentation_time: i64, is_key_frame: bool) -> Result<(), String> {
            const BUFFER_FLAG_KEY_FRAME: u32 = 1;
            let decoder = self.decoder.as_ref().ok_or("no decoder")?;
            match decoder.codec.dequeue_input_buffer(self.input_wait).map_err(|error| format!("dequeue input: {error:?}"))? {
                DequeuedInputBufferResult::Buffer(mut input) => {
                    let buffer: &mut [MaybeUninit<u8>] = input.buffer_mut();
                    if buffer.len() < stream.len() {
                        return Err(format!("a frame of {} bytes does not fit the {} byte input buffer", stream.len(), buffer.len()));
                    }
                    // SAFETY: the sizes were checked, and the two ranges do not overlap.
                    unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), buffer.as_mut_ptr().cast::<u8>(), stream.len()) };
                    let flags = if is_key_frame { BUFFER_FLAG_KEY_FRAME } else { 0 };
                    decoder
                        .codec
                        .queue_input_buffer(input, 0, stream.len(), presentation_time.max(0) as u64, flags)
                        .map_err(|error| format!("queue input: {error:?}"))
                }
                DequeuedInputBufferResult::TryAgainLater => Err("the decoder has no free input buffer".into()),
            }
        }

        /// Releases what the decoder has ready to the surface. The first wait is `wait`, the rest do not wait.
        fn drain(&mut self, wait: Duration) {
            let Some(decoder) = &self.decoder else { return };
            let mut timeout = wait;
            loop {
                match decoder.codec.dequeue_output_buffer(timeout) {
                    Ok(DequeuedOutputBufferInfoResult::Buffer(output)) => {
                        timeout = Duration::ZERO;
                        let presentation_time = output.info().presentation_time_us();
                        let has_picture = output.info().size() > 0;
                        if self.traces {
                            log::info!(
                                "out pts={presentation_time} size={} flags={} t={}ms",
                                output.info().size(),
                                output.info().flags(),
                                self.started.elapsed().as_millis()
                            );
                        }
                        let _ = decoder.codec.release_output_buffer(output, has_picture);
                        if !has_picture {
                            continue;
                        }
                        let decode_ms = self
                            .arrivals
                            .remove(&presentation_time)
                            .map(|arrived| arrived.elapsed().as_secs_f64() * 1000.0);
                        if let Some(decode_ms) = decode_ms {
                            self.decode_ms_total += decode_ms;
                        }
                        let total = self.decode_ms_total;
                        self.rendered_since_open += 1;
                        if let Some(since) = self.opening_since.take() {
                            let first_ms = since.elapsed().as_secs_f64() * 1000.0;
                            log::info!("first picture {first_ms:.0} ms after the window was asked for");
                            self.update(|summary| summary.first_picture_ms = Some(first_ms));
                        }
                        self.update_rendered(decode_ms, total);
                    }
                    Ok(DequeuedOutputBufferInfoResult::TryAgainLater) => break,
                    Ok(DequeuedOutputBufferInfoResult::OutputFormatChanged | DequeuedOutputBufferInfoResult::OutputBuffersChanged) => {
                        timeout = Duration::ZERO;
                    }
                    Err(error) => {
                        log::warn!("dequeue output: {error:?}");
                        break;
                    }
                }
            }
        }

        /// A frame that stays inside the decoder after the last input is shown only when the next input pushes it out
        /// (measured on a MediaTek decoder for both H.264 and HEVC, with or without delimiters, a small DPB or an end of
        /// sequence). On a still screen that hides the last change. A key frame request makes the server send one more
        /// frame, which pushes the held one out. The key frame that is then held in its turn is identical to what is
        /// shown, so no further request is made for it, unless nothing was shown yet. The delta frame that the server
        /// sends about 450 ms after a change (a sharper picture, as big as a key frame) is not flushed either: asking
        /// for a key frame makes the server refine again, which looped.
        fn flush_held_frame(&mut self) {
            if !self.flushes_held_frame || self.arrivals.is_empty() || self.idle_flushes_for_frame >= MAX_IDLE_FLUSHES_PER_FRAME {
                return;
            }
            let Some(queued_at) = self.last_queued_at else { return };
            let now = Instant::now();
            let is_overdue = now.saturating_duration_since(queued_at) >= super::held_frame_wait(self.change_gap);
            let is_allowed = self.last_idle_flush.is_none_or(|at| now.saturating_duration_since(at) >= IDLE_FLUSH_INTERVAL);
            // A delta frame with a capture time of its own is a real change (typing, a cursor, a selection, a scrolled page, of
            // any size: judged by size, a selection in a large window was taken for a refinement and stayed unseen); one with
            // the capture time of the frame before it is the server's refinement of a still picture.
            let is_real_change = !self.last_queued_was_key_frame && !self.last_queued_was_refinement;
            let is_unseen = is_real_change || self.rendered_since_open == 0;
            if !(is_overdue && is_allowed && is_unseen) {
                return;
            }
            let Some(stream_id) = self.stream_id else { return };
            self.last_idle_flush = Some(now);
            self.idle_flushes_for_frame += 1;
            self.update(|summary| summary.idle_flushes += 1);
            self.request_key_frame(stream_id, "the decoder holds back the last frame");
        }

        fn update_rendered(&self, decode_ms: Option<f64>, total: f64) {
            self.update(|summary| {
                summary.rendered += 1;
                summary.average_decode_ms = total / summary.rendered as f64;
                if let Some(decode_ms) = decode_ms {
                    summary.max_decode_ms = summary.max_decode_ms.max(decode_ms);
                }
            });
        }
    }
}
