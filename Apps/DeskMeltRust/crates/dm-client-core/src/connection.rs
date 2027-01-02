//! `DMClient/HostConnection.swift`: the connection to one DeskMelt server as a state machine without I/O.
//!
//! The machine is told what happened (`transport_ready`, `message`, `closed`, `timer_fired`, a user's action, an event of
//! a window) and answers with `Output`s to carry out (send a message, open or close the TCP connection, set a timer, do
//! something to a window). The caller (`driver::Driver` on a thread of its own, or a test) does them and tells the
//! machine what came of them. That keeps the part that is hard to get right (the reconnect, the windows that wait for
//! their stream, streams numbered per connection) free of threads, sockets and sleeping, so that it is tested by
//! stepping through it.
//!
//! Windows are `WindowKey`s the machine numbers itself; the platform makes a local window for each `OpenWindow` and reports
//! what happens to it as `WindowEvent`s. Timers: setting a timer replaces the earlier one of the same kind, and
//! `CancelTimer` clears it.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use dm_protocol::{
    AudioMode, CursorImage, ElementAction, ElementQuery, ElementSnapshot, EncodingProfile, Hello, InputEvent,
    LaunchableApp, OpenStream, PROTOCOL_VERSION, Rect, RemoteSessionState, ServerCapability, ServerPlatform, Size,
    StreamActivity, StreamStarted, VideoCodec, WindowChanged, WindowInfo,
};
use dm_protocol::{ControlMessage, HelloAck, ServerBuild, WidgetInfo, WidgetList, WidgetPictureRequest};
use uuid::Uuid;

use crate::session_status::ElevatedInput;
use crate::app_icon_cache::CachedIcon;
use crate::clock::ClockOffsetEstimator;
use crate::control_follow::{self, Choice, ControlFollow};
use crate::overlay::{self, Language, OverlayContent, StreamStats};
use crate::reconnect;
use crate::server_color;
use crate::widget_refresh::{self, WidgetRefresh};
use crate::widget_selection;
use crate::window_list::WindowListHistory;
use crate::settings::{ClientSettings, OverlayCorner, WindowBorder};

/// The rules are `reconnect.rs`'s (shared with the Swift `ReconnectPolicy`).
pub use crate::reconnect::{
    ATTEMPT_TIMEOUT as RECONNECT_ATTEMPT_TIMEOUT, DELAYS as RECONNECT_DELAYS, MAX_ATTEMPTS as MAX_RECONNECT_ATTEMPTS, REATTACH_TIMEOUT,
};
pub const WINDOW_LIST_REFRESH_DELAY: Duration = Duration::from_millis(400);
pub const PING_INTERVAL: Duration = Duration::from_secs(1);
/// A connected server that has said nothing for this long is taken for gone: it answers every ping, once a second. TCP alone
/// takes many minutes to notice a server that was restarted, or went out of reach, without closing the connection (the
/// Android client stayed "connected" for over five minutes after the Mac server was redeployed, A-20).
pub const SILENCE_LIMIT: Duration = Duration::from_secs(10);

/// How long a notification waits for the icon of its app (the Mac client's `notificationIconWait`).
const NOTIFICATION_ICON_WAIT: Duration = Duration::from_millis(700);
/// A thumbnail that never comes (it failed) must not hold the checks of the kept icons back for good.
pub const ICON_CHECK_FALLBACK_DELAY: Duration = Duration::from_secs(2);
/// How many requests for kept icons may be on their way at once.
pub const MAXIMUM_ICON_CHECKS_IN_FLIGHT: usize = 4;
const THUMBNAIL_PIXEL_SIZE: i64 = 320;
/// How often a shown widget refresh is ticked (`WidgetRefresh::tick`).
const WIDGET_TICK: Duration = Duration::from_millis(500);
/// Windows closed whose stream may still get a key release.
const REMEMBERED_CLOSED_STREAMS: usize = 16;
/// A picture is a window; this is far above any real one and keeps a wrong server from filling the disk.
const MAX_PICTURE_BYTES: u64 = 256 << 20;

/// A local window, numbered by the connection.
pub type WindowKey = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// The connection dropped after it had worked; windows stay open and are reattached when it is back.
    Reconnecting { attempt: u32 },
    Failed(String),
    Closed,
}

/// Why a remote window cannot be used right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowStatus {
    /// The connection dropped; DeskMelt is reconnecting.
    Reconnecting,
    /// The remote Mac's screen is locked: input reaches its lock screen.
    Locked,
    /// The remote computer is locked and cannot be unlocked from here.
    LockedAtServer,
    /// Another user's session is on the remote machine's display.
    SessionInactive,
    /// The server cannot send this window input (it runs as administrator on a Windows server that does not; W-45).
    /// The user can dismiss it (`HostConnection::status_action`).
    InputBlocked,
    /// The same, on a PC that lets clients control such windows (W-136): asks for the user's consent
    /// (`HostConnection::set_elevated_input`), which holds until the connection ends. The user can dismiss it.
    ElevatedWindowConsent,
    /// Windows shows a secure desktop (a User Account Control prompt, W-104): no input reaches any window until the
    /// prompt is answered at the PC.
    SecureDesktopAtServer,
    /// The same, on a PC that lets clients answer the prompt (W-136): asks for the user's consent.
    ElevatedPromptConsent,
    /// The user agreed, and the prompt can be answered on the entire screen, which the button opens
    /// (`HostConnection::status_action`). Never shown over an entire screen.
    ElevatedPromptOnDisplay,
    /// A system dialog of another process that no window shows is on the server's screen (M-21): the window's button
    /// opens the entire screen that shows it (`HostConnection::status_action`). Never shown over an entire screen.
    SystemDialog,
}

impl WindowStatus {
    /// The message has an Allow button (`WindowEvent::ElevatedConsent`).
    pub fn asks_for_consent(self) -> bool {
        matches!(self, Self::ElevatedWindowConsent | Self::ElevatedPromptConsent)
    }

    pub fn message(self, language: Language) -> &'static str {
        match self {
            Self::Reconnecting => crate::localized::tr(language, "Reconnecting…"),
            Self::Locked => crate::localized::tr(language, "The remote machine is locked."),
            Self::LockedAtServer => crate::localized::tr(language, "The remote computer is locked. Unlock it at the computer."),
            Self::SessionInactive => crate::localized::tr(language, "The remote machine's session is not active (another user is on its display)."),
            Self::InputBlocked => crate::localized::tr(language, "This window runs as administrator on the remote PC, so DeskMelt cannot send it keys or clicks, and the close button in its picture does not work. To close it, use Close on Remote Machine in the window list."),
            Self::SecureDesktopAtServer => crate::localized::tr(language, "A security prompt (such as User Account Control) is open on the remote computer. Answer it at the computer."),
            Self::ElevatedWindowConsent => crate::localized::tr(language, "This window runs as administrator on the remote PC. Allow this device to control administrator windows and User Account Control prompts on that PC until it disconnects?"),
            Self::ElevatedPromptConsent => crate::localized::tr(language, "A security prompt (such as User Account Control) is open on the remote PC. Allow this device to answer such prompts and control administrator windows on that PC until it disconnects?"),
            Self::ElevatedPromptOnDisplay => crate::localized::tr(language, "A security prompt (such as User Account Control) is open on the remote PC. Open the entire screen to answer it."),
            Self::SystemDialog => crate::localized::tr(language, "A system dialog is open on the remote Mac. Open the entire screen to answer it."),
        }
    }
}

/// The colour of a window's inner border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderColor {
    Accent,
    /// An index into the six server colours.
    Server { index: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timer {
    /// Time to open the next connection.
    Reconnect,
    /// The connection being opened did not answer in time.
    ReconnectAttempt,
    /// The windows still waiting for their stream are gone.
    Reattach,
    WindowListRefresh,
    /// The thumbnails have not all come, but the kept icons are checked anyway (`ICON_CHECK_FALLBACK_DELAY`).
    IconChecks,
    Ping,
    /// More file chunks may go out (a pump handed out as many as it may at once).
    FilePump,
    /// The notifications waiting for the icon of their app are shown without it (`NOTIFICATION_ICON_WAIT`).
    NotificationIcon,
    /// The widgets are on screen: time to see whether their pictures are due (`WIDGET_TICK`, G-102).
    WidgetRefresh,
}

/// What the client tells the server about itself, and what the platform can do.
#[derive(Clone, Debug)]
pub struct ClientIdentity {
    pub app_version: String,
    pub device_name: String,
    pub keyboard_type: Option<u32>,
    /// The windows can show a video larger than the window (`StreamStarted::video_canvas_size`).
    pub accepts_video_canvas: bool,
    /// The largest picture the decoder takes (G-59), told to the servers in the hello so that they fit the video into it;
    /// none when the decoder has no limit worth reporting.
    pub max_video_size: Option<dm_core::video_limit::VideoSizeLimit>,
    /// The client draws the server's pointer where `RemotePointer` puts it (G-118).
    pub draws_remote_pointer: bool,
    /// The scale of the main display; streams are never captured above it.
    pub main_display_scale: f64,
    pub language: Language,
    /// The client plays sound; without it the server is asked for none.
    pub plays_audio: bool,
    /// Local decoder configuration support; this is not a wire capability or a guarantee for every frame size.
    pub supports_hevc: bool,
    /// Where the files the server sends (window pictures, the files of a drag out) are staged, one folder per transfer;
    /// none where the platform cannot receive them (such an offer is refused).
    pub incoming_root: Option<std::path::PathBuf>,
    /// The free bytes of the volume that holds a folder (which exists), or none where the platform cannot tell (G-84).
    pub free_bytes: Option<fn(&std::path::Path) -> Option<u64>>,
    /// Opens a window of its own the user's operation brought up on the server (`WindowOpenedByInput`, G-100). The MCP
    /// helper does not: automation opens what it asks for.
    pub opens_windows_from_input: bool,
}

/// What a file transfer of this connection is for (the owner tag of `FileTransferEndpoint`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileTag {
    /// Files dropped on the window of `stream_id`.
    Drop { stream_id: u32 },
    /// A window picture asked for with `request_id`, to be done with `action`.
    Picture { request_id: u32, action: PictureAction },
    /// The files of a drag out (`drag_id`) of the window of `stream_id`.
    DragOut { drag_id: u32, stream_id: u32 },
}

/// A window is opened for a stream, with how to show it at once.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenWindow {
    pub key: WindowKey,
    pub started: StreamStarted,
    /// The window of the stream this one is a dialog of.
    pub parent: Option<WindowKey>,
    pub server_platform: ServerPlatform,
    pub host_name: String,
    /// `host:port`.
    pub host_key: String,
    pub shows_statistics: bool,
    pub statistics_corner: OverlayCorner,
    pub border: Option<BorderColor>,
    pub cursor: Option<CursorImage>,
    pub status: Option<WindowStatus>,
    /// The status has an Open Entire Screen button (as in `WindowCommand::ShowStatus`).
    pub can_open_display: bool,
    /// The PNG of the remote app's icon, when it is known already (`WindowCommand::SetAppIcon` brings it otherwise).
    pub app_icon: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowCommand {
    /// Bring it to the front.
    Present,
    /// A message over the video (reconnecting, locked …; `None` removes it). `can_open_display`: it has an Open Entire
    /// Screen button (`HostConnection::status_action`; M-21 a system dialog, M-20 the lock screen).
    ShowStatus { status: Option<WindowStatus>, can_open_display: bool },
    /// A window of a stream that came back after a reconnect gets the new stream of the same remote window.
    Rebind(StreamStarted),
    ApplyChange(WindowChanged),
    BeginWindowDrag,
    /// Where the server's pointer is in the window while another client moves it; `None` takes it away (G-118, only when
    /// `ClientIdentity::draws_remote_pointer`).
    SetRemotePointer(Option<dm_protocol::NormalizedPoint>),
    ShowCaret { rect: Option<Rect>, font_size: Option<f64> },
    SetCursor(CursorImage),
    ShowOverlay(OverlayContent),
    SetStatisticsVisible(bool),
    SetStatisticsCorner(OverlayCorner),
    SetBorder(Option<BorderColor>),
    /// The remote app's icon (PNG) arrived: for the window's icon and the taskbar.
    SetAppIcon(Vec<u8>),
    /// A file transfer of this window (files dropped on it) made progress or ended.
    ShowTransfer(crate::transfers::TransferUpdate),
    /// The server's answer to `WindowEvent::ProbeDragOut`: the files the remote drag holds, or None when it holds none.
    DragOutOffered { drag_id: u32, items: Option<Vec<dm_protocol::FileItem>> },
    /// The remote app's menu bar (Mac servers): the window shows it as its menu.
    SetMenus(Vec<dm_protocol::RemoteMenuItem>),
    /// A submenu was (re)read: its items replace the stored ones.
    UpdateMenu { path: Vec<dm_protocol::MenuPathElement>, items: Vec<dm_protocol::RemoteMenuItem> },
    /// Close the local window (the remote one is not touched).
    Close,
}

/// The server's identity after a successful hello, for the saved servers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedServer {
    pub host: String,
    pub port: u16,
    pub pairing_code: String,
    pub name: String,
    pub server_id: Uuid,
    pub server_platform: ServerPlatform,
}

/// What to do with a window picture once it has arrived (the Mac client's Remote › Copy / Save Window Picture).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureAction {
    Copy,
    /// The file is named after the window (`name`: its title, else its app; may be empty), as the Mac client names it (W-78).
    Save { name: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// Open a TCP connection to the server and call `transport_ready` when it is up (or `closed` when it fails).
    Connect,
    /// Close the TCP connection; `closed` follows.
    Disconnect,
    Send(ControlMessage),
    SetTimer { timer: Timer, after: Duration },
    CancelTimer(Timer),
    OpenWindow(Box<OpenWindow>),
    Window { key: WindowKey, command: WindowCommand },
    RecordServer(RecordedServer),
    /// Local history epoch; never sent over the network.
    WindowHistorySession(Option<Uuid>),
    /// Record only if the platform has successfully created/presented this local window.
    WindowPresented { key: WindowKey, window_id: u32, process_id: i32 },
    /// The server's clipboard changed: the platform puts it on its own clipboard (only while `shares_clipboard`).
    Clipboard(dm_protocol::ClipboardContent),
    /// `server clock - client clock`, for the video and audio that measure their delay with it.
    ClockOffset(Option<i64>),
    /// The server's sound starts (or starts again with another packet length): the player is built from the format.
    AudioStarted(dm_protocol::AudioFormat),
    /// The server's sound ended; `last_error` says why.
    AudioEnded,
    /// The PNG asked for with `request_picture` is in (`None`: the staged file could not be read): the platform does `action`.
    PictureReceived { request_id: u32, action: PictureAction, png: Option<Vec<u8>> },
    /// The PNG asked for with `request_picture` will not come (refused, failed, cancelled or the connection ended).
    PictureFailed { request_id: u32, action: PictureAction, reason: String },
    /// A screenshot failed before the server offered a file. Also sets `last_error` for GUI clients.
    ScreenshotFailed { request_id: u32, reason: String },
    /// The files of a drag out that was probed (`FilePurpose::DragOut`) are in (the path of each item of the offer, by index)
    /// or will not come; the platform uses them and, when it is done with the drag, calls `drag_out_done`.
    DragOutReceived { drag_id: u32, result: Result<Vec<std::path::PathBuf>, String> },
    /// The server answered a click on notification `id` (`notificationOpened`) with the window to show, or none. The
    /// window itself is opened by the connection; this tells a platform that wants the outcome (the MCP helper).
    NotificationOpened { id: u32, window_id: Option<u32> },
    /// The user's operation brought up a window of its own on the server (`WindowOpenedByInput`, G-100). The connection
    /// has asked for it already (when `ClientIdentity::opens_windows_from_input`); this tells a platform that puts a new
    /// window forward (Android's stage).
    WindowOpenedByInput { window_id: u32 },
    /// The server sent an icon that is not what was known (or none, for an app that had one), or the app's date moved on
    /// with the same icon: the platform keeps it, with `modified_at` (the date the server listed the app with), for the
    /// next connection (`app_icon_cache`), or drops its copy when `png` is `None`.
    AppIconChanged { host_key: String, bundle_id: String, png: Option<Vec<u8>>, modified_at: Option<i64> },
    /// A notification appeared on the server: the platform shows it (with the app's icon PNG when it is known).
    Notification { notification: dm_protocol::RemoteNotification, server_name: String, icon: Option<Vec<u8>> },
    /// A chunk of a file being sent: written as a `file` frame.
    SendFile(dm_protocol::FilePacket),
    /// Response to `request_elements`.
    ElementTree { request_id: u32, snapshot: ElementSnapshot },
    /// Failure response to `request_elements`.
    ElementsFailed { request_id: u32, reason: String },
    /// Response to `perform_element_action` (`error` is `None` on success).
    ElementActionResult { request_id: u32, error: Option<String> },
    /// Response to `request_logs`.
    Logs { request_id: u32, lines: Vec<String>, truncated: bool },
    /// Failure response to `request_logs`.
    LogsFailed { request_id: u32, reason: String },
}

/// What happens to a local window.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    /// The user (or the system) closed it.
    Closed,
    /// It became the key window: the server brings the remote one to the front.
    Focused,
    /// It stopped being the key window.
    Unfocused,
    Input(InputEvent),
    /// New size in points.
    Resized(Size),
    DisplayScaleChanged(f64),
    Minimized(bool),
    /// An Option-click on the close button, or the setting: close the remote window as well.
    CloseRemote,
    CaretTracking(bool),
    /// The window is shown, kept in the background or not watched (protocol 24): the server sends fewer frames, or none.
    Activity(StreamActivity),
    /// The pointer left the window during a forwarded left drag, at this (clamped) position: ask the server whether the
    /// remote drag carries files.
    ProbeDragOut(dm_protocol::NormalizedPoint),
    /// The local drag of pulled-out files ended without a drop: the server cancels the remote drag.
    EndDragOut(u32),
    Unlock(String),
    /// The button of the message over the window (`HostConnection::status_action`): the OK of
    /// `WindowStatus::InputBlocked`, the Open Entire Screen of `WindowStatus::SystemDialog`, the Not Now of
    /// `WindowStatus::ElevatedWindowConsent`.
    StatusAction,
    /// The Allow of a message that asks for consent (`WindowStatus::asks_for_consent`, W-136).
    ElevatedConsent,
}

#[derive(Clone, Debug)]
struct WindowRecord {
    window_id: u32,
    /// The window the stream shows now: another one once a native tab took the place of the first.
    current_id: u32,
    process_id: i32,
    is_display: bool,
    bundle_id: Option<String>,
    parent_stream_id: Option<u32>,
    /// None while the window waits for its stream (after a reconnect).
    stream_id: Option<u32>,
    is_open: bool,
    is_key: bool,
    display_scale: f64,
    includes_own_apps: Option<bool>,
    /// What the platform last said of the window's use; said again to the new stream after a reconnect.
    activity: StreamActivity,
    /// The server cannot send the window input (`WindowInfo::is_input_blocked`, W-45).
    is_input_blocked: bool,
    /// The user dismissed the message that says so; kept while the window stays open, across reconnects.
    is_notice_dismissed: bool,
    /// The question for the consent (W-136) got Not Now: until the connection ends, as the consent itself.
    is_consent_postponed: bool,
}

pub struct HostConnection {
    host: String,
    port: u16,
    pairing_code: String,
    identity: ClientIdentity,
    settings: ClientSettings,
    now: Box<dyn Fn() -> u64 + Send>,
    /// When the server last said anything (`now`'s time), for `SILENCE_LIMIT`.
    last_heard: u64,
    outputs: Vec<Output>,

    state: State,
    server_name: Option<String>,
    default_encoding: Option<EncodingProfile>,
    server_platform: ServerPlatform,
    capabilities: Option<Vec<ServerCapability>>,
    /// The server process the open windows came from: after it restarts, their window IDs may name other windows.
    server_instance_id: Option<Uuid>,
    server_build: Option<ServerBuild>,
    windows: Vec<WindowInfo>,
    thumbnails: HashMap<u32, Vec<u8>>,
    apps: Vec<LaunchableApp>,
    app_icons: HashMap<String, Option<Vec<u8>>>,
    launching_apps: BTreeSet<String>,
    /// Only unsent local launcher requests, never replayed after a transport failure.
    pending_app_launches: Vec<String>,
    /// Window pictures asked for and not yet offered, by request ID.
    pictures: std::collections::HashMap<u32, PictureAction>,
    /// The transfer of each window picture that was offered, by request ID (to cancel it with the picture).
    picture_transfers: HashMap<u32, u32>,
    /// The picture `cancel_picture` is cancelling: the end of its transfer is not a failure to report.
    cancelling_picture: Option<u32>,
    next_picture_id: u32,
    next_element_request_id: u32,
    next_log_request_id: u32,
    pending_own_apps: HashMap<u32, Option<bool>>,
    /// Every file transfer of this connection, in both directions: files dropped on windows on their way to the server, and
    /// the pictures and drag-out files the server sends (`FileTag` says what each is for).
    files: dm_core::file_transfer_endpoint::FileTransferEndpoint<FileTag>,
    /// Drags out of remote windows that were probed and not over yet: drag ID → stream. The server's offers of files
    /// for a drag are accepted only for these.
    drag_outs: HashMap<u32, u32>,
    next_drag_id: u32,
    /// App names of the notifications shown, by ID, for "<app> has no window to show."
    notification_apps: std::collections::VecDeque<(u32, String)>,
    /// Notifications of apps whose icon has been asked for and has not come yet: shown when it comes, or after
    /// `NOTIFICATION_ICON_WAIT` (`Timer::NotificationIcon`), as the Mac client waits for the icon before it posts one.
    pending_notifications: Vec<dm_protocol::RemoteNotification>,
    is_notification_timer_set: bool,
    /// The platform shows the icon of the app (`wait_for_notification_icons`); without it nothing waits.
    waits_for_notification_icons: bool,
    /// A click that came while the connection was down: sent when it is back.
    pending_notification_open: Option<(u32, Option<String>)>,
    last_error: Option<String>,
    session_state: Option<RemoteSessionState>,
    /// The user agreed to control administrator windows and User Account Control prompts of this PC (W-136). For one
    /// connection only: asked again after a reconnect, and when the PC took its permission back in between.
    has_elevated_consent: bool,

    next_key: WindowKey,
    records: HashMap<WindowKey, WindowRecord>,
    /// The windows that have a stream on the current connection.
    streams: HashMap<u32, WindowKey>,
    /// Windows waiting for their stream after a reconnect, by remote window ID.
    pending_reattach: HashMap<u32, WindowKey>,
    closed_streams: VecDeque<(WindowKey, u32)>,
    encodings: HashMap<u32, EncodingProfile>,
    overlays: HashMap<u32, OverlayContent>,
    server_stats: HashMap<u32, dm_protocol::ServerStreamStats>,
    /// What the client last measured of each stream (`video_stats`), for the idle values (G-78).
    client_stats: HashMap<u32, StreamStats>,
    audio_line: Option<crate::overlay::Line>,
    last_audio_stats: Option<crate::overlay::AudioStats>,
    clock: ClockOffsetEstimator,
    remote_cursor: Option<CursorImage>,
    has_connected: bool,
    is_disconnecting: bool,
    /// Counts the connections that were answered with `helloAck`.
    connection_generation: u64,
    requested_icons: HashSet<String>,
    /// Apps whose icon the server has answered for. A request still open when the connection ended is asked again after
    /// the next app list.
    answered_icons: HashSet<String>,
    /// Apps with a kept icon, which is only checked again: the requests wait until the window thumbnails are here and
    /// then go a few at a time. A Windows server answers requests one after the other and replies share the one
    /// connection with the thumbnails and the video, so a burst of icons would hold back the windows the user came for.
    deferred_icon_checks: Vec<String>,
    /// Whether the server's list of windows has come on this connection. Until it has, an empty `windows` is not "no
    /// windows": the server may still be making the list (a Mac with many apps takes seconds).
    has_window_list: bool,
    /// What the window cards are sorted by besides the settings (the order of the last opened): the thumbnails are asked
    /// for in the order the cards are shown. Handed over by the platform, which keeps the history.
    window_history: WindowListHistory,
    /// The `LaunchableApp.modified_at` each kept icon was made for (from the cache, or what the server last said): an app
    /// listed with that date has the icon already, so it is not asked for at all.
    icon_dates: HashMap<String, i64>,
    icon_checks_in_flight: HashSet<String>,
    /// The windows whose thumbnail was asked for and has not come.
    pending_thumbnails: HashSet<u32>,
    /// Set when the thumbnails are here, or the fallback timer ran out; reset when the connection ends.
    can_check_icons: bool,
    is_icon_check_timer_set: bool,
    /// The windows whose stream was asked for, also after a reconnect, and has not come: none is asked for twice.
    pending_open_window_ids: HashSet<u32>,
    /// Those of them only "Headless Mode" asked for: nobody wants them once the mode is over.
    controls_open_window_ids: HashSet<u32>,
    /// Those nobody wants any more: the stream is closed when it comes, unless the window is asked for again before.
    abandoned_open_window_ids: HashSet<u32>,
    /// The app is not on the screen: no window comes to the front on the server until the user is back (`set_user_away`).
    is_user_away: bool,
    is_focus_held_back: bool,
    /// The windows the user opened while they waited for their stream after a reconnect: that goes into the history.
    opened_while_waiting: HashSet<u32>,
    /// The top-level streams closed here on this connection: a child of theirs that was on its way is closed as well.
    closed_parent_streams: HashSet<u32>,
    /// Monotonic sequence bumped on every `WindowList` message received (even identical lists).
    window_list_seq: u64,
    /// Monotonic sequence bumped on every `AppList` message received (even identical/empty lists).
    app_list_seq: u64,
    /// The server's desktop widgets (G-102): the last list on this connection, none before the first.
    widget_list: Option<WidgetList>,
    /// The latest picture of each widget of `widget_list` with its revision, kept apart from the window thumbnails.
    widget_pictures: HashMap<u32, (Vec<u8>, u64)>,
    widget_refresh: WidgetRefresh,
    /// Whether the widgets on screen are the picker's (all of them) rather than the chosen ones.
    widgets_for_picker: bool,
    /// The widget keys the user chose for this server, in their order (the platform keeps them in `widget_selection::Store`).
    widget_keys: Vec<String>,
    widget_picture_count: u64,

    /// "Headless Mode" (G-118): this client works the server and shows no picture. What its input goes to; none while the
    /// mode is off.
    controls: Option<ControlFollow>,
    /// The server tells what the other clients show and takes `SetControlsOnly` (one that does not would close the
    /// connection at the unknown message).
    supports_controls_only: bool,
}

impl HostConnection {
    /// An empty `pairing_code` is the caller's to fill in from the saved one.
    pub fn new(host: &str, port: u16, pairing_code: &str, identity: ClientIdentity, settings: ClientSettings) -> Self {
        Self::with_clock(host, port, pairing_code, identity, settings, Box::new(crate::clock::now))
    }

    /// `now`: the client's monotonic clock in nanoseconds (the pings carry it).
    pub fn with_clock(
        host: &str,
        port: u16,
        pairing_code: &str,
        identity: ClientIdentity,
        settings: ClientSettings,
        now: Box<dyn Fn() -> u64 + Send>,
    ) -> Self {
        let mut configuration = dm_core::file_transfer_endpoint::Configuration::new(dm_protocol::files::CLIENT_IDS);
        if let Some(free_bytes) = identity.free_bytes {
            configuration.free_bytes = free_bytes;
        }
        let files = dm_core::file_transfer_endpoint::FileTransferEndpoint::new(configuration);
        Self {
            host: host.to_string(),
            port,
            pairing_code: pairing_code.to_string(),
            identity,
            settings,
            last_heard: now(),
            now,
            outputs: Vec::new(),
            state: State::Connecting,
            server_name: None,
            default_encoding: None,
            server_platform: ServerPlatform::MacOs,
            capabilities: None,
            server_instance_id: None,
            server_build: None,
            windows: Vec::new(),
            thumbnails: HashMap::new(),
            apps: Vec::new(),
            app_icons: HashMap::new(),
            launching_apps: BTreeSet::new(),
            pending_app_launches: Vec::new(),
            pictures: std::collections::HashMap::new(),
            next_picture_id: 1,
            next_element_request_id: 1,
            next_log_request_id: 1,
            pending_own_apps: HashMap::new(),
            picture_transfers: HashMap::new(),
            cancelling_picture: None,
            files,
            drag_outs: HashMap::new(),
            next_drag_id: 1,
            notification_apps: std::collections::VecDeque::new(),
            pending_notifications: Vec::new(),
            is_notification_timer_set: false,
            waits_for_notification_icons: false,
            pending_notification_open: None,
            last_error: None,
            session_state: None,
            has_elevated_consent: false,
            next_key: 1,
            records: HashMap::new(),
            streams: HashMap::new(),
            pending_reattach: HashMap::new(),
            closed_streams: VecDeque::new(),
            encodings: HashMap::new(),
            overlays: HashMap::new(),
            server_stats: HashMap::new(),
            client_stats: HashMap::new(),
            audio_line: None,
            last_audio_stats: None,
            clock: ClockOffsetEstimator::default(),
            remote_cursor: None,
            has_connected: false,
            is_disconnecting: false,
            connection_generation: 0,
            requested_icons: HashSet::new(),
            answered_icons: HashSet::new(),
            deferred_icon_checks: Vec::new(),
            has_window_list: false,
            window_history: WindowListHistory::default(),
            icon_dates: HashMap::new(),
            icon_checks_in_flight: HashSet::new(),
            pending_thumbnails: HashSet::new(),
            can_check_icons: false,
            is_icon_check_timer_set: false,
            pending_open_window_ids: HashSet::new(),
            controls_open_window_ids: HashSet::new(),
            abandoned_open_window_ids: HashSet::new(),
            is_user_away: false,
            is_focus_held_back: false,
            opened_while_waiting: HashSet::new(),
            closed_parent_streams: HashSet::new(),
            window_list_seq: 0,
            app_list_seq: 0,
            widget_list: None,
            widget_pictures: HashMap::new(),
            widget_refresh: WidgetRefresh::new(),
            widgets_for_picker: false,
            widget_keys: Vec::new(),
            widget_picture_count: 0,
            controls: None,
            supports_controls_only: false,
        }
    }

    // MARK: What the platform reads

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Identifies the server across reconnects and launches: `host:port`.
    pub fn host_key(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn display_name(&self) -> &str {
        self.server_name.as_deref().unwrap_or(&self.host)
    }

    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    pub fn default_encoding(&self) -> Option<&EncodingProfile> {
        self.default_encoding.as_ref()
    }

    /// What the server runs on; a Mac until `helloAck` says otherwise.
    pub fn server_platform(&self) -> ServerPlatform {
        self.server_platform
    }

    /// The keyboard type to type with is known or has changed (protocol 26; `wanted` is `ResolvedLayout::keyboard_type`, `None`
    /// when nothing is known). A Mac server is told before the keys that follow; the hello of a reconnect carries it too. A
    /// Windows server does not use it and gets nothing. The same value again does nothing. `None` sends nothing (the protocol
    /// cannot take a type back) but leaves it out of a reconnect's hello, as a new connection's would be (Android's "Forget
    /// Result", G-98; review of 88e8c73..c31532d, R20). The Windows client always gives a type.
    pub fn note_keyboard_type(&mut self, wanted: Option<u32>) {
        let Some(wanted) = wanted else {
            self.identity.keyboard_type = None;
            return;
        };
        if self.identity.keyboard_type == Some(wanted) {
            return;
        }
        self.identity.keyboard_type = Some(wanted);
        if self.state == State::Connected && self.server_platform != ServerPlatform::Windows {
            self.send(ControlMessage::SetKeyboardType { keyboard_type: wanted });
        }
    }

    /// Which build the server runs; None from a server that does not say.
    pub fn server_build(&self) -> Option<&ServerBuild> {
        self.server_build.as_ref()
    }

    /// What the server can do; everything until `helloAck` says otherwise.
    pub fn supports(&self, capability: ServerCapability) -> bool {
        self.capabilities.as_ref().is_none_or(|list| list.contains(&capability))
    }

    pub fn windows(&self) -> &[WindowInfo] {
        &self.windows
    }

    pub fn window_list_seq(&self) -> u64 {
        self.window_list_seq
    }

    /// Whether the server offers its desktop widgets (protocol 29): only a Mac server that says so.
    pub fn supports_widgets(&self) -> bool {
        self.state == State::Connected && self.capabilities.as_ref().is_some_and(|list| list.contains(&ServerCapability::Widgets))
    }

    /// The server's last widget list on this connection.
    pub fn widget_list(&self) -> Option<&WidgetList> {
        self.widget_list.as_ref()
    }

    /// The JPEG of a widget's latest picture and its revision, which grows with every new picture.
    pub fn widget_picture(&self, window_id: u32) -> Option<(&[u8], u64)> {
        self.widget_pictures.get(&window_id).map(|(jpeg, revision)| (jpeg.as_slice(), *revision))
    }

    /// The widget keys the user chose for this server, in their order: the platform hands them over from its store at
    /// the start and after every change.
    pub fn widget_keys(&self) -> &[String] {
        &self.widget_keys
    }

    pub fn set_widget_keys(&mut self, keys: Vec<String>) {
        self.widget_keys = keys;
        if let (false, Some(list)) = (self.widgets_for_picker, self.widget_list.clone()) {
            self.widgets_listed(&list);
        }
    }

    /// The chosen widgets the server has now, in the chosen order.
    pub fn chosen_widgets(&self) -> Vec<&WidgetInfo> {
        widget_selection::resolve(&self.widget_keys, self.widget_list.as_ref().map_or(&[][..], |list| &list.widgets))
    }

    /// The widgets come on screen: the overlay's chosen ones, kept fresh, or every widget for the picker, pictured once
    /// (`Mode::Picker`) or not at all (`Mode::Titles`), also after a lost connection comes back, until `hide_widgets` with
    /// the token returned here.
    pub fn show_widgets(&mut self, mode: widget_refresh::Mode) -> u64 {
        self.widgets_for_picker = mode != widget_refresh::Mode::Overlay;
        let now = self.widget_now();
        let request = self.widget_refresh.show(now, mode);
        self.perform_widget_request(request);
        self.outputs.push(Output::SetTimer { timer: Timer::WidgetRefresh, after: WIDGET_TICK });
        self.widget_refresh.token()
    }

    /// The widgets of the show `token` leave the screen (closed, or the app went to the background). A view that leaves
    /// after another came (a sheet's dismissal) names an older token and changes nothing.
    pub fn hide_widgets(&mut self, token: u64) {
        if self.widget_refresh.hide(token) {
            self.outputs.push(Output::CancelTimer(Timer::WidgetRefresh));
        }
    }

    fn widget_now(&self) -> f64 {
        (self.now)() as f64 / 1e9
    }

    fn perform_widget_request(&mut self, request: Option<widget_refresh::Request>) {
        match request {
            Some(widget_refresh::Request::List) => self.send(ControlMessage::ListWidgets {}),
            Some(widget_refresh::Request::Pictures { generation, window_ids }) => {
                // The client's own display scale: a tile is drawn at most at the widget's size.
                let scale = self.identity.main_display_scale.max(1.0);
                self.send(ControlMessage::RequestWidgetPictures {
                    value: WidgetPictureRequest { generation, window_ids, scale },
                });
            }
            None => {}
        }
    }

    fn widgets_listed(&mut self, list: &WidgetList) {
        let wanted: Vec<u32> = if self.widgets_for_picker {
            list.widgets.iter().map(|widget| widget.window_id).collect()
        } else {
            self.chosen_widgets().iter().map(|widget| widget.window_id).collect()
        };
        let now = self.widget_now();
        let request = self.widget_refresh.listed(list.generation, wanted, now);
        self.perform_widget_request(request);
    }

    /// The JPEG of a window's thumbnail.
    pub fn thumbnail(&self, window_id: u32) -> Option<&[u8]> {
        self.thumbnails.get(&window_id).map(Vec::as_slice)
    }

    pub fn apps(&self) -> &[LaunchableApp] {
        &self.apps
    }

    pub fn app_list_seq(&self) -> u64 {
        self.app_list_seq
    }

    /// Whether the server's list of windows has come on this connection.
    pub fn has_window_list(&self) -> bool {
        self.has_window_list
    }

    /// Connected, and still waiting for the first list of windows (and no error to explain why it does not come): an empty
    /// list is then not "no windows".
    pub fn is_loading_windows(&self) -> bool {
        self.state == State::Connected && !self.has_window_list && self.last_error.is_none()
    }

    /// The history the platform keeps of the windows opened last, for the order the thumbnails are asked for in.
    pub fn set_window_history(&mut self, history: WindowListHistory) {
        self.window_history = history;
    }

    /// The PNG of an app's icon; None while it is unknown or the server has none.
    pub fn app_icon(&self, bundle_id: &str) -> Option<&[u8]> {
        self.app_icons.get(bundle_id).and_then(|icon| icon.as_deref())
    }

    /// Icons kept from earlier connections (G-46), shown until the server answers. An icon this connection already knows
    /// (the server's answer, or none) is newer than the copy, so it stays. The icons are still asked for after the app
    /// list, which keeps them up to date.
    pub fn seed_app_icons(&mut self, icons: HashMap<String, CachedIcon>) {
        for (bundle_id, icon) in icons {
            if self.app_icons.contains_key(&bundle_id) {
                continue;
            }
            if let Some(date) = icon.modified_at {
                self.icon_dates.insert(bundle_id.clone(), date);
            }
            self.app_icons.insert(bundle_id, Some(icon.png));
        }
    }

    pub fn launching_apps(&self) -> &BTreeSet<String> {
        &self.launching_apps
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Hides the last error (the user dismissed it). The next action clears it as well.
    pub fn clear_error(&mut self) {
        self.last_error = None;
    }

    /// Whether the server's screen is locked; input does not reach its apps meanwhile.
    pub fn session_state(&self) -> Option<RemoteSessionState> {
        self.session_state.clone()
    }

    /// Remote window IDs that are open here (for marking them in the window list), as the list has them now.
    pub fn open_window_ids(&self) -> BTreeSet<u32> {
        self.records.values().map(|record| record.current_id).collect()
    }

    /// The ID the window list has for a window known here by the one it was opened with (`WindowRecord::current_id`).
    pub fn listed_id(&self, window_id: u32) -> u32 {
        if self.windows.iter().any(|window| window.window_id == window_id) {
            return window_id;
        }
        self.top_level_window(window_id).map_or(window_id, |key| self.records[&key].current_id)
    }

    /// The top-level window that shows this remote window now, or that was opened with this ID.
    fn top_level_window(&self, window_id: u32) -> Option<WindowKey> {
        let find = |matches: &dyn Fn(&WindowRecord) -> bool| {
            self.records.iter().find(|(_, record)| record.parent_stream_id.is_none() && matches(record)).map(|(&key, _)| key)
        };
        find(&|record| record.current_id == window_id).or_else(|| find(&|record| record.window_id == window_id))
    }

    pub fn clock_offset(&self) -> Option<i64> {
        self.clock.offset()
    }

    pub fn encoding_of(&self, stream_id: u32) -> Option<&EncodingProfile> {
        self.encodings.get(&stream_id)
    }

    pub fn server_stats(&self, stream_id: u32) -> Option<&dm_protocol::ServerStreamStats> {
        self.server_stats.get(&stream_id)
    }

    /// The parent stream of a child/dialog window, if any.
    pub fn parent_stream_of(&self, key: WindowKey) -> Option<u32> {
        self.records.get(&key).and_then(|record| record.parent_stream_id)
    }

    /// The stream of a window that has one.
    pub fn stream_of(&self, key: WindowKey) -> Option<u32> {
        self.records.get(&key).and_then(|record| record.stream_id)
    }

    pub fn window_of_stream(&self, stream_id: u32) -> Option<WindowKey> {
        self.streams.get(&stream_id).copied()
    }

    /// Takes what is to be done, in order.
    pub fn take_outputs(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.outputs)
    }

    // MARK: What the caller tells it

    /// Begins connecting.
    pub fn start(&mut self) {
        self.outputs.push(Output::Connect);
    }

    /// The TCP connection is up: introduce the client (`.ready` in Swift).
    pub fn transport_ready(&mut self) {
        let hello = Hello {
            protocol_version: PROTOCOL_VERSION,
            app_version: self.identity.app_version.clone(),
            device_name: self.identity.device_name.clone(),
            pairing_code: self.pairing_code.clone(),
            keyboard_type: self.identity.keyboard_type,
            // The Windows key is the right ⌘ to a Windows server whose ⌘ is Ctrl (`keys::ModifierScheme`), when the setting says
            // so (the Mac and iPad send it as `true` or leave it out, as here).
            right_command_is_windows_key: self.settings.sends_right_command_as_windows_key().then_some(true),
            accepts_video_canvas: self.identity.accepts_video_canvas.then_some(true),
            max_video_width: self.identity.max_video_size.map(|limit| limit.width),
            max_video_height: self.identity.max_video_size.map(|limit| limit.height),
            draws_remote_pointer: self.identity.draws_remote_pointer.then_some(true),
        };
        self.send(ControlMessage::Hello { value: hello });
    }

    /// The user is done with this server: close the connection and every window.
    pub fn disconnect(&mut self) {
        self.is_disconnecting = true;
        self.pending_app_launches.clear();
        self.outputs.push(Output::CancelTimer(Timer::Reconnect));
        self.outputs.push(Output::CancelTimer(Timer::ReconnectAttempt));
        self.outputs.push(Output::CancelTimer(Timer::WindowListRefresh));
        self.outputs.push(Output::Disconnect);
    }

    /// The TCP connection ended (`reason` is why, when it failed).
    pub fn closed(&mut self, reason: Option<String>) {
        // What was waiting for an icon is shown without it: it was received, and no icon will come now.
        self.release_notifications(None);
        self.requested_icons.retain(|bundle_id| self.answered_icons.contains(bundle_id));
        self.has_window_list = false;
        self.icon_checks_in_flight.clear();
        self.pending_thumbnails.clear();
        // The server numbers its lists from 1 again on the next connection: the old list and pictures go, so that a
        // picture is never shown for another widget with the same window ID. Whether the widgets are shown stays.
        self.widget_refresh.disconnected();
        self.widget_list = None;
        self.widget_pictures.clear();
        self.outputs.push(Output::CancelTimer(Timer::WidgetRefresh));
        self.can_check_icons = false;
        if std::mem::take(&mut self.is_icon_check_timer_set) {
            self.outputs.push(Output::CancelTimer(Timer::IconChecks));
        }
        self.pending_app_launches.clear();
        self.launching_apps.clear();
        self.pictures.clear();
        self.audio_line = None;
        self.last_audio_stats = None;
        self.files.cancel_all(self.transfer_time());
        self.run_files();
        self.picture_transfers.clear();
        self.drag_outs.clear();
        self.pending_open_window_ids.clear();
        self.controls_open_window_ids.clear();
        self.abandoned_open_window_ids.clear();
        self.opened_while_waiting.clear();
        self.closed_parent_streams.clear();
        self.pending_own_apps.clear();
        self.outputs.push(Output::CancelTimer(Timer::Ping));
        self.outputs.push(Output::CancelTimer(Timer::Reattach));
        // The attempt that just ended needs no timeout any more: left running, it would cut the next attempt short.
        self.outputs.push(Output::CancelTimer(Timer::ReconnectAttempt));
        // Windows still waiting for their stream are as disconnected as the others.
        let waiting: Vec<WindowKey> = self.pending_reattach.values().copied().collect();
        for key in waiting {
            self.window_command(key, WindowCommand::ShowStatus { status: Some(WindowStatus::Reconnecting), can_open_display: false });
        }
        if let Some(controls) = &mut self.controls {
            controls.disconnected();
        }
        let attempt = if let State::Reconnecting { attempt } = self.state { Some(attempt) } else { None };
        let step = reconnect::after_close(self.is_disconnecting, self.has_connected, attempt);
        if attempt.is_none() && matches!(step, reconnect::Step::Retry { .. }) {
            self.close_dialogs_for_reconnect();
        }
        self.perform(step, reason);
    }

    pub fn timer_fired(&mut self, timer: Timer) {
        match timer {
            Timer::Reconnect => {
                if matches!(self.state, State::Reconnecting { .. }) {
                    self.outputs.push(Output::Connect);
                    // If this attempt fails too, `closed` arrives and the next one is scheduled from there.
                    self.outputs.push(Output::SetTimer { timer: Timer::ReconnectAttempt, after: RECONNECT_ATTEMPT_TIMEOUT });
                }
            }
            Timer::ReconnectAttempt => {
                if matches!(self.state, State::Reconnecting { .. }) {
                    self.outputs.push(Output::Disconnect);
                }
            }
            Timer::Reattach => {
                let gone: Vec<(u32, WindowKey)> = self.pending_reattach.drain().collect();
                for (window_id, key) in gone {
                    if self.controls.is_some() {
                        // From here on the controls alone may still want it.
                        self.controls_open_window_ids.insert(window_id);
                    }
                    let record = self.records.remove(&key);
                    self.window_command(key, WindowCommand::Close);
                    if let Some(record) = record {
                        self.follow(|controls| controls.ended(record.window_id));
                    }
                }
            }
            Timer::WidgetRefresh => {
                if self.widget_refresh.is_shown() {
                    let now = self.widget_now();
                    let request = self.widget_refresh.tick(now);
                    self.perform_widget_request(request);
                    self.outputs.push(Output::SetTimer { timer: Timer::WidgetRefresh, after: WIDGET_TICK });
                }
            }
            Timer::WindowListRefresh => {
                if self.state == State::Connected {
                    self.send(ControlMessage::ListWindows {});
                }
            }
            Timer::IconChecks => {
                self.is_icon_check_timer_set = false;
                self.can_check_icons = true;
                self.check_kept_icons();
            }
            Timer::Ping => {
                if self.state == State::Connected {
                    let silence = (self.now)().saturating_sub(self.last_heard);
                    if silence > SILENCE_LIMIT.as_nanos() as u64 {
                        // Close the connection: `closed` follows and reconnects, as for any lost connection.
                        self.outputs.push(Output::Disconnect);
                    } else {
                        self.send_ping();
                    }
                }
            }
            Timer::FilePump => self.run_files(),
            Timer::NotificationIcon => {
                self.is_notification_timer_set = false;
                // An app whose icon did not come in time is recorded as having none, so that its next notification
                // neither waits again nor asks again (a server that never answers would stall every one by the wait).
                for notification in &self.pending_notifications {
                    if let Some(app_id) = &notification.app_id {
                        self.app_icons.entry(app_id.clone()).or_insert(None);
                    }
                }
                self.release_notifications(None);
            }
        }
    }

    /// The platform shows the icon of the app on its notifications (the Windows and Android clients do; the MCP helper does
    /// not): a notification of an app whose icon has been asked for waits for it up to `NOTIFICATION_ICON_WAIT`.
    pub fn wait_for_notification_icons(&mut self) {
        self.waits_for_notification_icons = true;
    }

    /// Posts a notification with the icon of its app, when that is known.
    fn show_notification(&mut self, value: dm_protocol::RemoteNotification) {
        let icon = value.app_id.as_deref().and_then(|app_id| self.app_icon(app_id)).map(<[u8]>::to_vec);
        self.notification_apps.push_back((value.id, value.app_name.clone()));
        while self.notification_apps.len() > 64 {
            self.notification_apps.pop_front();
        }
        self.outputs.push(Output::Notification { notification: value, server_name: self.display_name().to_string(), icon });
    }

    /// Posts the notifications that were waiting for an icon: those of `app_id`, or all of them (`None`).
    fn release_notifications(&mut self, app_id: Option<&str>) {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_notifications)
            .into_iter()
            .partition(|notification| app_id.is_none_or(|id| notification.app_id.as_deref() == Some(id)));
        self.pending_notifications = waiting;
        if self.pending_notifications.is_empty() && std::mem::take(&mut self.is_notification_timer_set) {
            self.outputs.push(Output::CancelTimer(Timer::NotificationIcon));
        }
        for notification in due {
            self.show_notification(notification);
        }
    }

    /// Tries again at once while waiting to reconnect, e.g. when the PC comes back from sleep.
    pub fn reconnect_now(&mut self) {
        let attempt = if let State::Reconnecting { attempt } = self.state { Some(attempt) } else { None };
        if let Some(step) = reconnect::reconnect_now(attempt) {
            self.perform(step, None);
        }
    }

    // MARK: What the user does

    pub fn refresh_windows(&mut self) {
        self.send(ControlMessage::ListWindows {});
        self.send(ControlMessage::ListApps {});
    }

    pub fn open(&mut self, window: &WindowInfo) {
        self.open_window_id(window.window_id, window.is_minimized == Some(true));
    }

    pub fn open_window_id(&mut self, window_id: u32, is_minimized: bool) {
        self.open_window_id_with_options(window_id, is_minimized, None);
    }

    pub fn open_window_id_with_options(&mut self, window_id: u32, is_minimized: bool, includes_own_apps: Option<bool>) {
        if self.state != State::Connected {
            return;
        }
        if self.controls.is_some() {
            // Asked for by name (Open Entire Screen in a message): that is what the controls work on now.
            self.choose_controlled(Choice::Window(window_id));
            return;
        }
        // One that is on its way already is the user's from now on.
        self.controls_open_window_ids.remove(&window_id);
        self.abandoned_open_window_ids.remove(&window_id);
        self.open_stream(window_id, is_minimized, includes_own_apps);
    }

    /// True when the server was asked for the stream; false when it is here or on its way already.
    fn open_stream(&mut self, window_id: u32, is_minimized: bool, includes_own_apps: Option<bool>) -> bool {
        if let Some(&key) = self.pending_reattach.get(&window_id) {
            // It waits for the stream that was asked for after the reconnect.
            if self.controls.is_none() {
                self.opened_while_waiting.insert(window_id);
            }
            self.window_command(key, WindowCommand::Present);
            return false;
        }
        let find = |matches: &dyn Fn(&WindowRecord) -> bool| self.streams.iter().find(|(_, key)| matches(&self.records[key])).map(|(&s, &k)| (s, k));
        let existing = find(&|record| record.current_id == window_id).or_else(|| find(&|record| record.window_id == window_id));
        if let Some((stream_id, key)) = existing {
            if self.records[&key].includes_own_apps != includes_own_apps && self.records[&key].is_display {
                self.window_command(key, WindowCommand::Close);
                self.window_closed(key);
            } else {
                let window_id = self.records[&key].current_id;
                let listed_minimized = self.windows.iter().find(|window| window.window_id == window_id).is_some_and(|window| window.is_minimized == Some(true));
                if is_minimized || listed_minimized {
                    if self.session_state.as_ref().is_some_and(|state| !state.accepts_input()) {
                        return false;
                    }
                    self.send(ControlMessage::SetWindowMinimized { stream_id, is_minimized: false });
                }
                self.window_command(key, WindowCommand::Present);
                let record = &self.records[&key];
                if record.parent_stream_id.is_none() && !record.is_display {
                    self.outputs.push(Output::WindowPresented { key, window_id, process_id: record.process_id });
                }
                return false;
            }
        }
        if !self.pending_open_window_ids.insert(window_id) {
            return false;
        }
        self.pending_own_apps.insert(window_id, includes_own_apps);
        self.last_error = None;
        // The window opens on the main screen; it reports a different scale if it ends up elsewhere.
        self.send(ControlMessage::OpenStream {
            value: OpenStream {
                window_id,
                encoding: self.requested_encoding(),
                client_scale: self.identity.main_display_scale,
                priority: self.settings.priority,
                includes_own_apps,
            },
        });
        true
    }

    /// Launches or reopens an offered remote app, then shows the window the server reports.
    pub fn launch(&mut self, bundle_id: &str) {
        if self.state != State::Connected || self.launching_apps.contains(bundle_id) {
            return;
        }
        if !self.supports(ServerCapability::AppLaunch) {
            self.last_error = Some(crate::localized::tr(self.identity.language, "This server does not support opening apps.").into());
            return;
        }
        self.launching_apps.insert(bundle_id.to_string());
        self.last_error = None;
        self.send(ControlMessage::LaunchApp { bundle_id: bundle_id.to_string() });
    }

    /// Waits for authentication before opening a saved launcher, coalescing repeated requests.
    pub fn request_launch(&mut self, bundle_id: &str) {
        if bundle_id.is_empty() || self.is_disconnecting { return; }
        match self.state {
            State::Connected => self.launch(bundle_id),
            State::Connecting | State::Reconnecting { .. } => {
                if !self.pending_app_launches.iter().any(|id| id == bundle_id) {
                    self.pending_app_launches.push(bundle_id.to_string());
                }
            }
            State::Closed | State::Failed(_) => {}
        }
    }

    /// Presses the remote window's close button, allowing the app to ask to save.
    pub fn close_remote(&mut self, window: &WindowInfo) {
        if window.display_id.is_some() {
            return;
        }
        self.send(ControlMessage::CloseRemoteWindow { window_id: window.window_id });
    }

    /// Requests normal termination of an app on the remote machine.
    pub fn quit(&mut self, bundle_id: &str) {
        self.send(ControlMessage::QuitApp { bundle_id: bundle_id.to_string() });
    }

    /// Whether files can be dropped on this server's windows: the setting is on and the server takes them.
    pub fn accepts_file_drops(&self) -> bool {
        self.settings.transfers_files && self.supports(ServerCapability::FileDrop)
    }

    /// Sends files dropped on the window `key` shows; the server drops them where `position` is, or saves them. Progress
    /// comes back as `WindowCommand::ShowTransfer`.
    pub fn send_files(&mut self, key: WindowKey, position: dm_protocol::NormalizedPoint, paths: Vec<std::path::PathBuf>) {
        let Some(stream_id) = self.live_stream(key) else { return };
        if !self.accepts_file_drops() {
            let language = self.identity.language;
            let reason = match self.settings.transfers_files {
                true => crate::localized::tr(language, "This server does not accept files."),
                false => crate::localized::tr(language, "File transfer is turned off in Settings."),
            };
            let name = paths.first().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let update = crate::transfers::TransferUpdate::failed(stream_id, name, paths.len(), reason.into());
            self.window_command(key, WindowCommand::ShowTransfer(update));
            return;
        }
        let purpose = dm_protocol::FilePurpose::Drop { stream_id, position };
        self.files.offer(&paths, purpose, FileTag::Drop { stream_id }, self.transfer_time());
        self.run_files();
    }

    /// Whether the server lets the user pull files out of its windows and the setting allows it.
    pub fn accepts_file_drag_out(&self) -> bool {
        self.settings.transfers_files && self.supports(ServerCapability::FileDragOut)
    }

    /// The platform is done with a drag out (its files arrived or failed, or the drag ended).
    pub fn drag_out_done(&mut self, drag_id: u32) {
        self.drag_outs.remove(&drag_id);
    }

    /// The user cancels a file transfer (either outgoing or incoming).
    pub fn cancel_transfer(&mut self, transfer_id: u32) {
        self.files.cancel(transfer_id, self.transfer_time());
        self.run_files();
    }

    /// A chunk of a file the server sends. It is written and acknowledged without a `Changed` event of its own: an upload or
    /// a download brings thousands of chunks a second, and a window rebuilt for each was W-111.
    pub fn file_packet(&mut self, packet: dm_protocol::FilePacket) {
        self.files.receive(&packet, self.transfer_time());
        self.run_files();
    }

    /// The client's clock in seconds, for the pacing of file chunks.
    fn transfer_time(&self) -> f64 {
        (self.now)() as f64 / 1e9
    }

    /// Hands out the chunks the window allows and carries out what the transfers want, until they want nothing more.
    fn run_files(&mut self) {
        let has_more = self.files.pump(self.transfer_time());
        loop {
            let actions = self.files.take_actions();
            if actions.is_empty() {
                break;
            }
            for action in actions {
                self.carry_out_file(action);
            }
        }
        if has_more {
            self.outputs.push(Output::SetTimer { timer: Timer::FilePump, after: Duration::from_millis(1) });
        }
    }

    fn carry_out_file(&mut self, action: dm_core::file_transfer_endpoint::Action<FileTag>) {
        use dm_core::file_transfer_endpoint::Action;
        match action {
            Action::Send(message) => self.send(message),
            Action::Packet(packet) => self.outputs.push(Output::SendFile(packet)),
            Action::Update { tag, update } => {
                let stream_id = match tag {
                    FileTag::Drop { stream_id } | FileTag::DragOut { stream_id, .. } => stream_id,
                    // A picture shows no progress of its own.
                    FileTag::Picture { .. } => return,
                };
                if let Some(key) = self.streams.get(&stream_id).copied() {
                    let update = crate::transfers::TransferUpdate::from_endpoint(update, stream_id);
                    self.window_command(key, WindowCommand::ShowTransfer(update));
                }
            }
            Action::Received { transfer_id, tag, root, paths, .. } => {
                let now = self.transfer_time();
                match tag {
                    FileTag::Picture { request_id, action } => {
                        let png = paths.first().and_then(|path| std::fs::read(path).ok());
                        let _ = std::fs::remove_dir_all(&root);
                        self.picture_transfers.remove(&request_id);
                        self.files.finish_receiving(transfer_id, dm_protocol::FileTransferOutcome::Received {}, now);
                        self.outputs.push(Output::PictureReceived { request_id, action, png });
                    }
                    FileTag::DragOut { drag_id, .. } => {
                        self.files.finish_receiving(transfer_id, dm_protocol::FileTransferOutcome::Received {}, now);
                        self.outputs.push(Output::DragOutReceived { drag_id, result: Ok(paths) });
                    }
                    FileTag::Drop { .. } => {
                        // Never accepted (`offered_files` refuses a drop): nothing to do with the files.
                        let _ = std::fs::remove_dir_all(&root);
                        self.files.finish_receiving(transfer_id, dm_protocol::FileTransferOutcome::Failed { reason: "Not supported".into() }, now);
                    }
                }
            }
            Action::Ended { tag, direction, outcome, .. } => {
                // Only an incoming transfer that did not arrive is left to tell; a sent one is shown by its updates.
                if direction != dm_core::file_transfer_endpoint::Direction::Receiving {
                    return;
                }
                let Err(reason) = outcome else { return };
                match tag {
                    FileTag::Picture { request_id, action } => {
                        self.picture_transfers.remove(&request_id);
                        // The caller gave it up itself (an MCP call that timed out): no error for the calls after it.
                        if self.cancelling_picture == Some(request_id) {
                            return;
                        }
                        self.last_error = Some(reason.clone());
                        self.outputs.push(Output::PictureFailed { request_id, action, reason });
                    }
                    FileTag::DragOut { drag_id, .. } => {
                        self.drag_outs.remove(&drag_id);
                        self.outputs.push(Output::DragOutReceived { drag_id, result: Err(reason) });
                    }
                    FileTag::Drop { .. } => {}
                }
            }
        }
    }

    /// The server offers files: only the ones asked for are taken (a picture of a request, the files of a drag that was
    /// probed), checked and staged by the endpoint; the rest is refused.
    fn offered_files(&mut self, offer: dm_protocol::FileOffer) {
        let now = self.transfer_time();
        let id = offer.transfer_id;
        let refuse = |this: &mut Self, offer: &dm_protocol::FileOffer, tag: FileTag, reason: &str| {
            this.files.refuse(offer, tag, reason.to_string());
            this.run_files();
        };
        let tag = match offer.purpose {
            dm_protocol::FilePurpose::DragOut { drag_id } => match self.drag_outs.get(&drag_id) {
                Some(&stream_id) => FileTag::DragOut { drag_id, stream_id },
                None => return self.refuse_unasked(id, "Not requested"),
            },
            dm_protocol::FilePurpose::Screenshot { request_id } => match self.pictures.remove(&request_id) {
                Some(action) => FileTag::Picture { request_id, action },
                // Not asked for: the server must not fill this PC's disk.
                None => return self.refuse_unasked(id, "Not requested"),
            },
            dm_protocol::FilePurpose::Drop { .. } | dm_protocol::FilePurpose::Save {} => {
                return self.refuse_unasked(id, "Not supported");
            }
        };
        let Some(root) = self.identity.incoming_root.clone() else {
            return refuse(self, &offer, tag, "Cannot stage the files");
        };
        if matches!(tag, FileTag::Picture { .. })
            && (offer.items.len() != 1 || !offer.items[0].is_file() || offer.total_bytes == 0 || offer.total_bytes > MAX_PICTURE_BYTES)
        {
            return refuse(self, &offer, tag, "Unexpected picture");
        }
        if let FileTag::Picture { request_id, .. } = &tag {
            self.picture_transfers.insert(*request_id, id);
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        let root = root.join(format!("{id}-{nanos}"));
        self.files.accept(offer, tag, &root, now);
        self.run_files();
    }

    /// Answers an offer nobody asked for, without a transfer.
    fn refuse_unasked(&mut self, transfer_id: u32, reason: &str) {
        self.send(ControlMessage::FileOfferAnswer { transfer_id, is_accepted: false, reason: Some(reason.into()) });
    }

    /// Asks for a lossless picture of the window `key` shows (protocol 17); the file arrives as `Output::PictureReceived`.
    pub fn request_picture(&mut self, key: WindowKey, action: PictureAction) {
        let _ = self.request_picture_with_id(key, action);
    }

    /// Like `request_picture`, returning the wire request ID so a caller can match or cancel its reply.
    pub fn request_picture_with_id(&mut self, key: WindowKey, action: PictureAction) -> Option<u32> {
        if !self.supports(ServerCapability::Screenshot) {
            self.last_error = Some("This server cannot take window pictures.".into());
            return None;
        }
        let stream_id = self.live_stream(key)?;
        let request_id = self.next_picture_id;
        self.next_picture_id = if request_id == u32::MAX { 1 } else { request_id + 1 };
        self.pictures.insert(request_id, action);
        self.send(ControlMessage::RequestScreenshot { stream_id, request_id });
        Some(request_id)
    }

    /// Forgets an outstanding picture and asks the platform to cancel any transfer already offered for it.
    pub fn cancel_picture(&mut self, request_id: u32) {
        self.pictures.remove(&request_id);
        if let Some(transfer_id) = self.picture_transfers.remove(&request_id) {
            self.cancelling_picture = Some(request_id);
            self.files.cancel(transfer_id, self.transfer_time());
            self.run_files();
            self.cancelling_picture = None;
        }
    }

    /// The platform could not receive or use a picture.
    pub fn picture_failed(&mut self, reason: String) {
        self.last_error = Some(reason);
    }

    /// Asks the server for a fresh key frame on the active video stream of `key`.
    pub fn request_key_frame(&mut self, key: WindowKey) {
        if let Some(stream_id) = self.live_stream(key) {
            self.send(ControlMessage::RequestKeyFrame { stream_id });
        }
    }

    /// Asks for the accessible UI element tree of `key` (protocol 20). Returns the `request_id` if sent.
    pub fn request_elements(&mut self, key: WindowKey, query: ElementQuery) -> Option<u32> {
        if !self.supports(ServerCapability::UiElements) {
            return None;
        }
        let stream_id = self.live_stream(key)?;
        let request_id = self.next_element_request_id;
        self.next_element_request_id = if request_id == u32::MAX { 1 } else { request_id + 1 };
        self.send(ControlMessage::RequestElements { stream_id, request_id, query });
        Some(request_id)
    }

    /// Asks the server for recent lines of its own log (protocol 23). Returns the `request_id` if sent, `None` while
    /// the server does not advertise `serverLogs`.
    pub fn request_logs(&mut self, query: dm_protocol::LogQuery) -> Option<u32> {
        if !self.supports(ServerCapability::ServerLogs) {
            return None;
        }
        let request_id = self.next_log_request_id;
        self.next_log_request_id = if request_id == u32::MAX { 1 } else { request_id + 1 };
        self.send(ControlMessage::RequestLogs { request_id, query });
        Some(request_id)
    }

    /// Runs an accessibility action on a cached element of `key` (protocol 20). Returns the `request_id` if sent.
    pub fn perform_element_action(
        &mut self,
        key: WindowKey,
        generation: u64,
        element_id: u32,
        action: ElementAction,
    ) -> Option<u32> {
        if !self.supports(ServerCapability::UiElements) {
            return None;
        }
        let stream_id = self.live_stream(key)?;
        let request_id = self.next_element_request_id;
        self.next_element_request_id = if request_id == u32::MAX { 1 } else { request_id + 1 };
        self.send(ControlMessage::PerformElementAction {
            stream_id,
            request_id,
            generation,
            element_id,
            action,
        });
        Some(request_id)
    }

    /// Closes this client's top-level window while leaving the remote window open. One whose stream is still on its way is
    /// given up: the stream is closed when it comes, unless the window is opened again before that.
    pub fn stop_viewing(&mut self, window_id: u32) {
        if let Some(key) = self.top_level_window(window_id) {
            self.window_command(key, WindowCommand::Close);
            self.window_closed(key);
        } else if self.pending_open_window_ids.contains(&window_id) {
            self.abandoned_open_window_ids.insert(window_id);
        }
    }

    /// Stop Viewing on a window's card: the top-level window, or else the child window with a card of its own (a settings
    /// window the list has too), which ends by itself while its parent stays (as Swift's `stopViewing`).
    pub fn stop_viewing_listed(&mut self, window_id: u32) {
        let is_top_level = self.top_level_window(window_id).is_some() || self.pending_open_window_ids.contains(&window_id);
        let child = self
            .records
            .iter()
            .find(|(_, record)| record.parent_stream_id.is_some() && (record.current_id == window_id || record.window_id == window_id))
            .map(|(&key, _)| key);
        match child {
            Some(key) if !is_top_level => {
                self.window_command(key, WindowCommand::Close);
                self.window_closed(key);
            }
            _ => self.stop_viewing(window_id),
        }
    }

    /// Closes a dialog (a child window) on this client while leaving it open on the remote machine: only its stream
    /// ends, its parent stays (Android's close button over a Mac server's dialog, A-65; the iPad closes the dialog's own
    /// surface, which ends it through `WindowEvent::Closed`).
    pub fn stop_viewing_dialog(&mut self, window_id: u32) {
        let found = self
            .records
            .iter()
            .find(|(_, record)| record.window_id == window_id && record.parent_stream_id.is_some() && record.stream_id.is_some())
            .map(|(&key, _)| key);
        if let Some(key) = found {
            self.window_command(key, WindowCommand::Close);
            self.window_closed(key);
        }
    }

    /// Presses the close button of a dialog this client is viewing on the remote machine. A dialog is no window of the
    /// list (`close_remote` takes those), so it is found among the open windows.
    pub fn close_remote_dialog(&mut self, window_id: u32) {
        let is_viewed = self.records.values().any(|record| record.window_id == window_id && record.parent_stream_id.is_some() && record.stream_id.is_some());
        if is_viewed {
            self.send(ControlMessage::CloseRemoteWindow { window_id });
        }
    }

    /// Types the password into the server's lock screen. The password is not kept.
    pub fn unlock(&mut self, password: String) {
        self.last_error = None;
        self.send(ControlMessage::UnlockScreen { password });
    }

    /// Requests the top-level menu bar for the window without focusing or activating it.
    pub fn request_menu_bar(&mut self, key: WindowKey) {
        if let Some(stream_id) = self.records.get(&key).and_then(|record| record.stream_id) {
            self.send(ControlMessage::RequestMenuBar { stream_id });
        }
    }

    /// A menu of the window was opened: the server reads it again (its items change with the app's state).
    pub fn refresh_menu(&mut self, key: WindowKey, path: Vec<dm_protocol::MenuPathElement>) {
        if let Some(stream_id) = self.records.get(&key).and_then(|record| record.stream_id) {
            self.send(ControlMessage::RefreshMenu { stream_id, path });
        }
    }

    /// An item of the window's menu was chosen.
    pub fn press_menu_item(&mut self, key: WindowKey, path: Vec<dm_protocol::MenuPathElement>) {
        if let Some(stream_id) = self.records.get(&key).and_then(|record| record.stream_id) {
            self.send(ControlMessage::PressMenuItem { stream_id, path });
        }
    }

    /// The user's clipboard goes to the server (what a window coming to the front does when it changed).
    pub fn send_clipboard(&mut self, content: dm_protocol::ClipboardContent) {
        if self.settings.shares_clipboard {
            self.send(ControlMessage::Clipboard { value: content });
        }
    }

    /// Applies the current settings to this connection's windows and to the server.
    pub fn apply_settings(&mut self, settings: ClientSettings) {
        let audio_changed = settings.audio_mode != self.settings.audio_mode;
        let notifications_changed = settings.shows_remote_notifications != self.settings.shows_remote_notifications;
        self.settings = settings;
        if notifications_changed && !self.settings.shows_remote_notifications {
            // Notifications that wait for an icon were accepted while they were on: they are not shown now.
            self.pending_notifications.clear();
            if std::mem::take(&mut self.is_notification_timer_set) {
                self.outputs.push(Output::CancelTimer(Timer::NotificationIcon));
            }
        }
        // A normal OFF stops packets without an AudioEnded message. Clear the last snapshot before refreshing windows.
        if self.settings.audio_mode == AudioMode::Off {
            self.audio_line = None;
            self.last_audio_stats = None;
        }
        let keys: Vec<WindowKey> = self.records.keys().copied().collect();
        for key in keys {
            let shows = self.shows_statistics_on(key);
            self.window_command(key, WindowCommand::SetStatisticsVisible(shows));
            self.window_command(key, WindowCommand::SetStatisticsCorner(self.settings.statistics_corner));
            self.window_command(key, WindowCommand::SetBorder(self.border_color()));
        }
        let streams: Vec<u32> = self.overlays.keys().copied().collect();
        for stream_id in streams {
            self.push_overlay(stream_id);
        }
        if self.state != State::Connected {
            return;
        }
        // The priority (and each window's display scale) for windows the user opened; the server applies it to their
        // dialogs too.
        let top_level: Vec<(u32, f64)> = self
            .records
            .values()
            .filter(|record| record.parent_stream_id.is_none())
            .filter_map(|record| record.stream_id.map(|stream| (stream, record.display_scale)))
            .collect();
        for (stream_id, client_scale) in top_level {
            self.send(ControlMessage::SetStreamPreferences { stream_id, client_scale, priority: self.settings.priority });
        }
        if audio_changed {
            self.send_audio_mode();
        }
        if notifications_changed {
            self.apply_notification_forwarding();
        }
    }

    /// Tells the server whether to send its notifications: the setting is on and the server can.
    fn apply_notification_forwarding(&mut self) {
        if self.state == State::Connected && self.supports(ServerCapability::Notifications) {
            self.send(ControlMessage::SetNotificationForwarding { is_enabled: self.settings.shows_remote_notifications });
        }
    }

    /// The user clicked the local copy of notification `id`: the server presses it or brings the app forward and answers
    /// with the window to show (`notificationOpened`). While the connection is down the click waits for it.
    pub fn open_notification(&mut self, id: u32, app_id: Option<String>) {
        if self.state != State::Connected {
            self.pending_notification_open = Some((id, app_id));
            return;
        }
        self.last_error = None;
        self.send(ControlMessage::OpenNotification { id, app_id });
    }

    /// What the client measures of a stream's video, a second or so of it at a time.
    pub fn video_stats(&mut self, stream_id: u32, stats: StreamStats) {
        let Some((client, summary)) = self.keep_client_stats(stream_id, stats) else { return };
        self.update_overlay(stream_id, |content| {
            content.client = Some(client);
            content.summary = Some(summary);
        });
    }

    /// Keeps a stream's measured statistics and gives the overlay's client and summary lines for them; None while its
    /// encoding is unknown.
    fn keep_client_stats(&mut self, stream_id: u32, stats: StreamStats) -> Option<(overlay::Line, overlay::Line)> {
        let encoding = self.encodings.get(&stream_id).copied()?;
        let language = self.identity.language;
        let round_trip = self.clock.last_round_trip().map(|round_trip| round_trip as f64 / 1_000_000.0);
        let client = overlay::client_line(&stats, &encoding, round_trip, language);
        let summary = overlay::summary_line(&stats, language);
        self.client_stats.insert(stream_id, stats);
        Some((client, summary))
    }

    /// What the audio player measures for this connection, shared across every window's detailed overlay.
    /// Snapshots delivered while audio is OFF are ignored, including ones queued before the setting changed.
    pub fn audio_stats(&mut self, stats: Option<overlay::AudioStats>) {
        // A snapshot already queued by the player must not restore the audio line after OFF was applied.
        let stats = stats.filter(|_| self.settings.audio_mode != AudioMode::Off);
        let language = self.identity.language;
        let line = stats.as_ref().map(|stats| overlay::audio_line(stats, self.last_audio_stats.as_ref(), language));
        self.last_audio_stats = stats;
        if line == self.audio_line {
            return;
        }
        self.audio_line = line;
        let stream_ids: Vec<u32> = self.overlays.keys().copied().collect();
        for stream_id in stream_ids {
            self.push_overlay(stream_id);
        }
    }

    /// The user left the app, or is back. Meanwhile no window comes to the front on the server, also after a reconnect; what was
    /// held back is done once for the window that has the focus then (the iPad's `WindowStage.isAppInBackground`).
    pub fn set_user_away(&mut self, is_away: bool) {
        self.is_user_away = is_away;
        if is_away || !std::mem::take(&mut self.is_focus_held_back) {
            return;
        }
        let focused = self.records.iter().find(|(_, record)| record.is_key).map(|(&key, _)| key);
        if let Some(stream_id) = focused.and_then(|key| self.live_stream(key)) {
            self.send(ControlMessage::FocusWindow { stream_id });
        }
    }

    /// The user works in this window: a reconnect brings it to the front again.
    pub fn has_focus(&self, key: WindowKey) -> bool {
        self.records.get(&key).is_some_and(|record| record.is_key)
    }

    /// Something happened to a local window.
    pub fn window_event(&mut self, key: WindowKey, event: WindowEvent) {
        if let WindowEvent::Input(input) = event {
            self.send_input(key, input);
            return;
        }
        if !self.records.contains_key(&key) {
            return;
        }
        match event {
            WindowEvent::Closed => {
                self.records.get_mut(&key).expect("checked").is_open = false;
                self.window_closed(key);
            }
            WindowEvent::Focused => {
                self.records.get_mut(&key).expect("checked").is_key = true;
                if self.is_user_away {
                    self.is_focus_held_back = true;
                } else if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::FocusWindow { stream_id });
                }
            }
            WindowEvent::Unfocused => self.records.get_mut(&key).expect("checked").is_key = false,
            WindowEvent::Resized(size) => {
                if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::ResizeWindow { stream_id, size });
                }
            }
            WindowEvent::DisplayScaleChanged(scale) => {
                self.records.get_mut(&key).expect("checked").display_scale = scale;
                if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::SetStreamPreferences {
                        stream_id,
                        client_scale: scale,
                        priority: self.settings.priority,
                    });
                }
            }
            WindowEvent::Minimized(is_minimized) => {
                if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::SetWindowMinimized { stream_id, is_minimized });
                }
            }
            WindowEvent::CloseRemote => {
                // Also a window the server cannot send input to: the close it posts reaches an elevated window, unlike
                // injected keys and clicks (checked on windows-pc 2026-12-04, which undid review R10).
                if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::CloseWindow { stream_id });
                }
            }
            WindowEvent::CaretTracking(is_enabled) => {
                if let Some(stream_id) = self.live_stream(key) {
                    self.send(ControlMessage::SetCaretTracking { stream_id, is_enabled });
                }
            }
            WindowEvent::Activity(activity) => {
                if let Some(record) = self.records.get_mut(&key) {
                    record.activity = activity;
                }
                // Only a server that knows the message gets it (an unknown message closes the connection).
                if self.supports(ServerCapability::StreamActivity)
                    && let Some(stream_id) = self.live_stream(key)
                {
                    self.send(ControlMessage::SetStreamActivity { stream_id, activity });
                }
            }
            WindowEvent::ProbeDragOut(position) => {
                let Some(stream_id) = self.live_stream(key) else { return };
                if !self.accepts_file_drag_out() {
                    self.window_command(key, WindowCommand::DragOutOffered { drag_id: 0, items: None });
                    return;
                }
                let drag_id = self.next_drag_id;
                self.next_drag_id = if drag_id == u32::MAX { 1 } else { drag_id + 1 };
                self.drag_outs.insert(drag_id, stream_id);
                self.send(ControlMessage::ProbeDragOut { stream_id, drag_id, position });
            }
            WindowEvent::EndDragOut(drag_id) => {
                if self.drag_outs.remove(&drag_id).is_some() {
                    self.send(ControlMessage::EndDragOut { drag_id });
                }
            }
            WindowEvent::Unlock(password) => self.unlock(password),
            WindowEvent::StatusAction => self.status_action(key),
            WindowEvent::ElevatedConsent => self.set_elevated_input(true),
            WindowEvent::Input(_) => unreachable!("handled above"),
        }
    }

    // MARK: Headless Mode (G-118)

    /// This client's keyboard, trackpad and game pad work the server from now on, without a picture. `window_id` is the
    /// window they work on already, if any. The mode is over at `end_controls_only`, or when the connection is gone.
    pub fn start_controls_only(&mut self, window_id: Option<u32>) {
        if self.state != State::Connected || self.controls.is_some() {
            return;
        }
        let mut open: Vec<u32> = self.records.values().filter(|record| record.parent_stream_id.is_none()).map(|record| record.window_id).collect();
        open.sort_unstable();
        self.controls = Some(ControlFollow::new(open, window_id, self.supports_controls_only));
        if self.supports_controls_only {
            self.send(ControlMessage::SetControlsOnly { is_enabled: true });
        }
        self.send_audio_mode();
        self.refresh_windows();
    }

    pub fn end_controls_only(&mut self) {
        // Nothing takes the place of the windows that close now.
        let Some(mut controls) = self.controls.take() else { return };
        self.perform_control(controls.finish());
        // What is still on its way for them comes for nobody.
        self.abandoned_open_window_ids.extend(self.controls_open_window_ids.drain());
        if self.state == State::Connected {
            if self.supports_controls_only {
                self.send(ControlMessage::SetControlsOnly { is_enabled: false });
            }
            self.send_audio_mode();
        }
    }

    pub fn is_controls_only(&self) -> bool {
        self.controls.is_some()
    }

    /// The window the controls work on, by the ID it was opened with.
    pub fn controlled_window(&self) -> Option<u32> {
        self.controls.as_ref().and_then(ControlFollow::shown)
    }

    /// The window the user chose, as the window list has it; none while it is automatic (or the mode is off).
    pub fn controlled_choice(&self) -> Option<u32> {
        let Choice::Window(id) = self.controls.as_ref()?.choice() else { return None };
        Some(self.records.values().find(|record| record.window_id == id && record.parent_stream_id.is_none()).map_or(id, |record| record.current_id))
    }

    /// The user chose what the controls work on.
    pub fn choose_controlled(&mut self, choice: Choice) {
        if self.state != State::Connected {
            return;
        }
        self.last_error = None;
        let choice = match choice {
            Choice::Window(id) => Choice::Window(self.opened_id(id)),
            Choice::Automatic => Choice::Automatic,
        };
        self.follow(|controls| controls.choose(choice));
    }

    /// The other entire screens of the server as shares of the one with this window ID; none beside a window.
    pub fn displays_beside(&self, window_id: u32) -> Vec<Rect> {
        let displays: Vec<&WindowInfo> = self.windows.iter().filter(|window| window.display_id.is_some()).collect();
        let Some(display) = displays.iter().find(|window| window.window_id == window_id) else { return Vec::new() };
        ControlFollow::neighbors(display.frame, &displays.iter().map(|window| window.frame).collect::<Vec<_>>())
    }

    /// The ID by which the controls know the window: the one it was opened with here (`WindowRecord::current_id`), its
    /// parent's for a child shown here (the input reaches it through the parent), or the ID itself.
    fn opened_id(&self, window_id: u32) -> u32 {
        let Some(record) = self.records.values().find(|record| record.current_id == window_id) else { return window_id };
        let parent = record.parent_stream_id.and_then(|parent| self.records.get(self.streams.get(&parent)?));
        parent.unwrap_or(record).window_id
    }

    /// The windows a native tab took the place of: the ID each was opened with here, and the one it has now.
    pub fn renamed_windows(&self) -> Vec<(u32, u32)> {
        let mut renamed: Vec<(u32, u32)> = self
            .records
            .values()
            .filter(|record| record.parent_stream_id.is_none() && record.current_id != record.window_id)
            .map(|record| (record.window_id, record.current_id))
            .collect();
        renamed.sort_unstable();
        renamed
    }

    fn follow(&mut self, change: impl FnOnce(&mut ControlFollow) -> Vec<control_follow::Action>) {
        let Some(controls) = &mut self.controls else { return };
        let actions = change(controls);
        if self.state == State::Connected {
            self.perform_control(actions);
        }
    }

    fn perform_control(&mut self, actions: Vec<control_follow::Action>) {
        for action in actions {
            match action {
                control_follow::Action::Open(id) => {
                    // A stream that was given up and is still on its way serves them as well.
                    let was_abandoned = self.abandoned_open_window_ids.remove(&id);
                    if self.open_stream(id, false, None) || was_abandoned {
                        self.controls_open_window_ids.insert(id);
                    }
                }
                control_follow::Action::Show(id) => {
                    let key = self.records.iter().find(|(_, record)| record.window_id == id && record.parent_stream_id.is_none()).map(|(&key, _)| key);
                    if let Some(key) = key {
                        self.window_command(key, WindowCommand::Present);
                    }
                }
                control_follow::Action::Close(id) => {
                    let key = self.records.iter().find(|(_, record)| record.window_id == id && record.parent_stream_id.is_none()).map(|(&key, _)| key);
                    if let Some(key) = key {
                        self.window_command(key, WindowCommand::Close);
                        self.window_closed(key);
                    }
                }
            }
        }
    }

    // MARK: Messages

    pub fn message(&mut self, message: ControlMessage) {
        self.last_heard = (self.now)();
        match message {
            ControlMessage::HelloAck { value } => self.hello_ack(value),
            ControlMessage::Error { message, window_id: Some(window_id) } => {
                // This window could not be opened; what else was asked for still comes.
                self.last_error = Some(message);
                self.pending_open_window_ids.remove(&window_id);
                self.controls_open_window_ids.remove(&window_id);
                self.abandoned_open_window_ids.remove(&window_id);
                self.pending_own_apps.remove(&window_id);
                match self.pending_reattach.remove(&window_id) {
                    // It does not come back after the reconnect: no need to wait for the timer.
                    Some(key) => {
                        self.records.remove(&key);
                        self.window_command(key, WindowCommand::Close);
                        self.follow(|controls| controls.ended(window_id));
                    }
                    None => self.follow(|controls| controls.failed(Some(window_id))),
                }
            }
            ControlMessage::Error { message, window_id: None } => {
                self.last_error = Some(message);
                self.pending_app_launches.clear();
                self.launching_apps.clear();
                if !self.supports_controls_only {
                    // It may be about any window. A server that knows the controls names the window it could not open.
                    self.pending_open_window_ids.clear();
                    self.pending_own_apps.clear();
                }
                self.follow(|controls| controls.failed(None));
            }
            ControlMessage::AppList { value } => {
                for app in &value {
                    let bundle_id = &app.bundle_id;
                    let has_copy = matches!(self.app_icons.get(bundle_id), Some(Some(_)));
                    if has_copy && app.modified_at.is_some() && self.icon_dates.get(bundle_id) == app.modified_at.as_ref() {
                        // The copy is of this very version of the app: nothing to ask the server.
                        continue;
                    }
                    if !has_copy || app.modified_at.is_some() {
                        // No copy, or the app changed since it was made: the tile lacks the right icon, so ask at once.
                        if self.requested_icons.insert(bundle_id.clone()) {
                            self.send(ControlMessage::RequestAppIcon { bundle_id: bundle_id.clone() });
                        }
                    } else if !self.requested_icons.contains(bundle_id) && !self.deferred_icon_checks.contains(bundle_id) {
                        // The server gives no date: only comparing the icons tells, which can wait for the windows
                        // (`check_kept_icons`).
                        self.deferred_icon_checks.push(bundle_id.clone());
                    }
                }
                self.check_kept_icons();
                self.apps = value;
                self.app_list_seq = self.app_list_seq.wrapping_add(1);
            }
            ControlMessage::AppLaunched { bundle_id, window_id } => {
                self.launching_apps.remove(&bundle_id);
                self.refresh_windows();
                match window_id {
                    Some(window_id) => self.open_window_id(window_id, false),
                    None => {
                        let name = self.apps.iter().find(|app| app.bundle_id == bundle_id).map_or(bundle_id.as_str(), |app| app.name.as_str()).to_string();
                        self.last_error = Some(crate::localized::text(self.identity.language, "{name} has no window to show.", &[("name", name)]));
                    }
                }
            }
            ControlMessage::WindowList { value } => {
                self.thumbnails.retain(|id, _| value.iter().any(|window| window.window_id == *id && window.is_minimized != Some(true)));
                self.has_window_list = true;
                self.pending_thumbnails = value.iter().filter(|window| window.is_minimized != Some(true)).map(|window| window.window_id).collect();
                // In the order the cards are shown, so that the first cards get their pictures first (the server's list
                // order is the app-name order only).
                let host_key = self.host_key();
                let shown = self.window_history.sorted(&value, self.settings.window_list_sort_order, &host_key, self.server_instance_id);
                for window in shown.iter().filter(|window| window.is_minimized != Some(true)) {
                    self.send(ControlMessage::RequestThumbnail { window_id: window.window_id, max_pixel_size: THUMBNAIL_PIXEL_SIZE });
                }
                self.windows = value;
                self.window_list_seq = self.window_list_seq.wrapping_add(1);
                if self.pending_thumbnails.is_empty() {
                    self.thumbnails_arrived();
                }
                // Open Entire Screen follows the screens the list offers (M-20): a message shown already is shown again
                // (review 2026-12-08: a lock that came before the list kept the guess made without it).
                let keys: Vec<WindowKey> = self.streams.values().copied().filter(|&key| self.window_status(key).is_some()).collect();
                for key in keys {
                    self.show_status(key);
                }
                let displays = self.windows.iter().filter(|window| window.display_id.is_some()).map(|window| window.window_id).collect();
                let frontmost = self.windows.iter().find(|window| window.is_frontmost == Some(true)).map(|window| self.opened_id(window.window_id));
                self.follow(|controls| controls.listed(displays, frontmost));
            }
            ControlMessage::Thumbnail { window_id, jpeg } => {
                if self.windows.iter().find(|window| window.window_id == window_id).is_none_or(|window| window.is_minimized != Some(true)) {
                    self.thumbnails.insert(window_id, jpeg);
                }
                self.pending_thumbnails.remove(&window_id);
                if self.pending_thumbnails.is_empty() {
                    self.thumbnails_arrived();
                }
            }
            ControlMessage::StreamStarted { value } => self.stream_started(value),
            ControlMessage::StreamEnded { stream_id, reason } => self.stream_ended(stream_id, reason),
            ControlMessage::WindowChanged { value } => {
                if let Some(&key) = self.streams.get(&value.stream_id)
                    && let Some(record) = self.records.get_mut(&key)
                {
                    let old = std::mem::replace(&mut record.current_id, value.window.window_id);
                    self.rename_listed_window(old, &value.window, value.is_minimized);
                }
                self.update_listed_window(&value.window, value.is_minimized);
                if let Some(&key) = self.streams.get(&value.stream_id) {
                    self.window_command(key, WindowCommand::ApplyChange(value));
                }
            }
            ControlMessage::BeginWindowDrag { stream_id } => {
                if let Some(&key) = self.streams.get(&stream_id) {
                    self.window_command(key, WindowCommand::BeginWindowDrag);
                }
            }
            ControlMessage::TextCaret { stream_id, rect, font_size } => {
                if let Some(&key) = self.streams.get(&stream_id) {
                    self.window_command(key, WindowCommand::ShowCaret { rect, font_size });
                }
            }
            ControlMessage::ServerStats { value } => {
                let (server, network, diagnostics) = overlay::server_lines(&value, self.identity.language);
                let stream_id = value.stream_id;
                let sent_frames = value.sent_frames;
                self.server_stats.insert(stream_id, value);
                // A stream that went still shows its idle values in the same change as the server's lines: one overlay,
                // not two.
                let idle = crate::stats_idle::idle_stats(self.client_stats.get(&stream_id), sent_frames)
                    .and_then(|idle| self.keep_client_stats(stream_id, idle));
                self.update_overlay(stream_id, |content| {
                    content.server = Some(server);
                    content.network = Some(network);
                    content.diagnostics = Some(diagnostics);
                    if let Some((client, summary)) = idle {
                        content.client = Some(client);
                        content.summary = Some(summary);
                    }
                });
            }
            ControlMessage::AppIcon { bundle_id, png } => {
                let icon_app = bundle_id.clone();
                self.answered_icons.insert(bundle_id.clone());
                self.icon_checks_in_flight.remove(&bundle_id);
                let date = self.apps.iter().find(|app| app.bundle_id == bundle_id).and_then(|app| app.modified_at);
                // The copy kept from before is still right: nothing to show again. Only the date of the app it belongs to
                // may have moved on (an update that kept the icon), which is then kept with it.
                let is_known = png.is_some() && self.app_icons.get(&bundle_id) == Some(&png);
                if is_known {
                    if let Some(date) = date
                        && self.icon_dates.get(&bundle_id) != Some(&date)
                    {
                        self.icon_dates.insert(bundle_id.clone(), date);
                        self.outputs.push(Output::AppIconChanged { host_key: self.host_key(), bundle_id, png, modified_at: Some(date) });
                    }
                } else {
                    match date {
                        Some(date) => self.icon_dates.insert(bundle_id.clone(), date),
                        None => self.icon_dates.remove(&bundle_id),
                    };
                    if let Some(png) = &png {
                        let keys: Vec<WindowKey> =
                            self.records.iter().filter(|(_, record)| record.is_open && record.bundle_id.as_deref() == Some(bundle_id.as_str())).map(|(key, _)| *key).collect();
                        for key in keys {
                            self.window_command(key, WindowCommand::SetAppIcon(png.clone()));
                        }
                    }
                    self.app_icons.insert(bundle_id.clone(), png.clone());
                    self.outputs.push(Output::AppIconChanged { host_key: self.host_key(), bundle_id, png, modified_at: date });
                }
                // The notifications of this app that were waiting for its icon.
                self.release_notifications(Some(&icon_app));
                self.check_kept_icons();
            }
            ControlMessage::MenuBar { stream_id, menus } => {
                if let Some(&key) = self.streams.get(&stream_id) {
                    self.window_command(key, WindowCommand::SetMenus(menus));
                }
            }
            ControlMessage::MenuUpdated { stream_id, path, items } => {
                if let Some(&key) = self.streams.get(&stream_id) {
                    self.window_command(key, WindowCommand::UpdateMenu { path, items });
                }
            }
            ControlMessage::Cursor { value } => {
                self.remote_cursor = Some(value.clone());
                let keys: Vec<WindowKey> = self.streams.values().copied().collect();
                for key in keys {
                    self.window_command(key, WindowCommand::SetCursor(value.clone()));
                }
            }
            ControlMessage::SessionState { value } => {
                if self.session_state.as_ref().is_some_and(|state| !state.accepts_input()) && value.accepts_input() {
                    self.last_error = None;
                }
                self.has_elevated_consent &= value.is_elevated_input_allowed == Some(true);
                self.session_state = Some(value);
                let keys: Vec<WindowKey> = self.streams.values().copied().collect();
                for key in keys {
                    self.show_status(key);
                }
            }
            ControlMessage::DragOutOffer { drag_id, items } => {
                let Some(&stream_id) = self.drag_outs.get(&drag_id) else { return };
                if items.is_none() {
                    self.drag_outs.remove(&drag_id);
                }
                if let Some(key) = self.streams.get(&stream_id).copied() {
                    self.window_command(key, WindowCommand::DragOutOffered { drag_id, items });
                }
            }
            transfer_message @ (ControlMessage::OfferFiles { .. }
            | ControlMessage::FileOfferAnswer { .. }
            | ControlMessage::FileAck { .. }
            | ControlMessage::FileTransferEnded { .. }
            | ControlMessage::CancelFileTransfer { .. }) => {
                let now = self.transfer_time();
                match self.files.handle(&transfer_message, now) {
                    dm_core::file_transfer_endpoint::Handled::Offer(offer) => self.offered_files(offer),
                    _ => self.run_files(),
                }
            }
            ControlMessage::ScreenshotFailed { request_id, reason } => {
                if self.pictures.remove(&request_id).is_some() {
                    self.last_error = Some(reason.clone());
                    self.outputs.push(Output::ScreenshotFailed { request_id, reason });
                }
            }
            // DeskMelt's own toasts are what this client shows: passing them on again would loop for ever.
            ControlMessage::RemoteNotification { value }
                if self.settings.shows_remote_notifications && !value.app_id.as_deref().is_some_and(dm_core::notification::is_own_app) =>
            {
                // The icon is shown when it is known. An app that has none yet is asked for, and the notification waits
                // a moment for the answer (W-77); one whose answer is in already (even "no icon") does not wait.
                let is_waiting_for_icon = match value.app_id.clone() {
                    Some(app_id) if !self.app_icons.contains_key(&app_id) => {
                        if self.requested_icons.insert(app_id.clone()) {
                            self.send(ControlMessage::RequestAppIcon { bundle_id: app_id });
                        }
                        self.waits_for_notification_icons
                    }
                    _ => false,
                };
                if is_waiting_for_icon {
                    self.pending_notifications.push(value);
                    if !std::mem::replace(&mut self.is_notification_timer_set, true) {
                        self.outputs.push(Output::SetTimer { timer: Timer::NotificationIcon, after: NOTIFICATION_ICON_WAIT });
                    }
                } else {
                    self.show_notification(value);
                }
            }
            ControlMessage::NotificationOpened { id, window_id } => {
                self.outputs.push(Output::NotificationOpened { id, window_id });
                let app_name = self.notification_apps.iter().position(|(known, _)| *known == id).and_then(|index| self.notification_apps.remove(index)).map(|(_, name)| name);
                self.refresh_windows();
                match window_id {
                    Some(window_id) => self.open_window_id(window_id, false),
                    None => {
                        let name = app_name.unwrap_or_else(|| self.display_name().to_string());
                        self.last_error = Some(crate::localized::text(self.identity.language, "{name} has no window to show.", &[("name", name)]));
                    }
                }
            }
            ControlMessage::WindowOpenedByInput { window } => {
                if self.controls.is_some() {
                    self.refresh_windows();
                    let window_id = self.opened_id(window.window_id);
                    self.follow(|controls| controls.opened_by_input(window_id));
                } else if self.identity.opens_windows_from_input {
                    self.refresh_windows();
                    self.open_window_id(window.window_id, false);
                    self.outputs.push(Output::WindowOpenedByInput { window_id: window.window_id });
                }
            }
            ControlMessage::ControlTarget { window } => {
                // A window that is new here is not in the list the user chooses from yet.
                if window.as_ref().is_some_and(|window| !self.windows.iter().any(|listed| listed.window_id == window.window_id)) {
                    self.refresh_windows();
                }
                let target = window.map(|window| self.opened_id(window.window_id));
                self.follow(|controls| controls.told(target));
            }
            ControlMessage::RemotePointer { stream_id, position } => {
                if let Some(&key) = self.streams.get(&stream_id) {
                    self.window_command(key, WindowCommand::SetRemotePointer(position));
                }
            }
            ControlMessage::AudioStarted { value } => self.outputs.push(Output::AudioStarted(value)),
            ControlMessage::AudioEnded { reason } => {
                self.last_error = Some(reason);
                self.audio_stats(None);
                self.outputs.push(Output::AudioEnded);
            }
            ControlMessage::Pong { client_time, server_time } => {
                let received = (self.now)();
                self.clock.add(client_time, server_time, received);
                self.outputs.push(Output::ClockOffset(self.clock.offset()));
            }
            ControlMessage::Clipboard { value } if self.settings.shares_clipboard => self.outputs.push(Output::Clipboard(value)),
            ControlMessage::ElementTree { request_id, snapshot } => {
                self.outputs.push(Output::ElementTree { request_id, snapshot });
            }
            ControlMessage::ElementsFailed { request_id, reason } => {
                self.outputs.push(Output::ElementsFailed { request_id, reason });
            }
            ControlMessage::ElementActionResult { request_id, error } => {
                self.outputs.push(Output::ElementActionResult { request_id, error });
            }
            ControlMessage::Logs { request_id, lines, truncated } => {
                self.outputs.push(Output::Logs { request_id, lines, truncated });
            }
            ControlMessage::LogsFailed { request_id, reason } => {
                self.outputs.push(Output::LogsFailed { request_id, reason });
            }
            ControlMessage::WidgetList { value } => {
                self.widget_pictures.retain(|id, _| value.widgets.iter().any(|widget| widget.window_id == *id));
                self.widget_list = Some(value.clone());
                self.widgets_listed(&value);
            }
            ControlMessage::WidgetPictures { value } => {
                if self.widget_refresh.accepts(value.generation) {
                    for picture in &value.pictures {
                        if let Some(jpeg) = &picture.jpeg {
                            self.widget_picture_count += 1;
                            self.widget_pictures.insert(picture.window_id, (jpeg.clone(), self.widget_picture_count));
                        }
                    }
                }
                let all_succeeded = value.pictures.iter().all(|picture| picture.jpeg.is_some());
                let answered: Vec<u32> = value.pictures.iter().map(|picture| picture.window_id).collect();
                let now = self.widget_now();
                let request = self.widget_refresh.pictured(value.generation, &answered, all_succeeded, now);
                self.perform_widget_request(request);
            }
            // Handled in later phases, or not for a client: ignored, as Swift ignores what it does not handle.
            _ => {}
        }
    }

    /// The window thumbnails are here: the kept icons may be checked now.
    fn thumbnails_arrived(&mut self) {
        self.can_check_icons = true;
        if std::mem::take(&mut self.is_icon_check_timer_set) {
            self.outputs.push(Output::CancelTimer(Timer::IconChecks));
        }
        self.check_kept_icons();
    }

    /// Asks the server again for kept icons, as many as may be on their way at once; before the thumbnails are here,
    /// waits for them (but not longer than `ICON_CHECK_FALLBACK_DELAY`).
    fn check_kept_icons(&mut self) {
        if self.deferred_icon_checks.is_empty() {
            return;
        }
        if !self.can_check_icons {
            if !self.is_icon_check_timer_set {
                self.is_icon_check_timer_set = true;
                self.outputs.push(Output::SetTimer { timer: Timer::IconChecks, after: ICON_CHECK_FALLBACK_DELAY });
            }
            return;
        }
        while self.icon_checks_in_flight.len() < MAXIMUM_ICON_CHECKS_IN_FLIGHT && !self.deferred_icon_checks.is_empty() {
            let bundle_id = self.deferred_icon_checks.remove(0);
            // It may have been asked for meanwhile (a window of the app was opened).
            if !self.requested_icons.insert(bundle_id.clone()) {
                continue;
            }
            self.icon_checks_in_flight.insert(bundle_id.clone());
            self.send(ControlMessage::RequestAppIcon { bundle_id });
        }
    }

    fn hello_ack(&mut self, ack: HelloAck) {
        let is_reconnect = self.has_connected;
        self.connection_generation += 1;
        self.state = State::Connected;
        self.has_connected = true;
        // Every connection asks anew, and only where its own first session state says that the PC allows it.
        self.has_elevated_consent = false;
        for record in self.records.values_mut() {
            record.is_consent_postponed = false;
        }
        if let Some(state) = &mut self.session_state {
            state.is_elevated_input_allowed = None;
        }
        self.outputs.push(Output::CancelTimer(Timer::ReconnectAttempt));
        self.outputs.push(Output::CancelTimer(Timer::Reconnect));
        let is_restarted =
            self.server_instance_id.is_some() && ack.server_instance_id.is_some() && self.server_instance_id != ack.server_instance_id;
        self.server_platform = ack.server_platform.unwrap_or(ServerPlatform::MacOs);
        self.capabilities = ack.capabilities.clone();
        self.server_instance_id = ack.server_instance_id;
        self.server_build = ack.server_build.clone();
        // Reattached windows must use this hello's profile, including when the server changed it while disconnected.
        self.default_encoding = Some(ack.default_encoding);
        self.outputs.push(Output::WindowHistorySession(ack.server_instance_id));
        self.last_error = None;
        self.supports_controls_only = ack.supports_controls_only == Some(true);
        if let Some(controls) = &mut self.controls {
            controls.connected(self.supports_controls_only, !is_restarted);
            // Before its windows' streams: the server must not take them for a display's.
            if self.supports_controls_only {
                self.send(ControlMessage::SetControlsOnly { is_enabled: true });
            }
        }
        if is_reconnect {
            if is_restarted {
                self.close_all_windows();
            } else {
                self.reattach_windows();
            }
        }
        // G-94: a client let in with the six digits the server shows gets the pairing code here and keeps that one
        // for saving and reconnecting; the six digits pass only once.
        if let Some(code) = ack.pairing_code.as_ref().filter(|code| !code.is_empty()) {
            self.pairing_code = code.clone();
        }
        self.outputs.push(Output::RecordServer(RecordedServer {
            host: self.host.clone(),
            port: self.port,
            pairing_code: self.pairing_code.clone(),
            name: ack.server_name.clone(),
            server_id: ack.server_id,
            server_platform: self.server_platform,
        }));
        self.server_name = Some(ack.server_name);
        self.refresh_windows();
        self.send_audio_mode();
        self.apply_notification_forwarding();
        if let Some((id, app_id)) = self.pending_notification_open.take() {
            self.send(ControlMessage::OpenNotification { id, app_id });
        }
        let launches = std::mem::take(&mut self.pending_app_launches);
        for bundle_id in launches { self.launch(&bundle_id); }
        // Widgets still on screen from before a lost connection are listed again (review c31532d..09b174a).
        if self.supports_widgets() {
            let now = self.widget_now();
            let request = self.widget_refresh.connected(now);
            self.perform_widget_request(request);
            if self.widget_refresh.is_shown() {
                self.outputs.push(Output::SetTimer { timer: Timer::WidgetRefresh, after: WIDGET_TICK });
            }
        }
        self.send_ping();
    }

    fn send_audio_mode(&mut self) {
        // A client that only controls the server is silent: the one that shows the picture plays the sound.
        let mode = if self.identity.plays_audio && self.controls.is_none() { self.settings.audio_mode } else { AudioMode::Off };
        self.send(ControlMessage::SetAudio { mode });
    }

    fn send_ping(&mut self) {
        let client_time = (self.now)();
        self.send(ControlMessage::Ping { client_time });
        self.outputs.push(Output::SetTimer { timer: Timer::Ping, after: PING_INTERVAL });
    }

    // MARK: Streams and windows

    fn stream_started(&mut self, started: StreamStarted) {
        let window_id = started.window.window_id;
        if started.parent_stream_id.is_some_and(|parent| self.closed_parent_streams.contains(&parent)) {
            // It was on its way when its parent was closed here.
            self.close_arrived_stream(started.stream_id);
            return;
        }
        let is_waiting = self.pending_reattach.contains_key(&window_id);
        let was_opened_meanwhile = self.opened_while_waiting.remove(&window_id);
        let was_requested = self.pending_open_window_ids.remove(&window_id) && (!is_waiting || was_opened_meanwhile);
        if started.parent_stream_id.is_none() {
            self.controls_open_window_ids.remove(&window_id);
            if self.abandoned_open_window_ids.remove(&window_id) {
                self.pending_own_apps.remove(&window_id);
                self.close_arrived_stream(started.stream_id);
                return;
            }
        }
        let is_new_window = started.parent_stream_id.is_none() && !is_waiting;
        let history_window = (was_requested && self.controls.is_none() && started.parent_stream_id.is_none() && started.window.display_id.is_none())
            .then_some((started.window.window_id, started.window.process_id));
        self.update_listed_window(&started.window, false);
        self.encodings.insert(started.stream_id, started.encoding);
        let key = match self.pending_reattach.remove(&started.window.window_id) {
            Some(key) => {
                self.reattach(key, started);
                key
            }
            None => {
                let key = self.next_key;
                self.open_window(started);
                key
            }
        };
        if let Some((window_id, process_id)) = history_window
            && self.records.get(&key).is_some_and(|record| record.is_open && record.stream_id.is_some()) {
            self.outputs.push(Output::WindowPresented { key, window_id, process_id });
        }
        if is_new_window {
            self.follow(|controls| controls.opened(window_id));
        }
    }

    /// Ends a stream nobody wants here, before a window is made for it.
    fn close_arrived_stream(&mut self, stream_id: u32) {
        self.closed_parent_streams.insert(stream_id);
        self.send(ControlMessage::CloseStream { stream_id });
    }

    fn open_window(&mut self, started: StreamStarted) {
        let key = self.next_key;
        self.next_key += 1;
        let stream_id = started.stream_id;
        let parent = started.parent_stream_id.and_then(|parent| self.streams.get(&parent).copied());
        let includes_own_apps = self.pending_own_apps.remove(&started.window.window_id).flatten();
        self.records.insert(
            key,
            WindowRecord {
                window_id: started.window.window_id,
                current_id: started.window.window_id,
                process_id: started.window.process_id,
                is_display: started.window.display_id.is_some(),
                bundle_id: started.window.bundle_id.clone(),
                parent_stream_id: started.parent_stream_id,
                stream_id: Some(stream_id),
                is_open: true,
                is_key: false,
                display_scale: self.identity.main_display_scale,
                includes_own_apps,
                activity: StreamActivity::Active,
                is_input_blocked: started.window.is_input_blocked == Some(true),
                is_notice_dismissed: false,
                is_consent_postponed: false,
            },
        );
        self.streams.insert(stream_id, key);
        // Dialogs belong to their parent's app.
        if started.parent_stream_id.is_none()
            && let Some(bundle_id) = started.window.bundle_id.clone()
            && self.requested_icons.insert(bundle_id.clone())
        {
            self.send(ControlMessage::RequestAppIcon { bundle_id });
        }
        let open = OpenWindow {
            key,
            parent,
            server_platform: self.server_platform,
            host_name: self.display_name().to_string(),
            host_key: self.host_key(),
            shows_statistics: self.shows_statistics_on(key),
            statistics_corner: self.settings.statistics_corner,
            border: self.border_color(),
            cursor: self.remote_cursor.clone(),
            status: self.window_status(key),
            can_open_display: self.status_display(self.window_status(key)).is_some(),
            app_icon: started.window.bundle_id.as_deref().and_then(|bundle_id| self.app_icon(bundle_id)).map(<[u8]>::to_vec),
            started,
        };
        self.outputs.push(Output::OpenWindow(Box::new(open)));
        // Frames that arrived before the picture could be shown were dropped: start from a key frame.
        self.send(ControlMessage::RequestKeyFrame { stream_id });
    }

    /// A window that survived a reconnect gets the new stream for the same remote window.
    fn reattach(&mut self, key: WindowKey, started: StreamStarted) {
        let Some(record) = self.records.get_mut(&key) else {
            self.send(ControlMessage::CloseStream { stream_id: started.stream_id });
            return;
        };
        let stream_id = started.stream_id;
        let is_key = record.is_key;
        let activity = record.activity;
        record.stream_id = Some(stream_id);
        record.is_input_blocked = started.window.is_input_blocked == Some(true);
        record.current_id = started.window.window_id;
        self.streams.insert(stream_id, key);
        self.window_command(key, WindowCommand::Rebind(started));
        self.show_status(key);
        self.send(ControlMessage::RequestKeyFrame { stream_id });
        if is_key && self.is_user_away {
            self.is_focus_held_back = true;
        } else if is_key {
            self.send(ControlMessage::FocusWindow { stream_id });
        }
        // The new stream starts shown: a window that is not says so again.
        if activity != StreamActivity::Active && self.supports(ServerCapability::StreamActivity) {
            self.send(ControlMessage::SetStreamActivity { stream_id, activity });
        }
    }

    fn stream_ended(&mut self, stream_id: u32, reason: String) {
        let Some(key) = self.streams.get(&stream_id).copied() else {
            // A stream this client no longer has (its window closed first): no error to show, but the list is the truth.
            self.forget_stream(stream_id);
            self.outputs.push(Output::SetTimer { timer: Timer::WindowListRefresh, after: WINDOW_LIST_REFRESH_DELAY });
            return;
        };
        // A dialog closing is routine; only report windows the user opened.
        let is_top_level = self.records.get(&key).is_none_or(|record| record.parent_stream_id.is_none());
        if is_top_level {
            self.last_error = Some(reason);
        }
        self.streams.remove(&stream_id);
        self.forget_stream(stream_id);
        self.remember_closed(key, stream_id);
        let record = self.records.remove(&key);
        self.window_command(key, WindowCommand::Close);
        if let Some(record) = record.filter(|_| is_top_level) {
            self.follow(|controls| controls.ended(record.window_id));
        }
        if is_top_level {
            self.outputs.push(Output::SetTimer { timer: Timer::WindowListRefresh, after: WINDOW_LIST_REFRESH_DELAY });
        }
    }

    /// The user closed (or the platform closed) a window. Only the window that owns the stream ends it; one that waits for
    /// its stream after a reconnect gives it up.
    fn window_closed(&mut self, key: WindowKey) {
        let Some(record) = self.records.get(&key) else { return };
        let Some(stream_id) = record.stream_id else {
            let window_id = record.window_id;
            self.records.remove(&key);
            if self.pending_reattach.remove(&window_id).is_some() && self.state == State::Connected {
                self.abandoned_open_window_ids.insert(window_id);
            }
            self.follow(|controls| controls.ended(window_id));
            return;
        };
        if self.streams.get(&stream_id) != Some(&key) {
            return;
        }
        self.streams.remove(&stream_id);
        self.forget_stream(stream_id);
        self.remember_closed(key, stream_id);
        let record = self.records.remove(&key);
        if self.state == State::Connected && record.as_ref().is_some_and(|record| record.parent_stream_id.is_none()) {
            self.closed_parent_streams.insert(stream_id);
        }
        self.send(ControlMessage::CloseStream { stream_id });
        // The server stops the dialogs of a closed window; close their local windows too.
        let children: Vec<(u32, WindowKey)> = self
            .streams
            .iter()
            .filter(|(_, child)| self.records.get(child).is_some_and(|record| record.parent_stream_id == Some(stream_id)))
            .map(|(&stream, &child)| (stream, child))
            .collect();
        for (child_stream, child) in children {
            self.streams.remove(&child_stream);
            self.forget_stream(child_stream);
            self.records.remove(&child);
            self.window_command(child, WindowCommand::Close);
        }
        if let Some(record) = record.filter(|record| record.parent_stream_id.is_none()) {
            self.follow(|controls| controls.ended(record.window_id));
        }
    }

    fn remember_closed(&mut self, key: WindowKey, stream_id: u32) {
        self.closed_streams.push_back((key, stream_id));
        while self.closed_streams.len() > REMEMBERED_CLOSED_STREAMS {
            self.closed_streams.pop_front();
        }
    }

    fn forget_stream(&mut self, stream_id: u32) {
        self.encodings.remove(&stream_id);
        self.overlays.remove(&stream_id);
        self.server_stats.remove(&stream_id);
        self.client_stats.remove(&stream_id);
    }

    /// The connection was up and is lost: keeps the user's windows (dialogs close; the server reopens none of them) while
    /// it tries to come back.
    fn close_dialogs_for_reconnect(&mut self) {
        let dialogs: Vec<(u32, WindowKey)> = self
            .streams
            .iter()
            .filter(|(_, key)| self.records.get(key).is_some_and(|record| record.parent_stream_id.is_some()))
            .map(|(&stream, &key)| (stream, key))
            .collect();
        for (stream_id, key) in dialogs {
            self.streams.remove(&stream_id);
            self.forget_stream(stream_id);
            self.records.remove(&key);
            self.window_command(key, WindowCommand::Close);
        }
        let keys: Vec<WindowKey> = self.records.keys().copied().collect();
        for key in keys {
            self.window_command(key, WindowCommand::ShowStatus { status: Some(WindowStatus::Reconnecting), can_open_display: false });
        }
    }

    /// Does what `reconnect` decided.
    fn perform(&mut self, step: reconnect::Step, reason: Option<String>) {
        match step {
            reconnect::Step::Close => {
                self.state = State::Closed;
                self.close_all_windows();
                self.controls = None;
            }
            reconnect::Step::Fail => {
                self.state = reason.map(State::Failed).unwrap_or(State::Closed);
                self.close_all_windows();
                self.controls = None;
            }
            reconnect::Step::GiveUp => {
                self.state = State::Failed(crate::localized::tr(self.identity.language, "Could not reconnect.").to_string());
                self.close_all_windows();
                self.controls = None;
            }
            reconnect::Step::Retry { attempt, delay } => {
                self.state = State::Reconnecting { attempt };
                self.outputs.push(Output::SetTimer { timer: Timer::Reconnect, after: delay });
            }
        }
    }

    /// Closes every window of this server, including those still waiting for their stream after a reconnect.
    fn close_all_windows(&mut self) {
        self.outputs.push(Output::CancelTimer(Timer::Reattach));
        let mut keys: Vec<WindowKey> = self.records.keys().copied().collect();
        keys.sort_unstable();
        self.pending_reattach.clear();
        self.streams.clear();
        self.records.clear();
        self.encodings.clear();
        self.overlays.clear();
        self.server_stats.clear();
        self.client_stats.clear();
        for key in keys {
            self.window_command(key, WindowCommand::Close);
        }
    }

    /// After a reconnect, asks for the windows that were open again and gives up on those that do not come back. Windows
    /// that were still waiting when the connection dropped again are asked for once more.
    fn reattach_windows(&mut self) {
        let encoding = self.requested_encoding();
        let mut keys: Vec<WindowKey> = self.records.keys().copied().collect();
        keys.sort_unstable();
        self.streams.clear();
        // The streams are numbered again by the new connection: what was kept per stream belongs to no window now.
        self.encodings.clear();
        self.overlays.clear();
        self.server_stats.clear();
        self.client_stats.clear();
        self.pending_reattach.clear();
        for key in keys {
            let record = self.records.get_mut(&key).expect("listed");
            record.stream_id = None;
            let (window_id, client_scale, includes_own_apps) =
                (record.window_id, record.display_scale, record.includes_own_apps);
            self.pending_reattach.insert(window_id, key);
            self.pending_open_window_ids.insert(window_id);
            self.send(ControlMessage::OpenStream {
                value: OpenStream {
                    window_id,
                    encoding,
                    client_scale,
                    priority: self.settings.priority,
                    includes_own_apps,
                },
            });
        }
        // Setting the timer again replaces the earlier one: the first reconnect's cannot close what the second waits for.
        self.outputs.push(Output::SetTimer { timer: Timer::Reattach, after: REATTACH_TIMEOUT });
    }

    /// Preserve the server's entire default profile, overriding only a codec this platform cannot initialize.
    fn requested_encoding(&self) -> Option<EncodingProfile> {
        self.default_encoding.filter(|profile| profile.codec == VideoCodec::Hevc && !self.identity.supports_hevc)
            .map(|profile| EncodingProfile { codec: VideoCodec::H264, ..profile })
    }

    /// The stream of a window whose messages may be sent now: on the connection it was bound on, which is up.
    fn live_stream(&self, key: WindowKey) -> Option<u32> {
        let stream_id = self.records.get(&key)?.stream_id?;
        (self.state == State::Connected && self.streams.get(&stream_id) == Some(&key)).then_some(stream_id)
    }

    /// Input for a stream, from the window that owns it. A key's release also goes when the stream is gone (a window
    /// that closes lets go of the keys it holds after `streamEnded` took it out): the server lets go of the keys it knows
    /// are down, and ignores the rest. Not from an earlier connection, whose keys the server let go of when it dropped.
    fn send_input(&mut self, key: WindowKey, event: InputEvent) {
        if let Some(stream_id) = self.live_stream(key) {
            self.send(ControlMessage::Input { stream_id, event });
            return;
        }
        if self.state != State::Connected || !is_key_release(&event) || self.records.contains_key(&key) {
            return;
        }
        if let Some(&(_, stream_id)) = self.closed_streams.iter().rev().find(|(closed, _)| *closed == key) {
            // Only while no other window has taken the number.
            if !self.streams.contains_key(&stream_id) {
                self.send(ControlMessage::Input { stream_id, event });
            }
        }
    }

    /// A native tab took the place of a listed window: the entry becomes the new window's, which the server lists instead.
    fn rename_listed_window(&mut self, old: u32, window: &WindowInfo, is_minimized: bool) {
        if old == window.window_id || self.windows.iter().any(|listed| listed.window_id == window.window_id) {
            return;
        }
        let Some(listed) = self.windows.iter_mut().find(|listed| listed.window_id == old) else { return };
        listed.window_id = window.window_id;
        self.thumbnails.remove(&old);
        if !is_minimized {
            self.send(ControlMessage::RequestThumbnail { window_id: window.window_id, max_pixel_size: THUMBNAIL_PIXEL_SIZE });
        }
    }

    fn update_listed_window(&mut self, window: &WindowInfo, is_minimized: bool) {
        let Some(index) = self.windows.iter().position(|listed| listed.window_id == window.window_id) else { return };
        let mut info = window.clone();
        info.is_minimized = is_minimized.then_some(true);
        // Only WindowList owns this field; stream metadata does not report foreground changes.
        info.is_frontmost = self.windows[index].is_frontmost;
        self.windows[index] = info;
        if is_minimized {
            self.thumbnails.remove(&window.window_id);
        }
    }

    // MARK: Overlay and settings

    /// Dialogs and the IME's candidates are too small for the overlay, which would hide them.
    fn shows_statistics_on(&self, key: WindowKey) -> bool {
        self.settings.shows_statistics && self.records.get(&key).is_some_and(|record| record.parent_stream_id.is_none())
    }

    fn border_color(&self) -> Option<BorderColor> {
        match self.settings.window_border {
            WindowBorder::Off => None,
            WindowBorder::Accent => Some(BorderColor::Accent),
            WindowBorder::Server => Some(BorderColor::Server { index: server_color::index(&self.host_key()) }),
        }
    }

    /// What one window shows over its video (P-window-status).
    fn window_status(&self, key: WindowKey) -> Option<WindowStatus> {
        let record = self.records.get(&key);
        crate::window_status::status(
            self.session_status(record.filter(|record| record.is_display).map(|record| record.window_id)),
            record.is_some_and(|record| record.is_input_blocked),
            record.is_some_and(|record| record.is_notice_dismissed),
            record.is_some_and(|record| record.is_consent_postponed),
            self.elevated_input(),
        )
    }

    /// The user pressed the button of the message over a window. OK: the message that the server cannot send the
    /// window input stays away while the window is open. Not Now: the question for the consent (W-136) stays away until
    /// the connection ends. Open Entire Screen: the entire screen that shows a system dialog (M-21) or the lock screen
    /// (M-20) opens, or comes forward when it is open. Unlock… has its own path (`unlock`).
    pub fn status_action(&mut self, key: WindowKey) {
        match self.window_status(key) {
            status @ Some(WindowStatus::SystemDialog | WindowStatus::Locked | WindowStatus::ElevatedPromptOnDisplay) => {
                if let Some(display_window_id) = self.status_display(status) {
                    // An open entire screen comes forward as it is (opened with other options it would be reopened).
                    let options = self.records.values().find(|record| record.window_id == display_window_id && record.stream_id.is_some());
                    let includes_own_apps = options.and_then(|record| record.includes_own_apps);
                    self.open_window_id_with_options(display_window_id, false, includes_own_apps);
                }
            }
            Some(status @ (WindowStatus::InputBlocked | WindowStatus::ElevatedWindowConsent)) => {
                let Some(record) = self.records.get_mut(&key) else { return };
                if status == WindowStatus::InputBlocked {
                    record.is_notice_dismissed = true;
                } else {
                    record.is_consent_postponed = true;
                }
                self.show_status(key);
            }
            _ => {}
        }
    }

    /// Shows a window's status, with Open Entire Screen when its button opens a screen (M-20, M-21).
    fn show_status(&mut self, key: WindowKey) {
        let status = self.window_status(key);
        let can_open_display = self.status_display(status).is_some();
        self.window_command(key, WindowCommand::ShowStatus { status, can_open_display });
    }

    /// The entire screen the button of a status opens (P-session-status): the screen with a system dialog (M-21), the
    /// main display with the lock screen (M-20). Before the first window list a Mac server's main display counts as
    /// offered: the server lists its displays always.
    pub fn status_display(&self, status: Option<WindowStatus>) -> Option<u32> {
        crate::session_status::display_to_open(status, self.session_state.as_ref(), |window_id| {
            if self.has_window_list {
                self.windows.iter().any(|window| window.window_id == window_id && window.display_id.is_some())
            } else {
                window_id == WindowInfo::display_window_id(0)
            }
        })
    }

    /// The entire screen the Open Entire Screen of a window that is not an entire screen opens now (Android waits for
    /// it to put it on the stage).
    pub fn status_display_window(&self) -> Option<u32> {
        self.status_display(self.session_status(None))
    }

    /// What the server's session state shows over a window, an entire screen or not (P-session-status).
    fn session_status(&self, display_window_id: Option<u32>) -> Option<WindowStatus> {
        crate::session_status::status(self.session_state.as_ref(), self.supports(ServerCapability::ScreenUnlock), display_window_id, self.has_elevated_consent)
    }

    fn elevated_input(&self) -> ElevatedInput {
        ElevatedInput::new(self.session_state.as_ref(), self.has_elevated_consent)
    }

    /// Whether the server's menu offers to control administrator windows (W-136), and whether that is on; `None` where the
    /// PC does not allow it.
    pub fn controls_elevated_windows(&self) -> Option<bool> {
        let elevated = self.elevated_input();
        (self.state == State::Connected && elevated != ElevatedInput::Unavailable).then_some(elevated == ElevatedInput::Allowed)
    }

    /// The user agrees to control administrator windows and User Account Control prompts of this PC until the connection
    /// ends, or takes it back. The MCP helper never calls it: automation must not answer such a prompt.
    pub fn set_elevated_input(&mut self, is_enabled: bool) {
        if self.controls_elevated_windows() != Some(!is_enabled) {
            return;
        }
        self.has_elevated_consent = is_enabled;
        self.send(ControlMessage::SetElevatedInput { is_enabled });
        let keys: Vec<WindowKey> = self.streams.values().copied().collect();
        for key in keys {
            self.show_status(key);
        }
    }

    fn update_overlay(&mut self, stream_id: u32, change: impl FnOnce(&mut OverlayContent)) {
        if !self.streams.contains_key(&stream_id) {
            return;
        }
        change(self.overlays.entry(stream_id).or_default());
        self.push_overlay(stream_id);
    }

    fn push_overlay(&mut self, stream_id: u32) {
        let Some(&key) = self.streams.get(&stream_id) else { return };
        let Some(mut content) = self.overlays.get(&stream_id).cloned() else { return };
        if !self.settings.shows_diagnostics {
            content.diagnostics = None;
        }
        content.is_compact = self.settings.statistics_style == crate::settings::StatisticsStyle::Compact;
        content.audio = if content.is_compact { None } else { self.audio_line.clone() };
        self.window_command(key, WindowCommand::ShowOverlay(content));
    }

    fn send(&mut self, message: ControlMessage) {
        self.outputs.push(Output::Send(message));
    }

    fn window_command(&mut self, key: WindowKey, command: WindowCommand) {
        self.outputs.push(Output::Window { key, command });
    }
}

fn is_key_release(event: &InputEvent) -> bool {
    matches!(event, InputEvent::Key { is_down: false, .. } | InputEvent::FlagsChanged { .. })
}

#[cfg(test)]
mod tests;
