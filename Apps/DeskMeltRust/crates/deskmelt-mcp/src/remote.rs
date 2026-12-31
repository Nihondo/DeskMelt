//! Connection lifecycle and remote state synchronization on top of `dm_client_core`.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dm_client_core::connection::{
    ClientIdentity, HostConnection, OpenWindow, Output, PictureAction, State, WindowCommand,
    WindowEvent, WindowKey,
};
use dm_client_core::driver::{Driver, DriverConfig, DriverEvent, Handle};
use dm_client_core::menu::{item_matching, replacing_children};
use dm_client_core::overlay::Language;
use dm_client_core::settings::ClientSettings;
use dm_client_core::transfers::{Phase, TransferUpdate};
use dm_core::annexb::to_annex_b;
use dm_protocol::{
    ClipboardContent, ElementAction, ElementQuery, ElementScope, ElementSnapshot, LaunchableApp, LogQuery, MenuPathElement,
    NormalizedPoint, RemoteMenuItem, RemoteSessionState, ServerCapability, ServerPlatform,
    ServerStreamStats, UIElement, VideoCodec, VideoPacket, WindowInfo,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{self, Config, ServerConfig};
use crate::elements::{CachedSnapshot, ElementSelector, ElementWaitSpec, HitElementInfo, hit_element_from_node, select_best_node};
use crate::geometry::{PixelRegion, ScreenshotMapping};
use crate::image::IntRect;
use crate::policy::ServerPolicy;
use crate::regex::Regex;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
const STREAM_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(15);
/// The start of the error for a picture that did not arrive in time; `wait` with `stable_ms` tells it from other errors.
const SCREENSHOT_TIMEOUT_MESSAGE: &str = "timed out waiting for screenshot";
const MENU_LOAD_TIMEOUT: Duration = Duration::from_millis(2500);
const ELEMENTS_TIMEOUT: Duration = Duration::from_secs(5);
/// The Mac server reads its log store, which takes a few seconds the first time.
const SERVER_LOGS_TIMEOUT: Duration = Duration::from_secs(20);
const ELEMENT_PROBE_TIMEOUT: Duration = Duration::from_millis(600);
const ELEMENT_ACTION_TIMEOUT: Duration = Duration::from_secs(5);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_NOTIFICATIONS: usize = 100;
const MAX_NOTIFICATION_OPENS: usize = 100;
const STATS_WINDOW: Duration = Duration::from_secs(1);
const MAX_STORED_SHOTS: usize = 64;
const MAX_RECORDING_BYTES: usize = 256 * 1024 * 1024;
const MIN_RECORD_SECONDS: f64 = 0.1;
const MAX_RECORD_SECONDS: f64 = 60.0;

/// Menu path selector accepted by `menu` and `press_menu` tools: a title (`"File"`) or `{index, title}`.
#[derive(Clone, Debug)]
pub enum MenuSelector {
    Element(MenuPathElement),
    Title(String),
}

impl<'de> Deserialize<'de> for MenuSelector {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        match &value {
            serde_json::Value::String(title) => Ok(MenuSelector::Title(title.clone())),
            serde_json::Value::Object(map) => {
                let index = map.get("index").and_then(serde_json::Value::as_i64);
                let title = map.get("title").and_then(serde_json::Value::as_str);
                match (index, title) {
                    (Some(index), Some(title)) => {
                        Ok(MenuSelector::Element(MenuPathElement { index, title: title.to_string() }))
                    }
                    _ => Err(serde::de::Error::custom(format!(
                        "a menu path item given as an object needs both an integer `index` and a string `title` (got {value}); \
                         or pass just the title as a string, e.g. [\"File\", \"Save\"]"
                    ))),
                }
            }
            other => Err(serde::de::Error::custom(format!(
                "a menu path item must be a title string such as \"File\" or an object {{\"index\": 0, \"title\": \"File\"}}, got {other}"
            ))),
        }
    }
}

/// Stored notification entry with reception timestamp.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredNotification {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub received_at_epoch_ms: u64,
}

/// What `open_notification` learned: the notification, and whether the server answered within the wait and which
/// window it chose (`None` when it has no window to show).
#[derive(Clone, Debug)]
pub struct NotificationOpenOutcome {
    pub notification: StoredNotification,
    pub answered: bool,
    pub window_id: Option<u32>,
}

/// Snapshot of runtime & server stream stats for a viewed window.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowStreamStats {
    #[serde(rename = "windowID")]
    pub window_id: u32,
    #[serde(rename = "streamID", skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<u32>,
    pub fps: f64,
    pub kbps: f64,
    pub packets_total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_frame_sequence: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_packet_age_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_stats: Option<ServerStreamStats>,
    /// The newest video packets (oldest first), only when asked for: when each arrived and how big it was. A
    /// still picture's refine (a higher-quality resend after the picture stopped changing) shows as a large packet
    /// arriving a few hundred milliseconds after the last small ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_packets: Option<Vec<RecentPacket>>,
}

/// One received video packet, for `WindowStreamStats::recent_packets`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentPacket {
    /// Milliseconds before this `stats` call that the packet arrived.
    pub age_ms: u64,
    pub bytes: usize,
    pub frame_sequence: u32,
    pub is_key_frame: bool,
}

/// Result of calling `launch_app`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOutcome {
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    #[serde(rename = "windowID", skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowInfo>,
}

/// Query parameters for `Remote::wait`.
#[derive(Clone, Copy, Debug)]
pub struct WaitQuery<'a> {
    pub window_id: Option<u32>,
    pub idle_ms: Option<u64>,
    pub title_regex: Option<&'a str>,
    pub appears_app: Option<&'a str>,
    pub appears_title_regex: Option<&'a str>,
    pub window_gone: bool,
    pub element: Option<&'a ElementWaitSpec>,
    pub timeout_ms: u64,
}

/// Result of `wait`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitOutcome {
    pub satisfied: bool,
    pub waited_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<HitElementInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Parameters of `wait` with `stable_ms`: the window's picture must stay unchanged that long.
#[derive(Clone, Copy, Debug)]
pub struct StableWaitQuery {
    pub window_id: u32,
    pub stable_ms: u64,
    /// Largest `changedRatio` between two consecutive pictures that still counts as unchanged.
    pub max_changed_ratio: f64,
    /// Per-channel difference a pixel needs to count as changed (ignores compression/dither noise).
    pub pixel_threshold: u8,
    /// Part of the picture to watch, as fractions of its width and height.
    pub region: Option<[f64; 4]>,
    pub timeout_ms: u64,
}

/// Result of `wait` with `stable_ms`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StableWaitOutcome {
    pub satisfied: bool,
    pub waited_ms: u64,
    /// Pictures taken and compared.
    pub frames: u32,
    /// How long the picture had been unchanged when the wait ended.
    pub stable_for_ms: u64,
    /// `changedRatio` of the last comparison (none before the second picture).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_changed_ratio: Option<f64>,
    /// Pictures compared with their predecessor, and how many of those differed in any pixel
    /// (also differences within `stable_ratio`, which do not count as a change).
    pub comparisons: u32,
    pub changed_comparisons: u32,
    /// Largest `changedRatio` of any comparison.
    pub max_changed_ratio: f64,
    /// Size of the compared pictures in pixels; the regions below are in these pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_size: Option<[u32; 2]>,
    /// Bounding box of the last difference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_diff_region: Option<IntRect>,
    /// Bounding box of every difference seen. A small tall and narrow box is typical of a blinking text caret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub union_diff_region: Option<IntRect>,
    /// Shape of `union_diff_region`: `tall_narrow`, `wide_flat`, `compact`, or `large` (a quarter of the picture or more).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub union_diff_shape: Option<DiffShape>,
    /// Only when the wait timed out after seeing differences: what they look like and what to try.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Shape of the area that changed between pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffShape {
    TallNarrow,
    WideFlat,
    Compact,
    Large,
}

/// What a stable wait has seen so far, for its result.
#[derive(Default)]
struct StableProgress {
    frames: u32,
    comparisons: u32,
    changed_comparisons: u32,
    max_ratio: f64,
    last_ratio: Option<f64>,
    image_size: Option<[u32; 2]>,
    last_diff: Option<IntRect>,
    union_diff: Option<IntRect>,
}

impl StableProgress {
    fn finish(self, query: &StableWaitQuery, satisfied: bool, start: Instant, stable_for: Duration) -> StableWaitOutcome {
        let union_diff_shape = self
            .union_diff
            .zip(self.image_size)
            .map(|(rect, size)| classify_diff_shape(rect, size));
        let hint = match (satisfied, self.union_diff, union_diff_shape) {
            (false, Some(rect), Some(shape)) => Some(stable_timeout_hint(
                query.stable_ms,
                self.changed_comparisons,
                self.comparisons,
                self.max_ratio,
                rect,
                shape,
            )),
            _ => None,
        };
        StableWaitOutcome {
            satisfied,
            waited_ms: start.elapsed().as_millis() as u64,
            frames: self.frames,
            stable_for_ms: stable_for.as_millis() as u64,
            last_changed_ratio: self.last_ratio,
            comparisons: self.comparisons,
            changed_comparisons: self.changed_comparisons,
            max_changed_ratio: self.max_ratio,
            image_size: self.image_size,
            last_diff_region: self.last_diff,
            union_diff_region: self.union_diff,
            union_diff_shape,
            hint,
        }
    }
}

fn union_rect(a: IntRect, b: IntRect) -> IntRect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.width).max(b.x + b.width);
    let y1 = (a.y + a.height).max(b.y + b.height);
    IntRect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
}

fn classify_diff_shape(rect: IntRect, image: [u32; 2]) -> DiffShape {
    let area = rect.width as f64 * rect.height as f64;
    let total = (image[0] as f64 * image[1] as f64).max(1.0);
    if area / total >= 0.25 {
        DiffShape::Large
    } else if rect.height as f64 >= 2.5 * rect.width as f64 {
        DiffShape::TallNarrow
    } else if rect.width as f64 >= 2.5 * rect.height as f64 {
        DiffShape::WideFlat
    } else {
        DiffShape::Compact
    }
}

/// Explains a timed-out stable wait that did see differences, so the caller can decide what to retry.
fn stable_timeout_hint(
    stable_ms: u64,
    changed: u32,
    compared: u32,
    max_ratio: f64,
    rect: IntRect,
    shape: DiffShape,
) -> String {
    let what = match shape {
        DiffShape::TallNarrow => "tall and narrow (a blinking text caret looks like this; so does a scroll bar)",
        DiffShape::WideFlat => "wide and flat (a progress bar, a status line or a moving text line)",
        DiffShape::Compact => "compact (a small icon, spinner, clock or badge)",
        DiffShape::Large => "large (an animation, video or a page still loading)",
    };
    let advice = if shape == DiffShape::Large || max_ratio > 0.01 {
        "A large part of the picture keeps changing: wait longer, or watch a quieter part with stable_region.".to_string()
    } else {
        let suggested = ((max_ratio * 2.0 * 10_000.0).ceil() / 10_000.0).max(0.0001);
        format!(
            "The changes are small: retry with stable_ratio >= {suggested} to ignore them, or leave their area out with stable_region."
        )
    };
    format!(
        "The picture did not stay unchanged for {stable_ms} ms: {changed} of {compared} comparisons differed (largest {:.4}% of the picture), all inside a {}x{} px area at ({}, {}) that is {what}. {advice}",
        max_ratio * 100.0,
        rect.width,
        rect.height,
        rect.x,
        rect.y,
    )
}

/// Tracks for how long a sequence of observations has reported "unchanged".
#[derive(Default)]
struct StabilityTracker {
    since: Option<Instant>,
}

impl StabilityTracker {
    /// How long the picture has been unchanged as of `now` (zero before the first picture or after a change).
    fn stable_for(&self, now: Instant) -> Duration {
        self.since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    /// Records an observation made at `now`; returns how long the picture has been unchanged.
    fn observe(&mut self, now: Instant, is_changed: bool) -> Duration {
        match self.since {
            Some(since) if !is_changed => now.saturating_duration_since(since),
            _ => {
                self.since = Some(now);
                Duration::ZERO
            }
        }
    }
}

/// Result of `send_files`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSendOutcome {
    pub transfer_id: u32,
    pub item_count: usize,
    pub total_bytes: u64,
    pub done_bytes: u64,
    /// `true` once the transfer reached a final state; `outcome` is then the final outcome,
    /// otherwise `queued`, `waiting` (offered, not yet answered) or `transferring`.
    pub finished: bool,
    pub outcome: String,
}

#[derive(Clone, Debug)]
pub struct StoredScreenshot {
    pub id: String,
    pub server: String,
    pub window_id: u32,
    pub rgba: crate::image::RgbaImage,
}

#[derive(Default)]
struct ScreenshotStore {
    next_id: u64,
    order: VecDeque<String>,
    items: HashMap<String, StoredScreenshot>,
}

impl ScreenshotStore {
    fn insert(&mut self, server: String, window_id: u32, rgba: crate::image::RgbaImage) -> String {
        self.next_id += 1;
        let id = format!("s{}", self.next_id);
        self.order.push_back(id.clone());
        self.items.insert(
            id.clone(),
            StoredScreenshot {
                id: id.clone(),
                server,
                window_id,
                rgba,
            },
        );
        while self.order.len() > MAX_STORED_SHOTS {
            if let Some(evicted) = self.order.pop_front() {
                self.items.remove(&evicted);
            }
        }
        id
    }

    fn get(&self, id: &str) -> Result<StoredScreenshot, String> {
        let resolved = match id {
            "latest" => self.order.back().map(String::as_str),
            "previous" => self
                .order
                .len()
                .checked_sub(2)
                .and_then(|idx| self.order.get(idx))
                .map(String::as_str),
            _ => Some(id),
        }
        .ok_or_else(|| format!("screenshot {id:?} is not available yet"))?;

        self.items.get(resolved).cloned().ok_or_else(|| {
            format!(
                "unknown or evicted screenshot id {id:?} (only the latest {MAX_STORED_SHOTS} screenshots are retained)"
            )
        })
    }
}

/// FFMPEG helper commands returned by `record`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegCommands {
    pub extract_frames: String,
    pub remux_mp4: String,
}

/// Result of `record` (`record_window`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingOutcome {
    pub path: String,
    pub codec: String,
    pub ffmpeg_format: String,
    pub bytes: usize,
    pub duration_ms: u64,
    pub frames_total: u64,
    pub frames_written: u64,
    pub key_frames: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_key_after_ms: Option<u64>,
    pub conversion_failures: u32,
    pub truncated: bool,
    pub ffmpeg_commands: FfmpegCommands,
}

#[derive(Debug)]
struct ActiveRecording {
    started_at: Instant,
    codec: Option<VideoCodec>,
    annex_b: Vec<u8>,
    frames_total: u64,
    frames_written: u64,
    key_frames: u64,
    first_key_after_ms: Option<u64>,
    conversion_failures: u32,
    truncated: bool,
}

impl ActiveRecording {
    fn new(started_at: Instant) -> Self {
        Self {
            started_at,
            codec: None,
            annex_b: Vec::new(),
            frames_total: 0,
            frames_written: 0,
            key_frames: 0,
            first_key_after_ms: None,
            conversion_failures: 0,
            truncated: false,
        }
    }

    fn push_packet(&mut self, pkt: &VideoPacket, now: Instant) {
        self.frames_total += 1;
        self.codec = Some(pkt.codec);
        if pkt.is_key_frame {
            self.key_frames += 1;
            self.first_key_after_ms
                .get_or_insert_with(|| now.duration_since(self.started_at).as_millis() as u64);
        }
        if !(pkt.is_key_frame || !self.annex_b.is_empty()) {
            return;
        }
        // An access unit delimiter (H.264: type 9, HEVC: type 35) starts each frame for ffmpeg/parsers.
        let delimiter: &[u8] = match pkt.codec {
            VideoCodec::H264 => &[0, 0, 0, 1, 0x09, 0xF0],
            VideoCodec::Hevc => &[0, 0, 0, 1, 0x46, 0x01, 0x50],
        };
        match to_annex_b(&pkt.parameter_sets, pkt.nal_unit_header_length, &pkt.data) {
            Some(frame) => {
                let needed = delimiter.len() + frame.len();
                if self.annex_b.len().saturating_add(needed) > MAX_RECORDING_BYTES {
                    self.truncated = true;
                    return;
                }
                self.annex_b.extend_from_slice(delimiter);
                self.annex_b.extend_from_slice(&frame);
                self.frames_written += 1;
            }
            None => {
                self.conversion_failures += 1;
            }
        }
    }
}

#[derive(Clone, Debug)]
struct PacketSample {
    at: Instant,
    bytes: usize,
}

/// How many packets `OpenWindowEntry::recent_packets` keeps.
const RECENT_PACKETS: usize = 128;

#[derive(Clone, Debug)]
struct PacketRecord {
    at: Instant,
    bytes: usize,
    frame_sequence: u32,
    is_key_frame: bool,
}

#[derive(Debug)]
struct OpenWindowEntry {
    key: WindowKey,
    stream_id: Option<u32>,
    /// A child dialog of a window that was open when it appeared. Whether it may still be used is decided from its
    /// ancestors' current permission (`SharedState::inherits_access`), not from this flag alone.
    is_inherited_child: bool,
    /// The window ID of the parent a child dialog belongs to.
    parent_window_id: Option<u32>,
    includes_own_apps: Option<bool>,
    window: WindowInfo,
    menus: Vec<RemoteMenuItem>,
    menu_bar_seq: u64,
    submenu_seq: u64,
    last_updated_menu_path: Option<Vec<MenuPathElement>>,
    last_screenshot: Option<ScreenshotMapping>,
    cached_elements: Option<CachedSnapshot>,
    samples: VecDeque<PacketSample>,
    recent_packets: VecDeque<PacketRecord>,
    packets_total: u64,
    last_frame_sequence: Option<u32>,
    last_packet_at: Option<Instant>,
    server_stats: Option<ServerStreamStats>,
}

impl OpenWindowEntry {
    fn from_open(open: OpenWindow, is_inherited_child: bool, parent_window_id: Option<u32>) -> Self {
        Self {
            key: open.key,
            stream_id: Some(open.started.stream_id),
            is_inherited_child,
            parent_window_id,
            includes_own_apps: None,
            window: open.started.window,
            menus: Vec::new(),
            menu_bar_seq: 0,
            submenu_seq: 0,
            last_updated_menu_path: None,
            last_screenshot: None,
            cached_elements: None,
            samples: VecDeque::new(),
            recent_packets: VecDeque::new(),
            packets_total: 0,
            last_frame_sequence: None,
            last_packet_at: None,
            server_stats: None,
        }
    }

    fn record_packet(&mut self, now: Instant, bytes: usize, frame_seq: u32, is_key_frame: bool) {
        if self.recent_packets.len() == RECENT_PACKETS {
            self.recent_packets.pop_front();
        }
        self.recent_packets.push_back(PacketRecord { at: now, bytes, frame_sequence: frame_seq, is_key_frame });
        self.packets_total += 1;
        self.last_frame_sequence = Some(frame_seq);
        self.last_packet_at = Some(now);
        self.samples.push_back(PacketSample { at: now, bytes });
        self.prune_samples(now);
    }

    fn prune_samples(&mut self, now: Instant) {
        while let Some(front) = self.samples.front() {
            if now.duration_since(front.at) > STATS_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    fn snapshot_stats(&mut self, now: Instant, with_packets: bool) -> WindowStreamStats {
        self.prune_samples(now);
        let frames = self.samples.len() as f64;
        let bytes: usize = self.samples.iter().map(|s| s.bytes).sum();
        WindowStreamStats {
            window_id: self.window.window_id,
            stream_id: self.stream_id,
            fps: frames,
            kbps: (bytes as f64 * 8.0) / 1000.0,
            packets_total: self.packets_total,
            last_frame_sequence: self.last_frame_sequence,
            last_packet_age_ms: self
                .last_packet_at
                .map(|t| now.duration_since(t).as_millis() as u64),
            server_stats: self.server_stats.clone(),
            recent_packets: with_packets.then(|| {
                self.recent_packets
                    .iter()
                    .map(|p| RecentPacket {
                        age_ms: now.duration_since(p.at).as_millis() as u64,
                        bytes: p.bytes,
                        frame_sequence: p.frame_sequence,
                        is_key_frame: p.is_key_frame,
                    })
                    .collect()
            }),
        }
    }
}

struct PendingPicture {
    request_id: u32,
    result: Option<Result<Vec<u8>, String>>,
}

struct SharedState {
    conn_state: Option<State>,
    server_platform: ServerPlatform,
    ui_elements_supported: bool,
    session_state: Option<RemoteSessionState>,
    server_build: Option<dm_protocol::ServerBuild>,
    windows: Vec<WindowInfo>,
    window_seq: u64,
    apps: Vec<LaunchableApp>,
    app_seq: u64,
    last_error: Option<String>,
    /// Bumped by `Remote::reset_error`; a connection snapshot read before the bump must not restore its error.
    error_epoch: u64,
    open_windows: HashMap<u32, OpenWindowEntry>,
    key_to_window_id: HashMap<WindowKey, u32>,
    stream_to_window_id: HashMap<u32, u32>,
    clipboard: Option<ClipboardContent>,
    clipboard_seq: u64,
    notifications: VecDeque<StoredNotification>,
    /// The server's answers to `open_notification` (`notificationOpened`): the notification ID and the window it chose.
    notification_opens: VecDeque<(u32, Option<u32>)>,
    /// `picture_lock` permits one waiter; only the result with this wire request ID can satisfy it.
    pending_picture: Option<PendingPicture>,
    element_results: HashMap<u32, Result<ElementSnapshot, String>>,
    log_results: HashMap<u32, Result<(Vec<String>, bool), String>>,
    element_action_results: HashMap<u32, Result<(), String>>,
    transfers: HashMap<u32, TransferUpdate>,
    transfer_seq: u64,
    active_recordings: HashMap<u32, ActiveRecording>,
    last_activity_at: Instant,
}

impl SharedState {
    /// Whether `entry` may be used under `policy` through the window it belongs to: a child dialog inherits the
    /// permission of its parent chain, so it is allowed exactly while the topmost ancestor still is. False for a
    /// window that is not a child (it is judged on its own) and for a child whose parent is gone.
    fn inherits_access(&self, entry: &OpenWindowEntry, policy: &ServerPolicy) -> bool {
        if !entry.is_inherited_child {
            return false;
        }
        let mut current = entry;
        for _ in 0..16 {
            let Some(parent) = current.parent_window_id.and_then(|id| self.open_windows.get(&id)) else {
                return false;
            };
            if !parent.is_inherited_child {
                return policy.check_read_window(&parent.window, false).is_ok();
            }
            current = parent;
        }
        false
    }

    fn new() -> Self {
        Self {
            conn_state: None,
            server_platform: ServerPlatform::MacOs,
            ui_elements_supported: false,
            session_state: None,
            server_build: None,
            windows: Vec::new(),
            window_seq: 0,
            apps: Vec::new(),
            app_seq: 0,
            last_error: None,
            error_epoch: 0,
            open_windows: HashMap::new(),
            key_to_window_id: HashMap::new(),
            stream_to_window_id: HashMap::new(),
            clipboard: None,
            clipboard_seq: 0,
            notifications: VecDeque::new(),
            notification_opens: VecDeque::new(),
            pending_picture: None,
            element_results: HashMap::new(),
            log_results: HashMap::new(),
            element_action_results: HashMap::new(),
            transfers: HashMap::new(),
            transfer_seq: 0,
            active_recordings: HashMap::new(),
            last_activity_at: Instant::now(),
        }
    }

    fn reset_connection_state(&mut self) {
        self.conn_state = None;
        self.ui_elements_supported = false;
        self.session_state = None;
        self.server_build = None;
        self.windows.clear();
        self.window_seq = 0;
        self.apps.clear();
        self.app_seq = 0;
        self.last_error = None;
        self.open_windows.clear();
        self.key_to_window_id.clear();
        self.stream_to_window_id.clear();
        self.pending_picture = None;
        self.element_results.clear();
        self.log_results.clear();
        self.element_action_results.clear();
        self.transfers.clear();
        self.active_recordings.clear();
    }
}

struct ActiveDriver {
    driver: Driver,
    handle: Handle,
    join: Option<JoinHandle<()>>,
}

impl ActiveDriver {
    fn stop(mut self) {
        let _ = self.handle.query(|_| ());
        thread::sleep(Duration::from_millis(20));
        drop(self.driver);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn flush_handle(handle: &Handle) {
    let _ = handle.query(|_| ());
    thread::sleep(Duration::from_millis(15));
}

fn push_secret(secrets: &Mutex<Vec<String>>, value: &str) {
    let mut guard = secrets.lock().unwrap();
    if !guard.iter().any(|existing| existing == value) {
        guard.push(value.to_string());
    }
}

struct RemoteSettings {
    config: ServerConfig,
    policy: ServerPolicy,
}

/// Manages one DeskMelt server connection, policy, and cached remote state.
pub struct Remote {
    pub name: String,
    settings: RwLock<RemoteSettings>,
    resolved_code: Mutex<Option<String>>,
    secrets: Arc<Mutex<Vec<String>>>,
    driver: Mutex<Option<ActiveDriver>>,
    picture_lock: Mutex<()>,
    state: Arc<(Mutex<SharedState>, Condvar)>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        let active = self.driver.lock().unwrap().take();
        if let Some(d) = active {
            d.stop();
        }
    }
}

impl Remote {
    /// Creates a disconnected `Remote` for a validated `ServerConfig`.
    pub fn new(config: ServerConfig, policy: ServerPolicy, secrets: Arc<Mutex<Vec<String>>>) -> Self {
        let pre_resolved = match &config.code {
            config::CodeSource::Value { value } if !value.is_empty() => {
                push_secret(&secrets, value);
                Some(value.clone())
            }
            config::CodeSource::Env { env } => std::env::var(env).ok().filter(|s| !s.is_empty()).inspect(|v| {
                push_secret(&secrets, v);
            }),
            _ => None,
        };
        Self {
            name: config.name.clone(),
            settings: RwLock::new(RemoteSettings { config, policy }),
            resolved_code: Mutex::new(pre_resolved),
            secrets,
            driver: Mutex::new(None),
            picture_lock: Mutex::new(()),
            state: Arc::new((Mutex::new(SharedState::new()), Condvar::new())),
        }
    }

    pub fn config(&self) -> ServerConfig {
        self.settings.read().unwrap().config.clone()
    }

    pub fn policy(&self) -> ServerPolicy {
        self.settings.read().unwrap().policy.clone()
    }

    /// Returns true if host, port, and pairing-code source match an existing `Remote`.
    pub fn connection_matches(&self, next: &ServerConfig) -> bool {
        let guard = self.settings.read().unwrap();
        guard.config.host == next.host
            && guard.config.port == next.port
            && guard.config.code == next.code
    }

    /// Updates allowlist and safety flags in-place without dropping an active connection.
    pub fn update_settings(&self, config: ServerConfig, policy: ServerPolicy) {
        {
            let mut guard = self.settings.write().unwrap();
            guard.config = config;
            guard.policy = policy;
        }
        self.revoke_unauthorized_streams();
    }

    /// After the policy changed: stops viewing every window the new policy no longer allows, children of those
    /// included (the remote windows stay open). Until the connection reports them closed, every access path already
    /// refuses them, because inheritance is judged from the current permission of the parents.
    fn revoke_unauthorized_streams(&self) {
        let policy = self.policy();
        let doomed: Vec<u32> = {
            let mut guard = self.state.0.lock().unwrap();
            let denied: Vec<u32> = guard
                .open_windows
                .iter()
                .filter(|(_, entry)| {
                    let inherits = guard.inherits_access(entry, &policy);
                    policy.check_read_window(&entry.window, inherits).is_err()
                })
                .map(|(&id, _)| id)
                .collect();
            for id in &denied {
                if let Some(entry) = guard.open_windows.get_mut(id) {
                    entry.cached_elements = None;
                    entry.menus.clear();
                }
            }
            // Only top-level windows can be stopped; their children go with them.
            denied
                .into_iter()
                .filter(|id| guard.open_windows.get(id).is_some_and(|e| !e.is_inherited_child))
                .collect()
        };
        if doomed.is_empty() {
            return;
        }
        let handle = self.driver.lock().unwrap().as_ref().map(|d| d.handle.clone());
        if let Some(handle) = handle {
            for window_id in doomed {
                handle.call(move |c| c.stop_viewing(window_id));
            }
            flush_handle(&handle);
        }
    }

    fn redact(&self, text: &str) -> String {
        let secrets = self.secrets.lock().unwrap();
        config::redact_secrets(text, &secrets)
    }

    fn resolve_pairing_code(&self) -> Result<String, String> {
        let mut guard = self.resolved_code.lock().unwrap();
        if let Some(code) = guard.as_ref() {
            return Ok(code.clone());
        }
        let cfg = self.config();
        let code = config::resolve_code(&cfg, |name| std::env::var(name).ok())?;
        push_secret(&self.secrets, &code);
        *guard = Some(code.clone());
        Ok(code)
    }

    /// Returns a quick status summary without forcing a connection attempt.
    pub fn status_summary(&self) -> serde_json::Value {
        let (cfg, policy) = {
            let s = self.settings.read().unwrap();
            (s.config.clone(), s.policy.clone())
        };
        let guard = self.state.0.lock().unwrap();
        let state_str = match &guard.conn_state {
            None => "disconnected".to_string(),
            Some(State::Connecting) => "connecting".to_string(),
            Some(State::Connected) => "connected".to_string(),
            Some(State::Reconnecting { attempt }) => format!("reconnecting (attempt {attempt})"),
            Some(State::Failed(msg)) => format!("failed: {}", self.redact(msg)),
            Some(State::Closed) => "closed".to_string(),
        };
        serde_json::json!({
            "name": self.name,
            "host": cfg.host,
            "port": cfg.port,
            "state": state_str,
            "platform": guard.conn_state.as_ref().map(|_| guard.server_platform),
            "uiElementsSupported": guard.ui_elements_supported,
            "sessionState": guard.session_state,
            "serverBuild": guard.server_build,
            "readOnly": policy.read_only,
            "allowDestructive": policy.allow_destructive,
            "allowDisplays": policy.allow_displays,
            "allowDisplayInput": policy.allow_display_input,
            "allowServerLogs": policy.allow_server_logs,
            "openWindows": guard.open_windows.len(),
        })
    }

    /// Disconnects cleanly, releasing all server-side streams for this client.
    pub fn release(&self) {
        let active = self.driver.lock().unwrap().take();
        if let Some(d) = active {
            d.stop();
        }
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        guard.reset_connection_state();
        cv.notify_all();
    }

    /// Connects lazily and waits until the handshake (`HelloAck`) completes.
    pub fn ensure_connected(&self) -> Result<Handle, String> {
        {
            let guard = self.state.0.lock().unwrap();
            if matches!(guard.conn_state, Some(State::Failed(_)) | Some(State::Closed)) {
                drop(guard);
                self.release();
            }
        }

        let handle = {
            let mut drv_guard = self.driver.lock().unwrap();
            if let Some(active) = drv_guard.as_ref() {
                active.handle.clone()
            } else {
                let code = self.resolve_pairing_code()?;
                let max_video_size = self
                    .config()
                    .max_video_size
                    .and_then(|limit| dm_core::video_limit::VideoSizeLimit::new(Some(limit.width), Some(limit.height)));
                // The pictures the server sends are staged here, one folder per transfer (the connection removes it).
                let incoming_root = std::env::temp_dir().join(format!("deskmelt-mcp-incoming-{}", Uuid::new_v4()));
                let identity = ClientIdentity {
                    app_version: env!("CARGO_PKG_VERSION").to_string(),
                    device_name: "DeskMelt MCP".to_string(),
                    keyboard_type: None,
                    accepts_video_canvas: false,
                    max_video_size,
                    draws_remote_pointer: false,
                    main_display_scale: 2.0,
                    language: Language::English,
                    plays_audio: false,
                    supports_hevc: false,
                    incoming_root: Some(incoming_root.clone()),
                    free_bytes: None,
                    opens_windows_from_input: false,
                };
                let settings = ClientSettings {
                    shares_clipboard: true,
                    transfers_files: true,
                    shows_remote_notifications: true,
                    ..Default::default()
                };

                let cfg = self.config();
                let connection = HostConnection::new(
                    &cfg.host,
                    cfg.port,
                    &code,
                    identity,
                    settings,
                );
                {
                    let (lock, _) = &*self.state;
                    let mut st = lock.lock().unwrap();
                    st.conn_state = Some(State::Connecting);
                    st.last_error = None;
                }

                let (ev_tx, ev_rx) = mpsc::channel();
                let driver = Driver::start(
                    connection,
                    DriverConfig {
                        acknowledges_video: true,
                        connect_timeout: CONNECT_TIMEOUT,
                    },
                    move |ev| {
                        let _ = ev_tx.send(ev);
                    },
                )
                .map_err(|e| self.redact(&format!("failed to start driver: {e}")))?;

                let handle = driver.handle();
                let state_arc = Arc::clone(&self.state);
                let handle_clone = handle.clone();
                let secrets_arc = Arc::clone(&self.secrets);
                let name_clone = self.name.clone();
                let join = thread::Builder::new()
                    .name(format!("deskmelt-mcp-{name_clone}"))
                    .spawn(move || {
                        run_event_loop(ev_rx, handle_clone, state_arc, secrets_arc, incoming_root);
                    })
                    .map_err(|e| format!("failed to spawn event thread: {e}"))?;

                *drv_guard = Some(ActiveDriver {
                    driver,
                    handle: handle.clone(),
                    join: Some(join),
                });
                handle
            }
        };

        let deadline = Instant::now() + CONNECT_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            match &guard.conn_state {
                Some(State::Connected) => return Ok(handle),
                Some(State::Failed(msg)) => {
                    let err = self.redact(msg);
                    drop(guard);
                    self.release();
                    return Err(format!("connection failed: {err}"));
                }
                Some(State::Closed) | None => {
                    return Err("connection closed before handshake".into());
                }
                Some(State::Connecting) | Some(State::Reconnecting { .. }) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                drop(guard);
                self.release();
                return Err(format!("timed out connecting to {}", self.name));
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    /// A caution to attach to the result of an input action: Secure Event Input is held on the server, so injected
    /// keys and clicks may be ignored although they were sent. Based on the server's last `sessionState`.
    pub fn input_warning(&self, window_id: u32) -> Option<String> {
        let guard = self.state.0.lock().unwrap();
        let secure_input = guard.session_state.as_ref().is_some_and(|state| state.is_secure_input_active == Some(true)).then_some(
            "Secure Event Input is active on the server: a password field has the focus (injected typing reached an \
             ordinary password field when tried) or a privileged prompt such as SecurityAgent does (these ignore \
             injected keys and clicks although they were sent).",
        );
        let secure_desktop = guard.session_state.as_ref().is_some_and(|state| state.is_secure_desktop_active == Some(true)).then_some(
            "A secure desktop (such as a User Account Control prompt) is up on the Windows server: this helper's \
             input is refused until a person answers it, at the PC or in a DeskMelt client that the PC lets control such \
             prompts. The helper itself is never allowed to: ask the user.",
        );
        let window = guard.open_windows.get(&window_id).map(|entry| &entry.window)
            .or_else(|| guard.windows.iter().find(|window| window.window_id == window_id));
        let input_blocked = window.is_some_and(|window| window.is_input_blocked == Some(true)).then_some(
            "The window runs as administrator on the Windows server and the server does not: Windows drops this \
             helper's keys and clicks for it (UIPI), although they were sent. A DeskMelt client may control such windows \
             with a person's consent; this helper never does: ask the user.",
        );
        // A system dialog that no window shows (M-21) is announced for the other windows, an entire screen of another display
        // too (P3-3); the entire screen it is on shows it.
        let system_dialog = guard.session_state.as_ref().and_then(|state| state.system_dialog.as_ref())
            .filter(|dialog| {
                !window.is_some_and(|window| shows_system_dialog(window.window_id, window.display_id, dialog.display_window_id))
            })
            .map(|dialog| format!(
                "A system dialog of {} is open on the server and no window of the list shows it: it can be seen and answered \
                 on the entire screen (windowID {}), and the app may wait for it.",
                dialog.app_name, dialog.display_window_id
            ));
        let mut reasons: Vec<String> = [secure_input, secure_desktop, input_blocked].into_iter().flatten().map(str::to_string).collect();
        reasons.extend(system_dialog);
        (!reasons.is_empty()).then(|| format!("{} Check the result with a screenshot.", reasons.join(" ")))
    }

    pub fn server_platform(&self) -> Result<ServerPlatform, String> {
        let _ = self.ensure_connected()?;
        Ok(self.state.0.lock().unwrap().server_platform)
    }

    /// Queries all allowlisted windows (and open inherited child dialogs) from the server.
    pub fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        let handle = self.ensure_connected()?;
        let start_seq = self.state.0.lock().unwrap().window_seq;
        handle.call(|c| c.refresh_windows());

        let deadline = Instant::now() + QUERY_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        while guard.window_seq == start_seq {
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                // If connected with no new delta or slow server, return what we have if seq > 0 else error.
                if guard.window_seq == 0 {
                    return Err("timed out waiting for window list".into());
                }
                break;
            }
            let wait = (deadline - now).min(Duration::from_millis(250));
            let (g, _) = cv.wait_timeout(guard, wait).unwrap();
            guard = g;
        }

        Ok(self.filter_allowed_windows(&guard))
    }

    fn filter_allowed_windows(&self, guard: &SharedState) -> Vec<WindowInfo> {
        let mut out: Vec<WindowInfo> = guard
            .windows
            .iter()
            .filter(|w| self.policy().allows_window(w))
            .cloned()
            .collect();
        let policy = self.policy();
        for entry in guard.open_windows.values() {
            if guard.inherits_access(entry, &policy)
                && !out.iter().any(|w| w.window_id == entry.window.window_id)
            {
                out.push(entry.window.clone());
            }
        }
        out
    }

    /// Lists launchable apps allowed by `allow.apps`.
    pub fn list_apps(&self) -> Result<Vec<LaunchableApp>, String> {
        let handle = self.ensure_connected()?;
        let has_apps = {
            let guard = self.state.0.lock().unwrap();
            guard.app_seq > 0 || !guard.apps.is_empty()
        };
        if !has_apps {
            let apps = handle
                .query(|c| c.apps().to_vec())
                .ok_or_else(|| "driver stopped".to_string())?;
            if apps.is_empty() {
                let deadline = Instant::now() + Duration::from_secs(2);
                let (lock, cv) = &*self.state;
                let mut guard = lock.lock().unwrap();
                while guard.app_seq == 0 && Instant::now() < deadline {
                    let (g, _) = cv.wait_timeout(guard, Duration::from_millis(100)).unwrap();
                    guard = g;
                }
            }
        }
        let guard = self.state.0.lock().unwrap();
        Ok(guard
            .apps
            .iter()
            .filter(|a| self.policy().allows_launchable_app(a))
            .cloned()
            .collect())
    }

    /// Launches an allowlisted app (`allow.apps`) and waits up to `timeout` for its window to appear.
    pub fn launch_app(&self, app_query: &str, wait_window: bool) -> Result<LaunchOutcome, String> {
        self.policy().check_mutating()?;
        let _ = self.ensure_connected()?;
        let apps = self.list_apps()?;

        let matched = apps
            .iter()
            .find(|a| a.bundle_id.eq_ignore_ascii_case(app_query) || a.name.eq_ignore_ascii_case(app_query))
            .or_else(|| {
                let q = app_query.to_ascii_lowercase();
                apps.iter().find(|a| {
                    a.bundle_id.to_ascii_lowercase().contains(&q)
                        || a.name.to_ascii_lowercase().contains(&q)
                })
            })
            .cloned();

        let (bundle_id, target_name) = match matched {
            Some(target) => {
                if !self.policy().allows_launchable_app(&target) {
                    return Err(format!("app {:?} is denied by policy", target.bundle_id));
                }
                (target.bundle_id, target.name)
            }
            None => {
                if !self.policy().matches_app(Some(app_query), app_query) {
                    return Err(format!(
                        "app {app_query:?} not found in allowlisted launchable apps"
                    ));
                }
                (app_query.to_string(), app_query.to_string())
            }
        };

        let handle = self.ensure_connected()?;
        let before_ids: Vec<u32> = self
            .state
            .0
            .lock()
            .unwrap()
            .windows
            .iter()
            .map(|w| w.window_id)
            .collect();
        self.reset_error(&handle);

        handle.call({
            let bid = bundle_id.clone();
            move |c| c.launch(&bid)
        });

        if !wait_window {
            flush_handle(&handle);
            return Ok(LaunchOutcome {
                bundle_id,
                window_id: None,
                window: None,
            });
        }

        let start = Instant::now();
        let deadline = start + LAUNCH_TIMEOUT;
        let fallback_after = start + Duration::from_secs(4);
        loop {
            if let Some(err) = self.state.0.lock().unwrap().last_error.clone() {
                return Err(self.redact(&err));
            }
            let windows = self.list_windows()?;
            if let Some(new_win) = windows.iter().find(|w| {
                !before_ids.contains(&w.window_id)
                    && self.policy().matches_app(w.bundle_id.as_deref(), &w.app_name)
                    && (w.bundle_id.as_deref() == Some(bundle_id.as_str())
                        || w.app_name.eq_ignore_ascii_case(&target_name))
            }) {
                return Ok(LaunchOutcome {
                    bundle_id,
                    window_id: Some(new_win.window_id),
                    window: Some(new_win.clone()),
                });
            }
            if Instant::now() >= fallback_after
                && let Some(existing) = windows.iter().find(|w| {
                    w.bundle_id.as_deref() == Some(bundle_id.as_str())
                        || w.app_name.eq_ignore_ascii_case(&target_name)
                })
            {
                return Ok(LaunchOutcome {
                    bundle_id,
                    window_id: Some(existing.window_id),
                    window: Some(existing.clone()),
                });
            }
            if Instant::now() >= deadline {
                return Ok(LaunchOutcome {
                    bundle_id,
                    window_id: None,
                    window: None,
                });
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    /// Forgets the previous operation's error before a new one starts, so that it cannot be reported
    /// as the new operation's failure.
    ///
    /// The connection's error is cleared and the driver is flushed first; then the shared copy is cleared
    /// and `error_epoch` bumped, which makes any snapshot read before this point (possibly still holding
    /// the old error) discard its `last_error` in `sync_connection_snapshot`.
    fn reset_error(&self, handle: &Handle) {
        handle.call(|c| c.clear_error());
        let _ = handle.query(|_| ());
        let mut guard = self.state.0.lock().unwrap();
        guard.last_error = None;
        guard.error_epoch += 1;
    }

    /// Ensures a stream is open for an allowed `window_id` and returns `(key, WindowInfo, is_inherited_child)`.
    pub fn ensure_window_stream(&self, window_id: u32) -> Result<(WindowKey, WindowInfo, bool), String> {
        self.ensure_window_stream_with_options(window_id, None)
    }

    /// Ensures a stream is open with an optional display `includes_own_apps` override.
    /// `desired_own_apps = None` reuses any open stream; `Some(v)` reopens display streams whose mode differs.
    pub fn ensure_window_stream_with_options(
        &self,
        window_id: u32,
        desired_own_apps: Option<Option<bool>>,
    ) -> Result<(WindowKey, WindowInfo, bool), String> {
        let handle = self.ensure_connected()?;

        let mut replacing_stream_id = None;
        {
            let guard = self.state.0.lock().unwrap();
            if let Some(entry) = guard.open_windows.get(&window_id)
                && entry.stream_id.is_some()
            {
                let policy = self.policy();
                let inherits = guard.inherits_access(entry, &policy);
                policy.check_read_window(&entry.window, inherits)?;
                if let Some(target_own) = desired_own_apps
                    && entry.window.display_id.is_some()
                    && entry.includes_own_apps != target_own
                {
                    replacing_stream_id = entry.stream_id;
                } else {
                    return Ok((entry.key, entry.window.clone(), inherits));
                }
            }
        }

        // Refresh window list if window isn't already known.
        let win = {
            let known = self
                .state
                .0
                .lock()
                .unwrap()
                .windows
                .iter()
                .find(|w| w.window_id == window_id)
                .cloned();
            match known {
                Some(w) => w,
                None => self
                    .list_windows()?
                    .into_iter()
                    .find(|w| w.window_id == window_id)
                    .ok_or_else(|| format!("window {window_id} not found or not in allowlist"))?,
            }
        };

        self.policy().check_read_window(&win, false)?;
        let is_minimized = win.is_minimized.unwrap_or(false);
        let open_own_apps = desired_own_apps.flatten();
        if open_own_apps.is_some() && win.display_id.is_none() {
            return Err("includeDeskmelt is only valid for display streams".into());
        }
        self.reset_error(&handle);
        handle.call(move |c| c.open_window_id_with_options(window_id, is_minimized, open_own_apps));

        let deadline = Instant::now() + STREAM_OPEN_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(entry) = guard.open_windows.get_mut(&window_id)
                && entry.stream_id.is_some()
                && entry.stream_id != replacing_stream_id
            {
                entry.includes_own_apps = open_own_apps;
                let (key, window) = (entry.key, entry.window.clone());
                let inherits = guard
                    .open_windows
                    .get(&window_id)
                    .is_some_and(|e| guard.inherits_access(e, &self.policy()));
                return Ok((key, window, inherits));
            }
            if let Some(err) = &guard.last_error {
                return Err(self.redact(err));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("timed out opening stream for window {window_id}"));
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    /// Whether the open stream of a display shows DeskMelt's own windows (`include_deskmelt: true`).
    /// Display streams hide them unless asked, which makes DeskMelt's own UI invisible in screenshots.
    pub fn display_shows_deskmelt(&self, window_id: u32) -> bool {
        self.state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .is_some_and(|e| e.includes_own_apps == Some(true))
    }

    pub fn last_screenshot(&self, window_id: u32) -> Option<ScreenshotMapping> {
        self.state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .and_then(|e| e.last_screenshot)
    }

    pub fn set_last_screenshot(&self, window_id: u32, mapping: ScreenshotMapping) {
        if let Some(entry) = self.state.0.lock().unwrap().open_windows.get_mut(&window_id) {
            entry.last_screenshot = Some(mapping);
        }
    }

    /// Requests a lossless PNG snapshot of an allowed window using `ControlMessage::RequestPicture`.
    pub fn request_screenshot(&self, window_id: u32) -> Result<(Vec<u8>, WindowKey, WindowInfo, bool), String> {
        self.request_screenshot_with_options(window_id, None)
    }

    fn ensure_stream_for_capture(
        &self,
        window_id: u32,
        include_deskmelt: Option<bool>,
    ) -> Result<(Handle, WindowKey, WindowInfo, bool), String> {
        let handle = self.ensure_connected()?;
        let desired_own = include_deskmelt.map(|inc| inc.then_some(true));
        if include_deskmelt == Some(true) && !self.policy().allow_displays {
            return Err("display access is disabled by server policy".into());
        }
        let (key, window, is_child) = self.ensure_window_stream_with_options(window_id, desired_own)?;
        if include_deskmelt.is_some() && window.display_id.is_none() {
            return Err("includeDeskmelt is only valid for display streams".into());
        }
        Ok((handle, key, window, is_child))
    }

    /// Requests a lossless PNG snapshot, optionally toggling display `include_deskmelt`.
    pub fn request_screenshot_with_options(
        &self,
        window_id: u32,
        include_deskmelt: Option<bool>,
    ) -> Result<(Vec<u8>, WindowKey, WindowInfo, bool), String> {
        self.request_screenshot_within(window_id, include_deskmelt, SCREENSHOT_TIMEOUT)
    }

    /// Like `request_screenshot_with_options`, giving up after `timeout` (the connection and the stream are prepared
    /// first, within their own limits). A request that gives up is cancelled by its wire request ID.
    pub fn request_screenshot_within(
        &self,
        window_id: u32,
        include_deskmelt: Option<bool>,
        timeout: Duration,
    ) -> Result<(Vec<u8>, WindowKey, WindowInfo, bool), String> {
        let _pic_guard = self.picture_lock.lock().unwrap();
        let (handle, key, window, is_child) =
            self.ensure_stream_for_capture(window_id, include_deskmelt)?;

        self.reset_error(&handle);
        let (tx, rx) = mpsc::channel();
        let state = Arc::clone(&self.state);
        handle.call(move |c| {
            let result = c.request_picture_with_id(key, PictureAction::Copy).ok_or_else(|| {
                c.last_error().unwrap_or("screenshots are not available on this stream").to_string()
            });
            if let Ok(request_id) = result {
                // Register before the driver publishes the request or processes its response.
                state.0.lock().unwrap().pending_picture = Some(PendingPicture { request_id, result: None });
                if tx.send(Ok(request_id)).is_err() {
                    state.0.lock().unwrap().pending_picture = None;
                    c.cancel_picture(request_id);
                }
            } else {
                let _ = tx.send(result);
            }
        });
        let request_id = rx
            .recv_timeout(QUERY_TIMEOUT)
            .map_err(|_| "driver did not accept the screenshot request in time".to_string())?
            .map_err(|e| self.redact(&e))?;

        let deadline = Instant::now() + timeout;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        let result = loop {
            if let Some(pending) = guard.pending_picture.as_mut()
                && pending.request_id == request_id
                && let Some(res) = pending.result.take()
            {
                break res
                    .map(|png| (png, key, window, is_child))
                    .map_err(|e| self.redact(&e));
            }
            if !guard.open_windows.contains_key(&window_id) {
                break Err(format!("window {window_id} closed before screenshot completed"));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                break Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                break Err(format!("{SCREENSHOT_TIMEOUT_MESSAGE} of window {window_id}"));
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        };
        guard.pending_picture = None;
        drop(guard);
        if result.is_err() {
            handle.call(move |c| c.cancel_picture(request_id));
        }
        result
    }

    /// Records Annex B (`to_annex_b`) video packets from an allowed window/display stream and returns ffmpeg commands.
    pub fn record_window(
        &self,
        window_id: u32,
        seconds: f64,
        include_deskmelt: Option<bool>,
        output_path: Option<&str>,
    ) -> Result<RecordingOutcome, String> {
        if !seconds.is_finite() || !(MIN_RECORD_SECONDS..=MAX_RECORD_SECONDS).contains(&seconds) {
            return Err(format!(
                "seconds must be between {MIN_RECORD_SECONDS} and {MAX_RECORD_SECONDS}"
            ));
        }

        let (handle, key, _window, _is_child) =
            self.ensure_stream_for_capture(window_id, include_deskmelt)?;
        let started = Instant::now();

        {
            let (lock, _) = &*self.state;
            let mut guard = lock.lock().unwrap();
            if guard.active_recordings.contains_key(&window_id) {
                return Err(format!("recording is already active for window {window_id}"));
            }
            guard
                .active_recordings
                .insert(window_id, ActiveRecording::new(started));
        }

        struct RecordingGuard<'a> {
            state: &'a (Mutex<SharedState>, Condvar),
            window_id: u32,
        }
        impl Drop for RecordingGuard<'_> {
            fn drop(&mut self) {
                self.state
                    .0
                    .lock()
                    .unwrap()
                    .active_recordings
                    .remove(&self.window_id);
            }
        }
        let _cleanup = RecordingGuard {
            state: &self.state,
            window_id,
        };

        handle.call(move |c| c.request_key_frame(key));

        let deadline = started + Duration::from_secs_f64(seconds);
        {
            let (lock, cv) = &*self.state;
            let mut guard = lock.lock().unwrap();
            loop {
                if !guard.open_windows.contains_key(&window_id) {
                    return Err(format!("window {window_id} closed during recording"));
                }
                if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                    return Err(err);
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
                guard = g;
            }
        }

        let rec = self
            .state
            .0
            .lock()
            .unwrap()
            .active_recordings
            .remove(&window_id)
            .ok_or_else(|| format!("recording state lost for window {window_id}"))?;

        if rec.frames_written == 0 || rec.annex_b.is_empty() {
            return Err(format!(
                "no decodable keyframes captured during recording (received {} video packets, {} keyframes, {} conversion failures)",
                rec.frames_total, rec.key_frames, rec.conversion_failures
            ));
        }

        let (codec_label, ffmpeg_format, default_ext) = match rec.codec {
            Some(VideoCodec::H264) => ("H.264", "h264", "h264"),
            Some(VideoCodec::Hevc) => ("HEVC", "hevc", "h265"),
            None => ("unknown", "h264", "bin"),
        };

        let target_path = match output_path {
            Some(raw) => PathBuf::from(raw),
            None => std::env::temp_dir().join(format!("deskmelt-mcp-rec-{}.{default_ext}", Uuid::new_v4())),
        };
        if let Some(parent) = target_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
        fs::write(&target_path, &rec.annex_b)
            .map_err(|e| format!("failed to write recording {}: {e}", target_path.display()))?;

        let path_str = target_path.to_string_lossy().into_owned();
        let quoted = shell_single_quote(&path_str);
        let ffmpeg_commands = FfmpegCommands {
            extract_frames: format!(
                "ffmpeg -y -f {ffmpeg_format} -i {quoted} /tmp/deskmelt-frames-%04d.png"
            ),
            remux_mp4: format!(
                "ffmpeg -y -f {ffmpeg_format} -i {quoted} -c copy /tmp/deskmelt-recording.mp4"
            ),
        };

        Ok(RecordingOutcome {
            path: path_str,
            codec: codec_label.to_string(),
            ffmpeg_format: ffmpeg_format.to_string(),
            bytes: rec.annex_b.len(),
            duration_ms: started.elapsed().as_millis() as u64,
            frames_total: rec.frames_total,
            frames_written: rec.frames_written,
            key_frames: rec.key_frames,
            first_key_after_ms: rec.first_key_after_ms,
            conversion_failures: rec.conversion_failures,
            truncated: rec.truncated,
            ffmpeg_commands,
        })
    }

    /// Recent lines of the server's own log (protocol 23). Needs `allowServerLogs`; lines pass through secret redaction.
    pub fn server_logs(&self, query: LogQuery, timeout: Duration) -> Result<(Vec<String>, bool), String> {
        self.policy().check_server_logs()?;
        let handle = self.ensure_connected()?;
        let (tx, rx) = mpsc::channel();
        handle.call(move |c| {
            let _ = tx.send(c.request_logs(query));
        });
        let req_id = rx
            .recv_timeout(QUERY_TIMEOUT)
            .map_err(|_| "driver did not accept the log request in time".to_string())?
            .ok_or_else(|| {
                "the connected DeskMelt server does not advertise serverLogs (it needs protocol 23; deploy and reconnect)".to_string()
            })?;
        let deadline = Instant::now() + timeout.min(SERVER_LOGS_TIMEOUT);
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(res) = guard.log_results.remove(&req_id) {
                return res
                    .map(|(lines, truncated)| (lines.iter().map(|line| self.redact(line)).collect(), truncated))
                    .map_err(|e| self.redact(&e));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timed out waiting for the server's log".into());
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    fn send_element_query(
        &self,
        window_id: u32,
        query: ElementQuery,
        timeout: Duration,
    ) -> Result<(WindowInfo, ElementSnapshot), String> {
        let handle = self.ensure_connected()?;
        let (key, window, _) = self.ensure_window_stream(window_id)?;
        if !self.state.0.lock().unwrap().ui_elements_supported {
            return Err(
                "connected DeskMelt server does not advertise uiElements capability (requires protocol 20)"
                    .into(),
            );
        }

        let (tx, rx) = mpsc::channel();
        handle.call(move |c| {
            let _ = tx.send(c.request_elements(key, query));
        });
        let req_id = rx
            .recv_timeout(QUERY_TIMEOUT)
            .map_err(|_| "driver did not accept element query in time".to_string())?
            .ok_or_else(|| "UI element queries are not available on this stream".to_string())?;

        let deadline = Instant::now() + timeout;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(res) = guard.element_results.remove(&req_id) {
                let latest_window = guard
                    .open_windows
                    .get(&window_id)
                    .map(|e| e.window.clone())
                    .unwrap_or(window);
                return res.map(|snap| (latest_window, snap)).map_err(|e| self.redact(&e));
            }
            if !guard.open_windows.contains_key(&window_id) {
                return Err(format!("window {window_id} closed before element query completed"));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("timed out waiting for element tree of window {window_id}"));
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    /// Reads the UI element tree of `window_id` and caches it as the active `ref` snapshot.
    pub fn snapshot_elements(
        &self,
        window_id: u32,
        max_depth: Option<u32>,
        max_nodes: Option<u32>,
        at: Option<NormalizedPoint>,
        scope: Option<ElementScope>,
    ) -> Result<(WindowInfo, u64, Vec<UIElement>, bool), String> {
        if scope == Some(ElementScope::Window) {
            // Checked here, where the stream's kind is known, rather than left to a server that ignores it on a window.
            let (_, window, _) = self.ensure_window_stream(window_id)?;
            if window.display_id.is_none() {
                return Err(
                    "scope \"window\" is only for display streams; a window's snapshot already starts at the window".into(),
                );
            }
            if at.is_none() {
                return Err("scope \"window\" needs a point (x/y or nx/ny) inside the window you want".into());
            }
        }
        let query = ElementQuery {
            max_depth,
            max_nodes,
            at,
            cache: Some(true),
            scope,
        };
        let (window, snapshot) = self.send_element_query(window_id, query, ELEMENTS_TIMEOUT)?;
        let generation = snapshot.generation;
        let truncated = snapshot.truncated;
        let cached = CachedSnapshot::from_snapshot(snapshot, window.frame.size);
        let nodes = cached.nodes.clone();
        if let Some(entry) = self.state.0.lock().unwrap().open_windows.get_mut(&window_id) {
            entry.cached_elements = Some(cached);
        }
        Ok((window, generation, nodes, truncated))
    }

    /// Non-destructively probes the deepest UI element under a normalized position (for pre-click AX discovery).
    pub fn probe_element_at(&self, window_id: u32, at: NormalizedPoint) -> Option<HitElementInfo> {
        if !self.state.0.lock().unwrap().ui_elements_supported {
            return None;
        }
        let query = ElementQuery {
            max_depth: Some(0),
            max_nodes: Some(1),
            at: Some(at),
            cache: Some(false),
            scope: None,
        };
        let (_, snapshot) = self
            .send_element_query(window_id, query, ELEMENT_PROBE_TIMEOUT)
            .ok()?;
        let node = snapshot.nodes.first()?;
        hit_element_from_node(node, window_id)
    }

    /// Resolves an element either by `ref_id` (from the cached snapshot) or by `selector` (fresh live snapshot).
    pub fn resolve_element(
        &self,
        window_id: u32,
        ref_id: Option<&str>,
        selector: Option<&ElementSelector>,
    ) -> Result<(WindowInfo, u64, UIElement), String> {
        if let Some(r) = ref_id {
            let _ = self.ensure_window_stream(window_id)?;
            let guard = self.state.0.lock().unwrap();
            let entry = guard
                .open_windows
                .get(&window_id)
                .ok_or_else(|| format!("window {window_id} is not open"))?;
            let cached = entry.cached_elements.as_ref().ok_or_else(|| {
                format!("no cached UI element snapshot for window {window_id}; call `snapshot` first or pass `selector`")
            })?;
            let el = cached.get_ref(r).ok_or_else(|| {
                format!(
                    "element ref '{r}' not found in snapshot generation {} for window {window_id}; call `snapshot` again",
                    cached.generation
                )
            })?;
            return Ok((entry.window.clone(), cached.generation, el.clone()));
        }

        let sel = selector.ok_or_else(|| "either `ref` or `selector` must be provided".to_string())?;
        if sel.is_empty() {
            return Err("`selector` must specify at least one of `role`, `name`, or `identifier`".into());
        }
        let (window, generation, nodes, _) = self.snapshot_elements(window_id, None, None, None, None)?;
        let node = select_best_node(&nodes, sel)?.clone();
        Ok((window, generation, node))
    }

    /// Performs an accessibility action on an element identified by `ref_id` or `selector`.
    pub fn perform_element_action(
        &self,
        window_id: u32,
        ref_id: Option<&str>,
        selector: Option<&ElementSelector>,
        action: ElementAction,
    ) -> Result<(WindowInfo, u64, UIElement), String> {
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_input(&window, is_child)?;
        if !self.state.0.lock().unwrap().ui_elements_supported {
            return Err(
                "connected DeskMelt server does not advertise uiElements capability (requires protocol 20)"
                    .into(),
            );
        }

        let (resolved_window, generation, el) = self.resolve_element(window_id, ref_id, selector)?;
        let el_id = el.id;
        let (tx, rx) = mpsc::channel();
        handle.call(move |c| {
            let _ = tx.send(c.perform_element_action(key, generation, el_id, action));
        });
        let req_id = rx
            .recv_timeout(QUERY_TIMEOUT)
            .map_err(|_| "driver did not accept element action in time".to_string())?
            .ok_or_else(|| "element action could not be sent (no live stream)".to_string())?;

        let deadline = Instant::now() + ELEMENT_ACTION_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(res) = guard.element_action_results.remove(&req_id) {
                return match res {
                    Ok(()) => Ok((resolved_window, generation, el)),
                    Err(msg) => Err(self.redact(&msg)),
                };
            }
            if !guard.open_windows.contains_key(&window_id) {
                return Err(format!("window {window_id} closed before element action completed"));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("timed out waiting for element action on window {window_id}"));
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    /// Sends one or more `WindowEvent`s to an allowed window (enforcing write + display input policy).
    pub fn send_window_events(
        &self,
        window_id: u32,
        events: Vec<WindowEvent>,
        delay_between: Duration,
    ) -> Result<WindowInfo, String> {
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_input(&window, is_child)?;

        if delay_between.is_zero() || events.len() <= 1 {
            handle.call(move |c| {
                for ev in events {
                    c.window_event(key, ev);
                }
            });
        } else {
            for (idx, ev) in events.into_iter().enumerate() {
                if idx > 0 {
                    thread::sleep(delay_between);
                }
                handle.call(move |c| c.window_event(key, ev));
            }
        }
        flush_handle(&handle);
        Ok(window)
    }

    /// Reads top-level or submenu items for an allowed window.
    pub fn get_menus(&self, window_id: u32, path: &[MenuSelector]) -> Result<Vec<RemoteMenuItem>, String> {
        let (key, items) = self.resolve_menu_children(window_id, path)?;
        let _ = key;
        Ok(items)
    }

    /// Resolves and presses a menu item on an allowed window (enforces `!readOnly` + window input policy).
    pub fn press_menu(&self, window_id: u32, path: &[MenuSelector]) -> Result<Vec<MenuPathElement>, String> {
        if path.is_empty() {
            return Err("menu path must not be empty".into());
        }
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_input(&window, is_child)?;
        if window.display_id.is_some() {
            return Err("display streams do not have a menu bar".into());
        }

        // Always fetch a live menu bar snapshot without focusing or activating the target window.
        self.refresh_menu_bar(&handle, key, window_id)?;

        let mut resolved_path = Vec::with_capacity(path.len());
        let mut current_items = self
            .state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .map(|e| e.menus.clone())
            .unwrap_or_default();

        for (depth, selector) in path.iter().enumerate() {
            let found = match_menu_item(selector, &current_items).cloned().ok_or_else(|| {
                format!("menu item not found at depth {depth}: {selector:?}")
            })?;
            if found.is_separator {
                return Err(format!("menu item {:?} is a separator", found.title));
            }
            let step = MenuPathElement {
                index: found.index,
                title: found.title.clone(),
            };
            resolved_path.push(step);

            let is_last = depth + 1 == path.len();
            if is_last {
                if !found.is_enabled {
                    return Err(format!("menu item {:?} is disabled", found.title));
                }
            } else {
                current_items = self.refresh_submenu(&handle, key, window_id, &resolved_path)?;
            }
        }

        let press_path = resolved_path.clone();
        handle.call(move |c| c.press_menu_item(key, press_path));
        flush_handle(&handle);
        Ok(resolved_path)
    }

    fn resolve_menu_children(
        &self,
        window_id: u32,
        path: &[MenuSelector],
    ) -> Result<(WindowKey, Vec<RemoteMenuItem>), String> {
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_read_window(&window, is_child)?;
        if window.display_id.is_some() {
            return Err("display streams do not have a menu bar".into());
        }
        // Always fetch a live menu bar snapshot without focusing or activating the target window.
        self.refresh_menu_bar(&handle, key, window_id)?;

        let mut current_items = self
            .state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .map(|e| e.menus.clone())
            .unwrap_or_default();

        let mut walked = Vec::with_capacity(path.len());
        for (depth, selector) in path.iter().enumerate() {
            let found = match_menu_item(selector, &current_items).cloned().ok_or_else(|| {
                format!("menu item not found at depth {depth}: {selector:?}")
            })?;
            walked.push(MenuPathElement {
                index: found.index,
                title: found.title.clone(),
            });
            current_items = if found.children.is_some() || depth == 0 || depth + 1 < path.len() {
                self.refresh_submenu(&handle, key, window_id, &walked)?
            } else {
                Vec::new()
            };
        }

        Ok((key, current_items))
    }

    fn refresh_menu_bar(&self, handle: &Handle, key: WindowKey, window_id: u32) -> Result<(), String> {
        let start_seq = self
            .state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .map(|e| e.menu_bar_seq)
            .unwrap_or(0);

        handle.call(move |c| c.request_menu_bar(key));

        let deadline = Instant::now() + MENU_LOAD_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let Some(entry) = guard.open_windows.get(&window_id) else {
                return Err(format!("window stream {window_id} closed while waiting for menu bar"));
            };
            if entry.menu_bar_seq > start_seq {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timed out waiting for menu bar".into());
            }
            let wait = (deadline - now).min(Duration::from_millis(250));
            let (g, _) = cv.wait_timeout(guard, wait).unwrap();
            guard = g;
        }
    }

    fn refresh_submenu(
        &self,
        handle: &Handle,
        key: WindowKey,
        window_id: u32,
        path: &[MenuPathElement],
    ) -> Result<Vec<RemoteMenuItem>, String> {
        let start_seq = self
            .state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .map(|e| e.submenu_seq)
            .unwrap_or(0);

        let path_vec = path.to_vec();
        handle.call(move |c| c.refresh_menu(key, path_vec));

        let deadline = Instant::now() + MENU_LOAD_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            if let Some(entry) = guard.open_windows.get(&window_id)
                && entry.submenu_seq > start_seq
                && entry.last_updated_menu_path.as_deref() == Some(path)
                && let Some(items) = find_submenu_children(&entry.menus, path)
            {
                return Ok(items.to_vec());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("timed out waiting for submenu at path depth {}", path.len()));
            }
            let wait = (deadline - now).min(Duration::from_millis(250));
            let (g, _) = cv.wait_timeout(guard, wait).unwrap();
            guard = g;
        }
    }

    /// Query parameters for `Remote::wait`.
    pub fn wait(&self, query: WaitQuery<'_>) -> Result<WaitOutcome, String> {
        let _ = self.ensure_connected()?;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(query.timeout_ms);

        let title_re = query.title_regex.map(Regex::new).transpose()?;
        let appears_re = query.appears_title_regex.map(Regex::new).transpose()?;

        if let Some(id) = query.window_id
            && !query.window_gone
        {
            let _ = self.ensure_window_stream(id)?;
        }

        if let Some(spec) = query.element {
            let Some(id) = query.window_id else {
                return Err("element wait requires windowID".into());
            };
            let selector = spec.selector();
            if selector.is_empty() {
                return Err("element wait must specify at least one of role, name, or identifier".into());
            }
            if !self.state.0.lock().unwrap().ui_elements_supported {
                return Err(
                    "connected DeskMelt server does not advertise uiElements capability (requires protocol 20)"
                        .into(),
                );
            }
            let _ = id;
        }

        let mut last_refresh = Instant::now() - Duration::from_secs(1);
        let mut last_element_probe = Instant::now() - Duration::from_secs(1);
        let mut last_element_truncated = false;
        let mut element_max_nodes: Option<u32> = None;
        loop {
            let now = Instant::now();

            if let Some(id) = query.window_id
                && let Some(spec) = query.element
            {
                if now.duration_since(last_element_probe) >= Duration::from_millis(200) {
                    last_element_probe = now;
                    let elem_query = ElementQuery {
                        max_depth: None,
                        max_nodes: element_max_nodes,
                        at: None,
                        cache: Some(false),
                        scope: None,
                    };
                    let (win, snap) = self.send_element_query(id, elem_query, ELEMENTS_TIMEOUT)?;
                    last_element_truncated = snap.truncated;
                    let matched = select_best_node(&snap.nodes, &spec.selector()).ok().cloned();
                    if matched.is_none() && snap.truncated {
                        // A truncated tree cannot prove absence: widen node budget on subsequent polls.
                        element_max_nodes = Some(2000);
                    } else if (!spec.gone && matched.is_some()) || (spec.gone && matched.is_none()) {
                        let element = matched.and_then(|n| hit_element_from_node(&n, id));
                        return Ok(WaitOutcome {
                            satisfied: true,
                            waited_ms: start.elapsed().as_millis() as u64,
                            window: Some(win),
                            element,
                            truncated: None,
                            reason: None,
                        });
                    }
                }
            } else if let Some(id) = query.window_id
                && let Some(re) = &title_re
            {
                let windows = self.filter_allowed_windows(&self.state.0.lock().unwrap());
                if let Some(w) = windows.into_iter().find(|w| w.window_id == id && re.is_match(&w.title)) {
                    return Ok(WaitOutcome {
                        satisfied: true,
                        waited_ms: start.elapsed().as_millis() as u64,
                        window: Some(w),
                        element: None,
                        truncated: None,
                        reason: None,
                    });
                }
            } else if query.window_gone {
                let id = query.window_id.ok_or_else(|| "window_gone requires window_id".to_string())?;
                let windows = self.filter_allowed_windows(&self.state.0.lock().unwrap());
                if !windows.iter().any(|w| w.window_id == id) {
                    return Ok(WaitOutcome {
                        satisfied: true,
                        waited_ms: start.elapsed().as_millis() as u64,
                        window: None,
                        element: None,
                        truncated: None,
                        reason: None,
                    });
                }
            } else if query.appears_app.is_some() || appears_re.is_some() {
                let windows = self.filter_allowed_windows(&self.state.0.lock().unwrap());
                if let Some(w) = windows.into_iter().find(|w| {
                    let app_ok = query.appears_app.is_none_or(|needle| {
                        let q = needle.to_ascii_lowercase();
                        w.app_name.to_ascii_lowercase().contains(&q)
                            || w.bundle_id
                                .as_deref()
                                .is_some_and(|b| b.to_ascii_lowercase().contains(&q))
                    });
                    let title_ok = appears_re.as_ref().is_none_or(|re| re.is_match(&w.title));
                    app_ok && title_ok
                }) {
                    return Ok(WaitOutcome {
                        satisfied: true,
                        waited_ms: start.elapsed().as_millis() as u64,
                        window: Some(w),
                        element: None,
                        truncated: None,
                        reason: None,
                    });
                }
            } else if let Some(idle) = query.idle_ms {
                let target_idle = Duration::from_millis(idle);
                let elapsed_idle = {
                    let guard = self.state.0.lock().unwrap();
                    let last = query
                        .window_id
                        .and_then(|id| guard.open_windows.get(&id))
                        .and_then(|e| e.last_packet_at)
                        .unwrap_or(guard.last_activity_at);
                    now.saturating_duration_since(last)
                };
                if elapsed_idle >= target_idle {
                    let win = query.window_id.and_then(|id| {
                        self.state
                            .0
                            .lock()
                            .unwrap()
                            .open_windows
                            .get(&id)
                            .map(|e| e.window.clone())
                    });
                    return Ok(WaitOutcome {
                        satisfied: true,
                        waited_ms: start.elapsed().as_millis() as u64,
                        window: win,
                        element: None,
                        truncated: None,
                        reason: None,
                    });
                }
            } else {
                // Plain sleep wait bounded by timeout_ms.
                let remaining = deadline.saturating_duration_since(now);
                if !remaining.is_zero() {
                    thread::sleep(remaining);
                }
                return Ok(WaitOutcome {
                    satisfied: true,
                    waited_ms: start.elapsed().as_millis() as u64,
                    window: None,
                    element: None,
                    truncated: None,
                    reason: None,
                });
            }

            let timed_out_now = Instant::now();
            if timed_out_now >= deadline {
                let (truncated, reason) = if let Some(spec) = query.element
                    && last_element_truncated
                {
                    (
                        Some(true),
                        Some(
                            if spec.gone {
                                "element tree truncated while waiting for absence"
                            } else {
                                "element tree truncated before element was found"
                            }
                            .to_string(),
                        ),
                    )
                } else {
                    (None, None)
                };
                return Ok(WaitOutcome {
                    satisfied: false,
                    waited_ms: start.elapsed().as_millis() as u64,
                    window: None,
                    element: None,
                    truncated,
                    reason,
                });
            }

            if (title_re.is_some()
                || query.window_gone
                || query.appears_app.is_some()
                || appears_re.is_some())
                && now.duration_since(last_refresh) >= Duration::from_millis(250)
            {
                if let Some(active) = self.driver.lock().unwrap().as_ref() {
                    active.handle.call(|c| c.refresh_windows());
                }
                last_refresh = now;
            }

            let step = (deadline - now).min(Duration::from_millis(50));
            let (lock, cv) = &*self.state;
            let guard = lock.lock().unwrap();
            let _ = cv.wait_timeout(guard, step).unwrap();
        }
    }

    pub fn get_clipboard(&self) -> Result<Option<ClipboardContent>, String> {
        let _ = self.ensure_connected()?;
        Ok(self.state.0.lock().unwrap().clipboard.clone())
    }

    pub fn set_clipboard(&self, content: ClipboardContent) -> Result<(), String> {
        self.policy().check_mutating()?;
        let handle = self.ensure_connected()?;
        {
            let (lock, _) = &*self.state;
            let mut guard = lock.lock().unwrap();
            guard.clipboard = Some(content.clone());
            guard.clipboard_seq += 1;
        }
        handle.call(move |c| c.send_clipboard(content));
        flush_handle(&handle);
        Ok(())
    }

    pub fn list_notifications(&self) -> Result<Vec<StoredNotification>, String> {
        let _ = self.ensure_connected()?;
        let guard = self.state.0.lock().unwrap();
        Ok(guard
            .notifications
            .iter()
            .filter(|n| self.policy().matches_app(n.app_id.as_deref(), &n.app_name))
            .cloned()
            .collect())
    }

    /// Presses notification `id` on the server and, with a non-zero `timeout`, waits for its answer (`notificationOpened`:
    /// the window it chose, or none).
    pub fn open_notification(&self, id: u32, timeout: Duration) -> Result<NotificationOpenOutcome, String> {
        self.policy().check_mutating()?;
        let handle = self.ensure_connected()?;
        let found = self
            .state
            .0
            .lock()
            .unwrap()
            .notifications
            .iter()
            .find(|n| n.id == id)
            .cloned()
            .ok_or_else(|| format!("notification {id} not found"))?;
        if !self.policy().matches_app(found.app_id.as_deref(), &found.app_name) {
            return Err(format!("notification {id} ({}) is denied by allow.apps", found.app_name));
        }
        let app_id = found.app_id.clone();
        // An older answer for the same ID (a repeated click) must not satisfy this wait.
        self.state.0.lock().unwrap().notification_opens.retain(|(known, _)| *known != id);
        handle.call(move |c| c.open_notification(id, app_id));
        flush_handle(&handle);
        let (lock, cv) = self.state.as_ref();
        let deadline = Instant::now() + timeout;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some((_, window_id)) = guard.notification_opens.iter().find(|(known, _)| *known == id) {
                return Ok(NotificationOpenOutcome { notification: found, answered: true, window_id: *window_id });
            }
            let now = Instant::now();
            if timeout.is_zero() || now >= deadline {
                return Ok(NotificationOpenOutcome { notification: found, answered: false, window_id: None });
            }
            let (g, _) = cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
        }
    }

    pub fn send_files(
        &self,
        window_id: u32,
        position: NormalizedPoint,
        paths: Vec<PathBuf>,
        wait: bool,
    ) -> Result<FileSendOutcome, String> {
        if paths.is_empty() {
            return Err("paths must not be empty".into());
        }
        for p in &paths {
            if !p.exists() {
                return Err(format!("file does not exist: {}", p.display()));
            }
        }
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_input(&window, is_child)?;
        self.reset_error(&handle);

        let existing_ids: std::collections::HashSet<u32> = self
            .state
            .0
            .lock()
            .unwrap()
            .transfers
            .keys()
            .copied()
            .collect();

        let item_count = paths.len();
        handle.call(move |c| c.send_files(key, position, paths));

        let stream_id = self
            .state
            .0
            .lock()
            .unwrap()
            .open_windows
            .get(&window_id)
            .and_then(|e| e.stream_id);

        let deadline = Instant::now() + TRANSFER_TIMEOUT;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        let mut tracked_id: Option<u32> = None;

        loop {
            if tracked_id.is_none() {
                tracked_id = guard
                    .transfers
                    .iter()
                    .find(|(tid, u)| {
                        !existing_ids.contains(tid)
                            && (stream_id.is_none() || Some(u.stream_id) == stream_id)
                    })
                    .map(|(tid, _)| *tid);
            }

            if let Some(tid) = tracked_id
                && let Some(u) = guard.transfers.get(&tid)
                && (u.is_final() || !wait)
            {
                return self.transfer_outcome(u, item_count);
            }

            if let Some(err) = &guard.last_error {
                return Err(self.redact(err));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timed out waiting for file transfer completion".into());
            }
            let (g, _) = cv.wait_timeout(guard, (deadline - now).min(Duration::from_millis(100))).unwrap();
            guard = g;
        }
    }

    /// Waits until the window's picture stops changing, by comparing consecutive screenshots.
    ///
    /// Video packets cannot tell (macOS vibrancy and animated icons never stop sending frames), so this
    /// takes a lossless picture about every 100 ms plus its round trip and compares them like `compare`.
    pub fn wait_visually_stable(&self, query: StableWaitQuery) -> Result<StableWaitOutcome, String> {
        if query.stable_ms == 0 {
            return Err("stable_ms must be positive".into());
        }
        if !(0.0..=1.0).contains(&query.max_changed_ratio) {
            return Err("stable_ratio must be between 0 and 1".into());
        }
        if let Some([x, y, w, h]) = query.region
            && !(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0 + 1e-9 && y + h <= 1.0 + 1e-9)
        {
            return Err("stable_region must lie inside the window: x, y >= 0, width, height > 0, x+width <= 1, y+height <= 1".into());
        }
        // The connection and the stream are prepared first, within their own limits: `timeout_ms` bounds the wait for
        // the picture to settle, and a picture still outstanding when it runs out is given up, not waited for.
        self.ensure_stream_for_capture(query.window_id, None)?;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(query.timeout_ms);
        let required = Duration::from_millis(query.stable_ms);
        let mut tracker = StabilityTracker::default();
        let mut previous: Option<crate::image::RgbaImage> = None;
        let mut progress = StableProgress::default();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(progress.finish(&query, false, start, tracker.stable_for(Instant::now())));
            }
            let png = match self.request_screenshot_within(query.window_id, None, remaining.min(SCREENSHOT_TIMEOUT)) {
                Ok((png, ..)) => png,
                // Out of time while the picture was on its way: an ordinary "not settled", not an error.
                Err(e) if e.starts_with(SCREENSHOT_TIMEOUT_MESSAGE) && Instant::now() >= deadline => {
                    return Ok(progress.finish(&query, false, start, tracker.stable_for(Instant::now())));
                }
                Err(e) => return Err(e),
            };
            let current = crate::image::decode_png(&png)?;
            let now = Instant::now();
            progress.frames += 1;
            let is_changed = match &previous {
                None => false,
                Some(prev) if prev.width != current.width || prev.height != current.height => true,
                Some(prev) => {
                    let region = query.region.map(|[x, y, w, h]| PixelRegion {
                        x: x * current.width as f64,
                        y: y * current.height as f64,
                        width: w * current.width as f64,
                        height: h * current.height as f64,
                    });
                    let report = crate::image::compare_rgba(prev, &current, region, query.pixel_threshold)?;
                    progress.comparisons += 1;
                    progress.image_size = Some([current.width, current.height]);
                    progress.last_ratio = Some(report.changed_ratio);
                    progress.max_ratio = progress.max_ratio.max(report.changed_ratio);
                    if let Some(rect) = report.diff_region {
                        progress.changed_comparisons += 1;
                        progress.last_diff = Some(rect);
                        progress.union_diff = Some(progress.union_diff.map_or(rect, |u| union_rect(u, rect)));
                    }
                    report.changed_ratio > query.max_changed_ratio
                }
            };
            previous = Some(current);
            let stable_for = tracker.observe(now, is_changed);
            // A picture that arrives after the deadline can only report what the picture did up to then, so it never
            // turns the wait into a success (a settling time longer than the timeout cannot succeed at all).
            let in_time = now <= deadline;
            if in_time && stable_for >= required {
                return Ok(progress.finish(&query, true, start, stable_for));
            }
            if !in_time {
                return Ok(progress.finish(&query, false, start, tracker.stable_for(deadline)));
            }
            thread::sleep(Duration::from_millis(100).min(deadline.saturating_duration_since(now)));
        }
    }

    fn transfer_outcome(&self, u: &TransferUpdate, item_count: usize) -> Result<FileSendOutcome, String> {
        let (outcome, finished) = match &u.phase {
            Phase::Finished(o) => (format!("{o:?}"), true),
            Phase::Failed(reason) => return Err(self.redact(reason)),
            Phase::Queued => ("queued".to_string(), false),
            Phase::Waiting => ("waiting".to_string(), false),
            Phase::Transferring => ("transferring".to_string(), false),
        };
        Ok(FileSendOutcome {
            transfer_id: u.transfer_id,
            item_count: u.item_count.max(item_count),
            total_bytes: u.total_bytes,
            done_bytes: u.done_bytes,
            finished,
            outcome,
        })
    }

    /// Waits until a transfer started by `send_files` reaches a final state.
    /// Returns `(satisfied, waited_ms, transfer)`; `satisfied` is false when `timeout_ms` ran out first.
    /// Errors unrelated to this transfer (`last_error`) do not interrupt the wait.
    pub fn wait_transfer(
        &self,
        transfer_id: u32,
        timeout_ms: u64,
    ) -> Result<(bool, u64, FileSendOutcome), String> {
        let _ = self.ensure_connected()?;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(timeout_ms);
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            let Some(u) = guard.transfers.get(&transfer_id) else {
                return Err(format!("unknown transfer {transfer_id}"));
            };
            let satisfied = u.is_final();
            let now = Instant::now();
            if satisfied || now >= deadline {
                let outcome = self.transfer_outcome(u, 0)?;
                return Ok((satisfied, start.elapsed().as_millis() as u64, outcome));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let (g, _) = cv
                .wait_timeout(guard, (deadline - now).min(Duration::from_millis(100)))
                .unwrap();
            guard = g;
        }
    }

    pub fn stats(&self, window_id: Option<u32>, with_packets: bool) -> Result<Vec<WindowStreamStats>, String> {
        let _ = self.ensure_connected()?;
        let now = Instant::now();
        let mut guard = self.state.0.lock().unwrap();
        let policy = self.policy();
        // Judged first, from the whole table, because a child's permission comes from its parents' entries.
        let allowed: HashMap<u32, Result<(), String>> = guard
            .open_windows
            .iter()
            .map(|(&id, entry)| {
                let inherits = guard.inherits_access(entry, &policy);
                (id, policy.check_read_window(&entry.window, inherits))
            })
            .collect();
        if let Some(id) = window_id {
            let entry = guard
                .open_windows
                .get_mut(&id)
                .ok_or_else(|| format!("window {id} does not have an active stream"))?;
            allowed[&id].clone()?;
            return Ok(vec![entry.snapshot_stats(now, with_packets)]);
        }
        let mut out = Vec::new();
        for (id, entry) in guard.open_windows.iter_mut() {
            if allowed[id].is_ok() {
                out.push(entry.snapshot_stats(now, with_packets));
            }
        }
        out.sort_by_key(|s| s.window_id);
        Ok(out)
    }

    pub fn close_window(&self, window_id: u32) -> Result<WindowInfo, String> {
        let handle = self.ensure_connected()?;
        let win = self
            .list_windows()?
            .into_iter()
            .find(|w| w.window_id == window_id)
            .ok_or_else(|| format!("window {window_id} not found or not in allowlist"))?;
        self.policy().check_close_window(&win)?;
        let win_clone = win.clone();
        handle.call(move |c| c.close_remote(&win_clone));
        flush_handle(&handle);
        Ok(win)
    }

    /// Asks the server for a fresh key frame on the window's stream and waits up to `timeout` for the next key frame
    /// to arrive. Returns the window and how many milliseconds the key frame took (`None` when none came in time).
    pub fn request_key_frame(&self, window_id: u32, timeout: Duration) -> Result<(WindowInfo, Option<u64>), String> {
        let handle = self.ensure_connected()?;
        let (key, window, is_child) = self.ensure_window_stream(window_id)?;
        self.policy().check_read_window(&window, is_child)?;
        let sent_at = Instant::now();
        handle.call(move |c| c.request_key_frame(key));
        flush_handle(&handle);

        let deadline = sent_at + timeout;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            let arrived = guard
                .open_windows
                .get(&window_id)
                .and_then(|entry| entry.recent_packets.iter().find(|p| p.is_key_frame && p.at >= sent_at))
                .map(|p| p.at.duration_since(sent_at).as_millis() as u64);
            if arrived.is_some() {
                return Ok((window, arrived));
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok((window, None));
            }
            let (g, _) = cv.wait_timeout(guard, (deadline - now).min(Duration::from_millis(50))).unwrap();
            guard = g;
        }
    }

    /// Types `password` into the Mac server's lock screen and waits up to `timeout` for the server to report the screen
    /// unlocked. Returns the last session state, which still says locked when the timeout ran out.
    pub fn unlock(&self, password: &str, timeout: Duration) -> Result<Option<RemoteSessionState>, String> {
        let handle = self.ensure_connected()?;
        self.policy().check_unlock()?;
        if self.server_platform()? == ServerPlatform::Windows {
            return Err("unlock is not supported by Windows servers".into());
        }
        push_secret(&self.secrets, password);
        let password = password.to_string();
        handle.call(move |c| c.unlock(password));
        flush_handle(&handle);

        let deadline = Instant::now() + timeout;
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap();
        loop {
            let state = guard.session_state.clone();
            if state.as_ref().is_some_and(|s| !s.is_screen_locked) {
                return Ok(state);
            }
            if let Some(err) = take_fatal_conn_error(&guard, |s| self.redact(s)) {
                return Err(err);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(state);
            }
            let (g, _) = cv.wait_timeout(guard, (deadline - now).min(Duration::from_millis(100))).unwrap();
            guard = g;
        }
    }

    pub fn quit_app(&self, app_query: &str) -> Result<LaunchableApp, String> {
        let handle = self.ensure_connected()?;
        let apps = self.list_apps()?;
        let target = apps
            .into_iter()
            .find(|a| a.bundle_id.eq_ignore_ascii_case(app_query) || a.name.eq_ignore_ascii_case(app_query))
            .or_else(|| {
                self.list_windows().ok().and_then(|wins| {
                    wins.into_iter()
                        .find(|w| {
                            w.bundle_id
                                .as_deref()
                                .is_some_and(|b| b.eq_ignore_ascii_case(app_query))
                                || w.app_name.eq_ignore_ascii_case(app_query)
                        })
                        .and_then(|w| {
                            w.bundle_id.map(|bid| LaunchableApp {
                                bundle_id: bid,
                                name: w.app_name,
                                is_running: true,
                                is_in_dock: false,
                                modified_at: None,
                            })
                        })
                })
            })
            .or_else(|| {
                self.policy()
                    .matches_app(Some(app_query), app_query)
                    .then(|| LaunchableApp {
                        bundle_id: app_query.to_string(),
                        name: app_query.to_string(),
                        is_running: false,
                        is_in_dock: false,
                        modified_at: None,
                    })
            })
            .ok_or_else(|| format!("app {app_query:?} not found in allowlisted apps"))?;
        self.policy().check_quit_app(&target.bundle_id, &target.name)?;
        let bid = target.bundle_id.clone();
        handle.call(move |c| c.quit(&bid));
        flush_handle(&handle);
        Ok(target)
    }
}

/// Collection of configured `Remote` servers.
pub struct RemoteManager {
    remotes: HashMap<String, Arc<Remote>>,
    order: Vec<String>,
    shots: Mutex<ScreenshotStore>,
    secrets: Arc<Mutex<Vec<String>>>,
}

impl RemoteManager {
    pub fn from_config(config: &Config) -> Result<Self, String> {
        let mut manager = Self {
            remotes: HashMap::new(),
            order: Vec::new(),
            shots: Mutex::new(ScreenshotStore::default()),
            secrets: Arc::new(Mutex::new(Vec::new())),
        };
        manager.apply_config(config)?;
        Ok(manager)
    }

    /// Reconciles active remotes with a reloaded `Config`.
    ///
    /// Keeps existing `Remote` instances (preserving active connections and streams)
    /// when `host`, `port`, and `code` match, updating their policy in-place.
    /// Releases removed remotes or remotes whose connection details changed.
    pub fn apply_config(&mut self, config: &Config) -> Result<(), String> {
        let mut prepared = Vec::with_capacity(config.servers.len());
        for server in &config.servers {
            let policy = ServerPolicy::from_config(server)?;
            prepared.push((server.clone(), policy));
        }

        let mut next_remotes = HashMap::with_capacity(prepared.len());
        let mut next_order = Vec::with_capacity(prepared.len());
        let mut to_release = Vec::new();

        for (server, policy) in prepared {
            let name = server.name.clone();
            next_order.push(name.clone());
            if let Some(existing) = self.remotes.remove(&name) {
                if existing.connection_matches(&server) {
                    existing.update_settings(server, policy);
                    next_remotes.insert(name, existing);
                } else {
                    to_release.push(existing);
                    let remote = Arc::new(Remote::new(server, policy, Arc::clone(&self.secrets)));
                    next_remotes.insert(name, remote);
                }
            } else {
                let remote = Arc::new(Remote::new(server, policy, Arc::clone(&self.secrets)));
                next_remotes.insert(name, remote);
            }
        }

        for (_, removed) in self.remotes.drain() {
            to_release.push(removed);
        }

        self.remotes = next_remotes;
        self.order = next_order;

        for old in to_release {
            old.release();
        }
        Ok(())
    }

    pub fn store_screenshot(
        &self,
        server: &str,
        window_id: u32,
        rgba: crate::image::RgbaImage,
    ) -> String {
        self.shots
            .lock()
            .unwrap()
            .insert(server.to_string(), window_id, rgba)
    }

    pub fn get_screenshot(&self, id: &str) -> Result<StoredScreenshot, String> {
        self.shots.lock().unwrap().get(id)
    }

    pub fn list_summaries(&self) -> Vec<serde_json::Value> {
        self.order
            .iter()
            .filter_map(|name| self.remotes.get(name))
            .map(|r| r.status_summary())
            .collect()
    }

    pub fn resolve(&self, name: Option<&str>) -> Result<Arc<Remote>, String> {
        if let Some(n) = name {
            return self
                .remotes
                .get(n)
                .cloned()
                .ok_or_else(|| format!("unknown server {n:?} (configured: {})", self.order.join(", ")));
        }
        if self.order.is_empty() {
            return Err("no server configured".to_string());
        }
        if self.order.len() == 1 {
            return self
                .remotes
                .get(&self.order[0])
                .cloned()
                .ok_or_else(|| "no server configured".to_string());
        }
        Err(format!(
            "server parameter is required when multiple servers are configured: {}",
            self.order.join(", ")
        ))
    }

    pub fn release(&self, name: Option<&str>) -> Result<Vec<String>, String> {
        if let Some(n) = name {
            let remote = self.resolve(Some(n))?;
            remote.release();
            return Ok(vec![remote.name.clone()]);
        }
        for n in &self.order {
            if let Some(r) = self.remotes.get(n) {
                r.release();
            }
        }
        Ok(self.order.clone())
    }
}

fn run_event_loop(
    ev_rx: mpsc::Receiver<DriverEvent>,
    handle: Handle,
    state: Arc<(Mutex<SharedState>, Condvar)>,
    secrets: Arc<Mutex<Vec<String>>>,
    incoming_root: PathBuf,
) {
    while let Ok(ev) = ev_rx.recv() {
        match ev {
            DriverEvent::Video(pkt) => {
                let now = Instant::now();
                let (lock, cv) = state.as_ref();
                let mut guard = lock.lock().unwrap();
                guard.last_activity_at = now;
                if let Some(&wid) = guard.stream_to_window_id.get(&pkt.stream_id) {
                    if let Some(entry) = guard.open_windows.get_mut(&wid) {
                        let bytes =
                            pkt.data.len() + pkt.parameter_sets.iter().map(|s| s.len()).sum::<usize>();
                        entry.record_packet(now, bytes, pkt.frame_sequence, pkt.is_key_frame);
                    }
                    if let Some(rec) = guard.active_recordings.get_mut(&wid) {
                        rec.push_packet(&pkt, now);
                    }
                }
                cv.notify_all();
            }
            DriverEvent::Audio(_) => {}
            DriverEvent::State(new_state) => {
                let is_dead = matches!(new_state, State::Failed(_) | State::Closed);
                {
                    let (lock, cv) = state.as_ref();
                    let mut guard = lock.lock().unwrap();
                    guard.conn_state = Some(new_state);
                    guard.last_activity_at = Instant::now();
                    cv.notify_all();
                }
                if !is_dead {
                    sync_connection_snapshot(&handle, &state);
                }
            }
            DriverEvent::Changed => {
                sync_connection_snapshot(&handle, &state);
            }
            DriverEvent::Log(line) => {
                let redacted = {
                    let s = secrets.lock().unwrap();
                    config::redact_secrets(&line, &s)
                };
                eprintln!("[deskmelt-mcp] {redacted}");
            }
            DriverEvent::Output(out) => {
                handle_output(out, &state);
            }
        }
    }

    let _ = fs::remove_dir_all(incoming_root);
}

fn sync_connection_snapshot(handle: &Handle, state: &Arc<(Mutex<SharedState>, Condvar)>) {
    let error_epoch = state.0.lock().unwrap().error_epoch;
    let snapshot = handle.query(|conn| {
        (
            conn.state().clone(),
            conn.server_platform(),
            conn.supports(ServerCapability::UiElements),
            conn.session_state(),
            conn.server_build().cloned(),
            conn.windows().to_vec(),
            conn.window_list_seq(),
            conn.apps().to_vec(),
            conn.app_list_seq(),
            conn.last_error().map(str::to_string),
        )
    });
    let Some((
        conn_state,
        platform,
        ui_elements_supported,
        session_state,
        server_build,
        windows,
        conn_window_seq,
        apps,
        conn_app_seq,
        last_error,
    )) = snapshot
    else {
        return;
    };

    // Query ServerStreamStats for currently tracked stream IDs.
    let stream_ids: Vec<u32> = {
        let guard = state.0.lock().unwrap();
        guard.stream_to_window_id.keys().copied().collect()
    };
    let stats_map = if stream_ids.is_empty() {
        HashMap::new()
    } else {
        handle
            .query(move |conn| {
                let mut m = HashMap::new();
                for sid in stream_ids {
                    if let Some(st) = conn.server_stats(sid) {
                        m.insert(sid, st.clone());
                    }
                }
                m
            })
            .unwrap_or_default()
    };

    let (lock, cv) = state.as_ref();
    let mut guard = lock.lock().unwrap();
    guard.conn_state = Some(conn_state);
    guard.server_platform = platform;
    guard.ui_elements_supported = ui_elements_supported;
    guard.session_state = session_state;
    guard.server_build = server_build;
    if guard.windows != windows || guard.window_seq != conn_window_seq {
        let changed = guard.windows != windows;
        guard.windows = windows;
        guard.window_seq = conn_window_seq;
        if changed {
            guard.last_activity_at = Instant::now();
        }
    }
    if guard.apps != apps || guard.app_seq != conn_app_seq {
        guard.apps = apps;
        guard.app_seq = conn_app_seq;
    }
    if guard.error_epoch == error_epoch {
        guard.last_error = last_error;
    }
    for (sid, st) in stats_map {
        if let Some(&wid) = guard.stream_to_window_id.get(&sid)
            && let Some(entry) = guard.open_windows.get_mut(&wid)
        {
            entry.server_stats = Some(st);
        }
    }
    cv.notify_all();
}

fn handle_output(output: Output, state: &Arc<(Mutex<SharedState>, Condvar)>) {
    match output {
        Output::OpenWindow(open) => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            let wid = open.started.window.window_id;
            let key = open.key;
            let sid = open.started.stream_id;
            let parent_window_id = open
                .parent
                .and_then(|pk| guard.key_to_window_id.get(&pk).copied())
                .filter(|pwid| guard.open_windows.contains_key(pwid));
            let is_inherited_child = parent_window_id.is_some();
            guard.key_to_window_id.insert(key, wid);
            guard.stream_to_window_id.insert(sid, wid);
            guard
                .open_windows
                .insert(wid, OpenWindowEntry::from_open(*open, is_inherited_child, parent_window_id));
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::Window { key, command } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            let Some(&wid) = guard.key_to_window_id.get(&key) else {
                return;
            };
            match command {
                WindowCommand::Rebind(started) => {
                    let old_sid = guard
                        .open_windows
                        .get_mut(&wid)
                        .and_then(|entry| entry.stream_id.take());
                    if let Some(sid) = old_sid {
                        guard.stream_to_window_id.remove(&sid);
                    }
                    if let Some(entry) = guard.open_windows.get_mut(&wid) {
                        let new_sid = started.stream_id;
                        entry.stream_id = Some(new_sid);
                        entry.window = started.window;
                        entry.cached_elements = None;
                        guard.stream_to_window_id.insert(new_sid, wid);
                        guard.last_activity_at = Instant::now();
                    }
                }
                WindowCommand::ApplyChange(changed) => {
                    if let Some(entry) = guard.open_windows.get_mut(&wid) {
                        let geometry_changed = (entry.window.frame.origin.x - changed.window.frame.origin.x).abs() > 0.5
                            || (entry.window.frame.origin.y - changed.window.frame.origin.y).abs() > 0.5
                            || (entry.window.frame.size.width - changed.window.frame.size.width).abs() > 0.5
                            || (entry.window.frame.size.height - changed.window.frame.size.height).abs() > 0.5;
                        entry.window = changed.window;
                        if geometry_changed {
                            entry.cached_elements = None;
                        }
                        guard.last_activity_at = Instant::now();
                    }
                }
                WindowCommand::SetMenus(items) => {
                    if let Some(entry) = guard.open_windows.get_mut(&wid) {
                        entry.menus = items;
                        entry.menu_bar_seq += 1;
                        entry.submenu_seq += 1;
                        guard.last_activity_at = Instant::now();
                    }
                }
                WindowCommand::UpdateMenu { path, items } => {
                    if let Some(entry) = guard.open_windows.get_mut(&wid) {
                        entry.menus = replacing_children(&entry.menus, &path, items);
                        entry.last_updated_menu_path = Some(path);
                        entry.submenu_seq += 1;
                        guard.last_activity_at = Instant::now();
                    }
                }
                WindowCommand::ShowTransfer(update) => {
                    guard.transfers.insert(update.transfer_id, update);
                    guard.transfer_seq += 1;
                    guard.last_activity_at = Instant::now();
                }
                WindowCommand::Close => {
                    if let Some(entry) = guard.open_windows.remove(&wid)
                        && let Some(sid) = entry.stream_id
                    {
                        guard.stream_to_window_id.remove(&sid);
                    }
                    guard.key_to_window_id.remove(&key);
                    guard.last_activity_at = Instant::now();
                }
                _ => {}
            }
            cv.notify_all();
        }
        Output::Clipboard(content) => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.clipboard = Some(content);
            guard.clipboard_seq += 1;
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::NotificationOpened { id, window_id } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.notification_opens.push_back((id, window_id));
            while guard.notification_opens.len() > MAX_NOTIFICATION_OPENS {
                guard.notification_opens.pop_front();
            }
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::Notification { notification, .. } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            let stored = StoredNotification {
                id: notification.id,
                app_id: notification.app_id,
                app_name: notification.app_name,
                title: notification.title,
                body: notification.body,
                received_at_epoch_ms: epoch_ms(),
            };
            guard.notifications.push_back(stored);
            while guard.notifications.len() > MAX_NOTIFICATIONS {
                guard.notifications.pop_front();
            }
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::PictureReceived { request_id, png, .. } => {
            let result = png.ok_or_else(|| "server picture staging file could not be read".to_string());
            finish_picture(state, request_id, result);
        }
        Output::PictureFailed { request_id, reason, .. } => {
            finish_picture(state, request_id, Err(reason));
        }
        Output::ScreenshotFailed { request_id, reason } => {
            finish_picture(state, request_id, Err(reason));
        }
        Output::ElementTree { request_id, snapshot } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.element_results.insert(request_id, Ok(snapshot));
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::ElementsFailed { request_id, reason } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.element_results.insert(request_id, Err(reason));
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::Logs { request_id, lines, truncated } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.log_results.insert(request_id, Ok((lines, truncated)));
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::LogsFailed { request_id, reason } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            guard.log_results.insert(request_id, Err(reason));
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        Output::ElementActionResult { request_id, error } => {
            let (lock, cv) = state.as_ref();
            let mut guard = lock.lock().unwrap();
            let res = match error {
                None => Ok(()),
                Some(msg) => Err(msg),
            };
            guard.element_action_results.insert(request_id, res);
            guard.last_activity_at = Instant::now();
            cv.notify_all();
        }
        _ => {}
    }
}

fn finish_picture(state: &Arc<(Mutex<SharedState>, Condvar)>, request_id: u32, result: Result<Vec<u8>, String>) {
    let (lock, cv) = state.as_ref();
    let mut guard = lock.lock().unwrap();
    if let Some(pending) = guard.pending_picture.as_mut()
        && pending.request_id == request_id
    {
        pending.result = Some(result);
        cv.notify_all();
    }
}

fn match_menu_item<'a>(
    selector: &MenuSelector,
    items: &'a [RemoteMenuItem],
) -> Option<&'a RemoteMenuItem> {
    match selector {
        MenuSelector::Element(el) => item_matching(el, items),
        MenuSelector::Title(query) => {
            let trimmed = query.trim();
            items
                .iter()
                .find(|i| !i.is_separator && i.title == trimmed)
                .or_else(|| {
                    items
                        .iter()
                        .find(|i| !i.is_separator && i.title.eq_ignore_ascii_case(trimmed))
                })
                .or_else(|| {
                    let norm_q = normalize_menu_title(trimmed);
                    items
                        .iter()
                        .find(|i| !i.is_separator && normalize_menu_title(&i.title) == norm_q)
                })
        }
    }
}

fn normalize_menu_title(title: &str) -> String {
    title
        .trim()
        .trim_end_matches('…')
        .trim_end_matches("...")
        .trim()
        .to_ascii_lowercase()
}

fn find_submenu_children<'a>(
    items: &'a [RemoteMenuItem],
    path: &[MenuPathElement],
) -> Option<&'a [RemoteMenuItem]> {
    let (head, tail) = path.split_first()?;
    let item = item_matching(head, items)?;
    let children = item.children.as_deref()?;
    if tail.is_empty() {
        Some(children)
    } else {
        find_submenu_children(children, tail)
    }
}

fn take_fatal_conn_error(
    guard: &SharedState,
    redact: impl FnOnce(&str) -> String,
) -> Option<String> {
    match &guard.conn_state {
        Some(State::Failed(msg)) => Some(format!("connection failed: {}", redact(msg))),
        Some(State::Closed) | None => Some("connection closed".into()),
        _ => None,
    }
}

fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn shell_single_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\"'\"'");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Whether a window of the list is the entire screen a system dialog is on (M-21): only that one shows the dialog; a window
/// or the entire screen of another display does not (P3-3, as `dm_client_core::session_status::status`).
fn shows_system_dialog(window_id: u32, display_id: Option<u32>, dialog_display_window_id: u32) -> bool {
    display_id.is_some() && window_id == dialog_display_window_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, width: u32, height: u32) -> IntRect {
        IntRect { x, y, width, height }
    }

    #[test]
    fn diff_shape_tells_a_caret_from_a_bar_a_blob_and_an_animation() {
        let image = [722, 708];
        assert_eq!(classify_diff_shape(rect(100, 80, 2, 18), image), DiffShape::TallNarrow);
        assert_eq!(classify_diff_shape(rect(10, 600, 300, 6), image), DiffShape::WideFlat);
        assert_eq!(classify_diff_shape(rect(10, 10, 24, 24), image), DiffShape::Compact);
        assert_eq!(classify_diff_shape(rect(0, 0, 500, 400), image), DiffShape::Large);
        // A single pixel is compact, not tall.
        assert_eq!(classify_diff_shape(rect(1, 1, 1, 1), image), DiffShape::Compact);
    }

    #[test]
    fn only_the_entire_screen_a_system_dialog_is_on_shows_it() {
        let main = WindowInfo::display_window_id(0);
        assert!(shows_system_dialog(main, Some(1), main));
        assert!(!shows_system_dialog(WindowInfo::display_window_id(1), Some(2), main), "another display");
        assert!(!shows_system_dialog(42, None, main), "a window");
    }

    #[test]
    fn union_rect_covers_both_rectangles() {
        assert_eq!(union_rect(rect(10, 10, 2, 16), rect(40, 5, 3, 20)), rect(10, 5, 33, 21));
        assert_eq!(union_rect(rect(5, 5, 4, 4), rect(6, 6, 1, 1)), rect(5, 5, 4, 4));
    }

    #[test]
    fn timeout_hint_names_the_shape_and_suggests_a_ratio_for_small_changes() {
        let hint = stable_timeout_hint(800, 22, 22, 0.0000626, rect(100, 80, 2, 18), DiffShape::TallNarrow);
        assert!(hint.contains("22 of 22"), "{hint}");
        assert!(hint.contains("2x18 px"), "{hint}");
        assert!(hint.contains("tall and narrow"), "{hint}");
        assert!(hint.contains("caret"), "{hint}");
        assert!(hint.contains("stable_ratio >= 0.0002"), "{hint}");
        // A big, busy picture gets different advice and no ratio to raise.
        let busy = stable_timeout_hint(800, 9, 10, 0.4, rect(0, 0, 500, 400), DiffShape::Large);
        assert!(busy.contains("wait longer"), "{busy}");
        assert!(!busy.contains("stable_ratio >="), "{busy}");
    }

    #[test]
    fn stability_tracker_resets_on_change_and_counts_unchanged_time() {
        let t0 = Instant::now();
        let mut tracker = StabilityTracker::default();
        // The first picture starts the clock.
        assert_eq!(tracker.observe(t0, false), Duration::ZERO);
        assert_eq!(tracker.observe(t0 + Duration::from_millis(300), false), Duration::from_millis(300));
        // A change restarts it from that picture.
        assert_eq!(tracker.observe(t0 + Duration::from_millis(400), true), Duration::ZERO);
        assert_eq!(tracker.observe(t0 + Duration::from_millis(900), false), Duration::from_millis(500));
        assert_eq!(tracker.observe(t0 + Duration::from_millis(1000), true), Duration::ZERO);
    }
    use crate::image::RgbaImage;

    #[test]
    fn screenshot_store_tracks_aliases_and_ring_eviction() {
        let mut store = ScreenshotStore::default();
        assert!(store.get("latest").is_err());

        let img = RgbaImage {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        for i in 0..(MAX_STORED_SHOTS + 3) {
            let id = store.insert("srv".into(), i as u32, img.clone());
            assert_eq!(id, format!("s{}", i + 1));
        }

        assert!(store.get("s1").is_err());
        assert!(store.get("s3").is_err());
        assert_eq!(store.get("s4").unwrap().window_id, 3);
        assert_eq!(store.get("latest").unwrap().id, format!("s{}", MAX_STORED_SHOTS + 3));
        assert_eq!(store.get("previous").unwrap().id, format!("s{}", MAX_STORED_SHOTS + 2));
    }

    #[test]
    fn active_recording_waits_for_keyframe_and_writes_annex_b() {
        let now = Instant::now();
        let mut rec = ActiveRecording::new(now);

        // Inter-frame before any keyframe is counted but skipped in Annex B output.
        rec.push_packet(
            &VideoPacket {
                stream_id: 1,
                frame_sequence: 1,
                capture_time: 1000,
                codec: VideoCodec::H264,
                is_key_frame: false,
                nal_unit_header_length: 4,
                parameter_sets: vec![],
                data: vec![0, 0, 0, 2, 0x41, 0x9A],
            },
            now,
        );
        assert_eq!(rec.frames_total, 1);
        assert_eq!(rec.frames_written, 0);
        assert!(rec.annex_b.is_empty());

        // Keyframe carrying SPS/PPS seeds Annex B stream with AUD + parameter sets + IDR.
        rec.push_packet(
            &VideoPacket {
                stream_id: 1,
                frame_sequence: 2,
                capture_time: 2000,
                codec: VideoCodec::H264,
                is_key_frame: true,
                nal_unit_header_length: 4,
                parameter_sets: vec![vec![0x67, 0x42], vec![0x68, 0xCE]],
                data: vec![0, 0, 0, 2, 0x65, 0x88],
            },
            now + Duration::from_millis(20),
        );
        // Subsequent P-frame appends after keyframe.
        rec.push_packet(
            &VideoPacket {
                stream_id: 1,
                frame_sequence: 3,
                capture_time: 3000,
                codec: VideoCodec::H264,
                is_key_frame: false,
                nal_unit_header_length: 4,
                parameter_sets: vec![],
                data: vec![0, 0, 0, 2, 0x41, 0x9A],
            },
            now + Duration::from_millis(40),
        );

        assert_eq!(rec.frames_total, 3);
        assert_eq!(rec.frames_written, 2);
        assert_eq!(rec.key_frames, 1);
        assert_eq!(rec.first_key_after_ms, Some(20));
        assert_eq!(
            rec.annex_b,
            vec![
                // AUD (H.264)
                0, 0, 0, 1, 0x09, 0xF0,
                // SPS + PPS + IDR
                0, 0, 0, 1, 0x67, 0x42,
                0, 0, 0, 1, 0x68, 0xCE,
                0, 0, 0, 1, 0x65, 0x88,
                // AUD + P
                0, 0, 0, 1, 0x09, 0xF0,
                0, 0, 0, 1, 0x41, 0x9A,
            ]
        );
    }
}
