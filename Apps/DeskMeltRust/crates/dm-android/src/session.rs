//! One connection to a DeskMelt server for the Kotlin side: wraps `dm_client_core`'s `HostConnection` and `Driver`
//! (the threads and the socket) and hands the app a `Snapshot` to draw (`Handle::query` on the driver's thread).
//!
//! S-A2 (the probe screen) needs only the connection, the lists and a stream's counters, so that is all there is for
//! now; the window events, input and the decoder follow with the spikes after it. Video is acknowledged by the driver
//! itself (`acknowledges_video`) until the decoder (S-A3) takes over that job.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use dm_client_core::connection::{
    ClientIdentity, HostConnection, Output, PictureAction, State, WindowStatus, WindowCommand, WindowEvent, WindowKey,
};
use dm_client_core::control_follow::Choice;
use dm_client_core::driver::{Driver, DriverConfig, DriverEvent, Handle};
use dm_client_core::key_recording::{AndroidCall, AndroidContext, AndroidDid, AndroidKeyAction, AndroidKeyIn, AndroidKeyPath, AndroidRecorderLine};
use dm_client_core::overlay::{Language, OverlayContent, Severity};
use dm_core::video_limit::VideoSizeLimit;
use crate::server_kind::ServerKind;
use dm_protocol::{AudioMode, InputEvent, Scale, ServerCapability, ServerPlatform, Size, StreamStarted, VideoCodec, VideoPacket};

use crate::audio::{AudioOut, AudioSummary};
use crate::menus::{MenuEntry, MenuStep, MenuStore, path_of as menu_path};
use crate::server_view::ServerData;
use crate::window_sizes::WindowSizes;
use crate::keys::{PaletteCap, StageKeys};
use crate::pad::{AndroidPad, PadKeys, PadPump, merged_values};
use crate::virtual_pad::VirtualPadPress;
use crate::cursors::{CursorBoard, CursorSprite};
use crate::dialogs::{DialogBoard, DialogInfo, Frame};
use crate::stage_share::ClosedWindow;
use crate::file_transfer::{TransferBoard, TransferItem, TransferSummary};
use crate::remote_inbox::{ClipboardPayload, PictureResult, RemoteInbox, RemoteNotificationItem, content_from_payload};
use crate::stage_input::StageInput;
use crate::stage_share::{StageShare, StreamInfo};
use crate::store::ServerLibrary;
use crate::video::{DecoderSummary, VideoSink};

/// Why a session could not be started (the thread could not be created).
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum SessionError {
    Start(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start(reason) => write!(formatter, "could not start the connection: {reason}"),
        }
    }
}

impl std::error::Error for SessionError {}

/// Called on the driver's thread when something the app shows may have changed: ask for a new `Snapshot`.
/// Do not block in it.
#[uniffi::export(with_foreign)]
pub trait SessionListener: Send + Sync {
    fn changed(&self);
    /// The server's pointer, which another client moves, is somewhere else over a window: read `remote_pointers` again. Up to
    /// 60 times a second, so it is no `changed` (nothing of the snapshot is another).
    fn pointer_moved(&self);
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting { attempt: u32 },
    Failed { reason: String },
    Closed,
}

impl From<&State> for ConnectionState {
    fn from(state: &State) -> Self {
        match state {
            State::Connecting => Self::Connecting,
            State::Connected => Self::Connected,
            State::Reconnecting { attempt } => Self::Reconnecting { attempt: *attempt },
            State::Failed(reason) => Self::Failed { reason: reason.clone() },
            State::Closed => Self::Closed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WindowSummary {
    pub window_id: u32,
    /// The ID the stage has this window under when it is open: the one it was opened with, also after a native tab took its
    /// place and the tab of before became a window of its own (then `window_id` is the tab's). Otherwise `window_id`.
    pub stage_id: u32,
    /// The ID the server has for the window this is about, whatever `window_id` is: the one to close it by there. Taken with
    /// what the user saw: looked up later, another window may have the ID.
    pub remote_id: u32,
    pub app_name: String,
    pub title: String,
    pub is_minimized: bool,
    /// The app's id on the server (a bundle id on a Mac, an AUMID or executable path on Windows); empty when unknown. A
    /// tile of the app list has the same id.
    pub app_id: String,
    /// A whole display rather than an app's window.
    pub is_display: bool,
    /// The window is open here (being viewed).
    pub is_open: bool,
    /// How many bytes of thumbnail (JPEG) there are for it now: 0 while there is none. It changes when the picture does.
    pub thumbnail_bytes: u32,
    pub frame_width: f64,
    pub frame_height: f64,
    pub button_x: Option<f64>,
    pub button_y: Option<f64>,
    pub button_background: Option<Vec<f64>>,
    /// A Windows window's close button in the video, [x, y, width, height] in the window's points: a touch on it follows
    /// the Close Button setting (`window_controls::remote_close_target`, the Mac and Windows clients' rule).
    pub close_bounds: Option<Vec<f64>>,
    /// A Mac server's child window with a close button (a settings window), which is on a stage of its own: the window it
    /// belongs to (P-child-stage). Its app is that window's, and it closes back to it.
    pub parent_window_id: Option<u32>,
    /// The server's window list has it (a card); false for a child window known only from its stream.
    pub is_listed: bool,
}

/// A child window of a Mac server with a close button, on a stage of its own (P-child-stage): its parent, and the window as
/// its stream last described it (the window list may not have it).
#[derive(Clone)]
struct StagedChild {
    parent_window_id: u32,
    window: dm_protocol::WindowInfo,
}

/// A window's transient input-blocking state, cleared when its stream is closed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WindowState {
    pub window_id: u32,
    pub message: String,
    pub can_unlock: bool,
    /// The message can be dismissed with OK (`status_action`): the server cannot send the window input (W-45).
    pub can_dismiss: bool,
    /// The message asks for the user's consent to control administrator windows and prompts (W-136): an Allow button
    /// (`set_elevated_input`), with Not Now beside it (`status_action`) when it can be dismissed.
    pub can_allow: bool,
    /// The message has an Open Entire Screen button (`status_action`): a system dialog is open on the remote Mac (M-21),
    /// or it is locked with the lock screen on its main display (M-20).
    pub can_open_display: bool,
    /// The window takes no input while the message is shown: the software keyboard goes, since it covered the message's
    /// buttons (W-136). Not while reconnecting, which is short and has no button (the iPad's `StageView.isInputStopped`).
    pub stops_input: bool,
}

/// How the server encodes by default, for the line under the server's name ("HEVC · Low latency · Retina").
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EncodingSummary {
    /// "HEVC" or "H.264".
    pub codec: String,
    pub is_low_latency: bool,
    /// The display's own pixels (Retina), not one pixel per point.
    pub is_native_scale: bool,
}

/// The platform whose key remapping rules apply to a connection's keys (A-44).
/// A hardware key being recorded (G-89): the key, the context line to write before it (when the settings changed) and the
/// calls made for it so far.
struct PendingKey {
    time: i64,
    input: AndroidKeyIn,
    context: Option<AndroidContext>,
    calls: Vec<AndroidCall>,
}

fn platform_for_keys(windows_server: &AtomicBool) -> ServerPlatform {
    if windows_server.load(Ordering::Relaxed) { ServerPlatform::Windows } else { ServerPlatform::MacOs }
}

/// What a ⌃⌥⌘ chord does on the stage (`dm_client_core::hardware_keys::StageShortcut`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StageShortcut {
    PreviousWindow,
    NextWindow,
    StopViewing,
}

impl From<dm_client_core::hardware_keys::StageShortcut> for StageShortcut {
    fn from(shortcut: dm_client_core::hardware_keys::StageShortcut) -> Self {
        use dm_client_core::hardware_keys::StageShortcut as Core;
        match shortcut {
            Core::PreviousWindow => Self::PreviousWindow,
            Core::NextWindow => Self::NextWindow,
            Core::StopViewing => Self::StopViewing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum OverlaySeverity {
    Normal,
    Warning,
    Critical,
}

/// The statistics text of a window being viewed (`overlay::OverlayContent`), for the corner of the stage.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WindowOverlay {
    pub window_id: u32,
    pub text: String,
    pub severity: OverlaySeverity,
}

/// An app the server offers to open (the tiles of the app list).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AppSummary {
    pub app_id: String,
    pub name: String,
    pub is_running: bool,
    /// A launch was asked for and the window has not come yet.
    pub is_launching: bool,
    /// How many bytes of icon (PNG) there are for it now: 0 while there is none. It changes when the icon does.
    pub icon_bytes: u32,
}

/// The size of a window being viewed, in the remote's points: what its picture's aspect ratio is (the server may not
/// give the window the size the stage asked for: a window has a smallest size).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct WindowSize {
    pub window_id: u32,
    pub width: f64,
    pub height: f64,
    /// The stage asks the server for its own size for this window (fit mode); false: the window is shown as it is (keep
    /// mode, a display, a dialog).
    pub is_fit: bool,
}

/// Where the text caret of a window being viewed is, in the window's points (the server reports it while caret tracking
/// is on): the stage keeps it above the software keyboard.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct WindowCaret {
    pub window_id: u32,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// What the server says of the stream it is sending (`ServerStats`, about once a second): whether frames are skipped because
/// the encoder or the network cannot keep up.
#[derive(Clone, Copy, Debug, Default, PartialEq, uniffi::Record)]
pub struct ServerStreamSummary {
    pub sent_frames: i64,
    /// Frames the server dropped before encoding (two were in flight, or the encoder was busy).
    pub skipped_frames: i64,
    pub captured_frames: i64,
    pub average_encode_ms: f64,
    pub max_encode_ms: f64,
    pub base_round_trip_ms: Option<f64>,
    pub queue_delay_ms: Option<f64>,
    pub pixel_width: i64,
    pub pixel_height: i64,
}

/// What the probe counted of the video of the window it opened.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct VideoSummary {
    /// The stream the server started, as text (codec and size), once it has.
    pub stream: Option<String>,
    pub frames: u64,
    pub key_frames: u64,
    pub bytes: u64,
    /// Milliseconds from the first frame to the last one.
    pub elapsed_ms: u64,
}

/// Where the server's pointer is over a window, 0…1 of its picture (outside of it on a screen beside the one that is worked on).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct RemotePointer {
    pub window_id: u32,
    pub x: f64,
    pub y: f64,
}

/// "Headless Mode" (A-76): this device works the server and shows no picture.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct ControlsState {
    /// The window or entire screen the input goes to; none until its stream is up.
    pub window_id: Option<u32>,
    /// What the user chose, as the window list has it; none while it is automatic.
    pub chosen_window: Option<u32>,
    /// The other screens of the server, four numbers each (x, y, width, height in shares of the one that is worked on): the
    /// cursor goes on to them (`VirtualCursor::set_areas`).
    pub areas: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Snapshot {
    /// While the connection is in "Headless Mode".
    pub controls: Option<ControlsState>,
    pub state: ConnectionState,
    pub server_name: String,
    /// Mac or Windows; unknown while closed.
    pub platform: ServerKind,
    /// In the order of the cards (the saved sort order).
    pub windows: Vec<WindowSummary>,
    /// In the order of the tiles (the saved sort order).
    pub apps: Vec<AppSummary>,
    /// Connected, and the server's first list of windows has not come yet.
    pub is_loading_windows: bool,
    /// The server's default encoding; known once connected.
    pub encoding: Option<EncodingSummary>,
    /// Counts every change of any window's menu: read `menu_entries` again when it changes.
    pub menu_revision: u32,
    /// Counts the windows the connection opened by itself (an app launched here came up with a window): the app shows the
    /// one in `auto_opened_window` when this changes. Windows opened by [`Session::open_window`] are not among them.
    pub auto_open_seq: u32,
    pub auto_opened_window: Option<u32>,
    /// Counts the windows the server closed (their streams ended): the app leaves the stage when it was on one of `closed_windows`.
    pub closed_seq: u32,
    /// The latest few windows the server closed, each with the window it was a child of (A-65: a window on a stage of
    /// its own goes back to its parent). Several close together (a window and its children).
    pub closed_windows: Vec<ClosedWindow>,
    /// Counts the child windows that opened on a stage of their own (P-child-stage): the app shows the latest,
    /// `staged_opened_window`, when its parent is on the stage.
    pub staged_open_seq: u32,
    pub staged_opened_window: Option<u32>,
    /// Counts the windows whose stream came back after a reconnect: a window in fit mode may have another size now, and the
    /// stage (whose size has not changed) asks for its own again when this changes (A-27).
    pub rebind_seq: u32,
    /// Count the server's clipboard changes and notifications not yet taken: `take_clipboard` / `take_notifications` when
    /// one changes (A-33).
    pub clipboard_seq: u32,
    pub notification_seq: u32,
    /// Count the answers of the server to a tap on a notification (`open_notification`) and the windows of their own the
    /// user's operation brought up on the server (G-100); `notification_opened_window` is the window to put on the stage, or
    /// none when a notification's app has none (the reason is in `last_error`). A window that is not open yet also arrives
    /// as `auto_open_seq`.
    pub notification_opened_seq: u32,
    pub notification_opened_window: Option<u32>,
    /// Counts the pictures asked for with `request_window_picture` that arrived or failed: `take_picture` when it changes.
    pub picture_seq: u32,
    /// The rows of the transfers that are drawn, for every window (`send_files`): three at most per window, under way
    /// first; a row that ended goes after a few seconds (`dm_client_core::transfer_list`).
    pub transfers: Vec<TransferItem>,
    /// The windows with more transfers than rows: "N more transfers" and what its Cancel All stops.
    pub transfer_summaries: Vec<TransferSummary>,
    /// The setting is on and the server takes files (`Send Files…` can be used), and the server can take window pictures.
    pub accepts_file_drops: bool,
    pub can_take_pictures: bool,
    /// The server offers its desktop widgets (G-102).
    pub supports_widgets: bool,
    /// Whether administrator windows of this PC are controlled (W-136); none where the PC does not allow it.
    pub controls_elevated_windows: Option<bool>,
    /// Its widgets and the chosen ones, with each picture's revision (`widget_picture`).
    pub widgets: crate::widgets::WidgetSnapshot,
    /// The dialogs of the windows being viewed, in the order they opened (the last is in front), placed relative to their
    /// parents (A-35). Each has its own surface: `attach_dialog_window`.
    pub dialogs: Vec<DialogInfo>,
    /// Counts the changes of the windows' cursor pictures (`cursor_sprite`), for the mouse's pointer (A-37).
    pub cursor_revision: u32,
    /// The statistics of the windows being viewed (shown when the setting is on).
    pub overlays: Vec<WindowOverlay>,
    pub window_statuses: Vec<WindowState>,
    /// The entire screen that shows the server's system dialog (M-21) or its lock screen (M-20): what a window's Open
    /// Entire Screen (`status_action`) puts on the stage. The app waits for this window only, so neither another window that opens by
    /// itself nor a request that failed takes the stage.
    pub status_display_window: Option<u32>,
    pub is_session_inactive: bool,
    /// The windows being viewed, with the size the server reports for each now.
    pub window_sizes: Vec<WindowSize>,
    /// The text carets of the windows being viewed that have one.
    pub carets: Vec<WindowCaret>,
    /// The server's statistics of the (first) stream being viewed.
    pub server_stream: Option<ServerStreamSummary>,
    pub app_count: u32,
    pub last_error: Option<String>,
    /// `server clock - client clock` in milliseconds, after the first pong.
    pub clock_offset_ms: Option<f64>,
    pub video: VideoSummary,
    pub decoder: DecoderSummary,
    pub audio: AudioSummary,
    /// The server's screen is locked: input does not reach its apps (`unlock` with the password).
    pub is_screen_locked: bool,
    /// The server reproduces a game controller with a virtual one (`ServerCapability::VirtualGamepad`): the Windows
    /// server does, a Mac server does not.
    pub has_virtual_gamepad: bool,
    /// The server can unlock its screen for the client (`ServerCapability::ScreenUnlock`).
    pub can_unlock: bool,
}

#[derive(Default)]
struct VideoCounters {
    stream: Option<String>,
    frames: u64,
    key_frames: u64,
    bytes: u64,
    first_frame_at: Option<Instant>,
    last_frame_at: Option<Instant>,
}

impl VideoCounters {
    fn count(&mut self, packet: &VideoPacket) {
        let now = Instant::now();
        self.first_frame_at.get_or_insert(now);
        self.last_frame_at = Some(now);
        self.frames += 1;
        self.key_frames += u64::from(packet.is_key_frame);
        self.bytes += packet.data.len() as u64;
    }

    fn summary(&self) -> VideoSummary {
        let elapsed = match (self.first_frame_at, self.last_frame_at) {
            (Some(first), Some(last)) => last.duration_since(first).as_millis() as u64,
            _ => 0,
        };
        VideoSummary {
            stream: self.stream.clone(),
            frames: self.frames,
            key_frames: self.key_frames,
            bytes: self.bytes,
            elapsed_ms: elapsed,
        }
    }
}

/// What a connection needs to start. `display_scale` is the device's density (streams are never captured above it);
/// `supports_hevc` says whether the device decodes HEVC.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SessionConfig {
    pub host: String,
    pub port: u16,
    pub pairing_code: String,
    pub device_name: String,
    pub display_scale: f64,
    /// The device's UI languages, most preferred first (`LocaleList.getDefault()`, language tags such as `ja-JP`): the
    /// sentences the session makes (window messages, statistics, errors) are in the first one there is a catalog for.
    pub preferred_languages: Vec<String>,
    pub supports_hevc: bool,
    /// The largest picture, in pixels, that the device's video decoders take (A-40, from `MediaCodecInfo.VideoCapabilities`);
    /// both are needed. The servers fit every stream's video into it (G-59), and so does the guess the decoder is
    /// configured with. None: the decoder's limit is not known.
    pub max_video_width: Option<i32>,
    pub max_video_height: Option<i32>,
    /// Play the server's sound: `Off` is asked of the server when false. `plays_entire_computer` asks for all of its
    /// sound, not only the apps that are being viewed.
    pub plays_audio: bool,
    pub plays_entire_computer: bool,
    /// The app's private files folder: the windows' and apps' history and the app icons are kept in it (A-13).
    pub data_directory: String,
}

/// The Mac virtual key code of V (`kVK_ANSI_V`).
const MAC_KEY_V: u16 = 0x09;

/// How long ⌘V waits after the clipboard was sent (the server sets its pasteboard on its main thread).
const PASTE_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// Tells the servers what changed in how much each open window is used (`setStreamActivity`).
fn send_activities(stage: &StageShare, keys: &Mutex<HashMap<u32, WindowKey>>, handle: &Handle) {
    let open: Vec<(u32, WindowKey)> = keys.lock().map(|keys| keys.iter().map(|(&id, &key)| (id, key)).collect()).unwrap_or_default();
    let ids: Vec<u32> = open.iter().map(|&(id, _)| id).collect();
    for (window_id, activity) in stage.activity_changes(&ids) {
        if let Some(&(_, key)) = open.iter().find(|&&(id, _)| id == window_id) {
            handle.call(move |connection| connection.window_event(key, WindowEvent::Activity(activity)));
        }
    }
}

/// The stream on the stage changed: the decoder shows it, and the counters and the statistics are about it from now on.
fn put_on_stage(stage: &StageShare, sink: &VideoSink, counters: &Mutex<VideoCounters>, stream_id: u32) {
    let info = stage.put_on_stage(stream_id);
    sink.show_stream(stream_id);
    if let Ok(mut counters) = counters.lock() {
        *counters = VideoCounters::default();
        counters.stream = info.map(|info| info.label);
    }
}

/// A window's stream started (the window was opened, or came back after a reconnect): the decoder keeps it ready, and it
/// goes on the stage when its window is the one the app shows.
fn begin_stream(
    started: &StreamStarted, display_scale: f64, max_video_size: Option<VideoSizeLimit>, stage: &StageShare, sink: &VideoSink,
    counters: &Mutex<VideoCounters>,
) {
    let size = started.window.frame.size;
    // Pixels to start the codec with: the server captures at the display's pixels (2x here) or at 1x.
    let pixels_per_point = if started.encoding.scale == Scale::OneX { 1.0 } else { display_scale.max(1.0) };
    // With the decoder's limit the guess is fitted into it the way the server fits the video (G-59), so it is never
    // above what the decoder takes, and it is the stream's size itself when the limit is what decides it.
    let pixels = match max_video_size {
        Some(limit) => limit.picture_size(pixels_per_point, size.width, size.height),
        None => ((size.width * pixels_per_point).round() as i64, (size.height * pixels_per_point).round() as i64),
    };
    stage.note_stream(
        started.stream_id,
        StreamInfo { label: format!("{:?} {:.0}x{:.0} pt", started.encoding.codec, size.width, size.height), pixels },
    );
    sink.stream_started(started.stream_id, pixels.0 as i32, pixels.1 as i32);
    if stage.shown_window() == Some(started.window.window_id) {
        put_on_stage(stage, sink, counters, started.stream_id);
    }
}

/// A dialog's stream started (it opened, or came back after a reconnect): its own decoder keeps it ready and shows it, with
/// the size the codec starts with worked out as for any window.
fn begin_dialog_stream(started: &StreamStarted, display_scale: f64, max_video_size: Option<VideoSizeLimit>, stage: &StageShare, sink: &VideoSink) {
    let size = started.window.frame.size;
    let pixels_per_point = if started.encoding.scale == Scale::OneX { 1.0 } else { display_scale.max(1.0) };
    let pixels = match max_video_size {
        Some(limit) => limit.picture_size(pixels_per_point, size.width, size.height),
        None => ((size.width * pixels_per_point).round() as i64, (size.height * pixels_per_point).round() as i64),
    };
    // Described for the developer log; the statistics and the counters stay about the stage's stream.
    stage.note_stream(started.stream_id, StreamInfo { label: format!("dialog {:?} {:.0}x{:.0} pt", started.encoding.codec, size.width, size.height), pixels });
    sink.stream_started(started.stream_id, pixels.0 as i32, pixels.1 as i32);
    sink.show_stream(started.stream_id);
}

fn frame_of(frame: &dm_protocol::Rect) -> Frame {
    Frame { x: frame.origin.x, y: frame.origin.y, width: frame.size.width, height: frame.size.height }
}

#[derive(uniffi::Object)]
pub struct Session {
    handle: Handle,
    driver: Mutex<Option<Driver>>,
    counters: Arc<Mutex<VideoCounters>>,
    sink: Arc<VideoSink>,
    audio: Arc<AudioOut>,
    /// The connection's key for each window being viewed, by the server's window id.
    window_keys: Arc<Mutex<HashMap<u32, WindowKey>>>,
    /// The stream of each window being viewed, for the game controller's packets.
    window_streams: Arc<Mutex<HashMap<u32, u32>>>,
    /// The windows a native tab took the place of: the server's ID now → the ID the stage has the window under.
    renamed: Arc<Mutex<HashMap<u32, u32>>>,
    pad: Arc<PadPump>,
    /// The controller as keys, for a server without a virtual controller (A-08).
    pad_keys: Arc<Mutex<PadKeys>>,
    /// Where the pointer last was in each window (normalized): the controller's clicks and wheel notches act there.
    pointers: Arc<Mutex<HashMap<u32, dm_protocol::NormalizedPoint>>>,
    /// The size of each window being viewed (points), by the server's window id.
    window_sizes: Arc<Mutex<WindowSizes>>,
    /// The hardware keyboard and the key palette (A-11).
    keys: Mutex<StageKeys>,
    /// The server is a Windows one (its hello said so): the key remapping rules of Windows servers apply (A-44).
    windows_server: Arc<AtomicBool>,
    /// The presets, profiles and what each app uses (shared with every connection).
    palette: Arc<crate::palette_store::PaletteStore>,
    /// The text caret of each window being viewed, by the server's window id.
    carets: Arc<Mutex<HashMap<u32, WindowCaret>>>,
    /// Windows opened from now on are kept at their own size (keep mode) rather than fitted to the stage.
    keeps_size_by_default: Arc<AtomicBool>,
    /// What is kept for this server between connections: the order things were opened in, and the icons.
    data: Arc<Mutex<ServerData>>,
    /// The saved choices, for the sort orders.
    settings_store: Option<Arc<crate::settings::SettingsStore>>,
    /// The keyboard type the connection was last given: the hello's, then what the keys said (protocol 26). The connection is
    /// asked to tell the server only when the layout of the keyboard in use changes.
    noted_keyboard_type: Mutex<Option<u32>>,
    /// The hardware key being recorded for the replay tests (G-89, `key_recorder`): from `record_key_begin` to `record_key_end`.
    key_record: Mutex<Option<PendingKey>>,
    /// The recording (`key_recorder::recording`) and the context its last context line gave.
    recorded_context: Mutex<Option<(u64, AndroidContext)>>,
    /// The remote apps' menu bars (A-14), by the server's window id.
    menus: Arc<Mutex<MenuStore>>,
    /// The statistics text of each window being viewed.
    overlays: Arc<Mutex<HashMap<u32, (String, OverlaySeverity)>>>,
    /// Windows [`Session::open_window`] asked for: their `OpenWindow` is not an automatic one.
    language: Language,
    statuses: Arc<Mutex<HashMap<u32, WindowStatus>>>,
    requested_opens: Arc<Mutex<HashSet<u32>>>,
    /// (count, the latest) of the windows the connection opened by itself.
    auto_opened: Arc<Mutex<(u32, Option<u32>)>>,
    /// Counts the windows that got their stream back after a reconnect (`Snapshot::rebind_seq`).
    rebind_seq: Arc<AtomicU32>,
    /// The server's clipboard and notifications, until the app takes them (A-33).
    inbox: Arc<Mutex<RemoteInbox>>,
    /// The reports of the files being sent, per window (A-34).
    transfers: Arc<Mutex<TransferBoard>>,
    /// The dialogs over the windows being viewed, each with its own decoder (A-35).
    dialogs: Arc<Mutex<DialogBoard>>,
    /// The child windows on a stage of their own, by window id (P-child-stage).
    staged: Arc<Mutex<HashMap<u32, StagedChild>>>,
    /// (count, the latest) of the child windows that opened on a stage of their own.
    staged_opened: Arc<Mutex<(u32, Option<u32>)>>,
    /// The pointer picture of each window being viewed (A-37).
    cursors: Arc<Mutex<CursorBoard>>,
    /// Where the server's pointer is over the windows being viewed, while another client moves it (G-118).
    remote_pointers: Arc<Mutex<HashMap<u32, dm_protocol::NormalizedPoint>>>,
    /// Which window and stream are on the stage, and what the server closed last.
    stage: Arc<StageShare>,
    /// Drops everything kept of a window (the stream, size, caret, menu, statistics): it is no longer open here.
    forget_window: Arc<dyn Fn(u32) + Send + Sync>,
    /// The app's private files folder and this server's `host:port`: where its chosen widgets are kept (`widgets.json`).
    widget_store: (String, String),
}

/// The focus is this window's alone (`Session::focus_window`).
fn give_focus(connection: &mut dm_client_core::connection::HostConnection, keys: &HashMap<u32, WindowKey>, focused: WindowKey) {
    for &key in keys.values().filter(|&&key| key != focused) {
        connection.window_event(key, WindowEvent::Unfocused);
    }
    connection.window_event(focused, WindowEvent::Focused);
}

/// The window the stage has under `opened` is the server's `current` now (the same ID: no native tab took its place).
fn note_renamed(renamed: &Mutex<HashMap<u32, u32>>, opened: u32, current: u32) {
    if let Ok(mut renamed) = renamed.lock() {
        renamed.retain(|_, stage| *stage != opened);
        if current != opened {
            renamed.insert(current, opened);
        }
    }
}

/// The ID the stage has the server's window `window_id` under (`WindowSummary::stage_id`).
fn stage_id(streams: &Mutex<HashMap<u32, u32>>, renamed: &Mutex<HashMap<u32, u32>>, window_id: u32) -> u32 {
    if streams.lock().is_ok_and(|streams| streams.contains_key(&window_id)) {
        return window_id;
    }
    renamed.lock().ok().and_then(|renamed| renamed.get(&window_id).copied()).unwrap_or(window_id)
}

/// Applies `change` to the latest chosen widget keys of the session's connection and keeps the result (`widgets.json`).
fn change_widget_keys(session: &Session, change: impl FnOnce(&HostConnection) -> Vec<String> + Send + 'static) {
    if let Some(keys) = session.handle.query(move |connection| change(connection)) {
        session.set_widget_keys(keys);
    }
}

#[uniffi::export]
impl Session {
    /// Starts connecting at once.
    #[uniffi::constructor]
    pub fn new(
        config: SessionConfig,
        listener: Arc<dyn SessionListener>,
        library: Option<Arc<ServerLibrary>>,
        settings_store: Option<Arc<crate::settings::SettingsStore>>,
    ) -> Result<Arc<Self>, SessionError> {
        let SessionConfig {
            host,
            port,
            pairing_code,
            device_name,
            display_scale,
            preferred_languages,
            supports_hevc,
            max_video_width,
            max_video_height,
            plays_audio,
            plays_entire_computer,
            data_directory,
        } = config;
        crate::init_logging();
        let language = Language::choosing(&preferred_languages);
        let max_video_size = VideoSizeLimit::new(max_video_width.map(i64::from), max_video_height.map(i64::from));
        // What the server sends here (a window picture) is staged under the app's files folder; what an earlier run left goes.
        // A folder per server: two connections share the app's files folder, and one must not delete what the other receives.
        let server_folder: String = format!("{host}-{port}").chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        let incoming_root = std::path::PathBuf::from(&data_directory).join("incoming").join(server_folder);
        let _ = std::fs::remove_dir_all(&incoming_root);
        let identity = ClientIdentity {
            app_version: env!("CARGO_PKG_VERSION").into(),
            device_name,
            keyboard_type: settings_store.as_ref().and_then(|store| store.keyboard_type()),
            accepts_video_canvas: false,
            max_video_size,
            draws_remote_pointer: true,
            main_display_scale: display_scale,
            language,
            plays_audio: true,
            supports_hevc,
            incoming_root: Some(incoming_root),
            free_bytes: None,
            opens_windows_from_input: true,
        };
        let initial_keyboard_type = identity.keyboard_type;
        // The saved choices (A-12); what the caller asks for in `config` (a debug launch's `audio=…`) wins for this connection.
        let mut settings = settings_store.as_ref().map(|store| store.client_settings()).unwrap_or_default();
        settings.audio_mode = if !plays_audio {
            AudioMode::Off
        } else if plays_entire_computer {
            AudioMode::EntireMac
        } else {
            AudioMode::ViewedApps
        };
        let mut connection = HostConnection::new(&host, port, &pairing_code, identity, settings);
        // A notification of an app whose icon is not known yet waits a moment for it (W-77, as on Windows).
        connection.wait_for_notification_icons();
        // The icons kept from earlier connections show at once, and the thumbnails are asked for in the order last opened.
        let data = Arc::new(Mutex::new(ServerData::new(&data_directory, &format!("{host}:{port}"))));
        if let Ok(mut data) = data.lock() {
            connection.seed_app_icons(data.kept_icons());
            connection.set_window_history(data.window_history());
        }
        let widget_store = (data_directory.clone(), format!("{host}:{port}"));
        connection.set_widget_keys(crate::widgets::load(&crate::widgets::store_path(&widget_store.0)).keys(&widget_store.1));
        let event_data = Arc::clone(&data);
        let menus: Arc<Mutex<MenuStore>> = Arc::default();
        let event_menus = Arc::clone(&menus);
        let windows_server: Arc<AtomicBool> = Arc::default();
        let event_windows_server = Arc::clone(&windows_server);
        let overlays: Arc<Mutex<HashMap<u32, (String, OverlaySeverity)>>> = Arc::default();
        let statuses: Arc<Mutex<HashMap<u32, WindowStatus>>> = Arc::default();
        let event_statuses = Arc::clone(&statuses);
        let requested_opens: Arc<Mutex<HashSet<u32>>> = Arc::default();
        let event_requested = Arc::clone(&requested_opens);
        let auto_opened: Arc<Mutex<(u32, Option<u32>)>> = Arc::default();
        let event_auto_opened = Arc::clone(&auto_opened);
        let rebind_seq: Arc<AtomicU32> = Arc::default();
        let event_rebind = Arc::clone(&rebind_seq);
        let inbox: Arc<Mutex<RemoteInbox>> = Arc::default();
        let event_inbox = Arc::clone(&inbox);
        let transfers: Arc<Mutex<TransferBoard>> = Arc::default();
        let event_transfers = Arc::clone(&transfers);
        let dialogs: Arc<Mutex<DialogBoard>> = Arc::default();
        let event_dialogs = Arc::clone(&dialogs);
        let staged: Arc<Mutex<HashMap<u32, StagedChild>>> = Arc::default();
        let event_staged = Arc::clone(&staged);
        let staged_opened: Arc<Mutex<(u32, Option<u32>)>> = Arc::default();
        let event_staged_opened = Arc::clone(&staged_opened);
        let cursors: Arc<Mutex<CursorBoard>> = Arc::default();
        let event_cursors = Arc::clone(&cursors);
        let event_overlays = Arc::clone(&overlays);
        let counters = Arc::new(Mutex::new(VideoCounters::default()));
        let event_counters = Arc::clone(&counters);
        // The decoder acknowledges frames through the driver's handle, which exists once the driver has started.
        let handle_cell = Arc::new(OnceLock::new());
        let pad_handle: Arc<OnceLock<Handle>> = Arc::clone(&handle_cell);
        let stats_handle: Arc<OnceLock<Handle>> = Arc::clone(&handle_cell);
        let dialog_handle: Arc<OnceLock<Handle>> = Arc::clone(&handle_cell);
        let stage: Arc<StageShare> = Arc::default();
        let event_stage = Arc::clone(&stage);
        let pad = Arc::new(PadPump::new(move |packet| {
            if let Some(handle) = pad_handle.get() {
                handle.send_gamepad(packet);
            }
        }));
        let event_pad = Arc::clone(&pad);
        let sink = VideoSink::new(Arc::clone(&handle_cell));
        let event_sink = Arc::clone(&sink);
        let audio = Arc::new(AudioOut::new());
        let event_audio = Arc::clone(&audio);
        let window_keys: Arc<Mutex<HashMap<u32, WindowKey>>> = Arc::default();
        let event_keys = Arc::clone(&window_keys);
        let window_streams: Arc<Mutex<HashMap<u32, u32>>> = Arc::default();
        let event_streams = Arc::clone(&window_streams);
        let renamed: Arc<Mutex<HashMap<u32, u32>>> = Arc::default();
        let event_renamed = Arc::clone(&renamed);
        let window_sizes: Arc<Mutex<WindowSizes>> = Arc::default();
        let event_sizes = Arc::clone(&window_sizes);
        let remap = settings_store.as_ref().map(|store| store.key_remap()).unwrap_or_else(|| Arc::new(crate::key_remap_store::KeyRemapStore::in_memory()));
        let palette = settings_store.as_ref().map(|store| store.palette()).unwrap_or_else(|| Arc::new(crate::palette_store::PaletteStore::in_memory()));
        let carets: Arc<Mutex<HashMap<u32, WindowCaret>>> = Arc::default();
        let event_carets = Arc::clone(&carets);
        let caret_keys = Arc::clone(&window_keys);
        let keeps_size_by_default: Arc<AtomicBool> = Arc::default();
        let event_keeps = Arc::clone(&keeps_size_by_default);
        let pointers: Arc<Mutex<HashMap<u32, dm_protocol::NormalizedPoint>>> = Arc::default();
        let event_pointers = Arc::clone(&pointers);
        let remote_pointers: Arc<Mutex<HashMap<u32, dm_protocol::NormalizedPoint>>> = Arc::default();
        let event_remote_pointers = Arc::clone(&remote_pointers);
        let forget_window: Arc<dyn Fn(u32) + Send + Sync> = {
            let window_remote_pointers = Arc::clone(&remote_pointers);
            let requested = Arc::clone(&requested_opens);
            let statuses = Arc::clone(&statuses);
            let keys = Arc::clone(&window_keys);
            let streams = Arc::clone(&window_streams);
            let renamed = Arc::clone(&renamed);
            let sizes = Arc::clone(&window_sizes);
            let window_carets = Arc::clone(&carets);
            let window_menus = Arc::clone(&menus);
            let window_overlays = Arc::clone(&overlays);
            let window_transfers = Arc::clone(&transfers);
            let window_dialogs = Arc::clone(&dialogs);
            let window_staged = Arc::clone(&staged);
            let window_cursors = Arc::clone(&cursors);
            let window_pointers = Arc::clone(&pointers);
            let stage = Arc::clone(&stage);
            let sink = Arc::clone(&sink);
            Arc::new(move |window_id: u32| {
                if let Ok(mut statuses) = statuses.lock() { statuses.remove(&window_id); }
                if let Ok(mut requested) = requested.lock() {
                    requested.remove(&window_id);
                }
                if let Ok(mut keys) = keys.lock() {
                    keys.remove(&window_id);
                }
                let stream_id = streams.lock().ok().and_then(|mut streams| streams.remove(&window_id));
                note_renamed(&renamed, window_id, window_id);
                if let Ok(mut sizes) = sizes.lock() {
                    sizes.remove(window_id);
                }
                if let Ok(mut carets) = window_carets.lock() {
                    carets.remove(&window_id);
                }
                // Nothing of the window's menu or statistics is shown after it: a window opened again reads them anew.
                if let Ok(mut menus) = window_menus.lock() {
                    menus.forget(window_id);
                }
                if let Ok(mut overlays) = window_overlays.lock() {
                    overlays.remove(&window_id);
                }
                if let Ok(mut transfers) = window_transfers.lock() {
                    transfers.forget_window(window_id);
                }
                if let Ok(mut cursors) = window_cursors.lock() {
                    cursors.forget(window_id);
                }
                if let Ok(mut pointers) = window_pointers.lock() {
                    pointers.remove(&window_id);
                }
                if let Ok(mut pointers) = window_remote_pointers.lock() {
                    pointers.remove(&window_id);
                }
                // A window on a stage of its own went: the dialogs drawn over it are drawn over its parent.
                let staged_parent = window_staged.lock().ok().and_then(|mut staged| staged.remove(&window_id)).map(|child| child.parent_window_id);
                if let Some(parent) = staged_parent {
                    stage.move_dialogs(window_id, parent);
                    if let Ok(mut dialogs) = window_dialogs.lock() {
                        dialogs.move_dialogs(window_id, parent);
                    }
                }
                stage.forget_window(window_id, stream_id);
                // A dialog has a decoder of its own: it lets go of its surface (waiting for that) and ends off this thread.
                let dialog_sink = window_dialogs.lock().ok().and_then(|mut dialogs| dialogs.forget(window_id));
                if let Some(dialog_sink) = dialog_sink {
                    std::thread::spawn(move || {
                        dialog_sink.detach_window();
                        dialog_sink.stop();
                    });
                } else if let Some(stream_id) = stream_id {
                    sink.stream_ended(stream_id);
                }
            })
        };
        let event_forget = Arc::clone(&forget_window);
        let driver = Driver::start(connection, DriverConfig::default(), move |event| {
            match event {
                DriverEvent::Video(packet) => {
                    // Every stream's traffic, for the developer log: a background window sends far fewer frames.
                    let traffic = event_stage.traffic.lock().ok().and_then(|mut log| log.record(packet.stream_id, packet.data.len(), Instant::now()));
                    if let Some(report) = traffic {
                        let shown = event_stage.shown_stream();
                        let line: Vec<String> = report
                            .iter()
                            .map(|t| format!("#{}{} {:.1} fps {:.2} Mbps", t.stream_id, if t.stream_id == shown { "*" } else { "" }, t.frames_per_second, t.megabits_per_second))
                            .collect();
                        log::info!("traffic: {}", line.join(" | "));
                    }
                    // The counters and the statistics are about the stream on the stage; the others are only passed on.
                    if packet.stream_id == event_stage.shown_stream() {
                        if let Ok(mut counters) = event_counters.lock() {
                            counters.count(&packet);
                        }
                        // The summary line of the statistics overlay: a second of video at a time.
                        let measured = event_stage.meter.lock().ok().and_then(|mut meter| {
                            meter.record(packet.stream_id, packet.data.len(), packet.capture_time, dm_client_core::clock::now(), Instant::now())
                        });
                        if let (Some((stream_id, stats)), Some(handle)) = (measured, stats_handle.get()) {
                            handle.call(move |connection| connection.video_stats(stream_id, stats));
                        }
                    }
                    // A dialog's video goes to its own decoder.
                    let dialog_sink = event_dialogs.lock().ok().and_then(|dialogs| dialogs.sink_for_stream(packet.stream_id));
                    match dialog_sink {
                        Some(dialog_sink) => dialog_sink.packet(packet),
                        None => event_sink.packet(packet),
                    }
                }
                DriverEvent::Output(Output::OpenWindow(open)) => {
                    if let Ok(mut statuses) = event_statuses.lock() {
                        if let Some(status) = open.status { statuses.insert(open.started.window.window_id, status); } else { statuses.remove(&open.started.window.window_id); }
                    }
                    if let Ok(mut data) = event_data.lock() {
                        data.opened(open.started.window.window_id, open.started.window.bundle_id.as_deref());
                    }
                    let size = open.started.window.frame.size;
                    // A window nobody here asked for (an app launched from the list opened one): the app is told to show it.
                    let was_requested = event_requested.lock().is_ok_and(|mut requested| requested.remove(&open.started.window.window_id));
                    if !was_requested
                        && open.started.parent_stream_id.is_none()
                        && let Ok(mut auto) = event_auto_opened.lock()
                    {
                        *auto = (auto.0.wrapping_add(1), Some(open.started.window.window_id));
                    }
                    if let Ok(mut keys) = event_keys.lock() {
                        keys.insert(open.started.window.window_id, open.key);
                    }
                    if let Ok(mut streams) = event_streams.lock() {
                        streams.insert(open.started.window.window_id, open.started.stream_id);
                    }
                    if let Ok(mut sizes) = event_sizes.lock() {
                        // A display or a dialog is shown as it is.
                        let can_resize = open.started.window.display_id.is_none() && open.started.parent_stream_id.is_none();
                        sizes.opened(open.started.window.window_id, size, can_resize, event_keeps.load(Ordering::Relaxed));
                        sizes.set_close_bounds(open.started.window.window_id, open.started.window.close_button_bounds.as_deref().copied());
                    }
                    let window_id = open.started.window.window_id;
                    if let (Some(cursor), Ok(mut cursors)) = (open.cursor.clone(), event_cursors.lock()) {
                        cursors.set(window_id, cursor);
                    }
                    if let Ok(mut dialogs) = event_dialogs.lock() {
                        dialogs.note_frame(window_id, frame_of(&open.started.window.frame));
                    }
                    let parent_window_id = open.started.parent_stream_id.and_then(|parent_stream| {
                        event_streams.lock().ok().and_then(|streams| streams.iter().find(|&(_, &stream)| stream == parent_stream).map(|(&id, _)| id))
                    });
                    let window = &open.started.window;
                    match (open.started.parent_stream_id, parent_window_id) {
                        // A Mac server's child window with a close button (a settings window): a stage of its own, which
                        // the app shows when its parent is on the stage (P-child-stage). The server's sharing indicator
                        // covers its buttons, and the button drawn over a dialog came under the pointer.
                        (Some(_), Some(parent_window_id))
                            if dm_client_core::child_stage::is_staged(true, window.display_id.is_some(), window.close_button_origin) =>
                        {
                            event_stage.set_server_parent(window_id, parent_window_id);
                            if let Ok(mut staged) = event_staged.lock() {
                                staged.insert(window_id, StagedChild { parent_window_id, window: window.clone() });
                            }
                            begin_stream(&open.started, display_scale, max_video_size, &event_stage, &event_sink, &event_counters);
                            if let Ok(mut opened) = event_staged_opened.lock() {
                                *opened = (opened.0.wrapping_add(1), Some(window_id));
                            }
                        }
                        // A dialog: its own decoder, shown at once over its parent, or over the parent's child on a stage of
                        // its own when that is shown (a menu of a settings window: the server has no child of a child), and
                        // as active as the window it is over.
                        (Some(_), Some(parent_window_id)) => {
                            let shown = event_stage.shown_window();
                            let is_family = |shown: u32| {
                                shown == parent_window_id
                                    || event_staged.lock().is_ok_and(|staged| staged.get(&shown).is_some_and(|child| child.parent_window_id == parent_window_id))
                            };
                            let host = shown.filter(|&shown| is_family(shown)).unwrap_or(parent_window_id);
                            let dialog_sink = VideoSink::new(Arc::clone(&dialog_handle));
                            begin_dialog_stream(&open.started, display_scale, max_video_size, &event_stage, &dialog_sink);
                            event_stage.set_parent(window_id, host);
                            event_stage.set_server_parent(window_id, parent_window_id);
                            if let Ok(mut dialogs) = event_dialogs.lock() {
                                dialogs.opened(window_id, host, open.started.stream_id, dialog_sink);
                            }
                        }
                        _ => begin_stream(&open.started, display_scale, max_video_size, &event_stage, &event_sink, &event_counters),
                    }
                    if let Some(handle) = stats_handle.get() {
                        send_activities(&event_stage, &event_keys, handle);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::ApplyChange(change) }) => {
                    // A native tab that took the window's place has another ID: here it stays the window that was opened.
                    let window_id = caret_keys
                        .lock()
                        .ok()
                        .and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id))
                        .unwrap_or(change.window.window_id);
                    note_renamed(&event_renamed, window_id, change.window.window_id);
                    if let Ok(mut dialogs) = event_dialogs.lock() {
                        dialogs.note_frame(window_id, frame_of(&change.window.frame));
                    }
                    if let Ok(mut staged) = event_staged.lock()
                        && let Some(child) = staged.get_mut(&window_id)
                    {
                        child.window = change.window.clone();
                    }
                    // The window was resized (by the stage's request or by the user at the remote).
                    if let Ok(mut sizes) = event_sizes.lock() {
                        sizes.changed(window_id, change.window.frame.size, Instant::now());
                        sizes.set_close_bounds(window_id, change.window.close_button_bounds.as_deref().copied());
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { command: WindowCommand::Rebind(started), .. }) => {
                    // The window's stream came back after a reconnect: what was asked of the old one is forgotten, and the
                    // window goes on with the new stream (on the stage if it was on it).
                    note_renamed(&event_renamed, started.window.window_id, started.window.window_id);
                    if let Ok(mut sizes) = event_sizes.lock() {
                        sizes.reconnected(started.window.window_id, started.window.frame.size, Instant::now());
                        sizes.set_close_bounds(started.window.window_id, started.window.close_button_bounds.as_deref().copied());
                    }
                    let old = event_streams.lock().ok().and_then(|mut streams| streams.insert(started.window.window_id, started.stream_id));
                    let dialog_sink = event_dialogs.lock().ok().and_then(|dialogs| dialogs.sink_for_window(started.window.window_id));
                    if let Ok(mut dialogs) = event_dialogs.lock() {
                        dialogs.note_frame(started.window.window_id, frame_of(&started.window.frame));
                    }
                    if let Ok(mut staged) = event_staged.lock()
                        && let Some(child) = staged.get_mut(&started.window.window_id)
                    {
                        child.window = started.window.clone();
                    }
                    if let Some(old) = old.filter(|&old| old != started.stream_id) {
                        event_stage.forget_stream(old);
                        match &dialog_sink {
                            Some(dialog_sink) => dialog_sink.stream_ended(old),
                            None => event_sink.stream_ended(old),
                        }
                    }
                    match dialog_sink {
                        Some(dialog_sink) => {
                            begin_dialog_stream(&started, display_scale, max_video_size, &event_stage, &dialog_sink);
                            if let Ok(mut dialogs) = event_dialogs.lock() {
                                dialogs.rebound(started.window.window_id, started.stream_id);
                            }
                        }
                        None => begin_stream(&started, display_scale, max_video_size, &event_stage, &event_sink, &event_counters),
                    }
                    event_rebind.fetch_add(1, Ordering::Relaxed);
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::Close }) => {
                    // The server ended the stream (its window closed there). A window this device stopped viewing is
                    // already forgotten and is not found.
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let Some(window_id) = window_id {
                        // Read before it is forgotten: a window on a stage of its own goes back to its parent.
                        let parent = event_stage.server_parent(window_id);
                        event_forget(window_id);
                        event_stage.note_closed(window_id, parent);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::Present }) => {
                    // A window that is open already was asked for again (the entire screen of a system dialog, M-21): the
                    // app puts it on the stage as it does a window that opened by itself. Nothing else tells it.
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut auto)) = (window_id, event_auto_opened.lock()) {
                        *auto = (auto.0.wrapping_add(1), Some(window_id));
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::ShowStatus { status, .. } }) => {
                    let id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(id), Ok(mut statuses)) = (id, event_statuses.lock()) {
                        if let Some(status) = status { statuses.insert(id, status); } else { statuses.remove(&id); }
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::ShowCaret { rect, .. } }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut carets)) = (window_id, event_carets.lock()) {
                        match rect {
                            Some(rect) => {
                                carets.insert(window_id, WindowCaret {
                                    window_id,
                                    left: rect.origin.x,
                                    top: rect.origin.y,
                                    width: rect.size.width,
                                    height: rect.size.height,
                                });
                            }
                            None => {
                                carets.remove(&window_id);
                            }
                        }
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::SetMenus(items) }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut menus)) = (window_id, event_menus.lock()) {
                        menus.set(window_id, items);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::UpdateMenu { path, items } }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut menus)) = (window_id, event_menus.lock()) {
                        menus.update(window_id, &path, items);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::ShowOverlay(content) }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut overlays)) = (window_id, event_overlays.lock()) {
                        overlays.insert(window_id, format_overlay(&content));
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::WindowHistorySession(instance)) => {
                    if let Ok(mut data) = event_data.lock() {
                        data.begin_history(instance);
                    }
                }
                DriverEvent::Output(Output::WindowPresented { window_id, process_id, .. }) => {
                    if let Ok(mut data) = event_data.lock() {
                        data.presented(window_id, process_id);
                    }
                }
                DriverEvent::Output(Output::AppIconChanged { bundle_id, png, modified_at, .. }) => {
                    if let Ok(mut data) = event_data.lock() {
                        data.icon_changed(&bundle_id, png.as_deref(), modified_at);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::RecordServer(server)) => {
                    if let Ok(mut menus) = event_menus.lock() {
                        menus.set_windows_server(server.server_platform == ServerPlatform::Windows);
                    }
                    event_windows_server.store(server.server_platform == ServerPlatform::Windows, Ordering::Relaxed);
                    // The hello succeeded: the server and its code are kept.
                    if let Some(library) = &library {
                        library.record(&server);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::SetCursor(image) }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    if let (Some(window_id), Ok(mut cursors)) = (window_id, event_cursors.lock()) {
                        cursors.set(window_id, image);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::SetRemotePointer(position) }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    let Some(window_id) = window_id else { return };
                    if let Ok(mut pointers) = event_remote_pointers.lock() {
                        match position {
                            Some(position) => pointers.insert(window_id, position),
                            None => pointers.remove(&window_id),
                        };
                    }
                    // With the controls only the device's cursor goes on from there, and so do a controller's clicks.
                    if let Some(position) = position.filter(|_| event_stage.is_controls_only())
                        && let Ok(mut pointers) = event_pointers.lock()
                    {
                        pointers.insert(window_id, position);
                    }
                    listener.pointer_moved();
                }
                DriverEvent::Output(Output::Window { key, command: WindowCommand::ShowTransfer(update) }) => {
                    let window_id = caret_keys.lock().ok().and_then(|keys| keys.iter().find(|&(_, &k)| k == key).map(|(&id, _)| id));
                    let is_final = update.is_final();
                    if let (Some(window_id), Ok(mut transfers)) = (window_id, event_transfers.lock()) {
                        transfers.update(window_id, &update, Instant::now());
                    }
                    listener.changed();
                    if is_final {
                        // The row goes after a while: the snapshot drops it then, and the app is told to read it again.
                        let later = Arc::clone(&listener);
                        let _ = std::thread::Builder::new().name("transfer-row".into()).spawn(move || {
                            std::thread::sleep(dm_client_core::transfer_list::FINAL_DISPLAY + std::time::Duration::from_millis(50));
                            later.changed();
                        });
                    }
                }
                DriverEvent::Output(Output::PictureReceived { request_id, action, png }) => {
                    let error = png.is_none().then(|| "The picture did not arrive.".to_string());
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_picture(PictureResult { request_id, attempt: 0, name: picture_name(action), png, error });
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::PictureFailed { request_id, action, reason }) => {
                    // The connection keeps the reason in `last_error` itself.
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_picture(PictureResult { request_id, attempt: 0, name: picture_name(action), png: None, error: Some(reason) });
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::ScreenshotFailed { request_id, reason }) => {
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_picture(PictureResult { request_id, attempt: 0, name: String::new(), png: None, error: Some(reason) });
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Clipboard(content)) => {
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_clipboard(&content);
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::Notification { notification, server_name, icon }) => {
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_notification(RemoteNotificationItem {
                            id: notification.id,
                            app_id: notification.app_id,
                            app_name: notification.app_name,
                            title: notification.title,
                            body: notification.body,
                            server_name,
                            icon_png: icon,
                        });
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::NotificationOpened { window_id, .. }) => {
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_opened(window_id.map(|id| stage_id(&event_streams, &event_renamed, id)));
                    }
                    listener.changed();
                }
                // A window of its own the user's operation brought up (G-100): the connection is opening it; it goes on the
                // stage as a tapped notification's window does (A-64), also over the window shown there.
                DriverEvent::Output(Output::WindowOpenedByInput { window_id }) => {
                    if let Ok(mut inbox) = event_inbox.lock() {
                        inbox.put_opened(Some(stage_id(&event_streams, &event_renamed, window_id)));
                    }
                    listener.changed();
                }
                DriverEvent::Output(Output::AudioStarted(format)) => {
                    event_audio.started(format);
                    listener.changed();
                }
                DriverEvent::Output(Output::AudioEnded) => {
                    event_audio.ended();
                    listener.changed();
                }
                DriverEvent::Audio(packet) => {
                    if packet.sequence < 3 {
                        log::info!("audio packet {} ({:?}, {} frames, {} bytes)", packet.sequence, packet.codec, packet.frame_count, packet.data.len());
                    }
                    if let Some(stats) = event_audio.packet(&packet) {
                        if let Some(handle) = stats_handle.get() { handle.call(move |connection| connection.audio_stats(Some(stats))); }
                    }
                }
                DriverEvent::Output(Output::ClockOffset(offset)) => {
                    event_pad.set_clock_offset(offset);
                    event_audio.set_clock_offset(offset);
                    if let Ok(mut meter) = event_stage.meter.lock() {
                        meter.set_clock_offset(offset);
                    }
                }
                DriverEvent::State(state) => {
                    // A new connection: the server knows of no pad.
                    if state == State::Connected {
                        event_pad.reset();
                    }
                    listener.changed();
                }
                DriverEvent::Changed => listener.changed(),
                DriverEvent::Log(line) => log::info!("{line}"),
                _ => {}
            }
        })
        .map_err(|error| SessionError::Start(error.to_string()))?;
        let handle = driver.handle();
        let _ = handle_cell.set(handle.clone());
        Ok(Arc::new(Self { handle, driver: Mutex::new(Some(driver)), counters, sink, audio, window_keys, window_streams, renamed, pad, pad_keys: Arc::default(), pointers, window_sizes, keys: Mutex::new(StageKeys::new(Arc::clone(&palette), remap)), windows_server, palette, carets, keeps_size_by_default, data, settings_store, noted_keyboard_type: Mutex::new(initial_keyboard_type), key_record: Mutex::default(), recorded_context: Mutex::default(), menus, overlays, language, statuses, requested_opens, auto_opened, rebind_seq, inbox, transfers, dialogs, staged, staged_opened, cursors, remote_pointers, stage, forget_window, widget_store }))
    }

    /// What to draw now. Blocks until the driver's thread answers: call it off the main thread. After `stop` it
    /// reports a closed connection.
    pub fn snapshot(&self) -> Snapshot {
        let video = self.counters.lock().map(|counters| counters.summary()).unwrap_or_default();
        let decoder = self.sink.summary();
        let audio = self.audio.summary();
        let window_sizes: Vec<WindowSize> = self.window_sizes.lock().map(|sizes| sizes.snapshot()).unwrap_or_default();
        // The close buttons of the windows being viewed: the window list does not carry them (review R3).
        let close_buttons = self.window_sizes.lock().map(|sizes| sizes.close_buttons()).unwrap_or_default();
        let first_stream = self.window_streams.lock().ok().and_then(|streams| streams.values().next().copied());
        let carets: Vec<WindowCaret> = self.carets.lock().map(|carets| carets.values().copied().collect()).unwrap_or_default();
        let (window_order, app_order) = self
            .settings_store
            .as_ref()
            .map(|store| {
                let settings = store.client_settings();
                (settings.window_list_sort_order, settings.app_list_sort_order)
            })
            .unwrap_or_default();
        let data = Arc::clone(&self.data);
        let menu_revision = self.menus.lock().map_or(0, |menus| menus.revision());
        let (auto_open_seq, auto_opened_window) = self.auto_opened.lock().map_or((0, None), |auto| *auto);
        let (closed_seq, closed_windows) = self.stage.closed();
        let (staged_open_seq, staged_opened_window) = self.staged_opened.lock().map_or((0, None), |opened| *opened);
        let mut staged: Vec<(u32, StagedChild)> =
            self.staged.lock().map(|staged| staged.iter().map(|(&id, child)| (id, child.clone())).collect()).unwrap_or_default();
        staged.sort_by_key(|&(id, _)| id);
        let rebind_seq = self.rebind_seq.load(Ordering::Relaxed);
        let (clipboard_seq, notification_seq) = self.inbox.lock().map_or((0, 0), |inbox| inbox.seqs());
        let cursor_revision = self.cursors.lock().map_or(0, |cursors| cursors.revision());
        let dialog_infos = self.dialogs.lock().map(|dialogs| dialogs.infos()).unwrap_or_default();
        // A dialog drawn over a window is not one of the windows on a stage (a card of it opens nothing).
        let dialog_ids: HashSet<u32> = dialog_infos.iter().map(|dialog| dialog.window_id).collect();
        // With the controls only nothing has a stage of its own: the cursor reaches every child of the window it works on.
        let dialog_infos = if self.stage.is_controls_only() {
            let parents: Vec<(u32, u32)> = staged.iter().map(|(id, child)| (*id, child.parent_window_id)).collect();
            self.dialogs.lock().map(|dialogs| dialogs.infos_with_staged(&parents)).unwrap_or_default()
        } else {
            dialog_infos
        };
        let picture_seq = self.inbox.lock().map_or(0, |inbox| inbox.picture_seq());
        let (transfers, transfer_summaries) = self.transfers.lock().map(|mut board| {
            board.remove_expired(Instant::now());
            (board.items(), board.summaries())
        }).unwrap_or_default();
        let (notification_opened_seq, notification_opened_window) = self.inbox.lock().map_or((0, None), |inbox| inbox.opened());
        let overlays: Vec<WindowOverlay> = self
            .overlays
            .lock()
            .map(|overlays| {
                overlays
                    .iter()
                    .map(|(&window_id, (text, severity))| WindowOverlay { window_id, text: text.clone(), severity: *severity })
                    .collect()
            })
            .unwrap_or_default();
        let language = self.language;
        let shown_statuses: Vec<(u32, WindowStatus)> =
            self.statuses.lock().map(|statuses| statuses.iter().map(|(&window_id, &status)| (window_id, status)).collect()).unwrap_or_default();
        self.handle
            .query(move |connection| {
                // Open Entire Screen: the screen with a system dialog (M-21) or with the lock screen (M-20), when there is one.
                let window_statuses: Vec<WindowState> = shown_statuses.into_iter().map(|(window_id, status)| WindowState {
                    window_id,
                    message: status.message(language).to_string(),
                    can_unlock: status == WindowStatus::Locked,
                    can_dismiss: matches!(status, WindowStatus::InputBlocked | WindowStatus::ElevatedWindowConsent),
                    can_allow: status.asks_for_consent(),
                    can_open_display: connection.status_display(Some(status)).is_some(),
                    stops_input: status != WindowStatus::Reconnecting,
                }).collect();
                // In the order of the cards and tiles; what was opened last comes from the saved history.
                let (windows, apps) = match data.lock() {
                    Ok(data) => (
                        data.sorted_windows(connection.windows(), window_order),
                        data.sorted_apps(connection.apps(), app_order),
                    ),
                    Err(_) => (connection.windows().to_vec(), connection.apps().to_vec()),
                };
                let open_windows = connection.open_window_ids();
                let renamed = connection.renamed_windows();
                // `id` is the one the stage knows the window by: the one it was opened with (`renamed_windows`).
                let summarize = |window: &dm_protocol::WindowInfo, id: u32, is_listed: bool| {
                    let stage_id = renamed.iter().find(|&&(_, current)| current == window.window_id).map_or(id, |&(opened, _)| opened);
                    WindowSummary {
                        window_id: id,
                        stage_id,
                        remote_id: window.window_id,
                        app_name: window.app_name.clone(),
                        title: window.title.clone(),
                        is_minimized: window.is_minimized == Some(true),
                        app_id: window.bundle_id.clone().unwrap_or_default(),
                        is_display: window.display_id.is_some(),
                        is_open: open_windows.contains(&window.window_id) && !dialog_ids.contains(&id),
                        thumbnail_bytes: connection.thumbnail(window.window_id).map_or(0, |jpeg| jpeg.len() as u32),
                        frame_width: window.frame.size.width,
                        frame_height: window.frame.size.height,
                        button_x: window.close_button_origin.map(|p| p.x),
                        button_y: window.close_button_origin.map(|p| p.y),
                        button_background: window.button_background.map(|c| vec![c.red, c.green, c.blue]),
                        close_bounds: dm_client_core::window_controls::remote_close_target(
                            close_buttons.get(&stage_id).map(|&(bounds, _)| bounds).or(window.close_button_bounds.as_deref().copied()),
                            close_buttons.get(&stage_id).map_or(window.frame.size, |&(_, size)| size),
                            connection.server_platform() == ServerPlatform::Windows,
                            window.display_id.is_some(),
                            false,
                        )
                        .map(|b| vec![b.origin.x, b.origin.y, b.size.width, b.size.height]),
                        parent_window_id: None,
                        is_listed,
                    }
                };
                // A child window on a stage of its own is described by its stream (the list has no close button, or no
                // such window) and belongs to its parent's app; one the list lacks comes after its parent.
                let staged_summary = |child: &StagedChild, is_listed: bool| {
                    let mut summary = summarize(&child.window, child.window.window_id, is_listed);
                    summary.parent_window_id = Some(child.parent_window_id);
                    if let Some(parent) = windows.iter().find(|window| window.window_id == child.parent_window_id) {
                        summary.app_name = parent.app_name.clone();
                        summary.app_id = parent.bundle_id.clone().unwrap_or_default();
                    }
                    summary
                };
                let mut summaries: Vec<WindowSummary> = windows
                    .iter()
                    .map(|window| match staged.iter().find(|(id, _)| *id == window.window_id) {
                        Some((_, child)) => staged_summary(child, true),
                        None => summarize(window, window.window_id, true),
                    })
                    .collect();
                for (id, child) in &staged {
                    if summaries.iter().any(|summary| summary.window_id == *id) {
                        continue;
                    }
                    let at = summaries.iter().rposition(|summary| summary.window_id == child.parent_window_id || summary.parent_window_id == Some(child.parent_window_id));
                    summaries.insert(at.map_or(summaries.len(), |at| at + 1), staged_summary(child, false));
                }
                // A window that a native tab took the place of has one entry too: under the ID it was opened with, which the
                // stage goes on with, unless the list has a window of that ID again (the tab was dragged out).
                let mut chosen_window = connection.controlled_choice();
                for (opened, current) in renamed.iter().copied() {
                    if !summaries.iter().any(|summary| summary.window_id == opened)
                        && let Some(window) = windows.iter().find(|window| window.window_id == current)
                        && let Some(summary) = summaries.iter_mut().find(|summary| summary.window_id == current)
                    {
                        *summary = summarize(window, opened, true);
                        if chosen_window == Some(current) {
                            chosen_window = Some(opened);
                        }
                    }
                }
                Snapshot {
                controls: connection.is_controls_only().then(|| ControlsState {
                    window_id: connection.controlled_window(),
                    chosen_window,
                    areas: connection
                        .controlled_window()
                        .map(|window_id| connection.displays_beside(window_id))
                        .unwrap_or_default()
                        .iter()
                        .flat_map(|area| [area.origin.x, area.origin.y, area.size.width, area.size.height])
                        .collect(),
                }),
                state: connection.state().into(),
                server_name: connection.display_name().to_string(),
                platform: Some(connection.server_platform()).into(),
                windows: summaries,
                apps: apps
                    .iter()
                    .map(|app| AppSummary {
                        app_id: app.bundle_id.clone(),
                        name: app.name.clone(),
                        is_running: app.is_running,
                        is_launching: connection.launching_apps().contains(&app.bundle_id),
                        icon_bytes: connection.app_icon(&app.bundle_id).map_or(0, |png| png.len() as u32),
                    })
                    .collect(),
                is_loading_windows: connection.is_loading_windows(),
                encoding: connection.default_encoding().map(|profile| EncodingSummary {
                    codec: match profile.codec {
                        VideoCodec::Hevc => "HEVC",
                        VideoCodec::H264 => "H.264",
                    }
                    .to_string(),
                    is_low_latency: profile.low_latency,
                    is_native_scale: profile.scale == Scale::Native,
                }),
                menu_revision,
                auto_open_seq,
                auto_opened_window,
                closed_seq,
                closed_windows,
                staged_open_seq,
                staged_opened_window,
                rebind_seq,
                clipboard_seq,
                notification_seq,
                notification_opened_seq,
                notification_opened_window,
                picture_seq,
                transfers,
                transfer_summaries,
                dialogs: dialog_infos.clone(),
                cursor_revision,
                accepts_file_drops: connection.accepts_file_drops(),
                can_take_pictures: connection.supports(ServerCapability::Screenshot),
                supports_widgets: connection.supports_widgets(),
                controls_elevated_windows: connection.controls_elevated_windows(),
                widgets: crate::widgets::snapshot(connection),
                overlays,
                window_statuses,
                status_display_window: connection.status_display_window(),
                is_session_inactive: connection.session_state().is_some_and(|s| !s.is_on_console),
                window_sizes,
                carets,
                server_stream: first_stream.and_then(|id| connection.server_stats(id)).map(|stats| ServerStreamSummary {
                    sent_frames: stats.sent_frames,
                    skipped_frames: stats.skipped_frames,
                    captured_frames: stats.captured_frames,
                    average_encode_ms: stats.average_encode_milliseconds,
                    max_encode_ms: stats.max_encode_milliseconds,
                    base_round_trip_ms: stats.base_round_trip_milliseconds,
                    queue_delay_ms: stats.queue_delay_milliseconds,
                    pixel_width: stats.pixel_width,
                    pixel_height: stats.pixel_height,
                }),
                app_count: connection.apps().len() as u32,
                last_error: connection.last_error().map(str::to_string),
                clock_offset_ms: connection.clock_offset().map(|offset| offset as f64 / 1e6),
                is_screen_locked: connection.session_state().is_some_and(|state| state.is_screen_locked),
                has_virtual_gamepad: connection.supports(ServerCapability::VirtualGamepad),
                can_unlock: connection.supports(ServerCapability::ScreenUnlock),
                video,
                decoder,
                audio,
                }
            })
            .unwrap_or_else(closed_snapshot)
    }

    // MARK: Headless Mode (A-76)

    /// This device's keyboard, trackpad and game pad work the server from now on and no picture is shown (`Snapshot::controls`).
    /// `window_id`: the window they work on already, if any. False when the connection is not up. Blocks until the driver's
    /// thread answers.
    pub fn start_controls_only(&self, window_id: Option<u32>) -> bool {
        // Before the connection opens a stream for it: none is watched here.
        self.stage.set_controls_only(true);
        let has_started = self
            .handle
            .query(move |connection| {
                connection.start_controls_only(window_id);
                connection.is_controls_only()
            })
            .unwrap_or(false);
        if !has_started {
            self.stage.set_controls_only(false);
        }
        self.refresh_activities();
        has_started
    }

    /// The mode is over (nothing happens when it was not on): the windows it opened close.
    pub fn end_controls_only(&self) {
        self.handle.call(|connection| connection.end_controls_only());
        self.stage.set_controls_only(false);
        self.refresh_activities();
    }

    /// The user chose what the controls work on: a window of the list, or none for what the other device shows.
    pub fn choose_controlled(&self, window_id: Option<u32>) {
        let choice = window_id.map_or(Choice::Automatic, Choice::Window);
        self.handle.call(move |connection| connection.choose_controlled(choice));
    }

    /// Where another client has the server's pointer, over each window being viewed that it is over.
    pub fn remote_pointers(&self) -> Vec<RemotePointer> {
        self.remote_pointers
            .lock()
            .map(|pointers| pointers.iter().map(|(&window_id, position)| RemotePointer { window_id, x: position.x, y: position.y }).collect())
            .unwrap_or_default()
    }

    // MARK: The remote app's menus (A-14, Mac servers)

    fn key_of(&self, window_id: u32) -> Option<WindowKey> {
        self.window_keys.lock().ok().and_then(|keys| keys.get(&window_id).copied())
    }

    /// Asks the server for the window's app's menu bar (it arrives in the snapshot's `menu_revision`).
    pub fn request_menu_bar(&self, window_id: u32) {
        if let Some(key) = self.key_of(window_id) {
            self.handle.call(move |connection| connection.request_menu_bar(key));
        }
    }

    /// A menu was opened: the server reads it again (its items change with the app's state).
    pub fn refresh_menu(&self, window_id: u32, path: Vec<MenuStep>) {
        if !path.is_empty()
            && let Ok(mut menus) = self.menus.lock()
        {
            menus.note_opened(window_id);
        }
        if let Some(key) = self.key_of(window_id) {
            let path = menu_path(path);
            self.handle.call(move |connection| connection.refresh_menu(key, path));
        }
    }

    /// The pointer picture the server last sent for the window (read again when the snapshot's `cursor_revision` changes).
    pub fn cursor_sprite(&self, window_id: u32) -> Option<CursorSprite> {
        self.cursors.lock().ok().and_then(|cursors| cursors.sprite(window_id))
    }

    /// The user is done with the menu (a Windows server opens menus on demand): an empty-path refresh, which such a server
    /// reads as "collapse what you opened" and does not answer. Nothing is sent for a Mac server or a menu not opened.
    pub fn close_menu(&self, window_id: u32) {
        let is_open = self.menus.lock().is_ok_and(|mut menus| menus.take_opened(window_id));
        if is_open && let Some(key) = self.key_of(window_id) {
            self.handle.call(move |connection| connection.refresh_menu(key, Vec::new()));
        }
    }

    /// An item of the menu was chosen.
    pub fn press_menu_item(&self, window_id: u32, path: Vec<MenuStep>) {
        if let Some(key) = self.key_of(window_id) {
            let path = menu_path(path);
            self.handle.call(move |connection| connection.press_menu_item(key, path));
        }
    }

    /// The items of the menu at the end of `path` (the menu bar for an empty one), as the server last sent them.
    pub fn menu_entries(&self, window_id: u32, path: Vec<MenuStep>) -> Vec<MenuEntry> {
        self.menus.lock().map(|menus| menus.entries(window_id, &path)).unwrap_or_default()
    }

    /// Whether the window's app has a menu bar to show (a Windows server's has none).
    pub fn has_menu(&self, window_id: u32) -> bool {
        self.menus.lock().is_ok_and(|menus| menus.has_menu(window_id))
    }

    /// Whether the server offers its desktop widgets (G-102): a Mac server that says so.
    pub fn supports_widgets(&self) -> bool {
        self.handle.query(|connection| connection.supports_widgets()).unwrap_or(false)
    }

    /// The server's widgets and the chosen ones. Blocks until the driver's thread answers.
    pub fn widgets(&self) -> crate::widgets::WidgetSnapshot {
        self.handle.query(|connection| crate::widgets::snapshot(connection)).unwrap_or_default()
    }

    /// The JPEG of a widget's latest picture. Blocks until the driver's thread answers.
    pub fn widget_picture(&self, window_id: u32) -> Option<Vec<u8>> {
        self.handle.query(move |connection| connection.widget_picture(window_id).map(|(jpeg, _)| jpeg.to_vec())).flatten()
    }

    /// The widgets the user chose for this server, in their order: kept in `widgets.json` and shown from now on.
    pub fn set_widget_keys(&self, keys: Vec<String>) {
        let kept = crate::widgets::remember(&self.widget_store.0, &self.widget_store.1, &keys);
        self.handle.call(move |connection| connection.set_widget_keys(kept));
    }

    /// The picker's tap on a widget: added at the end of the choice, or taken out. Applied to the latest choice, not the
    /// one the screen last drew, so that taps faster than the screen are all kept (review c31532d..09b174a, agy R15).
    pub fn toggle_widget_key(&self, key: String) {
        change_widget_keys(self, move |connection| dm_client_core::widget_selection::toggled(connection.widget_keys(), &key));
    }

    /// The picker's up (−1) and down (+1) buttons on a chosen widget the server has now.
    pub fn move_widget_key(&self, key: String, offset: i32) {
        change_widget_keys(self, move |connection| {
            let chosen: Vec<String> = connection.chosen_widgets().iter().map(|widget| widget.key.clone()).collect();
            crate::widgets::moved_among_chosen(connection.widget_keys(), &chosen, &key, offset as isize)
        });
    }

    /// "Forget Them": the chosen widgets the server does not have now leave the choice.
    pub fn forget_missing_widget_keys(&self) {
        change_widget_keys(self, |connection| {
            let present = connection
                .widget_list()
                .map(|_| connection.chosen_widgets().iter().map(|widget| widget.key.clone()).collect());
            crate::widgets::without_missing(connection.widget_keys(), present)
        });
    }

    /// The widgets come on screen (the overlay's chosen ones, kept fresh, or all of them for the picker, pictured once)
    /// until `hide_widgets` with the token returned here (0 when the connection is gone).
    pub fn show_widgets(&self, for_picker: bool) -> u64 {
        let mode = if for_picker { dm_client_core::widget_refresh::Mode::Picker } else { dm_client_core::widget_refresh::Mode::Overlay };
        self.handle.query(move |connection| connection.show_widgets(mode)).unwrap_or(0)
    }

    /// The widgets of the show `token` leave the screen; a later show of the same connection goes on.
    pub fn hide_widgets(&self, token: u64) {
        self.handle.call(move |connection| connection.hide_widgets(token));
    }

    /// The JPEG of a window's thumbnail, once the server has sent it. Blocks until the driver's thread answers.
    pub fn thumbnail(&self, window_id: u32) -> Option<Vec<u8>> {
        self.handle.query(move |connection| connection.thumbnail(connection.listed_id(window_id)).map(<[u8]>::to_vec)).flatten()
    }

    /// The PNG of an app's icon: what the server sent, or what was kept from an earlier connection.
    pub fn app_icon(&self, app_id: String) -> Option<Vec<u8>> {
        self.handle.query(move |connection| connection.app_icon(&app_id).map(<[u8]>::to_vec)).flatten()
    }

    /// Asks the server for the list of windows and the list of apps again.
    pub fn refresh(&self) {
        self.handle.call(|connection| connection.refresh_windows());
    }

    /// Hides the last error (the user dismissed it).
    pub fn clear_error(&self) {
        self.handle.call(|connection| connection.clear_error());
    }

    /// Opens an app (or reopens it): the server answers with its window.
    pub fn launch_app(&self, app_id: String) {
        // The window it comes up with is opened by the connection: the picture is timed from now.
        self.sink.opening();
        self.handle.call(move |connection| connection.launch(&app_id));
    }

    /// Asks an app on the remote machine to quit (it may ask to save first).
    pub fn quit_app(&self, app_id: String) {
        self.handle.call(move |connection| connection.quit(&app_id));
    }

    /// Presses the close button of a window on the remote machine (its app may ask to save first). A dialog being viewed
    /// is no window of the list but is closed the same way (its close button drawn over it, A-65). `window_id` is the
    /// server's (`WindowSummary::remote_id`), and only that window is closed.
    pub fn close_remote(&self, window_id: u32) {
        self.handle.call(move |connection| {
            match connection.windows().iter().find(|window| window.window_id == window_id).cloned() {
                Some(window) => connection.close_remote(&window),
                None => connection.close_remote_dialog(window_id),
            }
        });
    }

    /// Puts a window on the stage: it is opened when it is not open yet (the connection brings one that is open to the
    /// front, without a new stream). Windows that were open stay open when another is shown.
    pub fn open_window(&self, window_id: u32) {
        let stage_id = stage_id(&self.window_streams, &self.renamed, window_id);
        let is_open = self.window_streams.lock().is_ok_and(|streams| streams.contains_key(&stage_id));
        if !is_open {
            if let Ok(mut requested) = self.requested_opens.lock() {
                requested.insert(window_id);
            }
            self.sink.opening();
        }
        self.show_window(stage_id);
        self.handle.call(move |connection| connection.open_window_id(window_id, false));
    }

    /// The window is the one on the stage: its picture is decoded and the statistics are about it. A window whose stream
    /// is not up yet goes on the stage as soon as it is.
    pub fn show_window(&self, window_id: u32) {
        self.stage.set_shown_window(window_id);
        self.stage.set_stage_visible(true);
        let stream_id = self.window_streams.lock().ok().and_then(|streams| streams.get(&window_id).copied());
        match stream_id {
            Some(stream_id) => put_on_stage(&self.stage, &self.sink, &self.counters, stream_id),
            // Its stream is not up yet: until it is, the stage shows no picture (not the previous window's), and the
            // statistics are about no stream. The app waits for `video.stream` to bring the window to the front and fit
            // it to the stage (`StageScreen`'s `focusStage`): left at the previous window's, that ran before this
            // window's stream was up, and never again once it was, so a window opened after another was never fitted.
            None => {
                self.sink.show_stream(crate::video::NO_STREAM);
                if let Ok(mut counters) = self.counters.lock() {
                    *counters = VideoCounters::default();
                }
            }
        }
        self.refresh_activities();
    }

    /// The stage went away (the server list is shown): every open window is in the background, which saves the servers'
    /// frames (`setStreamActivity`). Showing a window puts the stage back.
    pub fn set_stage_visible(&self, is_visible: bool) {
        self.stage.set_stage_visible(is_visible);
        self.refresh_activities();
    }

    /// The app went to the background, or its Picture in Picture window has no window any more (or it came back): no window is
    /// watched in between, so the servers send nothing, and the sound stops here as on the iPad.
    pub fn set_app_in_background(&self, is_in_background: bool) {
        self.stage.set_app_in_background(is_in_background);
        self.audio.set_silent(is_in_background);
        self.handle.call(move |connection| connection.set_user_away(is_in_background));
        self.refresh_activities();
    }

    /// The app went into its Picture in Picture window (or left it): only the window on the stage is watched there.
    pub fn set_in_picture_in_picture(&self, is_in: bool) {
        self.stage.set_in_picture_in_picture(is_in);
        self.refresh_activities();
    }

    /// Restore the original size before minimizing remotely and ending this view.
    pub fn minimize_remote(&self, window_id: u32) {
        let window_id = stage_id(&self.window_streams, &self.renamed, window_id);
        let restored = self.window_sizes.lock().ok().and_then(|mut sizes| sizes.restore(window_id, Instant::now()));
        if let Some(size) = restored { self.window_event(window_id, WindowEvent::Resized(size)); }
        self.window_event(window_id, WindowEvent::Minimized(true));
        self.stop_viewing(window_id);
    }

    pub fn stop_viewing(&self, window_id: u32) {
        let window_id = stage_id(&self.window_streams, &self.renamed, window_id);
        self.detach_pad(window_id);
        // The window gets its own size back before the stream ends (when this device had resized it).
        let restored = self.window_sizes.lock().ok().and_then(|mut sizes| sizes.restore(window_id, Instant::now()));
        if let Some(size) = restored {
            self.window_event(window_id, WindowEvent::Resized(size));
        }
        // A dialog or a child window on a stage of its own (A-65) ends by itself; its parent stays.
        let parent = self
            .dialogs
            .lock()
            .ok()
            .and_then(|dialogs| dialogs.parent_of(window_id))
            .or_else(|| self.staged.lock().ok().and_then(|staged| staged.get(&window_id).map(|child| child.parent_window_id)));
        let keys = self.window_keys.lock().map(|keys| keys.clone()).unwrap_or_default();
        (self.forget_window)(window_id);
        let Some(parent) = parent else {
            self.handle.call(move |connection| connection.stop_viewing(window_id));
            return;
        };
        self.handle.call(move |connection| {
            let has_focus = [window_id, parent].iter().filter_map(|id| keys.get(id)).any(|&key| connection.has_focus(key));
            connection.stop_viewing_dialog(window_id);
            // The dialog stays open on the remote machine, and one inside its parent would go on showing in the parent's
            // picture: the parent is brought to the front there, as the Mac client's window becomes key when its dialog closes.
            // Not when the user works in another window, or in none: a child can be stopped in the list of open windows too.
            if has_focus && let Some(&parent) = keys.get(&parent) {
                give_focus(connection, &keys, parent);
            }
        });
    }

    /// Input for a window that is being viewed (ignored when it is not, or its stream is not up).
    pub fn send_input(&self, window_id: u32, input: StageInput) {
        if input.is_empty() {
            return;
        }
        self.send_events(window_id, vec![input.to_input_event()]);
    }

    /// The same for the window or screen "Headless Mode" works on: the pointer may be on a screen beside it (A-76).
    pub fn send_input_on_screens(&self, window_id: u32, input: StageInput) {
        if input.is_empty() {
            return;
        }
        self.send_events(window_id, vec![input.to_input_event_on_screens()]);
    }

    /// The controllers hold this now (one `AndroidPad` per device and the on-screen pad's two groups; they act as one after
    /// each controller's dead zone, `pad::merged_values`), for the window being viewed, whose app is `app_key` (`palette_app_key`). A
    /// server with a virtual controller gets it as a pad (buttons go at once, sticks and triggers at most 250 times a second)
    /// when the user chose that for the app ("Send as Game Controller"); any other gets keys and mouse buttons, as the app's
    /// profile binds them, which is what every server and every game takes.
    pub fn send_pads(&self, window_id: u32, app_key: String, pads: Vec<AndroidPad>, virtual_pads: Vec<VirtualPadPress>) {
        let key = self.window_keys.lock().ok().and_then(|keys| keys.get(&window_id).copied());
        let stream_id = self.window_streams.lock().ok().and_then(|streams| streams.get(&window_id).copied());
        let (Some(key), Some(stream_id)) = (key, stream_id) else { return };
        let pump = Arc::clone(&self.pad);
        let pad_keys = Arc::clone(&self.pad_keys);
        let palette = Arc::clone(&self.palette);
        let (pointer, modifiers) = self.pad_pointer_and_modifiers(window_id);
        // The capability is known on the connection's thread.
        self.handle.call(move |connection| {
            let values = merged_values(&pads, &virtual_pads);
            if connection.supports(ServerCapability::VirtualGamepad) && palette.sends_controller_directly(&app_key) {
                pump.send(values, stream_id);
                return;
            }
            let profile = palette.gamepad_profile_for_app(&app_key);
            let events = pad_keys.lock().map(|mut keys| keys.update(&values, &profile, pointer, modifiers)).unwrap_or_default();
            for event in events {
                connection.window_event(key, WindowEvent::Input(event));
            }
        });
    }

    /// The controller no longer goes to this window: the server lets go of every button and key.
    pub fn detach_pad(&self, window_id: u32) {
        let key = self.window_keys.lock().ok().and_then(|keys| keys.get(&window_id).copied());
        let stream_id = self.window_streams.lock().ok().and_then(|streams| streams.get(&window_id).copied());
        if let Some(stream_id) = stream_id {
            self.pad.detach(stream_id);
        }
        if let Some(key) = key {
            let pad_keys = Arc::clone(&self.pad_keys);
            let (pointer, modifiers) = self.pad_pointer_and_modifiers(window_id);
            self.handle.call(move |connection| {
                let events = pad_keys.lock().map(|mut keys| keys.release_all(pointer, modifiers)).unwrap_or_default();
                for event in events {
                    connection.window_event(key, WindowEvent::Input(event));
                }
            });
        }
    }

    /// The stage shows this window now: the server brings it to the front. Only the last one has the focus: a reconnect
    /// brings the windows that have it to the front again, and the stage shows one.
    pub fn focus_window(&self, window_id: u32) {
        let Some(keys) = self.window_keys.lock().ok().map(|keys| keys.clone()) else { return };
        let Some(&focused) = keys.get(&window_id) else { return };
        self.handle.call(move |connection| give_focus(connection, &keys, focused));
    }

    /// The stage is only watched from now on (Picture in Picture), went away, or shows a window of another server: no window
    /// comes to the front on this one by itself when the connection is made again. `focus_window` ends it.
    pub fn resign_focus(&self) {
        let keys: Vec<_> = self.window_keys.lock().map(|keys| keys.values().copied().collect()).unwrap_or_default();
        self.handle.call(move |connection| {
            for key in keys {
                connection.window_event(key, WindowEvent::Unfocused);
            }
        });
    }

    /// The window takes the stage's size (`width` × `height` in points, as the server counts): the server resizes the
    /// remote window, so that its picture fills the stage.
    pub fn resize_window(&self, window_id: u32, width: f64, height: f64) {
        if width < 1.0 || height < 1.0 {
            return;
        }
        let wanted = self.window_sizes.lock().ok().and_then(|mut sizes| sizes.fit(window_id, Size { width, height }, Instant::now()));
        if let Some(size) = wanted {
            self.window_event(window_id, WindowEvent::Resized(size));
        }
    }

    /// The name of the preset the app uses (`palette_app_key` makes the key), the bar's first cap.
    pub fn palette_name(&self, app_key: String) -> String {
        self.keys.lock().map(|keys| keys.name(&app_key)).unwrap_or_default()
    }

    /// Whether the preset the app uses is a built-in one (its name is English, which the app translates).
    pub fn palette_is_built_in(&self, app_key: String) -> bool {
        self.keys.lock().map(|keys| keys.is_built_in(&app_key)).unwrap_or(true)
    }

    /// The caps of the preset the app uses, with the state of its modifiers now.
    pub fn palette_caps(&self, app_key: String) -> Vec<PaletteCap> {
        self.keys.lock().map(|keys| keys.caps(&app_key)).unwrap_or_default()
    }

    /// Gives the app the next preset, remembered for the app on every server.
    pub fn palette_next(&self, app_key: String, app_name: String) {
        if let Ok(keys) = self.keys.lock() {
            keys.choose_next(&app_key, &app_name);
        }
    }

    /// A key of the app's bar was pressed. `time_millis` is any clock that only goes forward (a second tap of a modifier
    /// soon after the first holds it); `pointer` is where clicks and wheel notches act, 0…1 (the window's middle when none).
    pub fn palette_press(&self, window_id: u32, app_key: String, key: u32, time_millis: i64, pointer: Option<crate::stage_viewport::Pair>) {
        let events = self
            .keys
            .lock()
            .map(|mut keys| keys.press(&app_key, key as usize, time_millis as f64 / 1000.0, pointer.map(|p| (p.x, p.y))))
            .unwrap_or_default();
        self.send_events(window_id, events);
    }

    /// A character typed on the software keyboard: sent as a shortcut (⌃ then "c" is ⌃C) while a modifier of the bar other
    /// than Shift applies, and then true. False: it is ordinary text, for the caller to send.
    pub fn palette_typed(&self, window_id: u32, text: String) -> bool {
        let events = self.keys.lock().ok().and_then(|mut keys| keys.typed(&text));
        match events {
            Some(events) => {
                self.send_events(window_id, events);
                true
            }
            None => false,
        }
    }

    /// What "Identify Keyboard" found was forgotten (G-98): the keyboard type of the hello is worked out again, so that a
    /// reconnect's hello does not carry the forgotten one (nothing is sent: the protocol cannot take a type back; review of
    /// 88e8c73..c31532d, R20).
    pub fn refresh_keyboard_type(&self) {
        let Some(store) = &self.settings_store else { return };
        self.tell_keyboard_type(store.keyboard_type());
    }

    /// A key of a hardware keyboard (`KeyEvent`'s scan code, key code and meta state). True when it was sent; false when it
    /// stays with the device (a key the Mac has no code for, a reserved chord). `is_local_input`: the window types with the
    /// device's own input method, whose keys that type are not remapped (A-44). `descriptor`: the keyboard that sent the key
    /// (`InputDevice.getDescriptor()`, empty for a key of no device) and `unicode_char` what the key types without modifiers
    /// (`KeyEvent.getUnicodeChar(0)`, 0 when not known): the keyboards are told from each other, and the layout that applies to
    /// this one is told to a Mac server before the key (protocol 26).
    #[allow(clippy::too_many_arguments)] // the fields of one `KeyEvent`, the mode and the keyboard, as the bridge takes them
    pub fn hardware_key(&self, window_id: u32, scan_code: i32, key_code: i32, meta_state: i32, is_down: bool, is_repeat: bool, is_local_input: bool, descriptor: String, unicode_char: i32) -> bool {
        let input = dm_client_core::hardware_keys::KeyInput { scan_code, key_code, meta_state, is_down, is_repeat };
        let resolved = self.layout_for_key(&descriptor, &input, unicode_char);
        self.tell_keyboard_type(resolved.keyboard_type);
        let platform = platform_for_keys(&self.windows_server);
        let events = self.keys.lock().ok().and_then(|mut keys| keys.hardware_key(input, resolved.is_jis, platform, is_local_input));
        self.note_key_call(|| AndroidCall::HardwareKey {
            local_input: is_local_input,
            is_jis: resolved.is_jis,
            keyboard_type: resolved.keyboard_type,
            sent: events.is_some(),
            out: events.clone().unwrap_or_default(),
        });
        match events {
            Some(events) => {
                self.send_events(window_id, events);
                true
            }
            None => false,
        }
    }

    /// While the window types with the device's own input method (A-43): whether a key of a hardware keyboard goes to the
    /// remote window as a key (`true`) or stays with the device's input method (`false`). `is_composing`: the input method
    /// is composing text. The press decides; the repeats and the release of a key follow it. `descriptor` and `unicode_char`
    /// as for `hardware_key`: a key the input method takes still shows what the keyboard is.
    #[allow(clippy::too_many_arguments)] // the fields of one `KeyEvent`, the mode and the keyboard, as the bridge takes them
    pub fn local_ime_key_is_remote(&self, scan_code: i32, key_code: i32, meta_state: i32, is_down: bool, is_repeat: bool, is_composing: bool, descriptor: String, unicode_char: i32) -> bool {
        let input = dm_client_core::hardware_keys::KeyInput { scan_code, key_code, meta_state, is_down, is_repeat };
        let resolved = self.layout_for_key(&descriptor, &input, unicode_char);
        let platform = platform_for_keys(&self.windows_server);
        let remote = self.keys.lock().map(|mut keys| keys.local_ime_key_is_remote(input, resolved.is_jis, platform, is_composing)).unwrap_or(true);
        self.note_key_call(|| AndroidCall::LocalIme { composing: is_composing, remote });
        remote
    }

    /// Which stage shortcut (⌃⌥⌘←, ⌃⌥⌘→, ⌃⌥⌘W) a hardware key is, if it is one; the app then acts on it and keeps the key from the
    /// remote window.
    pub fn stage_shortcut(&self, scan_code: i32, key_code: i32, meta_state: i32, is_down: bool, is_repeat: bool) -> Option<StageShortcut> {
        let input = dm_client_core::hardware_keys::KeyInput { scan_code, key_code, meta_state, is_down, is_repeat };
        let base = self.keys.lock().map(|keys| keys.locked_flags()).unwrap_or(0);
        let shortcut = dm_client_core::hardware_keys::stage_shortcut(input, base);
        self.note_key_call(|| AndroidCall::StageShortcut { shortcut });
        shortcut.map(StageShortcut::from)
    }

    /// G-89: a hardware key reached the app (`ClientViewModel.dispatchHardwareKey`, the stage's view before the input method
    /// or the activity after it). While a test records the keys (`key_recorder`) it is noted with what follows for it up to
    /// `record_key_end`, and the answer is true; otherwise nothing is noted (the key is not even looked at).
    #[allow(clippy::too_many_arguments)] // the fields of one `KeyEvent`, as the bridge takes them
    pub fn record_key_begin(&self, is_after_ime: bool, key_code: i32, scan_code: i32, meta_state: i32, is_down: bool, repeat_count: i32, flags: i32, source: i32, descriptor: String, unicode_char: i32, event_time: i64) -> bool {
        let Some(recording) = crate::key_recorder::recording() else {
            if let Ok(mut pending) = self.key_record.lock() {
                *pending = None;
            }
            return false;
        };
        let device = crate::key_recorder::alias(&descriptor);
        let context = self.recording_context();
        // A new context line at the start of a recording and whenever it changed, what the keyboards had shown too: a row of
        // a recording then starts from the evidence the keys before it left.
        let new_context = self.recorded_context.lock().map(|mut last| {
            let current = (recording, context.clone());
            let is_new = last.as_ref() != Some(&current);
            *last = Some(current);
            is_new
        });
        let input = AndroidKeyIn {
            path: if is_after_ime { AndroidKeyPath::Activity } else { AndroidKeyPath::PreIme },
            key_code,
            scan_code,
            meta_state,
            action: if is_down { AndroidKeyAction::Down } else { AndroidKeyAction::Up },
            repeat_count,
            flags,
            source,
            device,
            unicode_char,
        };
        let pending = PendingKey { time: event_time, input, context: new_context.unwrap_or(false).then_some(context), calls: Vec::new() };
        self.key_record.lock().map(|mut slot| *slot = Some(pending)).is_ok()
    }

    /// G-89: the app is done with the key `record_key_begin` noted; `handled` is what it answered (the key goes no further).
    pub fn record_key_end(&self, handled: bool) {
        let Some(pending) = self.key_record.lock().ok().and_then(|mut slot| slot.take()) else { return };
        if let Some(context) = pending.context {
            crate::key_recorder::write(AndroidRecorderLine::Context { time: pending.time, context }.to_line());
        }
        let did = AndroidDid { calls: pending.calls, handled };
        crate::key_recorder::write(AndroidRecorderLine::Event { time: pending.time, input: pending.input, did }.to_line());
    }

    /// A key the software keyboard sent as an event (`KeyEvent.KEYCODE_*`: Return, Backspace, Tab, the arrows…), with the
    /// bar's modifiers on it as for a hardware key (A-25). False when the Mac has no key code for it.
    pub fn soft_key(&self, window_id: u32, android_key_code: i32, is_down: bool, is_repeat: bool) -> bool {
        let Some(key_code) = crate::stage_input::mac_key_code_for_android(android_key_code) else { return false };
        let events = self.keys.lock().map(|mut keys| keys.soft_key(key_code, is_down, is_repeat)).unwrap_or_default();
        self.send_events(window_id, events);
        true
    }

    /// A key of the keyboard drawn on the screen (A-75) went down: `usage` names it, `is_function_on` while fn is. A Mac server
    /// is told the type of the keyboard drawn first, as for a hardware one.
    pub fn screen_key_down(&self, window_id: u32, layout: Arc<crate::screen_keyboard::ScreenKeyboardLayout>, usage: i32, is_function_on: bool) {
        let layout = &layout.layout;
        let Some(key) = layout.keys.iter().find(|key| key.usage == usage) else { return };
        self.tell_keyboard_type(Some(layout.kind.keyboard_type()));
        let sent_as = if is_function_on { key.function_usage.unwrap_or(usage) } else { usage };
        let platform = platform_for_keys(&self.windows_server);
        let events = self.keys.lock().map(|mut keys| keys.screen_key_down(key, sent_as, layout.kind, platform)).unwrap_or_default();
        self.send_events(window_id, events);
    }

    /// A key of that keyboard went up; `usage` is what it went down as (its function usage with fn). `is_cancelled`: the system took
    /// the touch, which is no tap.
    pub fn screen_key_up(&self, window_id: u32, layout: Arc<crate::screen_keyboard::ScreenKeyboardLayout>, usage: i32, was_function_on: bool, is_cancelled: bool, time_millis: i64) {
        let Some(key) = layout.layout.keys.iter().find(|key| key.usage == usage) else { return };
        let sent_as = if was_function_on { key.function_usage.unwrap_or(usage) } else { usage };
        let events = self.keys.lock().map(|mut keys| keys.screen_key_up(sent_as, is_cancelled, time_millis as f64 / 1000.0)).unwrap_or_default();
        self.send_events(window_id, events);
    }

    /// A modifier of that keyboard was held for `screen_keyboard_hold_millis`: it is down on the remote machine from now on.
    pub fn screen_keys_hold(&self, window_id: u32) {
        let events = self.keys.lock().map(|mut keys| keys.screen_keys_hold()).unwrap_or_default();
        self.send_events(window_id, events);
    }

    /// One repeat of the key held there; false when none repeats any more.
    pub fn screen_key_repeat(&self, window_id: u32) -> bool {
        let events = self.keys.lock().ok().and_then(|mut keys| keys.screen_key_repeat());
        let repeats = events.is_some();
        self.send_events(window_id, events.unwrap_or_default());
        repeats
    }

    /// Whether the key that went down there repeats while it is held.
    pub fn is_screen_key_repeating(&self) -> bool {
        self.keys.lock().map(|keys| keys.is_screen_key_repeating()).unwrap_or(false)
    }

    /// The `KeyEvent.META_*` bits of the modifiers for the trackpad beside that keyboard: under a finger there, or locked.
    pub fn screen_pointer_meta_state(&self) -> i32 {
        let modifiers = self.keys.lock().map(|mut keys| keys.screen_pointer_modifiers()).unwrap_or(0);
        dm_client_core::on_screen_keyboard_input::meta_state(modifiers)
    }

    /// The modifiers that were tapped and Caps Lock, for drawing that keyboard.
    pub fn screen_keyboard_state(&self) -> Option<crate::screen_keyboard::ScreenKeyboardState> {
        self.keys.lock().ok().map(|keys| keys.screen_keyboard_state())
    }

    /// Lets go of the keys of that keyboard (the panel changes, the halves go): an attached keyboard's type applies again.
    pub fn release_screen_keys(&self, window_id: u32) {
        let events = self.keys.lock().map(|mut keys| keys.release_screen_keys()).unwrap_or_default();
        self.send_events(window_id, events);
        self.refresh_keyboard_type();
    }

    /// Lets go of the keys the keyboard holds and of the bar's locked modifiers on this window (it stops getting keys: the
    /// stage went, the app lost the focus).
    pub fn release_keys(&self, window_id: u32) {
        let events = self.keys.lock().map(|mut keys| keys.release_all()).unwrap_or_default();
        self.send_events(window_id, events);
    }

    /// The stage asks the server for the text caret's place (while the software keyboard covers part of the stage), or
    /// stops asking.
    pub fn set_caret_tracking(&self, window_id: u32, is_enabled: bool) {
        self.window_event(window_id, WindowEvent::CaretTracking(is_enabled));
    }

    /// Windows opened from now on keep their own size (keep mode) instead of being fitted to the stage.
    pub fn set_keeps_size_by_default(&self, keeps_size: bool) {
        self.keeps_size_by_default.store(keeps_size, Ordering::Relaxed);
    }

    /// Fit or keep for a window being viewed: becoming keep gives the window its own size back.
    pub fn set_keeps_window_size(&self, window_id: u32, keeps_size: bool) {
        let restored = self.window_sizes.lock().ok().and_then(|mut sizes| sizes.set_keeps_size(window_id, keeps_size, Instant::now()));
        if let Some(size) = restored {
            self.window_event(window_id, WindowEvent::Resized(size));
        }
    }

    /// Unlocks the server's screen with its login password (sent as it is; nothing is kept).
    pub fn unlock(&self, password: String) {
        self.handle.call(move |connection| connection.unlock(password));
    }

    /// The button of the message over a window: OK (W-45) keeps the message away while the window is open; Open Entire
    /// Screen (M-21) opens the entire screen that shows a system dialog.
    pub fn status_action(&self, window_id: u32) {
        self.window_event(window_id, WindowEvent::StatusAction);
    }

    /// The user agrees to control administrator windows and User Account Control prompts of this PC until the connection
    /// ends, or takes it back (W-136).
    pub fn set_elevated_input(&self, is_enabled: bool) {
        self.handle.call(move |connection| connection.set_elevated_input(is_enabled));
    }

    /// Connects again at once (the app came back to the foreground).
    pub fn reconnect_now(&self) {
        self.handle.call(|connection| connection.reconnect_now());
    }

    // MARK: The clipboard and the notifications (A-33)

    /// The server's clipboard, once: the app writes it to the device's clipboard (`clipboard_seq` says it changed).
    pub fn take_clipboard(&self) -> Option<ClipboardPayload> {
        self.inbox.lock().ok().and_then(|mut inbox| inbox.take_clipboard())
    }

    /// The notifications the server sent since the last call, oldest first (`notification_seq` says there are some).
    pub fn take_notifications(&self) -> Vec<RemoteNotificationItem> {
        self.inbox.lock().map(|mut inbox| inbox.take_notifications()).unwrap_or_default()
    }

    /// The user pasted on the stage: what they pasted becomes the server's clipboard and ⌘V is pressed in the window, as
    /// the iPad's paste button does. The server sets its pasteboard on its own thread, so ⌘V waits a moment: call this off
    /// the UI thread. False when there was nothing to send, or the window is not being viewed; the clipboard setting must
    /// be on for the server to get it (the app does not show the button otherwise).
    pub fn paste_clipboard(&self, window_id: u32, text: Option<String>, png: Option<Vec<u8>>) -> bool {
        let Some(content) = content_from_payload(text, png) else { return false };
        if self.key_of(window_id).is_none() {
            return false;
        }
        self.handle.call(move |connection| connection.send_clipboard(content));
        std::thread::sleep(PASTE_SETTLE);
        for is_down in [true, false] {
            self.window_event(
                window_id,
                WindowEvent::Input(InputEvent::Key { key_code: MAC_KEY_V, is_down, is_repeat: false, modifiers: dm_core::keymap::flags::COMMAND }),
            );
        }
        true
    }

    /// The user tapped notification `id` of this server: the server presses it or brings its app forward, and the window it
    /// answers with is opened (it reaches the app as `auto_open_seq`). While the connection is down the tap waits for it.
    pub fn open_notification(&self, id: u32, app_id: Option<String>) {
        self.handle.call(move |connection| connection.open_notification(id, app_id));
    }

    // MARK: Files and window pictures (A-34)

    /// Sends files (copied into the app's cache first, since a `content:` URI is not a path) to the window: the server drops
    /// them at its middle, or saves them when the app there takes none (the iPad's `Send Files…`). Progress and the end are
    /// in the snapshot's `transfers`.
    pub fn send_files(&self, window_id: u32, paths: Vec<String>) {
        let Some(key) = self.key_of(window_id) else { return };
        let paths: Vec<std::path::PathBuf> = paths.into_iter().map(std::path::PathBuf::from).collect();
        self.handle.call(move |connection| connection.send_files(key, dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 }, paths));
    }

    /// The user cancels a transfer listed in the snapshot.
    pub fn cancel_transfer(&self, transfer_id: u32) {
        self.handle.call(move |connection| connection.cancel_transfer(transfer_id));
    }

    /// Asks the server for a lossless picture of the window; `name` (the window's title, else its app) is kept with it for
    /// the file's name. It arrives as `picture_seq` and `take_picture`.
    ///
    /// Returns the request's ID (the `request_id` of the answer in `take_picture`), or 0 when nothing was asked (the window is not
    /// being viewed, or the server cannot take pictures). Only this request's answer is taken: an earlier one's is dropped. Not
    /// called on the UI thread: it waits for the driver.
    ///
    /// `attempt` is the app's own count of its requests and cancels, larger each time: the answer carries it, and a request
    /// that reaches the driver after a newer request or cancel does not take their place (review of 88e8c73..c31532d, R5).
    pub fn request_window_picture(&self, window_id: u32, name: String, attempt: u32) -> u32 {
        let Some(key) = self.key_of(window_id) else {
            if let Ok(mut inbox) = self.inbox.lock() {
                inbox.await_picture(attempt, None);
            }
            return 0;
        };
        let inbox = Arc::clone(&self.inbox);
        self.handle
            .query(move |connection| {
                let request_id = connection.request_picture_with_id(key, PictureAction::Save { name });
                // In the driver's own call, before it can read the answer.
                if let Ok(mut inbox) = inbox.lock() {
                    inbox.await_picture(attempt, request_id);
                }
                request_id
            })
            .flatten()
            .unwrap_or(0)
    }

    /// The answer to the picture waited for, once: its PNG, or why there is none.
    pub fn take_picture(&self) -> Option<PictureResult> {
        self.inbox.lock().ok().and_then(|mut inbox| inbox.take_picture())
    }

    /// The user stopped waiting for the picture: its answer is dropped when it comes (the transfer is not stopped, as on the iPad).
    /// `attempt` is the app's count after the cancel (see `request_window_picture`).
    pub fn cancel_picture(&self, attempt: u32) {
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.cancel_picture(attempt);
        }
    }

    /// Applies changed device choices to this connection without ending its streams. The keyboard layout takes effect
    /// when a new session is created, because it is part of the hello's identity.
    pub fn apply_settings(&self, settings: crate::settings::DeviceSettings) {
        let mut current = self.settings_store.as_ref().map(|store| store.client_settings()).unwrap_or_default();
        settings.apply_to(&mut current);
        self.handle.call(move |connection| connection.apply_settings(current));
    }

    /// Shows the video on a surface: `pointer` is what `NativeBridge.windowFromSurface` returned. The decoder takes
    /// the reference over (even when this fails), and asks the server for a key frame to start from. False off
    /// Android or for a null pointer.
    pub fn attach_window(&self, pointer: u64) -> bool {
        self.sink.attach_window(pointer)
    }

    /// Shows a dialog's video on its own surface (`pointer` as for `attach_window`). False for a window that is not a dialog
    /// (the dialog has closed meanwhile) or a null pointer.
    pub fn attach_dialog_window(&self, window_id: u32, pointer: u64) -> bool {
        let sink = self.dialogs.lock().ok().and_then(|dialogs| dialogs.sink_for_window(window_id));
        sink.is_some_and(|sink| sink.attach_window(pointer))
    }

    /// Stops drawing a dialog and waits until its decoder has let go of the surface. Call off the UI thread.
    pub fn detach_dialog_window(&self, window_id: u32) {
        let sink = self.dialogs.lock().ok().and_then(|dialogs| dialogs.sink_for_window(window_id));
        if let Some(sink) = sink {
            sink.detach_window();
        }
    }

    /// Stops drawing and waits until the decoder and its native window are released. Call off the UI thread before
    /// handing the same surface to another session.
    pub fn detach_window(&self) {
        self.sink.detach_window();
    }

    /// Closes the connection and ends the driver's thread. Safe to call twice.
    pub fn stop(&self) {
        self.pad.stop();
        self.sink.stop();
        let dialog_sinks = self.dialogs.lock().map(|dialogs| dialogs.sinks()).unwrap_or_default();
        for sink in dialog_sinks {
            sink.stop();
        }
        self.audio.stop();
        if let Some(driver) = self.driver.lock().ok().and_then(|mut driver| driver.take()) {
            driver.stop();
        }
    }
}

impl Session {
    /// Notes a call made for the hardware key being recorded (nothing is made when none is).
    fn note_key_call(&self, call: impl FnOnce() -> AndroidCall) {
        if let Ok(mut pending) = self.key_record.lock()
            && let Some(pending) = pending.as_mut()
        {
            pending.calls.push(call());
        }
    }

    /// The settings a key recording starts from (G-89): the server's platform, the keyboard layout setting, what each keyboard
    /// met so far was identified as and has shown, the bar's locked modifiers and the remapping rules for this server.
    fn recording_context(&self) -> AndroidContext {
        let server = platform_for_keys(&self.windows_server);
        let mut context = AndroidContext {
            server,
            keyboard_layout: Default::default(),
            identified: Default::default(),
            evidence: Default::default(),
            locked_modifiers: 0,
            remap_rules: Vec::new(),
        };
        if let Some(store) = &self.settings_store {
            // The keys of no device (an empty descriptor, `none` in a recording) have facts of their own too, and the layout
            // setting is there whatever keyboard was met.
            let keys_of_no_device = (String::new(), crate::key_recorder::alias(""));
            for (descriptor, name) in crate::key_recorder::aliases().into_iter().chain([keys_of_no_device]) {
                let (layout, identified, evidence) = store.keyboard_facts(&descriptor);
                context.keyboard_layout = layout;
                if let Some(identified) = identified {
                    context.identified.insert(name.clone(), identified);
                }
                if evidence != Default::default() {
                    context.evidence.insert(name, evidence);
                }
            }
        }
        if let Ok(keys) = self.keys.lock() {
            context.locked_modifiers = keys.locked_flags();
            context.remap_rules = keys.remap_rules(server);
        }
        context
    }

    /// A key of keyboard `descriptor` is about to be used: notes it as evidence of what the keyboard is and gives the layout
    /// that applies to that keyboard now (the default where there are no saved choices).
    fn layout_for_key(&self, descriptor: &str, input: &dm_client_core::hardware_keys::KeyInput, unicode_char: i32) -> dm_client_core::keyboard_identification::ResolvedLayout {
        let Some(store) = &self.settings_store else { return Default::default() };
        store.note_key(descriptor, input, unicode_char);
        store.resolve_layout(descriptor)
    }

    /// Gives the connection the keyboard type that applies (protocol 26) when it is not the one it has: a Mac server is told
    /// before the keys that follow (the connection's queue keeps the order), and a reconnect's hello carries it. `None`
    /// (nothing known) says nothing to the server but leaves the type out of a reconnect's hello, as a new session's.
    fn tell_keyboard_type(&self, wanted: Option<u32>) {
        let Ok(mut noted) = self.noted_keyboard_type.lock() else { return };
        if *noted == wanted {
            return;
        }
        *noted = wanted;
        self.handle.call(move |connection| connection.note_keyboard_type(wanted));
    }

    fn send_events(&self, window_id: u32, events: Vec<dm_protocol::InputEvent>) {
        for event in events {
            self.note_pointer(window_id, &event);
            self.window_event(window_id, WindowEvent::Input(event));
        }
    }

    /// Remembers where a pointer event was (the controller acts there; see `send_pads`).
    fn note_pointer(&self, window_id: u32, event: &dm_protocol::InputEvent) {
        use dm_protocol::InputEvent;
        let position = match event {
            InputEvent::MouseMove { position, .. }
            | InputEvent::MouseDown { position, .. }
            | InputEvent::MouseUp { position, .. }
            | InputEvent::MouseDrag { position, .. } => *position,
            InputEvent::Scroll { value } => value.position,
            _ => return,
        };
        if let Ok(mut pointers) = self.pointers.lock() {
            pointers.insert(window_id, position);
        }
    }

    /// Where the pointer last was in the window, and the modifiers the key palette holds: what the controller's clicks and
    /// wheel notches act with.
    fn pad_pointer_and_modifiers(&self, window_id: u32) -> (dm_protocol::NormalizedPoint, u64) {
        let pointer = self.pointers.lock().ok().and_then(|pointers| pointers.get(&window_id).copied()).unwrap_or(crate::pad::DEFAULT_KEYS_POINTER);
        let modifiers = self.keys.lock().map(|keys| keys.locked_flags()).unwrap_or(0);
        (pointer, modifiers)
    }

    fn refresh_activities(&self) {
        send_activities(&self.stage, &self.window_keys, &self.handle);
    }

    fn window_event(&self, window_id: u32, event: WindowEvent) {
        let key = self.window_keys.lock().ok().and_then(|keys| keys.get(&window_id).copied());
        if let Some(key) = key {
            self.handle.call(move |connection| connection.window_event(key, event));
        }
    }
}

/// The file name a saved picture is given (the window's name); a copied picture has none.
fn picture_name(action: PictureAction) -> String {
    match action {
        PictureAction::Save { name } => name,
        PictureAction::Copy => String::new(),
    }
}

/// Formats statistics without the `"Summary  "` / `"概要  "` label in compact style, carrying the worst line severity.
fn format_overlay(content: &OverlayContent) -> (String, OverlaySeverity) {
    let lines = content.lines();
    let text = if content.is_compact {
        lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
    } else {
        content.text()
    };
    let severity = lines.iter().map(|line| line.severity).fold(OverlaySeverity::Normal, |acc, next| match (acc, next) {
        (OverlaySeverity::Critical, _) | (_, Severity::Critical) => OverlaySeverity::Critical,
        (OverlaySeverity::Warning, _) | (_, Severity::Warning) => OverlaySeverity::Warning,
        _ => OverlaySeverity::Normal,
    });
    (text, severity)
}

fn closed_snapshot() -> Snapshot {
    Snapshot {
        controls: None,
        state: ConnectionState::Closed,
        server_name: String::new(),
        platform: ServerKind::Unknown,
        windows: Vec::new(),
        apps: Vec::new(),
        is_loading_windows: false,
        encoding: None,
        menu_revision: 0,
        auto_open_seq: 0,
        auto_opened_window: None,
        closed_seq: 0,
        closed_windows: Vec::new(),
        staged_open_seq: 0,
        staged_opened_window: None,
        rebind_seq: 0,
        clipboard_seq: 0,
        notification_seq: 0,
        notification_opened_seq: 0,
        notification_opened_window: None,
        picture_seq: 0,
        transfers: Vec::new(),
        transfer_summaries: Vec::new(),
        accepts_file_drops: false,
        can_take_pictures: false,
        supports_widgets: false,
        controls_elevated_windows: None,
        widgets: crate::widgets::WidgetSnapshot::default(),
        dialogs: Vec::new(),
        cursor_revision: 0,
        overlays: Vec::new(),
        window_statuses: Vec::new(),
        status_display_window: None,
        is_session_inactive: false,
        window_sizes: Vec::new(),
        carets: Vec::new(),
        server_stream: None,
        app_count: 0,
        last_error: None,
        clock_offset_ms: None,
        is_screen_locked: false,
        has_virtual_gamepad: false,
        can_unlock: false,
        video: VideoSummary::default(),
        decoder: DecoderSummary::default(),
        audio: AudioSummary::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    struct CountingListener(AtomicUsize);

    impl SessionListener for CountingListener {
        fn changed(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn pointer_moved(&self) {}
    }

    fn session_to(port: u16, listener: Arc<dyn SessionListener>) -> Arc<Session> {
        let config = SessionConfig {
            host: "127.0.0.1".into(),
            port,
            pairing_code: "000000".into(),
            device_name: "test".into(),
            display_scale: 2.0,
            preferred_languages: Vec::new(),
            supports_hevc: true,
            max_video_width: None,
            max_video_height: None,
            plays_audio: true,
            plays_entire_computer: false,
            data_directory: std::env::temp_dir().join(format!("deskmelt-session-test-{}", std::process::id())).to_string_lossy().into_owned(),
        };
        Session::new(config, listener, None, None).unwrap()
    }

    fn send_control(stream: &mut TcpStream, message: dm_protocol::ControlMessage) {
        stream.write_all(&dm_protocol::encode(&dm_protocol::WireMessage::Control(message)).unwrap()).unwrap();
    }

    const TEST_ENCODING: dm_protocol::EncodingProfile =
        dm_protocol::EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };

    /// The server's side of the start: reads the hello and answers it.
    fn greet(stream: &mut TcpStream, instance: uuid::Uuid) {
        assert!(matches!(read_control(stream), dm_protocol::ControlMessage::Hello { .. }));
        send_control(stream, dm_protocol::ControlMessage::HelloAck { value: dm_protocol::HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "test".into(),
            default_encoding: TEST_ENCODING, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![]), server_instance_id: Some(instance), server_build: None, pairing_code: None, supports_controls_only: None,
        } });
    }

    fn test_stream(stream_id: u32, window_id: u32) -> dm_protocol::ControlMessage {
        let window = serde_json::from_value(serde_json::json!({ "windowID": window_id, "processID": 1, "appName": "Test", "title": "", "frame": [[0, 0], [640, 480]] })).unwrap();
        dm_protocol::ControlMessage::StreamStarted { value: StreamStarted { stream_id, window, encoding: TEST_ENCODING, parent_stream_id: None, video_canvas_size: None } }
    }

    /// Reads what the client sends up to the message that fits.
    fn wait_for_message(stream: &mut TcpStream, fits: &dyn Fn(&dm_protocol::ControlMessage) -> bool) {
        while !fits(&read_control(stream)) {}
    }

    fn wait_until(session: &Session, what: &str, ready: &dyn Fn(&Snapshot) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !ready(&session.snapshot()) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A port nothing listens on: bind, note the port, close.
    fn unused_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    #[test]
    fn a_connection_that_is_refused_is_reported_and_the_listener_hears_of_it() {
        let listener = Arc::new(CountingListener(AtomicUsize::new(0)));
        let session = session_to(unused_port(), listener.clone());
        let mut state = session.snapshot().state;
        for _ in 0..100 {
            if !matches!(state, ConnectionState::Connecting) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            state = session.snapshot().state;
        }
        assert!(matches!(state, ConnectionState::Failed { .. } | ConnectionState::Reconnecting { .. }), "{state:?}");
        assert!(listener.0.load(Ordering::SeqCst) > 0, "the listener was never told");
        assert!(session.snapshot().windows.is_empty());
        session.stop();
    }

    #[test]
    fn after_stop_the_snapshot_says_closed_and_stop_can_be_repeated() {
        let session = session_to(unused_port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        session.stop();
        session.stop();
        assert_eq!(session.snapshot().state, ConnectionState::Closed);
    }

    fn read_control(stream: &mut TcpStream) -> dm_protocol::ControlMessage {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut header = [0; dm_protocol::HEADER_SIZE];
        stream.read_exact(&mut header).unwrap();
        let (kind, size) = dm_protocol::parse_header(&header).unwrap();
        let mut payload = vec![0; size];
        stream.read_exact(&mut payload).unwrap();
        match dm_protocol::decode(kind, &payload).unwrap() {
            dm_protocol::WireMessage::Control(message) => message,
            other => panic!("expected control, got {other:?}"),
        }
    }

    fn read_audio_mode(stream: &mut TcpStream) -> AudioMode {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let dm_protocol::ControlMessage::SetAudio { mode } = read_control(stream) {
                return mode;
            }
        }
        panic!("no audio mode was sent");
    }

    #[test]
    fn changing_sound_reaches_all_existing_sessions_including_one_connected_with_sound_off() {
        use crate::settings::{SettingsStore, SoundMode};
        use dm_protocol::{ControlMessage, EncodingProfile, HelloAck, PROTOCOL_VERSION, WireMessage};

        let directory = std::env::temp_dir().join(format!("deskmelt-live-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let store = SettingsStore::new(directory.to_string_lossy().into_owned());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peers = Vec::new();
        let mut sessions = Vec::new();
        for plays_audio in [false, true] {
            let session = Session::new(SessionConfig {
                host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port(),
                pairing_code: uuid::Uuid::new_v4().to_string(), device_name: "test".into(), display_scale: 1.0,
                preferred_languages: Vec::new(), supports_hevc: false, max_video_width: None, max_video_height: None,
                plays_audio, plays_entire_computer: false,
                data_directory: directory.to_string_lossy().into_owned(),
            }, Arc::new(CountingListener(AtomicUsize::new(0))), None, Some(store.clone())).unwrap();
            let (mut peer, _) = listener.accept().unwrap();
            assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
            let ack = ControlMessage::HelloAck { value: HelloAck {
                protocol_version: PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "test".into(),
                default_encoding: EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 },
                supported_codecs: vec![VideoCodec::H264], server_platform: None, capabilities: Some(vec![]),
                server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
            } };
            peer.write_all(&dm_protocol::encode(&WireMessage::Control(ack)).unwrap()).unwrap();
            assert_eq!(read_audio_mode(&mut peer), if plays_audio { AudioMode::ViewedApps } else { AudioMode::Off });
            sessions.push(session);
            peers.push(peer);
        }
        for (sound, mode) in [(SoundMode::EntireComputer, AudioMode::EntireMac), (SoundMode::Off, AudioMode::Off), (SoundMode::ViewedApps, AudioMode::ViewedApps)] {
            let mut next = store.settings();
            next.sound = sound;
            assert!(store.update(next.clone()));
            for session in &sessions { session.apply_settings(next.clone()); }
            for peer in &mut peers { assert_eq!(read_audio_mode(peer), mode); }
        }
        for session in sessions { session.stop(); }
        drop(peers);
        assert_eq!(SettingsStore::new(directory.to_string_lossy().into_owned()).settings().sound, SoundMode::ViewedApps);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn window_status_clears_on_unlock_and_stop_viewing() {
        use dm_protocol::{ControlMessage, EncodingProfile, HelloAck, RemoteSessionState, WireMessage};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let mut send = |message| peer.write_all(&dm_protocol::encode(&WireMessage::Control(message)).unwrap()).unwrap();
        send(ControlMessage::HelloAck { value: HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "test".into(),
            default_encoding: encoding, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![ServerCapability::ScreenUnlock]), server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
        } });
        let window: dm_protocol::WindowInfo = serde_json::from_value(serde_json::json!({
            "windowID": 7, "processID": 1, "appName": "Test", "title": "test", "frame": [[0,0],[640,480]]
        })).unwrap();
        send(ControlMessage::WindowList { value: vec![window.clone()] });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 1, window, encoding, parent_stream_id: None, video_canvas_size: None } });
        for (locked, on_console, expected) in [(true, true, Some(true)), (false, true, None), (false, false, Some(false))] {
            send(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: locked, is_on_console: on_console, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let snapshot = session.snapshot();
                let matches = snapshot.window_statuses.first().map(|status| status.can_unlock) == expected;
                if matches && snapshot.is_session_inactive == !on_console { break; }
                assert!(Instant::now() < deadline, "statuses={:?}", snapshot.window_statuses);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        session.stop_viewing(7);
        assert!(session.snapshot().window_statuses.is_empty());
        session.stop();
    }

    #[test]
    fn the_servers_clipboard_and_notifications_reach_the_app_and_a_paste_sends_clipboard_then_command_v() {
        use dm_protocol::{
            ClipboardContent, ClipboardRepresentation, ControlMessage, EncodingProfile, HelloAck, RemoteNotification, WireMessage,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let mut writer = peer.try_clone().unwrap();
        let mut send = |message| writer.write_all(&dm_protocol::encode(&WireMessage::Control(message)).unwrap()).unwrap();
        send(ControlMessage::HelloAck { value: HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "Studio".into(),
            default_encoding: encoding, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![ServerCapability::Notifications]), server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
        } });
        let window: dm_protocol::WindowInfo = serde_json::from_value(serde_json::json!({
            "windowID": 7, "processID": 1, "appName": "Test", "title": "test", "frame": [[0,0],[640,480]]
        })).unwrap();
        send(ControlMessage::WindowList { value: vec![window.clone()] });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 1, window, encoding, parent_stream_id: None, video_canvas_size: None } });
        send(ControlMessage::Clipboard { value: ClipboardContent { representations: vec![ClipboardRepresentation { uti: "public.utf8-plain-text".into(), data: b"from the server".to_vec() }] } });
        send(ControlMessage::RemoteNotification { value: RemoteNotification { id: 3, app_id: None, app_name: "Mail".into(), title: "Hi".into(), body: "There".into() } });
        send(ControlMessage::NotificationOpened { id: 3, window_id: Some(7) });

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snapshot = session.snapshot();
            if snapshot.clipboard_seq == 1 && snapshot.notification_seq == 1 && snapshot.notification_opened_seq == 1 {
                assert_eq!(snapshot.notification_opened_window, Some(7));
                break;
            }
            assert!(Instant::now() < deadline, "clipboard={} notifications={} opened={}", snapshot.clipboard_seq, snapshot.notification_seq, snapshot.notification_opened_seq);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(session.take_clipboard().and_then(|payload| payload.text).as_deref(), Some("from the server"));
        assert_eq!(session.take_clipboard(), None);
        let notifications = session.take_notifications();
        assert_eq!(notifications.len(), 1);
        assert_eq!((notifications[0].id, notifications[0].title.as_str(), notifications[0].server_name.as_str()), (3, "Hi", "Studio"));
        assert!(session.take_notifications().is_empty());

        // Nothing to paste, or a window that is not viewed: nothing is sent.
        assert!(!session.paste_clipboard(7, None, None));
        assert!(!session.paste_clipboard(99, Some("x".into()), None));
        assert!(session.paste_clipboard(7, Some("pasted".into()), None));
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while seen.len() < 3 && Instant::now() < deadline {
            match read_control(&mut peer) {
                ControlMessage::Clipboard { value } => seen.push(format!("clipboard:{}", String::from_utf8_lossy(&value.representations[0].data))),
                ControlMessage::Input { event: dm_protocol::InputEvent::Key { key_code, is_down, modifiers, .. }, .. } => {
                    assert_eq!((key_code, modifiers), (0x09, dm_core::keymap::flags::COMMAND));
                    seen.push(format!("v:{is_down}"));
                }
                _ => {}
            }
        }
        assert_eq!(seen, ["clipboard:pasted", "v:true", "v:false"]);
        session.stop();
    }

    #[test]
    fn a_window_picture_arrives_through_the_inbox_and_a_refused_send_is_listed_for_its_window() {
        use dm_protocol::{
            ControlMessage, EncodingProfile, FileItem, FileItemKind, FileOffer, FilePacket, FilePurpose, HelloAck, NormalizedPoint, WireMessage,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let mut writer = peer.try_clone().unwrap();
        let mut send = |message: WireMessage| writer.write_all(&dm_protocol::encode(&message).unwrap()).unwrap();
        send(WireMessage::Control(ControlMessage::HelloAck { value: HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "Studio".into(),
            default_encoding: encoding, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![ServerCapability::Screenshot, ServerCapability::FileDrop]), server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
        } }));
        let window: dm_protocol::WindowInfo = serde_json::from_value(serde_json::json!({
            "windowID": 7, "processID": 1, "appName": "Test", "title": "test", "frame": [[0,0],[640,480]]
        })).unwrap();
        send(WireMessage::Control(ControlMessage::WindowList { value: vec![window.clone()] }));
        send(WireMessage::Control(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 1, window, encoding, parent_stream_id: None, video_canvas_size: None } }));
        let wait_for = |what: &str, ready: &dyn Fn(&Snapshot) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !ready(&session.snapshot()) {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // Being listed is not enough: a picture can be asked for only once the stream has started, which comes later.
        wait_for("the window being viewed", &|_| session.key_of(7).is_some());

        // The picture: asked for, offered, accepted, delivered in one packet.
        let asked = session.request_window_picture(7, "Notes".into(), 1);
        let request_id = loop {
            if let ControlMessage::RequestScreenshot { request_id, .. } = read_control(&mut peer) { break request_id; }
        };
        assert_eq!(asked, request_id, "the app gets the wire's request ID");
        send(WireMessage::Control(ControlMessage::OfferFiles { value: FileOffer {
            transfer_id: 0x8000_0001,
            items: vec![FileItem { relative_path: "w.png".into(), kind: FileItemKind::File {}, size: 3, modified_at: None, is_executable: false }],
            total_bytes: 3,
            purpose: FilePurpose::Screenshot { request_id },
        } }));
        loop {
            if let ControlMessage::FileOfferAnswer { is_accepted, .. } = read_control(&mut peer) { assert!(is_accepted); break; }
        }
        send(WireMessage::File(FilePacket { transfer_id: 0x8000_0001, item_index: 0, offset: 0, data: vec![1, 2, 3] }));
        wait_for("the picture", &|snapshot| snapshot.picture_seq == 1);
        let picture = session.take_picture().unwrap();
        assert_eq!((picture.request_id, picture.attempt, picture.name.as_str(), picture.png, picture.error), (request_id, 1, "Notes", Some(vec![1, 2, 3]), None));
        assert_eq!(session.take_picture(), None);

        // A send the server refuses is listed for the window it was sent to, with the reason.
        let file = std::env::temp_dir().join(format!("deskmelt-send-{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"hello").unwrap();
        session.send_files(7, vec![file.to_string_lossy().into_owned()]);
        let transfer_id = loop {
            if let ControlMessage::OfferFiles { value } = read_control(&mut peer) {
                assert!(matches!(value.purpose, FilePurpose::Drop { stream_id: 1, position: NormalizedPoint { x, y } } if x == 0.5 && y == 0.5));
                break value.transfer_id;
            }
        };
        send(WireMessage::Control(ControlMessage::FileOfferAnswer { transfer_id, is_accepted: false, reason: Some("Not supported".into()) }));
        wait_for("the refused transfer", &|snapshot| snapshot.transfers.iter().any(|item| item.state == crate::TransferState::Failed));
        let items = session.snapshot().transfers;
        assert_eq!((items[0].window_id, items[0].detail.as_str()), (7, "Not supported"));
        // The row that ended goes by itself after a few seconds (the iPad's TransferList).
        let deadline = Instant::now() + dm_client_core::transfer_list::FINAL_DISPLAY + Duration::from_secs(2);
        while !session.snapshot().transfers.is_empty() {
            assert!(Instant::now() < deadline, "timed out waiting for the ended row to go");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_file(file);
        session.stop();
    }

    /// The review 5e8901e..59d5f2d (agy R3): the stage goes on with the ID it opened the window with.
    #[test]
    fn a_window_whose_native_tab_changed_keeps_its_id_and_size_on_the_stage() {
        use dm_protocol::{ControlMessage, EncodingProfile, HelloAck, WindowChanged};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let mut reader = peer.try_clone().unwrap();
        let mut send = |message| peer.write_all(&dm_protocol::encode(&dm_protocol::WireMessage::Control(message)).unwrap()).unwrap();
        send(ControlMessage::HelloAck { value: HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "test".into(),
            default_encoding: encoding, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![]), server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
        } });
        let window = |id: u32, title: &str, width: u32| -> dm_protocol::WindowInfo {
            serde_json::from_value(serde_json::json!({ "windowID": id, "processID": 1, "appName": "Test", "title": title, "frame": [[0, 0], [width, 480]] })).unwrap()
        };
        let wait_for = |what: &str, ready: &dyn Fn(&Snapshot) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !ready(&session.snapshot()) {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        send(ControlMessage::WindowList { value: vec![window(7, "One", 640)] });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 1, window: window(7, "One", 640), encoding, parent_stream_id: None, video_canvas_size: None } });
        wait_for("the window", &|_| session.key_of(7).is_some());
        send(ControlMessage::WindowChanged { value: WindowChanged { stream_id: 1, window: window(12, "Two", 800), is_minimized: false, video_canvas_size: None } });
        // One card with the tab's title, before the server lists its windows again and after it, and it is the open window's.
        let cards = |snapshot: &Snapshot| snapshot.windows.iter().map(|w| (w.window_id, w.title.clone(), w.is_listed, w.is_open, w.thumbnail_bytes)).collect::<Vec<_>>();
        let card = |thumbnail_bytes: u32| vec![(7, "Two".to_string(), true, true, thumbnail_bytes)];
        wait_for("the new size", &|snapshot| snapshot.window_sizes.iter().any(|size| size.window_id == 7 && size.width == 800.0));
        wait_for("the tab in the list", &|snapshot| cards(snapshot) == card(0));
        send(ControlMessage::Thumbnail { window_id: 12, jpeg: vec![1, 2, 3] });
        wait_for("the tab's picture", &|snapshot| cards(snapshot) == card(3));
        assert_eq!(session.thumbnail(7), Some(vec![1, 2, 3]));
        send(ControlMessage::WindowList { value: vec![window(12, "Two", 800), window(20, "Other", 640)] });
        wait_for("the list", &|snapshot| snapshot.windows.len() == 2);
        assert!(cards(&session.snapshot()).contains(&card(3)[0]));
        // The remote window to close is the one the server knows.
        let card_before = session.snapshot().windows.into_iter().find(|w| w.window_id == 7).unwrap();
        assert_eq!(card_before.remote_id, 12);
        session.close_remote(card_before.remote_id);
        while !matches!(read_control(&mut reader), ControlMessage::CloseRemoteWindow { window_id: 12 }) {}
        // The tab of before is a window of its own again: two cards.
        send(ControlMessage::WindowList { value: vec![window(12, "Two", 800), window(7, "One", 640)] });
        wait_for("both windows", &|snapshot| snapshot.windows.iter().map(|w| w.window_id).eq([12, 7]) || snapshot.windows.iter().map(|w| w.window_id).eq([7, 12]));
        // The review 1230eaa..ba6c972 (codex R2, R3): the card of the tab on the stage is the stage's window, whatever asks for it.
        let stage_ids = |snapshot: &Snapshot| {
            let mut ids: Vec<_> = snapshot.windows.iter().map(|w| (w.window_id, w.stage_id, w.is_open)).collect();
            ids.sort_unstable();
            ids
        };
        assert_eq!(stage_ids(&session.snapshot()), [(7, 7, false), (12, 7, true)]);
        // The review ba6c972..1a6a7df (codex R1, agy R1): each of them is closed by the server's ID. Also from a card read before
        // the tab was dragged out (the review 1a6a7df..bd4f175, codex R1): its `window_id` is the other window's by now.
        session.close_remote(card_before.remote_id);
        for card in session.snapshot().windows.iter().filter(|w| w.window_id != 20) { session.close_remote(card.remote_id); }
        let mut expected = vec![12];
        expected.extend(session.snapshot().windows.iter().map(|w| w.window_id).filter(|&id| id != 20));
        for expected in expected {
            let closed = loop {
                if let ControlMessage::CloseRemoteWindow { window_id } = read_control(&mut reader) { break window_id; }
            };
            assert_eq!(closed, expected);
        }
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 2, window: window(20, "Other", 640), encoding, parent_stream_id: None, video_canvas_size: None } });
        wait_for("the other window", &|_| session.key_of(20).is_some());
        session.open_window(20);
        assert_eq!(session.stage.shown_stream(), 2);
        session.open_window(12);
        assert_eq!((session.stage.shown_window(), session.stage.shown_stream()), (Some(7), 1));
        session.open_window(20);
        // The server answers with the ID it has.
        send(ControlMessage::NotificationOpened { id: 1, window_id: Some(12) });
        wait_for("the notification's window", &|snapshot| snapshot.notification_opened_seq == 1);
        assert_eq!(session.snapshot().notification_opened_window, Some(7));
        send(ControlMessage::WindowOpenedByInput { window: window(12, "Two", 800) });
        wait_for("the window of the user's operation", &|snapshot| snapshot.notification_opened_seq == 2);
        assert_eq!(session.snapshot().notification_opened_window, Some(7));
        // None of this asked for another stream, and the view that ends is the stage's.
        session.stop_viewing(12);
        loop {
            match read_control(&mut reader) {
                ControlMessage::OpenStream { value } => panic!("asked for window {}", value.window_id),
                ControlMessage::CloseStream { stream_id } => {
                    assert_eq!(stream_id, 1);
                    break;
                }
                _ => {}
            }
        }
        assert!(session.key_of(7).is_none());
        wait_for("no view of it", &|snapshot| !snapshot.windows.iter().any(|w| w.is_open));
        session.stop();
    }

    /// The review ba6c972..1a6a7df (codex R4): the × of the bar while the window's stream is on its way.
    #[test]
    fn a_window_stopped_before_its_stream_came_does_not_come_back() {
        use dm_protocol::ControlMessage;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        greet(&mut peer, uuid::Uuid::new_v4());
        wait_until(&session, "the connection", &|snapshot| matches!(snapshot.state, ConnectionState::Connected));
        session.open_window(7);
        session.stop_viewing(7);
        wait_for_message(&mut peer, &|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 7));
        send_control(&mut peer, test_stream(1, 7));
        wait_for_message(&mut peer, &|message| matches!(message, ControlMessage::CloseStream { stream_id: 1 }));
        assert!(session.key_of(7).is_none());
        assert_eq!(session.snapshot().auto_open_seq, 0, "the app would show it again");
        // Asked for again before it came: it is the user's.
        session.open_window(7);
        session.stop_viewing(7);
        session.open_window(7);
        wait_for_message(&mut peer, &|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 7));
        send_control(&mut peer, test_stream(2, 7));
        wait_until(&session, "the window", &|_| session.key_of(7).is_some());
        assert_eq!(session.snapshot().auto_open_seq, 0);
        session.stop();
    }

    /// The review ba6c972..1a6a7df (codex R3): watched in Picture in Picture, a reconnect changes nothing on the server.
    #[test]
    fn a_reconnect_brings_no_window_to_the_front_after_the_focus_was_resigned() {
        use dm_protocol::ControlMessage;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let instance = uuid::Uuid::new_v4();
        let mut peer = listener.accept().unwrap().0;
        greet(&mut peer, instance);
        for (stream_id, window_id) in [(1, 7), (2, 20)] {
            send_control(&mut peer, test_stream(stream_id, window_id));
            wait_until(&session, "the window", &|_| session.key_of(window_id).is_some());
            session.focus_window(window_id);
        }
        for (resigns, expected) in [(false, vec![12]), (true, vec![])] {
            if resigns { session.resign_focus(); }
            // What was asked for before is done once the server hears of something later.
            session.quit_app("marker".into());
            wait_for_message(&mut peer, &|message| matches!(message, ControlMessage::QuitApp { .. }));
            drop(peer);
            wait_until(&session, "the loss", &|snapshot| !matches!(snapshot.state, ConnectionState::Connected));
            session.reconnect_now();
            peer = listener.accept().unwrap().0;
            greet(&mut peer, instance);
            send_control(&mut peer, test_stream(11, 7));
            send_control(&mut peer, test_stream(12, 20));
            let mut focused = Vec::new();
            let mut key_frames = 0;
            loop {
                match read_control(&mut peer) {
                    ControlMessage::RequestKeyFrame { .. } => {
                        key_frames += 1;
                        // The focus of the last one comes after its key frame, and before this.
                        if key_frames == 2 { session.quit_app("marker".into()); }
                    }
                    ControlMessage::FocusWindow { stream_id } => focused.push(stream_id),
                    ControlMessage::QuitApp { .. } => break,
                    _ => {}
                }
            }
            assert_eq!(focused, expected, "resigned: {resigns}");
        }
        session.stop();
    }

    /// The review 1a6a7df..bd4f175: a child stopped in the list of open windows (codex R2), and the app away without Picture in
    /// Picture (agy R1).
    #[test]
    fn only_the_window_the_user_works_in_comes_to_the_front() {
        use dm_protocol::ControlMessage;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let instance = uuid::Uuid::new_v4();
        let mut peer = listener.accept().unwrap().0;
        greet(&mut peer, instance);
        let child = |stream_id, window_id, parent| {
            let ControlMessage::StreamStarted { mut value } = test_stream(stream_id, window_id) else { unreachable!() };
            value.parent_stream_id = Some(parent);
            ControlMessage::StreamStarted { value }
        };
        for (message, window_id) in [(test_stream(1, 10), 10), (child(2, 11, 1), 11), (child(3, 12, 1), 12), (test_stream(4, 20), 20)] {
            send_control(&mut peer, message);
            wait_until(&session, "the window", &|_| session.key_of(window_id).is_some());
        }
        // What the server was told to bring to the front up to now.
        let focused = |peer: &mut TcpStream| {
            session.quit_app("marker".into());
            let mut focused = Vec::new();
            loop {
                match read_control(peer) {
                    ControlMessage::FocusWindow { stream_id } => focused.push(stream_id),
                    ControlMessage::QuitApp { .. } => return focused,
                    _ => {}
                }
            }
        };
        session.focus_window(20);
        session.stop_viewing(11);
        assert_eq!(focused(&mut peer), [4], "the parent of a child nobody works in stays where it is");
        session.resign_focus();
        session.stop_viewing(12);
        assert!(focused(&mut peer).is_empty(), "nor while the stage is another server's");
        session.focus_window(20);
        assert_eq!(focused(&mut peer), [4]);
        session.set_app_in_background(true);
        assert!(focused(&mut peer).is_empty());
        session.set_app_in_background(false);
        assert!(focused(&mut peer).is_empty(), "nothing was held back");
        session.set_app_in_background(true);
        drop(peer);
        wait_until(&session, "the loss", &|snapshot| !matches!(snapshot.state, ConnectionState::Connected));
        session.reconnect_now();
        peer = listener.accept().unwrap().0;
        greet(&mut peer, instance);
        send_control(&mut peer, test_stream(11, 10));
        send_control(&mut peer, test_stream(12, 20));
        for _ in 0..2 { wait_for_message(&mut peer, &|message| matches!(message, ControlMessage::RequestKeyFrame { .. })); }
        assert!(focused(&mut peer).is_empty(), "the user is away");
        session.set_app_in_background(false);
        assert_eq!(focused(&mut peer), [12], "once, for the window the user worked in");
        session.stop();
    }

    #[test]
    fn a_dialog_stream_is_listed_over_its_parent_and_is_not_an_automatic_open() {
        use dm_protocol::{ControlMessage, EncodingProfile, HelloAck};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let session = session_to(listener.local_addr().unwrap().port(), Arc::new(CountingListener(AtomicUsize::new(0))));
        let (mut peer, _) = listener.accept().unwrap();
        assert!(matches!(read_control(&mut peer), ControlMessage::Hello { .. }));
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let mut send = |message| peer.write_all(&dm_protocol::encode(&dm_protocol::WireMessage::Control(message)).unwrap()).unwrap();
        send(ControlMessage::HelloAck { value: HelloAck {
            protocol_version: dm_protocol::PROTOCOL_VERSION, server_id: uuid::Uuid::new_v4(), server_name: "test".into(),
            default_encoding: encoding, supported_codecs: vec![VideoCodec::H264], server_platform: None,
            capabilities: Some(vec![]), server_instance_id: Some(uuid::Uuid::new_v4()), server_build: None, pairing_code: None, supports_controls_only: None,
        } });
        let window = |id: u32, frame: serde_json::Value| -> dm_protocol::WindowInfo {
            serde_json::from_value(serde_json::json!({ "windowID": id, "processID": 1, "appName": "Test", "title": "t", "frame": frame })).unwrap()
        };
        // The window list describes it without its close button.
        let settings_listed = || window(9, serde_json::json!([[120, 80], [500, 400]]));
        let parent = window(7, serde_json::json!([[100, 50], [640, 480]]));
        let dialog = window(8, serde_json::json!([[200, 150], [300, 200]]));
        // A settings window with a close button: a stage of its own (P-child-stage), not a dialog.
        let mut settings = window(9, serde_json::json!([[120, 80], [500, 400]]));
        settings.title = "Settings".into();
        settings.app_name = "Settings Helper".into();
        settings.close_button_origin = Some(dm_protocol::Point { x: 12.0, y: 6.0 });
        settings.button_background = Some(dm_protocol::RgbColor { red: 0.9, green: 0.8, blue: 0.7 });
        send(ControlMessage::WindowList { value: vec![parent.clone()] });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 1, window: parent.clone(), encoding, parent_stream_id: None, video_canvas_size: None } });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 2, window: dialog, encoding, parent_stream_id: Some(1), video_canvas_size: None } });
        send(ControlMessage::StreamStarted { value: StreamStarted { stream_id: 3, window: settings, encoding, parent_stream_id: Some(1), video_canvas_size: None } });
        let deadline = Instant::now() + Duration::from_secs(3);
        let snapshot = loop {
            let snapshot = session.snapshot();
            if !snapshot.dialogs.is_empty() && snapshot.staged_open_seq == 1 {
                break snapshot;
            }
            assert!(Instant::now() < deadline, "the dialog and the settings window were not listed");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(snapshot.dialogs, [DialogInfo { window_id: 8, parent_window_id: 7, offset_x: 100.0, offset_y: 100.0, width: 300.0, height: 200.0 }]);
        // The settings window is one window after its parent, of the parent's app, with its button; no card (the list
        // lacks it), and the app is told it opened.
        assert_eq!(snapshot.staged_opened_window, Some(9));
        let summaries: Vec<(u32, bool, Option<u32>)> = snapshot.windows.iter().map(|w| (w.window_id, w.is_listed, w.parent_window_id)).collect();
        assert_eq!(summaries, [(7, true, None), (9, false, Some(7))]);
        let staged = &snapshot.windows[1];
        assert_eq!((staged.title.as_str(), staged.app_name.as_str(), staged.is_open), ("Settings", "Test", true));
        assert_eq!((staged.button_x, staged.button_y, staged.frame_width), (Some(12.0), Some(6.0), 500.0));
        // Once the list has it too, it is still one window, with its button.
        let mut listed = settings_listed();
        listed.window_id = 9;
        send(ControlMessage::WindowList { value: vec![parent.clone(), listed] });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let windows = session.snapshot().windows;
            if windows.iter().any(|w| w.window_id == 9 && w.is_listed) {
                assert_eq!(windows.iter().filter(|w| w.window_id == 9).count(), 1);
                assert_eq!(windows.iter().find(|w| w.window_id == 9).map(|w| (w.button_x, w.parent_window_id)), Some((Some(12.0), Some(7))));
                break;
            }
            assert!(Instant::now() < deadline, "the list did not come");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Only the parent was opened by the connection itself; a dialog never takes the stage.
        assert_eq!(snapshot.auto_opened_window, Some(7));
        assert_eq!(snapshot.auto_open_seq, 1);
        // The server's cursor reaches every window being viewed, with its hot spot, and changes the snapshot's revision.
        assert_eq!(snapshot.cursor_revision, 0);
        send(ControlMessage::Cursor { value: dm_protocol::CursorImage {
            png: vec![9, 9, 9],
            size: Size { width: 16.0, height: 24.0 },
            hot_spot: dm_protocol::Point { x: 2.0, y: 3.0 },
        } });
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.snapshot().cursor_revision < 2 {
            assert!(Instant::now() < deadline, "the cursor did not arrive");
            std::thread::sleep(Duration::from_millis(10));
        }
        let sprite = session.cursor_sprite(7).expect("the parent has the cursor");
        assert_eq!((sprite.png.as_slice(), sprite.width, sprite.height, sprite.hot_x, sprite.hot_y), (&[9u8, 9, 9][..], 16.0, 24.0, 2.0, 3.0));
        assert!(session.cursor_sprite(8).is_some(), "so has the dialog");
        // The settings window's close button (A-65): closing it on the remote machine, then stopping to view it alone.
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let next_close = |peer: &mut TcpStream| loop {
            match read_control(peer) {
                message @ (ControlMessage::CloseRemoteWindow { .. } | ControlMessage::CloseStream { .. }) => break message,
                _ => continue,
            }
        };
        session.close_remote(9);
        assert_eq!(next_close(&mut peer), ControlMessage::CloseRemoteWindow { window_id: 9 });
        session.focus_window(9);
        session.stop_viewing(9);
        assert_eq!(next_close(&mut peer), ControlMessage::CloseStream { stream_id: 3 });
        // The parent is brought to the front on the remote machine, where the dialog stays open.
        let focus = loop {
            match read_control(&mut peer) {
                message @ ControlMessage::FocusWindow { .. } => break message,
                _ => continue,
            }
        };
        assert_eq!(focus, ControlMessage::FocusWindow { stream_id: 1 });
        let snapshot = session.snapshot();
        assert!(snapshot.windows.iter().find(|w| w.window_id == 9).is_none_or(|w| !w.is_open), "no longer open");
        assert_eq!(snapshot.dialogs.len(), 1, "the dialog stays");
        session.stop_viewing(8);
        assert_eq!(next_close(&mut peer), ControlMessage::CloseStream { stream_id: 2 });
        assert!(session.snapshot().dialogs.is_empty());
        session.stop();
    }

    #[test]
    fn compact_overlay_drops_summary_label_and_keeps_severity() {
        use dm_client_core::overlay::Line;
        let content = OverlayContent {
            summary: Some(Line { label: "概要".into(), text: "60 fps  55 ms".into(), severity: Severity::Warning }),
            is_compact: true,
            ..Default::default()
        };
        assert_eq!(format_overlay(&content), ("60 fps  55 ms".into(), OverlaySeverity::Warning));

        let critical = OverlayContent {
            summary: Some(Line { label: "Summary".into(), text: "30 fps  120 ms".into(), severity: Severity::Critical }),
            is_compact: true,
            ..Default::default()
        };
        assert_eq!(format_overlay(&critical), ("30 fps  120 ms".into(), OverlaySeverity::Critical));
    }
}
