//! One window's or display's video (`StreamPipeline` on the Mac): Windows.Graphics.Capture → NV12 on the GPU →
//! hardware H.264/HEVC → `VideoPacket`s.
//!
//! - Frames arrive only when the window changes. Each one is converted into a free texture slot and becomes the latest
//!   frame; it goes to the encoder when no frame is encoding and the client has acknowledged enough
//!   (`AckTracker`). A newer frame replaces a latest frame that has not gone yet (a skipped frame), so the encoder
//!   always gets the newest picture and its reference chain stays intact.
//! - The last frame sent is kept, so that a key frame can be sent on request while nothing changes.
//! - Once a second: statistics, the bit rate (`BitrateController`) and the capture scale (`CaptureScaleController`).
//! - The capture time sent is when the frame arrived: `SystemRelativeTime` lies about 27 ms in the future (S12).
//!
//! - A thread per window stream follows the window (`win::tracker`): size, title and minimized state go to the client as
//!   `windowChanged`, gathered for up to 150 ms while the window is dragged or resized.
//!
//! - Refine (Phase 4-3 on the Mac): 0.35 s after the last change, the last picture is encoded again `REFINE_FRAMES` times
//!   as delta frames at four times the bit rate, then the bit rate goes back. The Mac caps QP instead; the Intel encoder
//!   cannot (S13). The picture gets sharper with each frame (W-73: a single key frame at four times the bit rate came
//!   out as small as at the normal one, because the rate controller follows a new bit rate over some tens of frames).
//!   The encoder takes the new bit rate only if it was started with `CODECAPI_AVEncVideoTemporalLayerCount` (`win::encoder`).

use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_core::annexb::NAL_LENGTH_SIZE;
use dm_core::elevated_control::{Consent, DisplayCapture};
use dm_core::flow::{AckTracker, BitrateController, recommended_bit_rate};
use dm_core::scale::CaptureScaleController;
use dm_core::stream_activity;
use dm_protocol::{
    ControlMessage, EncodingProfile, Scale, ServerStreamStats, Size, StreamActivity, StreamPriority, StreamStarted, VideoCodec,
    VideoPacket, WindowChanged, WindowInfo, WireMessage,
};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureDirtyRegionMode, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::{Ref, Result};

use super::Server;
use super::outbox::Outbox;
use crate::encoding::{BitRateTarget, Selection};
use crate::log;
use crate::win::catalog::Source;
use crate::win::convert::{Converter, SLOTS};
use crate::win::encoder::{Configuration, Encoder, Output};
use crate::win::thumbnail::capture_item;
use crate::win::tracker::{self, Event};
use crate::win::{clock, d3d, display, input, session_state, window};
#[cfg(test)]
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP};

/// The window as the server lists it now (frame in points), or None once it is gone or no longer offered.
pub type Describe = Arc<dyn Fn() -> Option<WindowInfo> + Send + Sync>;

const DROP_DIALOG_WINDOW: Duration = Duration::from_secs(15);

#[derive(Default)]
struct DropTargetMark {
    active: usize,
    finished_at: Option<Instant>,
}

#[derive(Default)]
struct DropTargetTracker {
    targets: HashMap<usize, DropTargetMark>,
}

impl DropTargetTracker {
    fn note(&mut self, hwnd: usize, now: Instant) {
        self.prune(now);
        let mark = self.targets.entry(hwnd).or_default();
        mark.active += 1;
        mark.finished_at = None;
    }

    fn finish(&mut self, hwnd: usize, now: Instant) {
        self.prune(now);
        if let Some(mark) = self.targets.get_mut(&hwnd) {
            mark.active = mark.active.saturating_sub(1);
            if mark.active == 0 {
                mark.finished_at = Some(now);
            }
        }
    }

    fn is_recent(&mut self, hwnd: usize, now: Instant) -> bool {
        self.prune(now);
        self.targets
            .get(&hwnd)
            .is_some_and(|mark| mark.active > 0 || mark.finished_at.is_some_and(|at| now.saturating_duration_since(at) < DROP_DIALOG_WINDOW))
    }

    fn prune(&mut self, now: Instant) {
        self.targets.retain(|_, mark| {
            mark.active > 0 || mark.finished_at.is_some_and(|at| now.saturating_duration_since(at) < DROP_DIALOG_WINDOW)
        });
    }
}

static RECENT_DROP_TARGETS: OnceLock<Mutex<DropTargetTracker>> = OnceLock::new();

fn drop_targets() -> &'static Mutex<DropTargetTracker> {
    RECENT_DROP_TARGETS.get_or_init(|| Mutex::new(DropTargetTracker::default()))
}

pub(crate) fn note_drop_target(hwnd: usize) {
    drop_targets().lock().unwrap().note(hwnd, Instant::now());
}

pub(crate) fn finish_drop_target(hwnd: usize) {
    drop_targets().lock().unwrap().finish(hwnd, Instant::now());
}

fn is_recent_drop_target(hwnd: usize) -> bool {
    drop_targets().lock().unwrap().is_recent(hwnd, Instant::now())
}

/// The streams of one connection, shared by the session and the threads that open dialogs as child streams.
#[derive(Default)]
pub struct StreamTable {
    list: Mutex<HashMap<u32, Stream>>,
    next_id: AtomicU32,
    generation: AtomicU64,
    closed: AtomicBool,
}

impl StreamTable {
    pub fn next_id(&self) -> u32 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Monotonically increases whenever top-level streams enter or leave the table.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn insert(&self, stream: Stream) -> bool {
        let mut list = self.list.lock().unwrap();
        if self.closed.load(Ordering::Acquire)
            || stream.is_ended()
            || stream.is_announced()
            || list.contains_key(&stream.id)
            || stream.parent.is_some_and(|parent| list.get(&parent).is_none_or(Stream::is_ended))
        {
            drop(list);
            drop(stream);
            return false;
        }
        // Family activity changes hold this same lock. Inherit at insertion (not at the start of preparation), so a
        // parent changed meanwhile is observed and every later change includes this child. Capture has not started yet.
        if let Some(parent) = stream.parent.and_then(|id| list.get(&id)) {
            let activity = parent.shared.state.lock().unwrap().requested_activity;
            stream.set_activity(activity);
        }
        let is_top_level = stream.parent.is_none();
        list.insert(stream.id, stream);
        if is_top_level {
            self.generation.fetch_add(1, Ordering::Release);
        }
        true
    }

    /// Runs `body` with the stream, if it is there.
    pub fn with<T>(&self, id: u32, body: impl FnOnce(&Stream) -> T) -> Option<T> {
        self.list.lock().unwrap().get(&id).map(body)
    }

    /// Takes a stream out with its children (dialogs close with their window). Stop them after the table's lock is
    /// released: stopping waits for their threads, which may be opening a child stream here.
    pub fn take_with_children(&self, id: u32) -> Vec<Stream> {
        let mut list = self.list.lock().unwrap();
        let ids: Vec<u32> = list
            .values()
            .filter(|stream| stream.id == id || stream.parent == Some(id))
            .map(|stream| stream.id)
            .collect();
        let removed: Vec<Stream> = ids.into_iter().filter_map(|id| list.remove(&id)).collect();
        if removed.iter().any(|stream| stream.parent.is_none()) {
            self.generation.fetch_add(1, Ordering::Release);
        }
        removed
    }

    /// Streams that ended on their own (their window closed); they have told the client already.
    pub fn take_ended(&self) -> Vec<Stream> {
        let mut list = self.list.lock().unwrap();
        let ids: Vec<u32> = list.values().filter(|stream| stream.is_ended()).map(|stream| stream.id).collect();
        let removed: Vec<Stream> = ids.into_iter().filter_map(|id| list.remove(&id)).collect();
        if removed.iter().any(|stream| stream.parent.is_none()) {
            self.generation.fetch_add(1, Ordering::Release);
        }
        removed
    }

    /// The streams that have not ended with what they show and whether they are dialogs, by ID; only those the client watches with
    /// `only_watched`.
    pub fn sources(&self, only_watched: bool) -> Vec<(u32, Source, bool)> {
        let list = self.list.lock().unwrap();
        let mut sources: Vec<_> = list
            .values()
            .filter(|stream| !stream.is_ended() && (!only_watched || stream.is_watched()))
            .map(|stream| (stream.id, stream.source, stream.parent.is_some()))
            .collect();
        sources.sort_by_key(|source| source.0);
        sources
    }

    /// Whether the client watches the window of a top-level stream, or one of its children (a settings window it shows instead).
    pub fn is_family_watched(&self, id: u32) -> bool {
        let list = self.list.lock().unwrap();
        list.values().any(|stream| (stream.id == id || stream.parent == Some(id)) && !stream.is_ended() && stream.is_watched())
    }

    /// Runs `body` with the stream and its children.
    pub fn with_family(&self, id: u32, body: impl Fn(&Stream)) {
        for stream in self.list.lock().unwrap().values() {
            if stream.id == id || stream.parent == Some(id) {
                body(stream);
            }
        }
    }

    /// Whether at least one top-level stream is currently active (`entireMac` checks presence without enumerating OS processes).
    pub fn has_streams(&self) -> bool {
        self.list.lock().unwrap().values().any(|stream| stream.parent.is_none() && !stream.is_ended())
    }

    /// Snapshot of currently active top-level streams (`source`, `process_id`, `process_started`) without OS enumeration.
    pub fn top_level_streams(&self) -> Vec<(Source, u32, Option<u64>)> {
        self.list
            .lock()
            .unwrap()
            .values()
            .filter(|stream| stream.parent.is_none() && !stream.is_ended())
            .map(|stream| (stream.source, stream.process_id, stream.process_started))
            .collect()
    }

    pub fn take_all(&self) -> Vec<Stream> {
        let mut list = self.list.lock().unwrap();
        self.closed.store(true, Ordering::Release);
        let removed: Vec<Stream> = list.drain().map(|(_, stream)| stream).collect();
        if removed.iter().any(|stream| stream.parent.is_none()) {
            self.generation.fetch_add(1, Ordering::Release);
        }
        removed
    }

    /// Whether a stream of this connection shows `hwnd`.
    pub fn shows(&self, hwnd: usize) -> bool {
        self.list.lock().unwrap().values().any(|stream| stream.source == Source::Window(hwnd))
    }

    /// `shows`, without a stream that ended and waits to be taken out: the client no longer has that window, so a
    /// window its operation brings forward is opened for it again (agy R16). The streams' own child paths keep `shows`,
    /// so that a child whose stream just failed is not opened again at once.
    pub fn shows_live(&self, hwnd: usize) -> bool {
        self.list.lock().unwrap().values().any(|stream| stream.source == Source::Window(hwnd) && !stream.is_ended())
    }
}

/// What a stream needs to open further streams of the same connection (dialogs, the IME's candidates).
#[derive(Clone)]
pub struct Context {
    pub encoding: Selection,
    pub table: Arc<StreamTable>,
    pub server: Arc<Server>,
    pub outbox: Outbox,
    pub frame_rate: u32,
    pub client_scale: f64,
    pub priority: StreamPriority,
    /// The client draws a video larger than its window (`Hello.acceptsVideoCanvas`).
    pub accepts_video_canvas: bool,
    /// The largest picture the client's decoder takes (`Hello.maxVideoWidth` / `maxVideoHeight`): the output is fitted into it.
    pub max_video_size: Option<dm_core::video_limit::VideoSizeLimit>,
    /// Of the connection's user, to see and answer User Account Control prompts (W-136).
    pub consent: Arc<Consent>,
}

impl Context {
    /// Starts a stream and tells the client (`streamStarted`). `parent` makes it a child window there.
    pub fn open(&self, source: Source, window: WindowInfo, describe: Describe, parent: Option<u32>) -> Result<u32> {
        self.open_with_focus(source, window, describe, parent, source)
    }

    /// `open` with the window that the stream's keys go to and that its focus and clicks bring to the front.
    fn open_with_focus(
        &self,
        source: Source,
        window: WindowInfo,
        describe: Describe,
        parent: Option<u32>,
        focus: Source,
    ) -> Result<u32> {
        let id = self.table.next_id();
        let mut started = StreamStarted {
            stream_id: id,
            window,
            encoding: encoding(self.encoding.codec, self.frame_rate),
            parent_stream_id: parent,
            video_canvas_size: None,
        };
        // The IME's candidate windows are announced with their first picture, at the size it shows (W-37).
        let is_cropped = crops_to_opaque(source, focus).is_some();
        let placed = match source {
            Source::Window(hwnd) if parent.is_some() => Some(window::hwnd(hwnd)),
            _ => None,
        };
        if let Some(hwnd) = placed {
            window::set_placed_by_client(hwnd, true);
        }
        let pending_start = is_cropped.then(|| started.clone());
        let window = started.window.clone();
        let stream = match Stream::start(id, source, focus, window, describe, parent, pending_start, self.clone()) {
            Ok(stream) => stream,
            Err(error) => {
                if let Some(hwnd) = placed {
                    window::set_placed_by_client(hwnd, false);
                }
                return Err(error);
            }
        };
        started.encoding.codec = stream.shared.codec;
        let session = stream.capture.lock().unwrap().session.clone();
        let ready = stream.ready.clone();
        let shared = stream.shared.clone();
        if !self.table.insert(stream) {
            let reason = shared
                .end_reason
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "connection or parent closed during preparation".into());
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, reason));
        }
        if !is_cropped && !shared.announce_start(started) {
            self.close(id, "window closed during preparation");
            let reason =
                shared.end_reason.lock().unwrap().clone().unwrap_or_else(|| "window closed during preparation".into());
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, reason));
        }
        if let Err(error) = session.StartCapture() {
            self.close(id, &error.to_string());
            return Err(error);
        }
        ready.release();
        Ok(id)
    }

    /// A window shown as a child of the stream `parent`: a dialog, or the IME's candidate window. The candidates
    /// (`keeps_parent_focus`) leave the focus with the parent: bringing them to the front takes it from the text, and
    /// the IME closes them.
    fn open_child(&self, parent: u32, hwnd: usize, keeps_parent_focus: bool) -> Option<u32> {
        if self.table.shows(hwnd) {
            return None;
        }
        let focus =
            if keeps_parent_focus { self.table.with(parent, |stream| stream.source())? } else { Source::Window(hwnd) };
        let info = self.server.registry.lock().unwrap().child(window::hwnd(hwnd))?;
        let window_id = info.window_id;
        let server = self.server.clone();
        let describe: Describe = Arc::new(move || server.registry.lock().unwrap().child_info(window_id));
        let codec = self.table.with(parent, |stream| stream.shared.codec)?;
        let mut child_context = self.clone();
        child_context.encoding = Selection { codec, fallback: None };
        match child_context.open_with_focus(Source::Window(hwnd), info, describe, Some(parent), focus) {
            Ok(id) => {
                let summary = window::WindowSummary::of(window::hwnd(hwnd));
                let (frame, ex_style) = (summary.frame, summary.ex_style);
                log!(
                    "stream {parent}: window 0x{hwnd:X} shown as child stream {id} (class {}, {}x{} at {},{}, ex style 0x{ex_style:X})",
                    summary.class,
                    summary.width(),
                    summary.height(),
                    frame.left,
                    frame.top
                );
                Some(id)
            }
            Err(error) => {
                log!("stream {parent}: cannot show window 0x{hwnd:X}: {error}");
                None
            }
        }
    }

    fn close(&self, id: u32, reason: &str) {
        for stream in self.table.take_with_children(id) {
            stream.shared.end(reason);
            stream.stop();
        }
    }
}

const MAX_FRAMES_ENCODING: usize = 1;

/// After a capture for another desktop failed (`Shared::capture_again`).
const CAPTURE_RETRY: Duration = Duration::from_millis(500);

/// The bit rate a refine may ask for at most (four times the current one up to this).
const REFINE_CEILING: i64 = 40_000_000;

/// How many times the still picture is encoded again at the refine's bit rate: on an Edge page full of photos the
/// picture reached 36.8-37.4 dB (the most this content gives) in twelve frames, some 300 KB (W-73).
const REFINE_FRAMES: u32 = 12;

/// The side of the capture pool's buffers for a stream with a canvas, in pixels: the IME's candidate windows are
/// smaller, also at 200 % scaling.
const CANVAS_POOL_PIXELS: i32 = 1024;

/// Direct3D objects shared with the capture, encoder and timer threads (the device is free-threaded and in
/// multithread-protected mode; WinRT devices are agile).
struct Devices {
    device: ID3D11Device,
    winrt: IDirect3DDevice,
}

unsafe impl Send for Devices {}
unsafe impl Sync for Devices {}

#[derive(Default)]
struct Counters {
    captured: i64,
    skipped: i64,
    sent: i64,
    encode_total: f64,
    encode_max: f64,
    changed_area: f64,
}

struct State {
    generation: u64,
    encoder_bit_rate: BitRateTarget,
    acks: AckTracker,
    bit_rate: BitrateController,
    scale: CaptureScaleController,
    client_scale: f64,
    priority: StreamPriority,
    /// What the client asked for with `setStreamActivity`, and whether the window is minimized: together they decide
    /// how many frames go out (`activity`).
    requested_activity: StreamActivity,
    is_minimized: bool,
    /// When the last frame went to the encoder; a background stream waits after it.
    last_sent_at: Instant,
    /// Size of the frame pool's buffers; the window's content changes it.
    pool_size: SizeInt32,
    /// Pixels of the window's content in the last frame.
    content: (u32, u32),
    /// What `crops_to_opaque` leaves out of the content, from each edge.
    insets: Option<RECT>,
    /// For `crops_to_opaque`: the window as the client last got it. A new size goes with the first picture of that
    /// size, so that the client's window does not take it while it still has only the old picture (the window seemed
    /// to move); the stream itself is announced with its first picture, so that the client does not show a window of
    /// the uncropped size and place before it (W-37).
    announced: Option<WindowInfo>,
    /// For `crops_to_opaque`: `announced`'s size in pixels, and the canvas (in points) the client was told of.
    announced_pixels: (i32, i32),
    announced_canvas: Option<Size>,
    /// `streamStarted`, until the first picture goes (`crops_to_opaque` only).
    pending_start: Option<StreamStarted>,
    /// The part of the input that `converter` was built for, and what each slot holds (`crops_to_opaque` only).
    converter_source: RECT,
    pictures: [Option<Picture>; SLOTS],
    converter: Option<Converter>,
    encoder: Option<Encoder>,
    /// Slots in the encoder, oldest first, and whether each went in as a frame of a refine: a refine that the picture
    /// interrupted still has its frames in the encoder, and they are not samples of the path's delay (R12).
    encoding: VecDeque<(usize, bool)>,
    latest: Option<(usize, u64)>,
    last_sent: Option<(usize, u64)>,
    needs_key_frame: bool,
    /// When the last captured picture arrived, and whether it has been refined since.
    last_change: Instant,
    refined: bool,
    /// Whether the log already says why this still picture was not refined (W-73), once per stall.
    stall_logged: bool,
    /// Size in bytes of the last picture that was not a refine, to compare the refine's with (W-73).
    last_frame_bytes: usize,
    /// When the client's last key frame request was logged (at most once a second, W-73).
    key_request_logged: Option<Instant>,
    /// Frames of the refine still to be sent (0: no refine going on); the bit rate goes back after the last.
    refine_left: u32,
    /// Bytes of the refine's frames so far, for the log.
    refine_bytes: usize,
    /// The bit rate the refine going on encodes at, for the log (the current one where a change recreates the encoder).
    refine_rate: i64,
    /// The delay samples of this second (count, largest in milliseconds), for the flow line of the log (W-23).
    delay_samples: (u32, f64),
    sequence: u32,
    counters: Counters,
    last_tick: Instant,
}

/// What a slot of the converter holds: the part of the capture frame, and how big it is in the output.
#[derive(Clone, Copy)]
struct Picture {
    source: RECT,
    output: (u32, u32),
}

struct Shared {
    codec: VideoCodec,
    /// Serializes size and bitrate recreation without holding the state lock while joining the old worker.
    reconfigure: Mutex<()>,
    id: u32,
    outbox: Outbox,
    devices: Devices,
    frame_rate: u32,
    /// Physical pixels per point on the window's monitor, or the display's.
    monitor_scale: f64,
    /// The largest picture the client's decoder takes; the output size is fitted into it (`output_size`).
    max_video_size: Option<dm_core::video_limit::VideoSizeLimit>,
    /// The multiple the converter and the encoder pad their picture to; the SPS crops the padding off
    /// (`Capabilities::size_step`, W-115).
    size_step: u32,
    state: Mutex<State>,
    ended: AtomicBool,
    has_announced: AtomicBool,
    end_reason: Mutex<Option<String>>,
    /// See `crops_to_opaque()`.
    crops_to_opaque: Option<usize>,
    /// The window captured (none for a display): asked to paint again when the pool had to grow (`frame_arrived`).
    window: Option<usize>,
    /// For `crops_to_opaque`: the encoder keeps the size of a canvas larger than the content, which changes size
    /// often, and the client shows the top-left of it (`StreamStarted.videoCanvasSize`).
    canvas: bool,
    /// Held while a window change for the client is made and sent, so that they leave in the order they were made.
    announce: Mutex<()>,
    describe: Describe,
    /// See `Context::consent`.
    consent: Arc<Consent>,
}

/// An asynchronous setup error must survive the short interval before Shared exists.
#[derive(Default)]
struct InitialOutput {
    target: OnceLock<std::sync::Weak<Shared>>,
    failure: Mutex<Option<windows::core::Error>>,
}

impl InitialOutput {
    fn deliver(&self, result: Result<Output>) {
        let mut failure = self.failure.lock().unwrap();
        if let Some(shared) = self.target.get().and_then(std::sync::Weak::upgrade) {
            drop(failure);
            shared.encoded(0, result);
        } else if let Err(error) = result {
            *failure = Some(error);
        }
    }

    fn bind(&self, shared: &Arc<Shared>) {
        let _ = self.target.set(Arc::downgrade(shared));
        let failure = self.failure.lock().unwrap().take();
        if let Some(error) = failure {
            shared.encoded(0, Err(error));
        }
    }
}

/// The window to show only the opaque part of: the IME's candidate windows, whose transparent shadow the video would
/// show black and over the text being typed (W-36). They are the streams whose keys go to another window.
fn crops_to_opaque(source: Source, focus: Source) -> Option<usize> {
    match source {
        Source::Window(hwnd) if focus != source => Some(hwnd),
        _ => None,
    }
}

pub struct Stream {
    pub id: u32,
    source: Source,
    /// Where its keys go and what its focus and clicks bring to the front: the source, or the parent's window for the
    /// IME's candidates.
    focus: Source,
    /// Set for dialogs and the IME's candidates, shown as children of another stream's window.
    pub parent: Option<u32>,
    /// The catalog's ID of what the stream shows (`WindowInfo::window_id`), never given to another window.
    pub window_id: u32,
    /// The window's process, whose sound `viewedApps` plays; 0 for a display (the whole PC).
    pub process_id: u32,
    /// Creation time of `process_id` when the stream opened (`GetProcessTimes`), guarding against PID reuse (R2).
    pub process_started: Option<u64>,
    shared: Arc<Shared>,
    /// Made again by the ticker of a display's stream (`Shared::capture_again`).
    capture: Arc<Mutex<CaptureResources>>,
    ready: Arc<StartGate>,
    stopped: bool,
    ticker: Option<JoinHandle<()>>,
    follower: Option<JoinHandle<()>>,
    /// Where `resize` moved the window from (I-39), to put it back when it gets its own size again.
    placement: Mutex<window::Placement>,
}

pub fn encoding(codec: VideoCodec, frame_rate: u32) -> EncodingProfile {
    EncodingProfile { codec, low_latency: true, scale: Scale::Native, max_frame_rate: i64::from(frame_rate) }
}

#[derive(Default)]
struct StartGate {
    released: Mutex<bool>,
    changed: Condvar,
}
impl StartGate {
    fn wait(&self) {
        let _guard = self.changed.wait_while(self.released.lock().unwrap(), |value| !*value).unwrap();
    }
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

struct CaptureResources {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
}
impl CaptureResources {
    /// Sets up a capture of `item`, not started yet.
    fn new(winrt: &IDirect3DDevice, source: Source, item: &GraphicsCaptureItem, size: SizeInt32, frame_rate: u32) -> Result<Self> {
        let pool =
            Direct3D11CaptureFramePool::CreateFreeThreaded(winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
        let session = pool.CreateCaptureSession(item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        if matches!(source, Source::Window(_)) {
            // Menus, dropdowns and dialogs of the window's app are drawn into its frames (S12).
            let _ = session.SetIncludeSecondaryWindows(true);
        }
        let _ = session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportAndRender);
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000_000 / i64::from(frame_rate.max(1)) });
        Ok(Self { session, pool })
    }

    /// Hands its frames to the stream, and ends the stream when `item` is gone.
    fn deliver(&self, source: Source, item: &GraphicsCaptureItem, shared: &Arc<Shared>) -> Result<()> {
        let frames = Arc::downgrade(shared);
        self.pool.FrameArrived(&TypedEventHandler::new(move |pool: Ref<Direct3D11CaptureFramePool>, _| {
            let (Some(shared), Ok(pool)) = (frames.upgrade(), pool.ok()) else { return Ok(()) };
            if let Ok(frame) = pool.TryGetNextFrame()
                && let Err(error) = shared.frame_arrived(pool, &frame)
            {
                shared.end(&crate::localization::text("error.capture", &[("error", error.to_string())]));
            }
            Ok(())
        }))?;
        let closed = Arc::downgrade(shared);
        let reason = match source {
            Source::Window(_) => crate::localization::text("stream.window_closed", &[]),
            Source::Display(_) => crate::localization::text("stream.display_disconnected", &[]),
        };
        item.Closed(&TypedEventHandler::new(move |_, _| {
            if let Some(shared) = closed.upgrade() {
                shared.end(&reason);
            }
            Ok(())
        }))?;
        Ok(())
    }
}
impl Drop for CaptureResources {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn time_span(duration: Duration) -> TimeSpan {
    TimeSpan { Duration: (duration.as_nanos() / 100) as i64 }
}

fn seconds_now() -> f64 {
    clock::now_ns() as f64 / 1e9
}

impl Stream {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        id: u32,
        source: Source,
        focus: Source,
        window: WindowInfo,
        describe: Describe,
        parent: Option<u32>,
        mut pending_start: Option<StreamStarted>,
        mut context: Context,
    ) -> Result<Self> {
        let window_id = window.window_id;
        let (outbox, frame_rate, client_scale, priority) =
            (context.outbox.clone(), context.frame_rate, context.client_scale, context.priority);
        let crops_to_opaque = crops_to_opaque(source, focus);
        let device = d3d::create_device()?;
        let winrt = d3d::winrt_device(&device)?;
        let item: GraphicsCaptureItem = capture_item(source)?;
        let item_size = item.Size()?;
        // With a canvas the converter takes the pool's size as its input, so the pool starts large enough for the IME's
        // windows: it would otherwise grow with them, and the converter and the encoder be made again each time.
        let canvas = crops_to_opaque.is_some() && context.accepts_video_canvas;
        let size = if canvas {
            SizeInt32 {
                Width: item_size.Width.max(CANVAS_POOL_PIXELS),
                Height: item_size.Height.max(CANVAS_POOL_PIXELS),
            }
        } else {
            item_size
        };
        let capture = CaptureResources::new(&winrt, source, &item, size, frame_rate)?;

        let monitor_scale = match source {
            Source::Window(hwnd) => window::WindowSummary::of(window::hwnd(hwnd)).scale(),
            Source::Display(monitor) => {
                display::list().iter().find(|display| display.monitor == monitor).map_or(1.0, |display| display.scale)
            }
        };
        let scale_limit = client_scale.min(monitor_scale);
        let scale = CaptureScaleController::new(scale_limit, priority, frame_rate).with_native_scale(monitor_scale);
        let content = (item_size.Width.max(1) as u32, item_size.Height.max(1) as u32);
        let max_video_size = context.max_video_size;
        let initial_output = dm_core::video_limit::fit_output_size(scale.scale() / monitor_scale, content, max_video_size);
        let initial_output = if canvas {
            // The remembered canvas may come from a client without a limit: it is the encoder's size, so it is fitted again.
            dm_core::video_limit::clamp_canvas(dm_core::canvas::grow(crops_to_opaque.and_then(remembered_canvas), initial_output), max_video_size)
        } else {
            initial_output
        };
        let initial_input = if canvas { (size.Width as u32, size.Height as u32) } else { content };
        let size_step = context.server.encoding_capabilities.size_step();
        let converter = Converter::new(&device, initial_input, initial_output, size_step, frame_rate)?;
        let relay = Arc::new(InitialOutput::default());
        let (codec, (encoder, initial_rate)) = context
            .encoding
            .prepare(|codec| {
                let rate = BitrateController::maximum(
                    recommended_bit_rate(codec, initial_output.0, initial_output.1, frame_rate),
                    priority,
                );
                let target = relay.clone();
                let encoder = Encoder::new(
                    &device,
                    Configuration {
                        codec,
                        width: initial_output.0,
                        height: initial_output.1,
                        size_step,
                        frame_rate,
                        bit_rate: rate as u32,
                    },
                    move |result| {
                        target.deliver(result);
                    },
                )?;
                let failure = relay.failure.lock().unwrap().take();
                if let Some(error) = failure {
                    drop(encoder);
                    return Err(error);
                }
                Ok((encoder, rate))
            })
            .map_err(|errors| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    errors
                        .into_iter()
                        .map(|(codec, error)| format!("{codec:?}: {error}"))
                        .collect::<Vec<_>>()
                        .join("; "),
                )
            })?;
        context.encoding = Selection { codec, fallback: None };
        if let Some(hwnd) = crops_to_opaque.filter(|_| canvas) {
            remember_canvas(hwnd, initial_output);
        }
        log!(
            "stream {id}: prepared {codec:?} {}x{} with {} at {} bps",
            initial_output.0,
            initial_output.1,
            encoder.name,
            initial_rate
        );
        if let Some(started) = &mut pending_start {
            started.encoding.codec = codec;
        }
        let shared = Arc::new(Shared {
            codec,
            reconfigure: Mutex::new(()),
            id,
            outbox,
            devices: Devices { device, winrt },
            frame_rate,
            monitor_scale,
            max_video_size,
            size_step,
            state: Mutex::new(State {
                generation: 0,
                encoder_bit_rate: BitRateTarget::new(initial_rate as u32),
                acks: AckTracker::new(),
                bit_rate: BitrateController::new(initial_rate),
                scale,
                client_scale,
                priority,
                requested_activity: StreamActivity::Active,
                is_minimized: false,
                last_sent_at: Instant::now(),
                pool_size: size,
                content: (item_size.Width as u32, item_size.Height as u32),
                insets: None,
                announced: None,
                announced_pixels: (0, 0),
                announced_canvas: None,
                pending_start,
                converter_source: RECT { left: 0, top: 0, right: content.0 as i32, bottom: content.1 as i32 },
                pictures: [None; SLOTS],
                converter: Some(converter),
                encoder: Some(encoder),
                encoding: VecDeque::new(),
                latest: None,
                last_sent: None,
                needs_key_frame: true,
                sequence: 0,
                counters: Counters::default(),
                last_tick: Instant::now(),
                last_change: Instant::now(),
                refined: false,
                stall_logged: false,
                last_frame_bytes: 0,
                key_request_logged: None,
                refine_left: 0,
                refine_bytes: 0,
                refine_rate: 0,
                delay_samples: (0, 0.0),
            }),
            ended: AtomicBool::new(false),
            has_announced: AtomicBool::new(false),
            end_reason: Mutex::new(None),
            crops_to_opaque,
            window: match source { Source::Window(hwnd) => Some(hwnd), Source::Display(_) => None },
            canvas,
            announce: Mutex::new(()),
            describe: describe.clone(),
            consent: context.consent.clone(),
        });
        relay.bind(&shared);

        capture.deliver(source, &item, &shared)?;
        let capture = Arc::new(Mutex::new(capture));
        let ready = Arc::new(StartGate::default());
        let start_ticks = ready.clone();
        let ticks = Arc::downgrade(&shared);
        let recaptured = matches!(source, Source::Display(_)).then(|| capture.clone());
        let ticker = thread::Builder::new()
            .name(format!("stream {id} ticker"))
            .spawn(move || {
                start_ticks.wait();
                let _runtime = match crate::win::runtime::Mta::new() {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        if let Some(shared) = ticks.upgrade() {
                            shared.end(&error.to_string());
                        }
                        return;
                    }
                };
                let mut ticks_left = 10;
                // A capture made while the secure desktop is up shows that one.
                let mut captured =
                    if dm_win::desktop::is_secure_desktop_shown() { DisplayCapture::Opened } else { DisplayCapture::User };
                let mut retry_at: Option<Instant> = None;
                while let Some(shared) = ticks.upgrade() {
                    if shared.ended.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(capture) = &recaptured {
                        let wanted = shared.wanted_capture(captured);
                        if wanted == captured {
                            retry_at = None;
                        } else if wanted == DisplayCapture::Nothing {
                            shared.stop_capture(capture);
                            captured = wanted;
                        } else if retry_at.is_none_or(|at| at <= Instant::now()) {
                            match shared.capture_again(source, capture) {
                                Ok(()) => {
                                    log!("stream {}: captures again, for {wanted:?}", shared.id);
                                    captured = wanted;
                                }
                                Err(error) => {
                                    // Once for each change: right after it Windows may not be ready.
                                    if retry_at.is_none() {
                                        log!("stream {}: cannot capture for {wanted:?}: {error}; tries again", shared.id);
                                    }
                                    retry_at = Some(Instant::now() + CAPTURE_RETRY);
                                }
                            }
                        }
                    }
                    shared.refine_if_still();
                    shared.release_held_frame();
                    ticks_left -= 1;
                    if ticks_left == 0 {
                        shared.tick();
                        ticks_left = 10;
                    }
                    drop(shared);
                    thread::sleep(Duration::from_millis(100));
                }
            })
            .ok();
        // Displays are not followed: their size stays (the stream ends if the display goes).
        let (follower, process_id, process_started) = match source {
            Source::Window(target) => {
                // Only top-level windows watch for the IME's candidate window.
                let events = tracker::subscribe(window::hwnd(target), parent.is_none());
                // Only top-level windows describe their close button (`close_button_bounds`).
                let retries_close_button = parent.is_none() && crops_to_opaque.is_none();
                let followed = Arc::downgrade(&shared);
                let start_following = ready.clone();
                let follower = thread::Builder::new()
                    .name(format!("stream {id} window"))
                    .spawn(move || {
                        start_following.wait();
                        // Child streams are made on this thread.
                        let _runtime = match crate::win::runtime::Mta::new() {
                            Ok(runtime) => runtime,
                            Err(error) => {
                                if let Some(shared) = followed.upgrade() {
                                    shared.end(&error.to_string());
                                }
                                return;
                            }
                        };
                        follow(followed, events, window, describe, context, target, retries_close_button)
                    })
                    .ok();
                let pid = window::WindowSummary::of(window::hwnd(target)).app_process_id();
                let started = (pid != 0).then(|| window::process_creation_time(pid)).flatten();
                (follower, pid, started)
            }
            Source::Display(_) => (None, 0, None),
        };
        log!(
            "stream {id}: capturing {}x{} px at {monitor_scale}x{}",
            item_size.Width,
            item_size.Height,
            if canvas { ", with a canvas" } else { "" }
        );
        Ok(Self {
            id,
            source,
            focus,
            parent,
            window_id,
            process_id,
            process_started,
            shared,
            capture,
            ready,
            stopped: false,
            placement: Mutex::new(window::Placement::default()),
            ticker,
            follower,
        })
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn focus(&self) -> Source {
        self.focus
    }

    /// Menus may wait in the input queue: recheck the registry's window identity before using its HWND.
    pub fn menu_target(&self) -> Option<Source> {
        (!self.is_ended() && (self.shared.describe)().is_some()).then_some(self.focus)
    }

    pub fn is_ended(&self) -> bool {
        self.shared.ended.load(Ordering::Relaxed)
    }

    /// Whether the client has the stream on its screen, by what it said last (`setStreamActivity`).
    pub fn is_watched(&self) -> bool {
        self.shared.state.lock().unwrap().requested_activity == StreamActivity::Active
    }

    /// Whether the client has been told of the stream (`streamStarted`).
    pub fn is_announced(&self) -> bool {
        self.shared.has_announced.load(Ordering::Acquire)
    }

    pub fn acknowledge(&self, sequence: u32) {
        let mut state = self.shared.state.lock().unwrap();
        if let Some(delay) = state.acks.did_acknowledge(sequence, seconds_now()) {
            state.delay_samples = (state.delay_samples.0 + 1, state.delay_samples.1.max(delay));
        }
        self.shared.submit(&mut state);
    }

    /// A key frame now, from the last picture if nothing newer comes. A picture sent again carries the current time:
    /// its own capture time would show as seconds of delay on the client.
    pub fn request_key_frame(&self) {
        let mut state = self.shared.state.lock().unwrap();
        // The client asks when it could not decode a picture (W-73): worth a line, but not one per request.
        if state.key_request_logged.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            state.key_request_logged = Some(Instant::now());
            log!(
                "stream {}: key frame requested by the client ({:.1} s after the last change, encoding {}, last sent {})",
                self.id,
                state.last_change.elapsed().as_secs_f64(),
                state.encoding.len(),
                state.last_sent.is_some()
            );
        }
        state.needs_key_frame = true;
        if state.latest.is_none()
            && let Some((slot, _)) = state.last_sent
        {
            state.latest = Some((slot, clock::now_ns()));
        }
        self.shared.submit(&mut state);
    }

    pub fn set_preferences(&self, client_scale: f64, priority: StreamPriority) {
        let mut state = self.shared.state.lock().unwrap();
        state.client_scale = client_scale;
        state.priority = priority;
        let limit = client_scale.min(self.shared.monitor_scale);
        state.scale.set_limit(limit, priority);
    }

    /// The client shows the window, keeps it in the background, or is not watching (`setStreamActivity`).
    pub fn set_activity(&self, activity: StreamActivity) {
        if let Some(interval) = self.shared.set_requested_activity(activity) {
            self.apply_capture_interval(interval);
        }
    }

    /// Asks the capture for fewer pictures a second while the stream is not on the stage. Whether the session takes a new
    /// interval after it started is not documented; when it does not, the frames are held back in `submit` all the same.
    fn apply_capture_interval(&self, interval: Option<Duration>) {
        let interval = interval.unwrap_or_else(|| Duration::from_secs(1) / self.shared.frame_rate.max(1));
        let result = self.capture.lock().unwrap().session.SetMinUpdateInterval(time_span(interval));
        match result {
            Ok(()) => log!("stream {}: capture interval {interval:?} accepted", self.id),
            Err(error) => log!("stream {}: the capture would not take an interval of {interval:?}: {error}", self.id),
        }
    }

    /// Resizes the remote window to `size` points on its monitor (`resizeWindow`).
    pub fn resize(&self, size: Size) {
        let Source::Window(target) = self.source else { return };
        window::resize_to_points(window::hwnd(target), (size.width, size.height), &mut self.placement.lock().unwrap());
    }

    pub fn set_minimized(&self, is_minimized: bool) {
        if let Source::Window(target) = self.source {
            window::set_minimized(window::hwnd(target), is_minimized);
        }
    }

    /// `closeWindow`: as the window's own close button; the stream ends when the window is gone.
    pub fn close_window(&self) {
        if let Source::Window(target) = self.source {
            window::close(window::hwnd(target));
        }
    }

    pub fn stop(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        self.shared.ended.store(true, Ordering::Relaxed);
        self.ready.release();
        {
            // The ticker makes no other one once `ended` is set.
            let capture = self.capture.lock().unwrap();
            let _ = capture.session.Close();
            let _ = capture.pool.Close();
        }
        for thread in [self.ticker.take(), self.follower.take()].into_iter().flatten() {
            let _ = thread.join();
        }
        // Dropped outside the lock: the encoder's thread takes it for each output.
        let encoder = self.shared.state.lock().unwrap().encoder.take();
        drop(encoder);
        if let Some(hwnd) = self.shared.crops_to_opaque {
            window::set_insets(window::hwnd(hwnd), None);
        }
        if self.parent.is_some()
            && let Source::Window(hwnd) = self.source
        {
            window::set_placed_by_client(window::hwnd(hwnd), false);
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Shared {
    /// What the display's capture is to show now (`DisplayCapture::next`): a prompt only to a connection whose user agreed, and
    /// never the lock screen.
    fn wanted_capture(&self, captured: DisplayCapture) -> DisplayCapture {
        let may_control = self.consent.is_given() && dm_win::elevated_permission::is_allowed();
        if captured == DisplayCapture::User && !may_control {
            return captured;
        }
        let is_shown = dm_win::desktop::is_secure_desktop_shown();
        // In the unlocked session only.
        let is_prompt = is_shown && may_control && session_state::current().is_secure_desktop_active == Some(true);
        captured.next(is_shown, is_prompt)
    }

    /// No more pictures until `capture_again`. The stream goes on, with the last one.
    fn stop_capture(&self, capture: &Mutex<CaptureResources>) {
        let capture = capture.lock().unwrap();
        let _ = capture.session.Close();
        let _ = capture.pool.Close();
        log!("stream {}: shows no more of the secure desktop", self.id);
    }

    /// A new capture of the display in place of the old one, which gets no frames while Windows shows its secure desktop: one
    /// made then shows the User Account Control prompt (W-104, W-136). Made again when the user's desktop is back. With a
    /// failure the old one stays.
    fn capture_again(self: &Arc<Self>, source: Source, capture: &Mutex<CaptureResources>) -> Result<()> {
        // Held to the end: a new activity of the stream waits, and then sets the interval of the new session.
        let mut capture = capture.lock().unwrap();
        if self.ended.load(Ordering::Relaxed) {
            return Ok(());
        }
        let item = capture_item(source)?;
        let size = item.Size()?;
        let new = CaptureResources::new(&self.devices.winrt, source, &item, size, self.frame_rate)?;
        new.deliver(source, &item, self)?;
        let (old_size, activity) = {
            let mut state = self.state.lock().unwrap();
            (std::mem::replace(&mut state.pool_size, size), state.activity())
        };
        if let Some(interval) = stream_activity::capture_interval(activity) {
            let _ = new.session.SetMinUpdateInterval(time_span(interval));
        }
        if let Err(error) = new.session.StartCapture() {
            self.state.lock().unwrap().pool_size = old_size;
            return Err(error);
        }
        // Closes the old one.
        *capture = new;
        Ok(())
    }

    fn announce_start(&self, started: StreamStarted) -> bool {
        let _order = self.announce.lock().unwrap();
        if self.ended.load(Ordering::Relaxed) {
            return false;
        }
        self.outbox.send(ControlMessage::StreamStarted { value: started });
        self.has_announced.store(true, Ordering::Release);
        true
    }

    fn end(&self, reason: &str) {
        let _order = self.announce.lock().unwrap();
        if !self.ended.swap(true, Ordering::Relaxed) {
            *self.end_reason.lock().unwrap() = Some(reason.into());
            log!("stream {}: ended: {reason}", self.id);
            // The client knows nothing of a stream whose first picture has not gone.
            if self.has_announced.load(Ordering::Acquire) {
                self.outbox.send(ControlMessage::StreamEnded { stream_id: self.id, reason: reason.into() });
            }
        }
    }

    fn frame_arrived(
        self: &Arc<Self>,
        pool: &Direct3D11CaptureFramePool,
        frame: &Direct3D11CaptureFrame,
    ) -> Result<()> {
        if self.ended.load(Ordering::Relaxed) {
            return Ok(());
        }
        let arrival = clock::now_ns();
        let _reconfigure = self.reconfigure.lock().unwrap();
        let content = frame.ContentSize()?;
        let mut state = self.state.lock().unwrap();
        state.counters.captured += 1;
        if content.Width <= 0 || content.Height <= 0 {
            return Ok(());
        }
        if content.Width > state.pool_size.Width || content.Height > state.pool_size.Height {
            // The window grew beyond the pool's buffers: frames from now on come at the new size.
            pool.Recreate(&self.devices.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content)?;
            state.pool_size = content;
            // This frame is dropped, and a still window sends no other: without a new one the client kept the old
            // picture, stretched to the window's new size (a tablet turned to portrait, 2026-11-30). The window paints
            // again, which captures it at the new size.
            if let Some(hwnd) = self.window {
                window::repaint(window::hwnd(hwnd));
            }
            return Ok(());
        }
        let input = (content.Width as u32, content.Height as u32);
        let texture = d3d::texture(&frame.Surface()?)?;
        let surface = d3d::texture_size(&texture);
        if input.0 > surface.0 || input.1 > surface.1 {
            // A frame captured into one of the pool's buffers from before `Recreate` can still come, with the window's
            // new size: its surface is smaller than that, and the converter refused it with E_INVALIDARG (W-117, the
            // iPad's first open on x270). The next frames come from the new buffers.
            log!("stream {}: dropped a {}x{} frame on a {}x{} surface", self.id, input.0, input.1, surface.0, surface.1);
            return Ok(());
        }
        state.counters.changed_area += changed_area(frame, content);
        state.content = input;
        let mut source = RECT { left: 0, top: 0, right: input.0 as i32, bottom: input.1 as i32 };
        let mut background = None;
        if let Some(hwnd) = self.crops_to_opaque {
            // These windows change only now and then, and are small: reading each frame back costs little.
            let image = d3d::read_bgra(&self.devices.device, &texture, input.0, input.1)?;
            let Some(opaque) = opaque_bounds(&image) else {
                // Not drawn yet.
                return Ok(());
            };
            source = opaque;
            background = Some(background_of(&image, opaque));
            let insets = RECT {
                left: opaque.left,
                top: opaque.top,
                right: input.0 as i32 - opaque.right,
                bottom: input.1 as i32 - opaque.bottom,
            };
            if state.insets != Some(insets) {
                state.insets = Some(insets);
                window::set_insets(window::hwnd(hwnd), Some(insets));
            }
        }
        let shown = ((source.right - source.left) as u32, (source.bottom - source.top) as u32);
        let content = self.output_size(&state, shown);
        // With a canvas the encoder, the converter and the client's decoder keep their size while the content changes
        // (they do not know the capture's size either: the pool's buffers stay as they are).
        let (converter_input, output) = match self.crops_to_opaque.filter(|_| self.canvas) {
            Some(hwnd) => {
                let canvas = dm_core::video_limit::clamp_canvas(dm_core::canvas::grow(remembered_canvas(hwnd), content), self.max_video_size);
                remember_canvas(hwnd, canvas);
                ((state.pool_size.Width as u32, state.pool_size.Height as u32), canvas)
            }
            None => (input, content),
        };
        let needs_rebuild = state.converter.as_ref().is_none_or(|converter| {
            (converter.input_width, converter.input_height) != converter_input
                || (converter.output_width, converter.output_height) != output
                || (!self.canvas && state.converter_source != source)
        });
        if needs_rebuild {
            state = self.rebuild(state, converter_input, output)?;
            state.converter_source = source;
        }
        let Some(slot) = state.free_slot() else {
            state.counters.skipped += 1;
            return Ok(());
        };
        // The content is the whole output unless there is a canvas.
        let destination = RECT { left: 0, top: 0, right: content.0 as i32, bottom: content.1 as i32 };
        state.converter.as_ref().expect("built above").convert(&texture, slot, source, destination, background)?;
        state.pictures[slot] = Some(Picture { source, output: content });
        if state.latest.replace((slot, arrival)).is_some() {
            state.counters.skipped += 1;
        }
        state.last_change = Instant::now();
        state.refined = false;
        state.stall_logged = false;
        if state.refine_left > 0 {
            // The picture moves again before the refine is through: the bit rate goes back at once.
            state.refine_left = 0;
            let rate = state.bit_rate.bit_rate() as u32;
            state.set_bit_rate(rate);
        }
        self.submit(&mut state);
        Ok(())
    }

    /// Makes the window one pixel smaller on an odd side once it has kept its size for a moment, when the picture is the
    /// window at its own size: the picture is even (NV12), and would otherwise be scaled by a pixel (`dm_core::even_window`).
    fn make_even(&self, even: &mut dm_core::even_window::EvenWindow, target: usize) {
        if self.crops_to_opaque.is_some() {
            return;
        }
        let (content, factor, is_active) = {
            let state = self.state.lock().unwrap();
            (state.content, state.scale.scale() / self.monitor_scale, state.activity() == StreamActivity::Active)
        };
        let hwnd = window::hwnd(target);
        // Only an odd size needs to know: the window's frame, style and state are read a few times a second otherwise.
        let is_odd = (content.0 | content.1) % 2 != 0;
        // The frame the difference is applied to: it must have kept still with the picture (`EvenWindow::observe`).
        let frame = is_odd.then(|| {
            let visible = window::frame(hwnd);
            (visible.right - visible.left, visible.bottom - visible.top)
        });
        // A suspended or background stream captures a picture a second or none: its picture can be an old size of a
        // window another stream or the user has changed since (review 88e8c73..c31532d, agy R13).
        let can_resize = is_odd
            && is_active
            && dm_core::even_window::is_native(factor, content, self.max_video_size)
            && window::may_resize_by_itself(hwnd);
        let Some(size) = even.observe(content, frame, seconds_now(), can_resize) else { return };
        let Some(observed) = frame else { return };
        // Applied only to the frame it was worked out from: another stream of the window may have changed it already.
        let given = window::resize_unless_changed(hwnd, |current| {
            dm_core::even_window::frame_for(content, size, observed, current)
        });
        match given {
            Some(_) => log!(
                "stream {}: window {}x{} px made {}x{} for an even picture",
                self.id,
                content.0,
                content.1,
                size.0,
                size.1
            ),
            None => {
                even.not_applied();
                log!("stream {}: window {}x{} px changed meanwhile; not made even", self.id, content.0, content.1);
            }
        }
    }

    /// Output pixels: the window's points at the capture scale, even (NV12), at least 2, within the client's decoder limit (W-84).
    fn output_size(&self, state: &State, size: (u32, u32)) -> (u32, u32) {
        dm_core::video_limit::fit_output_size(state.scale.scale() / self.monitor_scale, size, self.max_video_size)
    }

    /// A new converter and encoder for another size. The old encoder is dropped without the lock (its thread takes
    /// the lock for each output); frames still in it are lost, so the next one is a key frame.
    fn rebuild<'a>(
        self: &'a Arc<Self>,
        mut state: MutexGuard<'a, State>,
        input: (u32, u32),
        output: (u32, u32),
    ) -> Result<MutexGuard<'a, State>> {
        // Invalidation and publication share the same order. Never wait for this mutex with state held.
        drop(state);
        let order = self.announce.lock().unwrap();
        state = self.state.lock().unwrap();
        if self.ended.load(Ordering::Relaxed) {
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "stream ended"));
        }
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let old = state.encoder.take();
        state.encoding.clear();
        state.refine_left = 0;
        drop(state);
        drop(order);
        drop(old);
        let converter = Converter::new(&self.devices.device, input, output, self.size_step, self.frame_rate)?;
        let recommended = recommended_bit_rate(self.codec, output.0, output.1, self.frame_rate);
        let mut state = self.state.lock().unwrap();
        let maximum = BitrateController::maximum(recommended, state.priority);
        if state.sequence == 0 {
            // The first size: start at the ceiling, as the Mac does.
            state.bit_rate = BitrateController::new(maximum);
        } else {
            state.bit_rate.set_maximum(maximum);
        }
        let configuration = Configuration {
            codec: self.codec,
            width: output.0,
            height: output.1,
            size_step: self.size_step,
            frame_rate: self.frame_rate,
            bit_rate: state.bit_rate.bit_rate() as u32,
        };
        state.encoder_bit_rate = BitRateTarget::new(configuration.bit_rate);
        let outputs = Arc::downgrade(self);
        let encoder = Encoder::new(&self.devices.device, configuration, move |result| {
            if let Some(shared) = outputs.upgrade() {
                shared.encoded(generation, result);
            }
        })?;
        log!(
            "stream {}: {}x{} -> {}x{} with {}, {} Mbps",
            self.id,
            input.0,
            input.1,
            output.0,
            output.1,
            encoder.name,
            configuration.bit_rate / 1_000_000
        );
        state.converter = Some(converter);
        state.encoder = Some(encoder);
        state.encoding.clear();
        state.latest = None;
        state.last_sent = None;
        state.needs_key_frame = true;
        Ok(state)
    }

    /// Hands the latest frame to the encoder if the encoder and the network have room.
    fn submit(&self, state: &mut State) {
        if state.latest.is_none()
            || state.encoder_bit_rate.needs_recreation()
            || state.encoding.len() >= MAX_FRAMES_ENCODING
            || state.acks.unacknowledged() >= state.acks.limit(self.frame_rate)
            || state.holds_frame()
        {
            return;
        }
        let (Some(encoder), Some(converter)) = (&state.encoder, &state.converter) else { return };
        let (slot, capture_time) = state.latest.take().expect("checked");
        encoder.encode(converter.texture(slot), capture_time, state.needs_key_frame, slot);
        state.needs_key_frame = false;
        state.last_sent_at = Instant::now();
        let is_refinement = state.refine_left > 0;
        state.encoding.push_back((slot, is_refinement));
    }

    /// On the encoder's thread.
    fn encoded(&self, generation: u64, result: Result<Output>) {
        {
            let state = self.state.lock().unwrap();
            if state.generation != generation || self.ended.load(Ordering::Relaxed) {
                return;
            }
        }
        // Describing a foreign window may query the OS; no lifecycle or state mutex is held here.
        let described = if self.crops_to_opaque.is_some() && matches!(&result, Ok(Output::Frame(_))) {
            (self.describe)()
        } else {
            None
        };
        let order = self.announce.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        if state.generation != generation || self.ended.load(Ordering::Relaxed) {
            return;
        }
        let encoded = match result {
            Ok(Output::Frame(encoded)) => encoded,
            Ok(Output::ReconfigureBitRate(rate)) => {
                state.encoder_bit_rate.require_recreation(rate);
                return;
            }
            Ok(Output::Discarded { tag }) => {
                if state.encoding.front().map(|&(slot, _)| slot) != Some(tag) {
                    drop(state);
                    drop(order);
                    self.end("encoder discarded an unknown texture slot");
                    return;
                }
                state.encoding.pop_front();
                state.counters.skipped += 1;
                state.needs_key_frame = true;
                if state.refine_left > 0 {
                    state.refine_left = 0;
                    let rate = state.bit_rate.bit_rate() as u32;
                    state.set_bit_rate(rate);
                }
                self.submit(&mut state);
                return;
            }
            Err(error) => {
                drop(state);
                drop(order);
                self.end(&crate::localization::text("error.encoder", &[("error", error.to_string())]));
                return;
            }
        };
        let is_refinement = match state.encoding.front() {
            Some(&(slot, is_refinement)) if slot == encoded.tag => {
                state.encoding.pop_front();
                is_refinement
            }
            _ => {
                drop(state);
                drop(order);
                self.end("encoder returned an unknown texture slot");
                return;
            }
        };
        state.last_sent = Some((encoded.tag, encoded.capture_time));
        let frame_bytes = encoded.frame.data.len();
        // Refinements go back to back after a still picture: no sample of the path's queueing delay (W-23). What the frame
        // was when it went in decides, not whether the refine still goes on: a moving picture may have stopped it (R12).
        let is_delay_sample = !is_refinement;
        if is_refinement && state.refine_left > 0 {
            state.refine_bytes += frame_bytes;
            state.refine_left -= 1;
            if state.refine_left == 0 {
                log!(
                    "stream {}: refined: {} frames, {} bytes, bit rate {} -> {}, {:.2} s after the last change, previous picture {} bytes",
                    self.id,
                    REFINE_FRAMES,
                    state.refine_bytes,
                    state.bit_rate.bit_rate(),
                    state.refine_rate,
                    state.last_change.elapsed().as_secs_f64(),
                    state.last_frame_bytes
                );
                let rate = state.bit_rate.bit_rate() as u32;
                state.set_bit_rate(rate);
            } else {
                // The same picture again: the rate controller spends the larger budget on it.
                state.latest = Some((encoded.tag, clock::now_ns()));
            }
        } else if !is_refinement {
            state.last_frame_bytes = frame_bytes;
        }
        // Otherwise the rest of a refine the picture stopped: neither its bytes nor the size of a picture.
        state.sequence = state.sequence.wrapping_add(1);
        let sequence = state.sequence;
        state.acks.did_send_frame(sequence, seconds_now(), frame_bytes, is_delay_sample);
        state.counters.sent += 1;
        state.counters.encode_total += encoded.encode_milliseconds;
        state.counters.encode_max = state.counters.encode_max.max(encoded.encode_milliseconds);
        let packet = VideoPacket {
            stream_id: self.id,
            frame_sequence: sequence,
            capture_time: encoded.capture_time,
            codec: self.codec,
            is_key_frame: encoded.frame.is_key_frame,
            nal_unit_header_length: NAL_LENGTH_SIZE,
            parameter_sets: encoded.frame.parameter_sets,
            data: encoded.frame.data,
        };
        self.submit(&mut state);
        drop(state);
        // Just before the picture: the client applies window changes and then pictures in the order they came.
        self.announce_picture(encoded.tag, described);
        if self.has_announced.load(Ordering::Acquire) {
            self.outbox.send_wire(&WireMessage::Video(packet));
        }
    }

    /// For `crops_to_opaque`: tells the client about the window as the picture in `slot` shows it, if it has not got
    /// that yet: the stream itself with its first picture, then every new size (and canvas). The size is the
    /// picture's, not the window's now, which may have changed again; its new size waits for its own picture.
    fn announce_picture(&self, slot: usize, described: Option<WindowInfo>) {
        if self.crops_to_opaque.is_none() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        let Some(picture) = state.pictures[slot] else { return };
        let Some(mut info) = described
            .or_else(|| state.announced.clone())
            .or_else(|| state.pending_start.as_ref().map(|started| started.window.clone()))
        else {
            return;
        };
        let pixels = (picture.source.right - picture.source.left, picture.source.bottom - picture.source.top);
        info.frame.size =
            Size { width: f64::from(pixels.0) / self.monitor_scale, height: f64::from(pixels.1) / self.monitor_scale };
        // The picture's points per pixel, so that the client shows exactly the window's size of it.
        let canvas = state.converter.as_ref().filter(|_| self.canvas).map(|converter| Size {
            width: f64::from(converter.output_width) * info.frame.size.width / f64::from(picture.output.0),
            height: f64::from(converter.output_height) * info.frame.size.height / f64::from(picture.output.1),
        });
        let message = if let Some(mut started) = state.pending_start.take() {
            started.window = info.clone();
            started.video_canvas_size = canvas;
            ControlMessage::StreamStarted { value: started }
        } else if state.announced.as_ref() != Some(&info) || state.announced_canvas != canvas {
            ControlMessage::WindowChanged {
                value: WindowChanged {
                    stream_id: self.id,
                    window: info.clone(),
                    is_minimized: false,
                    video_canvas_size: canvas,
                },
            }
        } else {
            return;
        };
        state.announced = Some(info);
        state.announced_pixels = pixels;
        state.announced_canvas = canvas;
        drop(state);
        if let Some(hwnd) = self.crops_to_opaque {
            window::note_frame_sent_as(window::hwnd(hwnd), pixels);
        }
        let is_start = matches!(message, ControlMessage::StreamStarted { .. });
        self.outbox.send(message);
        if is_start {
            self.has_announced.store(true, Ordering::Release);
        }
    }

    /// For `crops_to_opaque`: the window moved or changed its title. That goes now, at the size the client has: a new
    /// size waits for its picture (`announce_picture`). Before the stream is announced the first picture brings it all.
    fn announce_moved(&self, current: &WindowInfo, is_minimized: bool) {
        let _order = self.announce.lock().unwrap();
        if self.ended.load(Ordering::Relaxed) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        let Some(announced) = &state.announced else { return };
        let mut info = current.clone();
        info.frame.size = announced.frame.size;
        if info == *announced {
            return;
        }
        let (pixels, canvas) = (state.announced_pixels, state.announced_canvas);
        state.announced = Some(info.clone());
        drop(state);
        if let Some(hwnd) = self.crops_to_opaque {
            window::note_frame_sent_as(window::hwnd(hwnd), pixels);
        }
        self.outbox.send(ControlMessage::WindowChanged {
            value: WindowChanged { stream_id: self.id, window: info, is_minimized, video_canvas_size: canvas },
        });
    }

    /// The last picture again `REFINE_FRAMES` times, sharper, once nothing has changed for 0.35 s and nothing else is on
    /// the way.
    fn refine_if_still(self: &Arc<Self>) {
        if let Err(error) = self.apply_bit_rate_reconfiguration() {
            self.end(&crate::localization::text("error.encoder", &[("error", error.to_string())]));
            return;
        }
        const STILL: Duration = Duration::from_millis(350);
        /// A picture that is still, not refined and blocked this long gets a line in the log (W-73: Edge showed a broken
        /// picture at 0 fps after scrolling; nothing says whether the refine was blocked or never came).
        const STALLED: Duration = Duration::from_secs(3);
        let mut state = self.state.lock().unwrap();
        // Nobody sees a sharper picture of a window that is not on the stage; it is refined again on the way back.
        if state.activity() != StreamActivity::Active {
            return;
        }
        if state.refined
            || state.last_change.elapsed() < STILL
            || !state.encoding.is_empty()
            || state.latest.is_some()
            || state.acks.unacknowledged() > 0
        {
            if !state.refined && !state.stall_logged && state.last_change.elapsed() >= STALLED {
                state.stall_logged = true;
                log!(
                    "stream {}: picture not refined after {:.1} s: encoding {}, latest {}, unacknowledged {}, last sent {}, encoder {}, converter {}",
                    self.id,
                    state.last_change.elapsed().as_secs_f64(),
                    state.encoding.len(),
                    state.latest.is_some(),
                    state.acks.unacknowledged(),
                    state.last_sent.is_some(),
                    state.encoder.is_some(),
                    state.converter.is_some()
                );
            }
            return;
        }
        let Some((slot, _)) = state.last_sent.filter(|_| state.encoder.is_some()) else { return };
        // W-120: where a new bit rate recreates the encoder, the picture is encoded again at the current rate.
        let recreates = crate::win::encoder::recreates_on_bit_rate_change(self.codec);
        state.refine_rate = crate::encoding::refine_bit_rate(state.bit_rate.bit_rate(), REFINE_CEILING, recreates);
        let rate = state.refine_rate as u32;
        state.set_bit_rate(rate);
        state.refined = true;
        state.refine_left = REFINE_FRAMES;
        state.refine_bytes = 0;
        state.latest = Some((slot, clock::now_ns()));
        self.submit(&mut state);
    }

    /// On the ticker, never on the encoder callback. Keep the newest converted picture, recreate at the same codec,
    /// invalidate the old generation before joining it, then resend a keyframe.
    fn apply_bit_rate_reconfiguration(self: &Arc<Self>) -> Result<()> {
        let _serial = self.reconfigure.lock().unwrap();
        let order = self.announce.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        let Some(rate) = state.encoder_bit_rate.take_recreation() else { return Ok(()) };
        if self.ended.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(old) = state.encoder.take() else { return Ok(()) };
        let configuration = Configuration { bit_rate: rate, ..old.configuration };
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        // The newest picture goes again, as a key frame: one the old encoder had taken comes out of it no more.
        let slot = crate::encoding::slot_after_recreation(
            state.latest.map(|(slot, _)| slot),
            state.encoding.back().map(|&(slot, _)| slot),
            state.last_sent.map(|(slot, _)| slot),
        );
        state.encoding.clear();
        state.latest = slot.map(|slot| (slot, clock::now_ns()));
        state.needs_key_frame = true;
        if rate == state.bit_rate.bit_rate() as u32 {
            state.refine_left = 0;
        }
        drop(state);
        drop(order);
        drop(old);
        let outputs = Arc::downgrade(self);
        let encoder = Encoder::new(&self.devices.device, configuration, move |result| {
            if let Some(shared) = outputs.upgrade() {
                shared.encoded(generation, result);
            }
        })?;
        let mut state = self.state.lock().unwrap();
        if self.ended.load(Ordering::Relaxed) {
            drop(state);
            drop(encoder);
            return Ok(());
        }
        state.encoder = Some(encoder);
        // The ticker can change the target while Encoder::new runs without state held.
        let latest_rate = state.encoder_bit_rate.rate();
        if latest_rate != configuration.bit_rate {
            state.set_bit_rate(latest_rate);
        }
        self.submit(&mut state);
        Ok(())
    }

    /// Records what the client asked for. Returns the capture interval to apply when the level changed.
    fn set_requested_activity(&self, activity: StreamActivity) -> Option<Option<Duration>> {
        let mut state = self.state.lock().unwrap();
        let previous = state.activity();
        state.requested_activity = activity;
        self.activity_changed(&mut state, previous)
    }

    /// The window was minimized or restored.
    fn set_window_minimized(&self, is_minimized: bool) {
        // The capture interval is not changed for a minimized window: it gets no frames from the capture anyway, and
        // `submit` holds what could come.
        let mut state = self.state.lock().unwrap();
        let previous = state.activity();
        state.is_minimized = is_minimized;
        self.activity_changed(&mut state, previous);
    }

    /// The level a stream runs at changed: on the way back to `Active` what changed meanwhile goes out at once, and a
    /// picture that stayed as it was is sharpened again. Returns the capture interval for the new level.
    fn activity_changed(&self, state: &mut State, previous: StreamActivity) -> Option<Option<Duration>> {
        let current = state.activity();
        if current == previous {
            return None;
        }
        log!("stream {}: activity {previous:?} -> {current:?} (asked {:?}, minimized {})", self.id, state.requested_activity, state.is_minimized);
        if current == StreamActivity::Active {
            state.last_change = Instant::now();
            state.refined = false;
            self.submit(state);
        }
        Some(stream_activity::capture_interval(current))
    }

    /// On the ticker: a frame held back for a background stream goes out once its interval is over.
    fn release_held_frame(&self) {
        let mut state = self.state.lock().unwrap();
        if state.activity() != StreamActivity::Active && state.latest.is_some() {
            self.submit(&mut state);
        }
    }

    /// Once a second: statistics, bit rate, scale.
    fn tick(&self) {
        let mut state = self.state.lock().unwrap();
        state.acks.expire(seconds_now());
        self.submit(&mut state);
        let interval = state.last_tick.elapsed().as_secs_f64();
        state.last_tick = Instant::now();
        let counters = std::mem::take(&mut state.counters);
        let queue_delay = state.acks.take_queue_delay(seconds_now());
        let (samples, largest) = std::mem::take(&mut state.delay_samples);
        let previous_rate = state.bit_rate.bit_rate();
        let changed = state.bit_rate.update(queue_delay);
        // What the flow control saw, in the seconds that say something: a delay worth noting or a new rate (W-23).
        if let Some(delay) = queue_delay.filter(|&delay| changed || delay >= 10.0 || largest >= 40.0) {
            log!(
                "stream {}: flow: {samples} samples, delay {delay:.1} ms (largest {largest:.1}), path {}, base {}, bit rate {previous_rate} -> {}",
                self.id,
                state.acks.path_bits_per_second().map_or("-".into(), |speed| format!("{:.1} Mbps", speed / 1e6)),
                state.acks.base_round_trip().map_or("-".into(), |base| format!("{:.1} ms", base * 1000.0)),
                state.bit_rate.bit_rate()
            );
        }
        if changed {
            let rate = state.bit_rate.bit_rate() as u32;
            state.refine_left = 0;
            state.set_bit_rate(rate);
        }
        let average_encode = if counters.sent > 0 { counters.encode_total / counters.sent as f64 } else { 0.0 };
        // A changed scale gives the next frame another size, which rebuilds the encoder.
        state.scale.update(average_encode, counters.sent as u32);
        if !self.has_announced.load(Ordering::Acquire) {
            return;
        }
        let (width, height) =
            state.converter.as_ref().map_or((0, 0), |converter| (converter.output_width, converter.output_height));
        let stats = ServerStreamStats {
            stream_id: self.id,
            interval,
            captured_frames: counters.captured,
            skipped_frames: counters.skipped,
            sent_frames: counters.sent,
            average_encode_milliseconds: average_encode,
            max_encode_milliseconds: counters.encode_max,
            changed_area: if counters.captured > 0 { counters.changed_area / counters.captured as f64 } else { 0.0 },
            pixel_width: i64::from(width),
            pixel_height: i64::from(height),
            scale: state.scale.scale(),
            bit_rate: state.bit_rate.bit_rate(),
            base_round_trip_milliseconds: state.acks.base_round_trip().map(|seconds| seconds * 1000.0),
            queue_delay_milliseconds: queue_delay,
            unchanged_frames: 0,
            last_dirty_union: None,
            last_dirty_count: 0,
            source_rect: None,
        };
        drop(state);
        self.outbox.send(ControlMessage::ServerStats { value: stats });
    }
}

impl State {
    /// What the stream does now: the client's request, except that a minimized window sends nothing.
    fn activity(&self) -> StreamActivity {
        stream_activity::effective(self.requested_activity, self.is_minimized)
    }

    /// Whether the picture waiting in `latest` is kept for later (a stream that is not on the stage).
    fn holds_frame(&self) -> bool {
        stream_activity::holds_frame(self.activity(), self.last_sent_at.elapsed(), self.needs_key_frame)
    }

    fn set_bit_rate(&mut self, rate: u32) {
        self.encoder_bit_rate.request(rate);
        if let Some(encoder) = &self.encoder {
            encoder.set_bit_rate(rate);
        }
    }

    /// A texture slot neither in the encoder, nor waiting, nor kept as the last frame sent.
    fn free_slot(&self) -> Option<usize> {
        (0..SLOTS).find(|slot| {
            !self.encoding.iter().any(|&(busy, _)| busy == *slot)
                && self.latest.is_none_or(|(latest, _)| latest != *slot)
                && self.last_sent.is_none_or(|(last, _)| last != *slot)
        })
    }
}

/// The smallest rectangle (right and bottom exclusive) holding the pixels of `image` that are at least half opaque,
/// or nothing if there are none. The IME's windows are opaque inside a shadow of 11 pixels at the sides and 19 above
/// and below (Windows 11, 100 %), transparent black.
fn opaque_bounds(image: &d3d::BgraImage) -> Option<RECT> {
    let width = image.width as usize;
    let mut bounds: Option<RECT> = None;
    for (index, pixel) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] < 128 {
            continue;
        }
        let (x, y) = ((index % width) as i32, (index / width) as i32);
        bounds = Some(match bounds {
            None => RECT { left: x, top: y, right: x + 1, bottom: y + 1 },
            Some(r) => {
                RECT { left: r.left.min(x), top: r.top.min(y), right: r.right.max(x + 1), bottom: r.bottom.max(y + 1) }
            }
        });
    }
    bounds
}

/// The colour of the candidate window's background, to fill what a canvas holds beyond the content: a pixel inside the
/// bottom edge, which is bare (as red, green, blue).
fn background_of(image: &d3d::BgraImage, opaque: RECT) -> [u8; 3] {
    let x = ((opaque.left + opaque.right) / 2).clamp(0, image.width as i32 - 1) as usize;
    let y = (opaque.bottom - 5).clamp(opaque.top, image.height as i32 - 1).max(0) as usize;
    let at = (y * image.width as usize + x) * 4;
    image.pixels.get(at..at + 3).map_or([0, 0, 0], |bgr| [bgr[2], bgr[1], bgr[0]])
}

/// The canvases that streams of IME windows have grown to, by window: the next stream of the window starts with it,
/// so that the encoder is not made again as the content grows.
static CANVASES: Mutex<Vec<(usize, (u32, u32))>> = Mutex::new(Vec::new());

fn remembered_canvas(hwnd: usize) -> Option<(u32, u32)> {
    CANVASES.lock().unwrap().iter().find(|(window, _)| *window == hwnd).map(|(_, canvas)| *canvas)
}

fn remember_canvas(hwnd: usize, canvas: (u32, u32)) {
    let mut list = CANVASES.lock().unwrap();
    list.retain(|(window, _)| *window != hwnd);
    list.push((hwnd, canvas));
}

/// The share of the frame its dirty regions cover (overlaps counted twice); the whole frame without them.
fn changed_area(frame: &Direct3D11CaptureFrame, content: SizeInt32) -> f64 {
    let Ok(regions) = frame.DirtyRegions() else { return 1.0 };
    let Ok(count) = regions.Size() else { return 1.0 };
    let area: f64 = (0..count)
        .filter_map(|index| regions.GetAt(index).ok())
        .map(|rect| f64::from(rect.Width) * f64::from(rect.Height))
        .sum();
    (area / (f64::from(content.Width) * f64::from(content.Height))).min(1.0)
}

/// Follows the window until the stream ends: `windowChanged` for new sizes, titles and positions (gathered while
/// events keep coming, up to 150 ms) and for minimizing, `streamEnded` when it is destroyed. Dialogs it owns that reach
/// outside it become child streams (those inside are in its frames already, `IncludeSecondaryWindows`), and so does the
/// IME's candidate window while this window is in front.
///
/// With `retries_close_button`, a close button that could not be verified (the app was busy, the window was still
/// settling after a move or a restore) is looked for again for a few seconds after each change: until the client
/// learns of it, clicks on it reach the remote window and close it.
#[allow(clippy::too_many_arguments)]
fn follow(
    shared: std::sync::Weak<Shared>,
    events: Receiver<Event>,
    mut window: WindowInfo,
    describe: Describe,
    context: Context,
    target: usize,
    retries_close_button: bool,
) {
    const QUIET: Duration = Duration::from_millis(60);
    const LONGEST: Duration = Duration::from_millis(150);
    /// The candidate window is cloaked for a moment between predictions and candidates (S12).
    const CANDIDATES_LINGER: Duration = Duration::from_millis(400);
    const OPERATION_DIALOG_LINGER: Duration = Duration::from_millis(150);
    const CLOSE_BUTTON_RETRY_FOR: Duration = Duration::from_secs(5);
    const CLOSE_BUTTON_RETRY_EVERY: Duration = Duration::from_millis(500);
    let is_explorer = window::WindowSummary::of(window::hwnd(target)).class == "CabinetWClass";
    let mut is_minimized = false;
    let mut candidates = TransientChild::new(CANDIDATES_LINGER, "IME window");
    let mut operation_dialog = TransientChild::new(OPERATION_DIALOG_LINGER, "Explorer operation dialog");
    let mut close_button_retry_until = Instant::now() + CLOSE_BUTTON_RETRY_FOR;
    let mut close_button_retried = Instant::now();
    let mut even = dm_core::even_window::EvenWindow::default();
    loop {
        let wait = if candidates.is_open() || operation_dialog.is_open() { Duration::from_millis(100) } else { Duration::from_millis(500) };
        let event = events.recv_timeout(wait);
        let Some(stream) = shared.upgrade() else { return };
        if stream.ended.load(Ordering::Relaxed) {
            return;
        }
        stream.make_even(&mut even, target);
        // Some transient windows (IME mode, Explorer OperationStatusWindow) are hidden instead of destroyed or cloaked.
        candidates.poll(&context, stream.id);
        operation_dialog.poll(&context, stream.id);
        let event = match event {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => {
                if retries_close_button
                    && !is_minimized
                    && window.close_button_bounds.is_none()
                    && Instant::now() < close_button_retry_until
                    && close_button_retried.elapsed() >= CLOSE_BUTTON_RETRY_EVERY
                {
                    close_button_retried = Instant::now();
                    if let Some(described) = describe()
                        && described.close_button_bounds.is_some()
                    {
                        window = described;
                        window::note_frame_sent(window::hwnd(target));
                        stream.outbox.send(ControlMessage::WindowChanged {
                            value: WindowChanged {
                                stream_id: stream.id,
                                window: window.clone(),
                                is_minimized,
                                video_canvas_size: None,
                            },
                        });
                    }
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        close_button_retry_until = Instant::now() + CLOSE_BUTTON_RETRY_FOR;
        let mut gathered = Gathered::default();
        gathered.take(event);
        let started = Instant::now();
        while gathered.changed && !gathered.destroyed && started.elapsed() < LONGEST {
            match events.recv_timeout(QUIET.min(LONGEST.saturating_sub(started.elapsed()))) {
                Ok(event) => gathered.take(event),
                Err(_) => break,
            }
        }
        if gathered.destroyed {
            stream.end(&crate::localization::text("stream.window_closed", &[]));
            return;
        }
        let was_minimized = is_minimized;
        if let Some(value) = gathered.minimized {
            is_minimized = value;
        }
        if is_minimized != was_minimized {
            // A minimized window sends nothing, whatever the client asked (`setStreamActivity`).
            stream.set_window_minimized(is_minimized);
        }
        // A minimized window's frame is off screen; the client keeps the last one.
        let mut current = window.clone();
        if !is_minimized && let Some(described) = describe() {
            current = described;
        }
        if current != window || is_minimized != was_minimized {
            window = current;
            if stream.crops_to_opaque.is_some() {
                // A cropped IME window's new size goes with its first picture of that size (`announce_picture`).
                stream.announce_moved(&window, is_minimized);
            } else {
                window::note_frame_sent(window::hwnd(target));
                stream.outbox.send(ControlMessage::WindowChanged {
                    value: WindowChanged {
                        stream_id: stream.id,
                        window: window.clone(),
                        is_minimized,
                        video_canvas_size: None,
                    },
                });
            }
        }
        for owned in gathered.owned {
            // Dialogs are shown before they are placed; look once they are.
            thread::sleep(Duration::from_millis(150));
            if needs_child_stream(owned, target)
                || ((is_explorer || is_recent_drop_target(target)) && is_inside_confirm_dialog(owned))
            {
                context.open_child(stream.id, owned, false);
            }
        }
        for (other, shown) in gathered.others {
            if is_candidate_window(other) {
                match (shown, candidates.held) {
                    (true, Some((hwnd, _))) if hwnd == other => candidates.hidden_since = None,
                    (true, _) if input::is_in_front(window::hwnd(target)) => {
                        // Another of the IME's windows replaces the one shown (the input mode, then the candidates).
                        candidates.replace(&context, stream.id, other, true);
                    }
                    (false, Some((hwnd, _))) if hwnd == other => candidates.mark_hidden(),
                    _ => {}
                }
            } else if is_explorer && is_explorer_operation_window(other) {
                match (shown, operation_dialog.held) {
                    (true, Some((hwnd, _))) if hwnd == other => operation_dialog.hidden_since = None,
                    (true, _) if is_recent_drop_target(target) || input::is_in_front(window::hwnd(target)) => {
                        // Explorer briefly shows progress sizing before settling into the conflict prompt.
                        thread::sleep(Duration::from_millis(150));
                        if is_explorer_operation_window(other) && !context.table.shows(other) {
                            operation_dialog.replace(&context, stream.id, other, false);
                        }
                    }
                    (false, Some((hwnd, _))) if hwnd == other => operation_dialog.mark_hidden(),
                    _ => {}
                }
            }
        }
    }
}

struct TransientChild {
    held: Option<(usize, u32)>,
    hidden_since: Option<Instant>,
    linger: Duration,
    label: &'static str,
}

impl TransientChild {
    fn new(linger: Duration, label: &'static str) -> Self {
        Self { held: None, hidden_since: None, linger, label }
    }

    fn is_open(&self) -> bool {
        self.held.is_some()
    }

    fn mark_hidden(&mut self) {
        if self.hidden_since.is_none() {
            self.hidden_since = Some(Instant::now());
        }
    }

    fn replace(&mut self, context: &Context, parent: u32, other: usize, keeps_parent_focus: bool) {
        if let Some((hwnd, id)) = self.held.take() {
            log!("stream {parent}: {} 0x{other:X} replaces 0x{hwnd:X} (child stream {id})", self.label);
            context.close(id, "hidden");
        }
        self.held = context.open_child(parent, other, keeps_parent_focus).map(|id| (other, id));
        self.hidden_since = None;
    }

    fn poll(&mut self, context: &Context, parent: u32) {
        let Some((hwnd, id)) = self.held else { return };
        if !context.table.shows(hwnd) {
            self.held = None;
            self.hidden_since = None;
            return;
        }
        let summary = window::WindowSummary::of(window::hwnd(hwnd));
        let is_showing = summary.is_visible && !summary.is_cloaked;
        match (is_showing, self.hidden_since) {
            (true, Some(_)) => self.hidden_since = None,
            (false, None) => self.hidden_since = Some(Instant::now()),
            _ => {}
        }
        if let Some(hidden) = self.hidden_since
            && hidden.elapsed() >= self.linger
        {
            self.held = None;
            self.hidden_since = None;
            log!("stream {parent}: {} 0x{hwnd:X} (child stream {id}) hidden", self.label);
            context.close(id, "hidden");
        }
    }
}

fn is_dialog_candidate_summary(child: &window::WindowSummary) -> bool {
    let scale = child.scale();
    child.is_visible
        && !child.is_cloaked
        && child.ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
        && dm_core::child_dialog::is_large_enough(f64::from(child.width()) / scale, f64::from(child.height()) / scale)
}

/// A dialog-like window (not a menu, tooltip or other popup that does not take the focus) of at least 100 x 60 points
/// that its owner's picture does not show.
fn needs_child_stream(hwnd: usize, owner: usize) -> bool {
    needs_child_stream_summary(&window::WindowSummary::of(window::hwnd(hwnd)), window::frame(window::hwnd(owner)))
}

/// The owner's window capture draws the windows it owns that have `WS_POPUP` (a `#32770` dialog, a message box), but
/// only where they lie inside it, and never an owned window without `WS_POPUP`: such a dialog (a WinForms one, centred
/// in its owner) was in no picture at all (W-100). So a dialog gets its own stream when it reaches outside its owner
/// (`dm_core::child_dialog`, shared with the Mac) or has no `WS_POPUP`.
fn needs_child_stream_summary(child: &window::WindowSummary, owner_frame: RECT) -> bool {
    if !is_dialog_candidate_summary(child) {
        return false;
    }
    if child.style & WS_POPUP.0 == 0 {
        return true;
    }
    let edges = |r: RECT| (f64::from(r.left), f64::from(r.top), f64::from(r.right), f64::from(r.bottom));
    dm_core::child_dialog::reaches_outside(edges(child.frame), edges(owner_frame))
}

/// Standard modal dialog (`#32770`) owned by Explorer or an active drop target even when centered inside its rect.
fn is_inside_confirm_dialog(hwnd: usize) -> bool {
    let summary = window::WindowSummary::of(window::hwnd(hwnd));
    is_inside_confirm_summary(&summary)
}

fn is_inside_confirm_summary(summary: &window::WindowSummary) -> bool {
    summary.class == "#32770" && is_dialog_candidate_summary(summary)
}

/// Windows 11 Explorer's file conflict / progress dialog (`OperationStatusWindow`), which runs unowned in Explorer's
/// shell process and often lies inside the parent Explorer window's bounds.
fn is_explorer_operation_window(hwnd: usize) -> bool {
    let summary = window::WindowSummary::of(window::hwnd(hwnd));
    let process_path = window::process_path(summary.process_id);
    is_explorer_operation_summary(&summary, process_path.as_deref())
}

fn is_explorer_operation_summary(summary: &window::WindowSummary, process_path: Option<&str>) -> bool {
    summary.class == "OperationStatusWindow"
        && process_path.is_some_and(|path| path.to_lowercase().ends_with("\\explorer.exe"))
        && is_dialog_candidate_summary(summary)
}

/// A window without an owner that a stream opens as a child of its own when it comes up (the IME's candidates,
/// Explorer's operation dialog), not as a window of its own (W-126).
pub fn is_child_of_its_app(hwnd: usize) -> bool {
    is_candidate_window(hwnd) || is_explorer_operation_window(hwnd)
}

/// Windows 11's IME shows its candidates in an untitled ApplicationFrameWindow of Explorer (S12).
fn is_candidate_window(hwnd: usize) -> bool {
    let summary = window::WindowSummary::of(window::hwnd(hwnd));
    summary.class == "ApplicationFrameWindow"
        && summary.title.is_empty()
        && window::process_path(summary.process_id).is_some_and(|path| path.to_lowercase().ends_with("\\explorer.exe"))
}

/// Events gathered while the window keeps changing.
#[derive(Default)]
struct Gathered {
    changed: bool,
    minimized: Option<bool>,
    destroyed: bool,
    owned: Vec<usize>,
    others: Vec<(usize, bool)>,
}

impl Gathered {
    fn take(&mut self, event: Event) {
        match event {
            Event::Changed => self.changed = true,
            Event::Minimized(value) => self.minimized = Some(value),
            Event::Destroyed => self.destroyed = true,
            Event::OwnedShown(hwnd) => self.owned.push(hwnd),
            Event::OtherWindow(hwnd, shown) => self.others.push((hwnd, shown)),
        }
    }
}

#[cfg(test)]
mod codec_tests {
    use super::*;
    use crate::win::encoder::Encoded;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};

    fn fixture(codec: VideoCodec) -> (Arc<Shared>, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let reader = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        reader.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (sender, _) = listener.accept().unwrap();
        let device = d3d::create_device().unwrap();
        let shared = Arc::new(Shared {
            codec,
            reconfigure: Mutex::new(()),
            id: 7,
            outbox: Outbox { stream: Arc::new(Mutex::new(sender)) },
            devices: Devices { winrt: d3d::winrt_device(&device).unwrap(), device },
            frame_rate: 60,
            monitor_scale: 1.0,
            max_video_size: None,
            size_step: 2,
            state: Mutex::new(State {
                generation: 3,
                encoder_bit_rate: BitRateTarget::new(4_000_000),
                acks: AckTracker::new(),
                bit_rate: BitrateController::new(4_000_000),
                scale: CaptureScaleController::new(1.0, StreamPriority::Sharpness, 60),
                client_scale: 1.0,
                requested_activity: StreamActivity::Active,
                is_minimized: false,
                last_sent_at: Instant::now(),
                priority: StreamPriority::Sharpness,
                pool_size: SizeInt32 { Width: 1280, Height: 720 },
                content: (1280, 720),
                insets: None,
                announced: None,
                announced_pixels: (0, 0),
                announced_canvas: None,
                pending_start: None,
                converter_source: RECT::default(),
                pictures: [None; SLOTS],
                converter: None,
                encoder: None,
                encoding: VecDeque::from([(2, true)]),
                latest: None,
                last_sent: None,
                needs_key_frame: false,
                last_change: Instant::now(),
                refined: true,
                stall_logged: false,
                last_frame_bytes: 0,
                key_request_logged: None,
                refine_left: 12,
                refine_bytes: 0,
                refine_rate: 0,
                delay_samples: (0, 0.0),
                sequence: 0,
                counters: Counters::default(),
                last_tick: Instant::now(),
            }),
            ended: AtomicBool::new(false),
            has_announced: AtomicBool::new(true),
            end_reason: Mutex::new(None),
            crops_to_opaque: None,
            window: None,
            canvas: false,
            announce: Mutex::new(()),
            describe: Arc::new(|| None),
            consent: Arc::default(),
        });
        (shared, reader)
    }

    struct Apartment;
    impl Apartment {
        fn new() -> Self {
            unsafe {
                RoInitialize(RO_INIT_MULTITHREADED).unwrap();
            }
            Self
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                windows::Win32::System::WinRT::RoUninitialize();
            }
        }
    }

    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_hevc_stream_discards_old_generation_and_frees_internal_drop() {
        let _apartment = Apartment::new();
        let (shared, _) = fixture(VideoCodec::Hevc);
        shared.encoded(2, Err(windows::Win32::Foundation::E_FAIL.into()));
        shared.encoded(2, Ok(Output::Discarded { tag: 2 }));
        shared.encoded(2, Ok(Output::ReconfigureBitRate(2_000_000)));
        assert!(!shared.ended.load(Ordering::Relaxed));
        assert_eq!(shared.state.lock().unwrap().encoding, [(2, true)]);
        assert!(!shared.state.lock().unwrap().encoder_bit_rate.needs_recreation());
        shared.state.lock().unwrap().set_bit_rate(16_000_000);
        shared.encoded(3, Ok(Output::ReconfigureBitRate(16_000_000)));
        assert!(shared.state.lock().unwrap().encoder_bit_rate.needs_recreation());
        shared.encoded(3, Ok(Output::Discarded { tag: 2 }));
        let state = shared.state.lock().unwrap();
        assert!(state.encoding.is_empty());
        assert_eq!(state.refine_left, 0);
        assert_eq!(state.counters.skipped, 1);
        assert!(state.needs_key_frame);
        drop(state);
        shared.encoded(3, Ok(Output::ReconfigureBitRate(16_000_000)));
        assert!(!shared.state.lock().unwrap().encoder_bit_rate.needs_recreation());
        shared.state.lock().unwrap().set_bit_rate(8_000_000);
        shared.encoded(3, Ok(Output::ReconfigureBitRate(8_000_000)));
        assert_eq!(shared.state.lock().unwrap().encoder_bit_rate.take_recreation(), Some(8_000_000));
    }

    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_hevc_stream_packet_uses_actual_codec_and_capture_metadata() {
        let _apartment = Apartment::new();
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            let (shared, mut reader) = fixture(codec);
            shared.state.lock().unwrap().refine_left = 0;
            shared.encoded(
                3,
                Ok(Output::Frame(Encoded {
                    frame: dm_core::annexb::LengthPrefixedFrame {
                        data: vec![0, 0, 0, 2, 0x26, 1],
                        is_key_frame: true,
                        parameter_sets: vec![],
                    },
                    capture_time: 123_456_789,
                    encode_milliseconds: 2.0,
                    tag: 2,
                })),
            );
            let mut header = [0; dm_protocol::HEADER_SIZE];
            reader.read_exact(&mut header).unwrap();
            let (kind, length) = dm_protocol::parse_header(&header).unwrap();
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            let WireMessage::Video(packet) = dm_protocol::decode(kind, &bytes).unwrap() else {
                panic!("expected video")
            };
            assert_eq!(packet.codec, codec);
            assert_eq!(packet.capture_time, 123_456_789);
            assert_eq!(packet.stream_id, 7);
            assert_eq!(packet.frame_sequence, 1);
            let state = shared.state.lock().unwrap();
            assert!(state.encoding.is_empty());
            assert_eq!(state.last_sent, Some((2, 123_456_789)));
            // The fixture's frame went in as a refine's, and the refine was stopped above (R12).
            assert_eq!((state.last_frame_bytes, state.refine_bytes), (0, 0));
        }
    }

    /// R12: a frame counts as what it was when it went into the encoder, not by whether a refine goes on when it comes out.
    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_stream_counts_a_frame_as_what_it_was_when_it_went_in() {
        let _apartment = Apartment::new();
        for (went_in_as_refinement, refine_left, expected) in [(false, 0, (6, 0, 0)), (true, 0, (0, 0, 0)), (true, 2, (0, 6, 1))] {
            let (shared, _reader) = fixture(VideoCodec::Hevc);
            {
                let mut state = shared.state.lock().unwrap();
                state.encoding = VecDeque::from([(2, went_in_as_refinement)]);
                state.refine_left = refine_left;
            }
            shared.encoded(
                3,
                Ok(Output::Frame(Encoded {
                    frame: dm_core::annexb::LengthPrefixedFrame {
                        data: vec![0, 0, 0, 2, 0x26, 1],
                        is_key_frame: true,
                        parameter_sets: vec![],
                    },
                    capture_time: 1,
                    encode_milliseconds: 1.0,
                    tag: 2,
                })),
            );
            let state = shared.state.lock().unwrap();
            assert!(!shared.ended.load(Ordering::Relaxed));
            assert_eq!(
                (state.last_frame_bytes, state.refine_bytes, state.refine_left),
                expected,
                "went in as a refine's: {went_in_as_refinement}, refine frames left: {refine_left}"
            );
        }
    }

    #[test]
    fn native_hevc_stream_workers_wait_until_start_or_cleanup_releases_gate() {
        let gate = Arc::new(StartGate::default());
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker_gate = gate.clone();
        let worker = thread::spawn(move || {
            worker_gate.wait();
            sender.send(()).unwrap();
        });
        assert!(matches!(receiver.recv_timeout(Duration::from_millis(30)), Err(RecvTimeoutError::Timeout)));
        gate.release();
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
    }

    #[test]
    #[ignore = "requires a native HEVC hardware MFT and loopback sockets"]
    fn native_hevc_stream_recreates_on_ticker_and_rejects_previous_callbacks() {
        let _apartment = Apartment::new();
        let (shared, _) = fixture(VideoCodec::Hevc);
        let outputs = Arc::downgrade(&shared);
        let encoder = Encoder::new(
            &shared.devices.device,
            Configuration {
                codec: VideoCodec::Hevc,
                width: 1280,
                height: 720,
                size_step: 2,
                frame_rate: 60,
                bit_rate: 4_000_000,
            },
            move |result| {
                if let Some(shared) = outputs.upgrade() {
                    shared.encoded(3, result);
                }
            },
        )
        .unwrap();
        shared.state.lock().unwrap().encoder = Some(encoder);
        shared.state.lock().unwrap().encoder_bit_rate.request(2_000_000);
        shared.encoded(3, Ok(Output::ReconfigureBitRate(2_000_000)));
        shared.apply_bit_rate_reconfiguration().unwrap();
        {
            let state = shared.state.lock().unwrap();
            assert_eq!(state.generation, 4);
            assert!(state.encoding.is_empty());
            let configuration = state.encoder.as_ref().unwrap().configuration;
            assert_eq!(configuration.codec, VideoCodec::Hevc);
            assert_eq!(configuration.bit_rate, 2_000_000);
        }
        shared.encoded(3, Err(windows::Win32::Foundation::E_FAIL.into()));
        shared.encoded(3, Ok(Output::ReconfigureBitRate(8_000_000)));
        assert!(!shared.ended.load(Ordering::Relaxed));
        assert!(!shared.state.lock().unwrap().encoder_bit_rate.needs_recreation());
        let encoder = shared.state.lock().unwrap().encoder.take();
        drop(encoder);
    }

    fn started() -> StreamStarted {
        StreamStarted {
            stream_id: 7,
            window: WindowInfo {
                window_id: 10,
                process_id: 1,
                bundle_id: None,
                app_name: "Synthetic".into(),
                title: "Synthetic".into(),
                frame: dm_protocol::Rect::new(0.0, 0.0, 640.0, 420.0),
                close_button_origin: None,
                close_button_bounds: None,
                button_background: None,
                display_id: None,
                is_minimized: None,
                is_frontmost: None,
                is_input_blocked: None,
            },
            encoding: encoding(VideoCodec::Hevc, 60),
            parent_stream_id: Some(1),
            video_canvas_size: None,
        }
    }

    fn receive(reader: &mut TcpStream) -> WireMessage {
        let mut header = [0; dm_protocol::HEADER_SIZE];
        reader.read_exact(&mut header).unwrap();
        let (kind, length) = dm_protocol::parse_header(&header).unwrap();
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload).unwrap();
        dm_protocol::decode(kind, &payload).unwrap()
    }

    fn assert_empty(reader: &mut TcpStream) {
        reader.set_nonblocking(true).unwrap();
        assert_eq!(reader.read(&mut [0_u8; 1]).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_hevc_stream_never_ends_before_start_or_after_end_twice() {
        let _apartment = Apartment::new();
        let (shared, mut reader) = fixture(VideoCodec::Hevc);
        shared.has_announced.store(false, Ordering::Release);
        shared.end("closed while preparing");
        assert!(!shared.announce_start(started()));
        assert_empty(&mut reader);

        let (shared, mut reader) = fixture(VideoCodec::Hevc);
        shared.has_announced.store(false, Ordering::Release);
        assert!(shared.announce_start(started()));
        shared.end("capture failed");
        shared.end("duplicate");
        assert!(
            matches!(receive(&mut reader),WireMessage::Control(ControlMessage::StreamStarted { value }) if value.stream_id==7 && value.encoding.codec==VideoCodec::Hevc)
        );
        assert!(
            matches!(receive(&mut reader),WireMessage::Control(ControlMessage::StreamEnded { stream_id:7,reason }) if reason=="capture failed")
        );
        assert_empty(&mut reader);
    }

    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_hevc_stream_crop_announces_with_first_picture_before_end() {
        let _apartment = Apartment::new();
        let (mut shared, mut reader) = fixture(VideoCodec::Hevc);
        // A dummy HWND is queried read-only; there is no registered placement entry or user window operation.
        Arc::get_mut(&mut shared).unwrap().crops_to_opaque = Some(0);
        shared.has_announced.store(false, Ordering::Release);
        {
            let mut state = shared.state.lock().unwrap();
            state.pending_start = Some(started());
            state.refine_left = 0;
            state.pictures[2] =
                Some(Picture { source: RECT { left: 0, top: 0, right: 640, bottom: 420 }, output: (640, 420) });
        }
        shared.encoded(
            3,
            Ok(Output::Frame(Encoded {
                frame: dm_core::annexb::LengthPrefixedFrame {
                    data: vec![0, 0, 0, 2, 0x26, 1],
                    is_key_frame: true,
                    parameter_sets: vec![],
                },
                capture_time: 123,
                encode_milliseconds: 2.0,
                tag: 2,
            })),
        );
        shared.end("closed");
        assert!(
            matches!(receive(&mut reader),WireMessage::Control(ControlMessage::StreamStarted { value }) if value.encoding.codec==VideoCodec::Hevc)
        );
        assert!(
            matches!(receive(&mut reader),WireMessage::Video(packet) if packet.capture_time==123 && packet.codec==VideoCodec::Hevc)
        );
        assert!(matches!(receive(&mut reader), WireMessage::Control(ControlMessage::StreamEnded { .. })));
        assert_empty(&mut reader);
    }

    #[test]
    #[ignore = "requires a native D3D device and loopback sockets"]
    fn native_hevc_stream_preserves_async_initialization_error_before_binding() {
        let _apartment = Apartment::new();
        let (shared, mut reader) = fixture(VideoCodec::Hevc);
        shared.state.lock().unwrap().generation = 0;
        shared.has_announced.store(false, Ordering::Release);
        let relay = InitialOutput::default();
        relay.deliver(Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            "deferred initialization failure",
        )));
        relay.bind(&shared);
        assert!(shared.ended.load(Ordering::Relaxed));
        assert!(shared.end_reason.lock().unwrap().as_ref().unwrap().contains("deferred initialization failure"));
        assert!(!shared.announce_start(started()));
        assert_empty(&mut reader);
    }

    fn summary(class: &str, width: i32, height: i32) -> window::WindowSummary {
        window::WindowSummary {
            hwnd: 0x1709EA,
            process_id: 9944,
            thread_id: 11720,
            class: class.into(),
            title: String::new(),
            frame: RECT { left: 167, top: 62, right: 167 + width, bottom: 62 + height },
            dpi: 96,
            owner: 0,
            root_owner: 0x1709EA,
            style: 0,
            ex_style: 0x100,
            is_visible: true,
            is_cloaked: false,
            is_minimized: false,
        }
    }

    /// The styles and frames measured on windows-pc (`docs/tests/w100-inside-dialog-20261130`): the owner's capture showed
    /// the `WS_POPUP` window inside it and not the same window without `WS_POPUP`.
    #[test]
    fn a_dialog_its_owners_picture_does_not_show_gets_a_stream() {
        let owner = RECT { left: 80, top: 60, right: 720, bottom: 480 };
        let dialog = |style: u32, frame: RECT| window::WindowSummary { style, frame, ..summary("WindowsForms10.Window.8.app.0.3e7bac1_r8_ad1", 300, 180) };
        let inside = RECT { left: 250, top: 180, right: 550, bottom: 360 };
        let outside = RECT { left: 570, top: 297, right: 870, bottom: 477 };
        // A WinForms dialog centred in its owner: no WS_POPUP, in no picture.
        assert!(needs_child_stream_summary(&dialog(0x16CF_0000, inside), owner));
        // The same with WS_POPUP: drawn with its owner while it lies inside.
        assert!(!needs_child_stream_summary(&dialog(0x96CF_0000, inside), owner));
        assert!(needs_child_stream_summary(&dialog(0x96CF_0000, outside), owner));
        assert!(needs_child_stream_summary(&dialog(0x16CF_0000, outside), owner));
        // Tool windows, windows that take no focus and small ones stay out whatever their style.
        let tool = window::WindowSummary { ex_style: WS_EX_TOOLWINDOW.0, ..dialog(0x16CF_0000, inside) };
        assert!(!needs_child_stream_summary(&tool, owner));
        let small = window::WindowSummary { frame: RECT { left: 300, top: 200, right: 380, bottom: 240 }, ..dialog(0x16CF_0000, inside) };
        assert!(!needs_child_stream_summary(&small, owner));
    }

    #[test]
    fn explorer_operation_filter_matches_only_explorer_dialog() {
        let dialog = summary("OperationStatusWindow", 449, 285);
        assert!(is_explorer_operation_summary(&dialog, Some(r"C:\Windows\explorer.exe")));
        assert!(!is_explorer_operation_summary(&dialog, Some(r"C:\Tools\other.exe")));

        let other_class = summary("#32770", 449, 285);
        assert!(!is_explorer_operation_summary(&other_class, Some(r"C:\Windows\explorer.exe")));
        assert!(is_inside_confirm_summary(&other_class));

        let tiny = summary("OperationStatusWindow", 80, 40);
        assert!(!is_explorer_operation_summary(&tiny, Some(r"C:\Windows\explorer.exe")));
    }

    #[test]
    fn drop_target_tracker_tracks_active_and_recent_window() {
        let mut tracker = DropTargetTracker::default();
        let t0 = Instant::now();
        tracker.note(0xF09CE, t0);
        assert!(tracker.is_recent(0xF09CE, t0 + Duration::from_secs(60)));
        tracker.finish(0xF09CE, t0 + Duration::from_secs(60));
        assert!(tracker.is_recent(0xF09CE, t0 + Duration::from_secs(65)));
        assert!(!tracker.is_recent(0xF09CE, t0 + Duration::from_secs(80)));
        assert!(!tracker.is_recent(0x12345, t0 + Duration::from_secs(65)));
    }
}
