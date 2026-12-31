//! `DMProtocol/ControlMessage.swift`.
//!
//! Swift's synthesized `Codable` shapes the JSON: an enum case is an object with one key, its labelled associated values
//! are the fields, an unlabelled one is `_0`, a case without values is `{}`, and nil optionals are left out. Field names
//! are Swift's (`streamID`, not `streamId`), hence the explicit renames.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::geometry::{Point, Rect, Size};
use crate::files::{FileItem, FileOffer, FileTransferOutcome};
use crate::input::{InputEvent, NormalizedPoint};
use crate::packets::{AudioCodecKind, VideoCodec};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ControlMessage {
    Hello {
        #[serde(rename = "_0")]
        value: Hello,
    },
    HelloAck {
        #[serde(rename = "_0")]
        value: HelloAck,
    },
    /// `window_id` is the window that could not be opened, when that is what failed. Servers before "Controls Only" (0.9.3 and
    /// older) never say it.
    Error {
        message: String,
        #[serde(rename = "windowID", default, skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
    },
    ListWindows {},
    WindowList {
        #[serde(rename = "_0")]
        value: Vec<WindowInfo>,
    },
    ListApps {},
    AppList {
        #[serde(rename = "_0")]
        value: Vec<LaunchableApp>,
    },
    LaunchApp {
        #[serde(rename = "bundleID")]
        bundle_id: String,
    },
    /// `window_id` is nil when the app showed no shareable window in time.
    AppLaunched {
        #[serde(rename = "bundleID")]
        bundle_id: String,
        #[serde(rename = "windowID", default, skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
    },
    RequestThumbnail {
        #[serde(rename = "windowID")]
        window_id: u32,
        max_pixel_size: i64,
    },
    Thumbnail {
        #[serde(rename = "windowID")]
        window_id: u32,
        #[serde(with = "crate::serde_helpers::base64_data")]
        jpeg: Vec<u8>,
    },
    OpenStream {
        #[serde(rename = "_0")]
        value: OpenStream,
    },
    StreamStarted {
        #[serde(rename = "_0")]
        value: StreamStarted,
    },
    CloseStream {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    StreamEnded {
        #[serde(rename = "streamID")]
        stream_id: u32,
        reason: String,
    },
    RequestKeyFrame {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    FrameAck {
        #[serde(rename = "streamID")]
        stream_id: u32,
        frame_sequence: u32,
    },
    FocusWindow {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    Input {
        #[serde(rename = "streamID")]
        stream_id: u32,
        event: InputEvent,
    },
    WindowChanged {
        #[serde(rename = "_0")]
        value: WindowChanged,
    },
    BeginWindowDrag {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    /// Size in points (DIPs on Windows).
    ResizeWindow {
        #[serde(rename = "streamID")]
        stream_id: u32,
        size: Size,
    },
    SetWindowMinimized {
        #[serde(rename = "streamID")]
        stream_id: u32,
        is_minimized: bool,
    },
    CloseWindow {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    CloseRemoteWindow {
        #[serde(rename = "windowID")]
        window_id: u32,
    },
    QuitApp {
        #[serde(rename = "bundleID")]
        bundle_id: String,
    },
    SetCaretTracking {
        #[serde(rename = "streamID")]
        stream_id: u32,
        is_enabled: bool,
    },
    TextCaret {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<Rect>,
        /// Points; the size of the text at the caret, for the client's composing box (M-43).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font_size: Option<f64>,
    },
    ServerStats {
        #[serde(rename = "_0")]
        value: ServerStreamStats,
    },
    SetStreamPreferences {
        #[serde(rename = "streamID")]
        stream_id: u32,
        client_scale: f64,
        priority: StreamPriority,
    },
    /// How much of the stream the client is using (protocol 24, capability `streamActivity`).
    SetStreamActivity {
        #[serde(rename = "streamID")]
        stream_id: u32,
        activity: StreamActivity,
    },
    /// The layout of the client's hardware keyboard, known only after `hello` (protocol 26): a Mac server types the following
    /// keys with it (40 ANSI, 41 ISO, 42 JIS). A Windows server ignores it, and clients send it to Macs only.
    SetKeyboardType {
        keyboard_type: u32,
    },
    Clipboard {
        #[serde(rename = "_0")]
        value: ClipboardContent,
    },
    Cursor {
        #[serde(rename = "_0")]
        value: CursorImage,
    },
    MenuBar {
        #[serde(rename = "streamID")]
        stream_id: u32,
        menus: Vec<RemoteMenuItem>,
    },
    RequestMenuBar {
        #[serde(rename = "streamID")]
        stream_id: u32,
    },
    RefreshMenu {
        #[serde(rename = "streamID")]
        stream_id: u32,
        path: Vec<MenuPathElement>,
    },
    MenuUpdated {
        #[serde(rename = "streamID")]
        stream_id: u32,
        path: Vec<MenuPathElement>,
        items: Vec<RemoteMenuItem>,
    },
    PressMenuItem {
        #[serde(rename = "streamID")]
        stream_id: u32,
        path: Vec<MenuPathElement>,
    },
    RequestAppIcon {
        #[serde(rename = "bundleID")]
        bundle_id: String,
    },
    AppIcon {
        #[serde(rename = "bundleID")]
        bundle_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_helpers::base64_option")]
        png: Option<Vec<u8>>,
    },
    SetAudio {
        mode: AudioMode,
    },
    AudioStarted {
        #[serde(rename = "_0")]
        value: AudioFormat,
    },
    AudioEnded {
        reason: String,
    },
    SessionState {
        #[serde(rename = "_0")]
        value: RemoteSessionState,
    },
    UnlockScreen {
        password: String,
    },
    OfferFiles {
        #[serde(rename = "_0")]
        value: FileOffer,
    },
    FileOfferAnswer {
        #[serde(rename = "transferID")]
        transfer_id: u32,
        is_accepted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    FileAck {
        #[serde(rename = "transferID")]
        transfer_id: u32,
        received_bytes: u64,
    },
    FileTransferEnded {
        #[serde(rename = "transferID")]
        transfer_id: u32,
        outcome: FileTransferOutcome,
    },
    CancelFileTransfer {
        #[serde(rename = "transferID")]
        transfer_id: u32,
    },
    ProbeDragOut {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(rename = "dragID")]
        drag_id: u32,
        position: NormalizedPoint,
    },
    DragOutOffer {
        #[serde(rename = "dragID")]
        drag_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        items: Option<Vec<FileItem>>,
    },
    RequestDragOut {
        #[serde(rename = "dragID")]
        drag_id: u32,
    },
    EndDragOut {
        #[serde(rename = "dragID")]
        drag_id: u32,
    },
    /// A lossless picture of the window or display of `stream_id` (client → server, protocol 17); answered with a PNG
    /// offered as `FilePurpose::Screenshot`, or `ScreenshotFailed`.
    RequestScreenshot {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(rename = "requestID")]
        request_id: u32,
    },
    ScreenshotFailed {
        #[serde(rename = "requestID")]
        request_id: u32,
        reason: String,
    },
    /// Whether the client wants `RemoteNotification`s (client → server, protocol 18).
    SetNotificationForwarding {
        is_enabled: bool,
    },
    /// A notification appeared on the server (server → client).
    RemoteNotification {
        #[serde(rename = "_0")]
        value: RemoteNotification,
    },
    /// The user clicked the local copy of a notification (client → server).
    OpenNotification {
        id: u32,
        #[serde(rename = "appID", default, skip_serializing_if = "Option::is_none")]
        app_id: Option<String>,
    },
    /// The front window of the notification's app, nil when it has none to show (server → client).
    NotificationOpened {
        id: u32,
        #[serde(rename = "windowID", default, skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
    },
    /// A window of its own that this client's operation brought up on the server (protocol 28, G-100; server → client):
    /// the client opens it, or brings it forward when it shows it already.
    WindowOpenedByInput {
        window: WindowInfo,
    },
    /// The widgets on the server's desktop (protocol 29, capability `widgets`, G-102; client → server).
    ListWidgets {},
    WidgetList {
        #[serde(rename = "_0")]
        value: WidgetList,
    },
    /// Pictures of listed widgets (client → server); answered with one `WidgetPictures`.
    RequestWidgetPictures {
        #[serde(rename = "_0")]
        value: WidgetPictureRequest,
    },
    WidgetPictures {
        #[serde(rename = "_0")]
        value: WidgetPictures,
    },
    /// The client's user agrees that this connection controls windows of apps that run as administrator and User Account
    /// Control prompts, or takes it back (W-136). Off at the start of every connection; without it the server drops that input.
    /// Only for a server that says `RemoteSessionState::is_elevated_input_allowed`.
    SetElevatedInput {
        is_enabled: bool,
    },
    /// This client works the server without a picture, or shows its windows again (client → server, G-118). Off at the start
    /// of every connection. Only for a server that says `HelloAck::supports_controls_only`; it answers with `ControlTarget`.
    SetControlsOnly {
        is_enabled: bool,
    },
    /// The window or display another client shows, for a client that said `SetControlsOnly`: at once and whenever it changes
    /// (server → client, G-118). None when no other client shows any.
    ControlTarget {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<WindowInfo>,
    },
    /// Where the server's pointer is in the stream's picture; None takes it away (server → client, G-118). Only for a client
    /// that said `Hello::draws_remote_pointer`: one that shows a window another client works on without a picture draws the
    /// pointer there, and that other client goes on from there (the place can be outside 0…1 for it).
    RemotePointer {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<NormalizedPoint>,
    },
    Ping {
        client_time: u64,
    },
    Pong {
        client_time: u64,
        server_time: u64,
    },
    /// Asks for the UI element tree of a stream's window or an element at `query.at` (protocol 20).
    RequestElements {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(rename = "requestID")]
        request_id: u32,
        query: ElementQuery,
    },
    ElementTree {
        #[serde(rename = "requestID")]
        request_id: u32,
        snapshot: ElementSnapshot,
    },
    ElementsFailed {
        #[serde(rename = "requestID")]
        request_id: u32,
        reason: String,
    },
    PerformElementAction {
        #[serde(rename = "streamID")]
        stream_id: u32,
        #[serde(rename = "requestID")]
        request_id: u32,
        generation: u64,
        #[serde(rename = "elementID")]
        element_id: u32,
        action: ElementAction,
    },
    ElementActionResult {
        #[serde(rename = "requestID")]
        request_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Asks for recent lines of the server's own log (protocol 23, capability `serverLogs`).
    RequestLogs {
        #[serde(rename = "requestID")]
        request_id: u32,
        query: LogQuery,
    },
    Logs {
        #[serde(rename = "requestID")]
        request_id: u32,
        lines: Vec<String>,
        /// Older matching lines were left out (a limit was reached).
        truncated: bool,
    },
    LogsFailed {
        #[serde(rename = "requestID")]
        request_id: u32,
        reason: String,
    },
}

/// Which log lines `RequestLogs` wants. The server applies its own hard limits on top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    /// The newest this many matching lines (the server's default and cap apply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
    /// Only lines logged within this many seconds before the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_seconds: Option<f64>,
    /// Only lines containing this text (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub protocol_version: u16,
    pub app_version: String,
    pub device_name: String,
    pub pairing_code: String,
    /// The client's `LMGetKbdType()` (40 ANSI, 41 ISO, 42 JIS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_type: Option<u32>,
    /// The user wants the right ⌘ to be the Windows key when the server's ⌘ is Ctrl.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_command_is_windows_key: Option<bool>,
    /// The client can draw a stream whose video is larger than its window (`StreamStarted::video_canvas_size`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepts_video_canvas: Option<bool>,
    /// The largest picture, in pixels, that the client's decoder takes (G-59): the server fits every stream's video into
    /// it (smaller by scale, same shape). Both are left out when the client has no limit; both are needed to apply it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_video_width: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_video_height: Option<i64>,
    /// The client takes `RemotePointer` (G-118). None from clients that would drop the connection at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draws_remote_pointer: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloAck {
    pub protocol_version: u16,
    #[serde(rename = "serverID", with = "crate::serde_helpers::uuid_upper")]
    pub server_id: Uuid,
    pub server_name: String,
    pub default_encoding: EncodingProfile,
    pub supported_codecs: Vec<VideoCodec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_platform: Option<ServerPlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<ServerCapability>>,
    #[serde(
        rename = "serverInstanceID",
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::serde_helpers::uuid_upper_option"
    )]
    pub server_instance_id: Option<Uuid>,
    /// Which build this server is and since when it runs, so a client can tell a stale deployment from a current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_build: Option<ServerBuild>,
    /// The server's pairing code, only for a client let in with the six-digit code the server shows (protocol 27, G-94).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_code: Option<String>,
    /// The server takes `SetControlsOnly` (G-118). None from servers that would drop the connection at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_controls_only: Option<bool>,
}

/// Identifies the running server build (optional in `HelloAck`; the protocol version stays).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerBuild {
    pub app_version: String,
    /// Size of the running executable in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_size: Option<u64>,
    /// Modification time of the running executable, seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_modified_at: Option<f64>,
    /// When the server process started, seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ServerPlatform {
    #[serde(rename = "macOS")]
    MacOs,
    #[serde(rename = "windows")]
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerCapability {
    RemoteMenus,
    AppLaunch,
    ScreenUnlock,
    TextCaret,
    Audio,
    Clipboard,
    Cursor,
    Displays,
    FileDrop,
    FileDragOut,
    Screenshot,
    Notifications,
    /// The server reproduces `GamepadPacket`s with a virtual game controller (protocol 19).
    VirtualGamepad,
    /// Exposes UI element tree queries and actions (protocol 20).
    UiElements,
    /// Answers `requestLogs` with lines of the server's log (protocol 23).
    ServerLogs,
    /// `SetStreamActivity`: fewer frames, or none, of a stream the client is not showing (protocol 24).
    StreamActivity,
    /// `ListWidgets` and `RequestWidgetPictures`: a Mac server's desktop widgets, to look at (protocol 29).
    Widgets,
}

/// `DMProtocol/Widgets.swift` `WidgetList`: `generation` grows with every list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetList {
    pub generation: u32,
    pub widgets: Vec<WidgetInfo>,
}

/// One desktop widget. `key` stays across lists and restarts (`<identifier>#<width>x<height>#<n>`); `size` is the visible
/// content in points, which is what its pictures show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetInfo {
    #[serde(rename = "windowID")]
    pub window_id: u32,
    pub key: String,
    pub title: String,
    pub app_name: String,
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetPictureRequest {
    pub generation: u32,
    #[serde(rename = "windowIDs")]
    pub window_ids: Vec<u32>,
    pub scale: f64,
}

impl WidgetPictureRequest {
    /// The most windows one request names: a server answers the first this many only, so a client asks for the rest in
    /// further requests (Swift `WidgetPictureRequest.mostWindowIDs`).
    pub const MOST_WINDOW_IDS: usize = 64;
}

/// The answer to one `RequestWidgetPictures`, in the request's order; `generation` is the server's current list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetPictures {
    pub generation: u32,
    pub pictures: Vec<WidgetPicture>,
}

/// A JPEG of the widget's content, or none when it could not be taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetPicture {
    #[serde(rename = "windowID")]
    pub window_id: u32,
    #[serde(with = "crate::serde_helpers::base64_option", default, skip_serializing_if = "Option::is_none")]
    pub jpeg: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncodingProfile {
    pub codec: VideoCodec,
    pub low_latency: bool,
    pub scale: Scale,
    pub max_frame_rate: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scale {
    /// The display's pixels (2x on Retina, the monitor's scale on Windows).
    Native,
    /// One pixel per point.
    OneX,
}

/// A shareable window. `frame` is in points (DIPs on Windows), global coordinates with a top-left origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    #[serde(rename = "windowID")]
    pub window_id: u32,
    #[serde(rename = "processID")]
    pub process_id: i32,
    /// An opaque app identifier for the client (its Dock proxies and icons): a bundle ID on the Mac, an AUMID or an
    /// executable path on Windows.
    #[serde(rename = "bundleID", default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    pub app_name: String,
    pub title: String,
    pub frame: Rect,
    /// macOS only: where the window buttons are, so that the client covers the sharing indicator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_button_origin: Option<Point>,
    /// Verified close-button hit bounds, relative to the visible window origin, in DIPs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_button_bounds: Option<Box<Rect>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_background: Option<RgbColor>,
    #[serde(rename = "displayID", default, skip_serializing_if = "Option::is_none")]
    pub display_id: Option<u32>,
    /// True for minimized catalog windows; omitted by older servers and for normal windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_minimized: Option<bool>,
    /// True for the one window that is in front of the others on the server (the topmost window of the frontmost
    /// app on a Mac, the foreground window on Windows). Only set in window lists, and only while it is one of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_frontmost: Option<bool>,
    /// True when the server cannot send this window input: on Windows, the window's process runs as administrator and
    /// the server does not (UIPI drops injected keys and clicks). Omitted otherwise and by the Mac server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_input_blocked: Option<bool>,
}

impl WindowInfo {
    /// `WindowInfo.displayWindowID(index:)`: display pseudo-windows count down from the top of the range.
    pub const fn display_window_id(index: u32) -> u32 {
        u32::MAX - index
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RgbColor {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

/// A notification shown on the server (protocol 18); `app_id` is like `WindowInfo::bundle_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteNotification {
    pub id: u32,
    #[serde(rename = "appID", default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub app_name: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchableApp {
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    pub name: String,
    pub is_running: bool,
    pub is_in_dock: bool,
    /// When the app was last changed, in seconds since 1970 (the Mac: its `Info.plist`; Windows: its executable). A client
    /// compares it with the date its kept copy of the icon was made for, and asks for the icon only when they differ; it
    /// is compared for equality only. None when the server cannot tell (a packaged Windows app): the client then asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenStream {
    #[serde(rename = "windowID")]
    pub window_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<EncodingProfile>,
    pub client_scale: f64,
    pub priority: StreamPriority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub includes_own_apps: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamStarted {
    #[serde(rename = "streamID")]
    pub stream_id: u32,
    pub window: WindowInfo,
    pub encoding: EncodingProfile,
    /// Set for a dialog shown as a child of another stream's window.
    #[serde(rename = "parentStreamID", default, skip_serializing_if = "Option::is_none")]
    pub parent_stream_id: Option<u32>,
    /// Set (for clients that accept it) when the video is larger than the window: the picture is this many points
    /// across and the window shows its top-left `window.frame.size` without scaling it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_canvas_size: Option<Size>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowChanged {
    #[serde(rename = "streamID")]
    pub stream_id: u32,
    pub window: WindowInfo,
    pub is_minimized: bool,
    /// A new `StreamStarted::video_canvas_size`; none leaves it as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_canvas_size: Option<Size>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStreamStats {
    #[serde(rename = "streamID")]
    pub stream_id: u32,
    pub interval: f64,
    pub captured_frames: i64,
    pub skipped_frames: i64,
    pub sent_frames: i64,
    pub average_encode_milliseconds: f64,
    pub max_encode_milliseconds: f64,
    pub changed_area: f64,
    pub pixel_width: i64,
    pub pixel_height: i64,
    pub scale: f64,
    pub bit_rate: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_round_trip_milliseconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_delay_milliseconds: Option<f64>,
    pub unchanged_frames: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_dirty_union: Option<Rect>,
    pub last_dirty_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_rect: Option<Rect>,
}

/// What a client does with a stream. The server chooses the frame rate and the quality work for each level, and treats a
/// minimized window as `Suspended` whatever the client asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamActivity {
    /// Shown: every frame the server can send.
    #[default]
    Active,
    /// Open but not visible: a few frames a second, no sharpening pass.
    Background,
    /// Not watched: no frames. Going back to `Active` sends the latest picture.
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamPriority {
    Smoothness,
    Sharpness,
    LowQuality,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardContent {
    pub representations: Vec<ClipboardRepresentation>,
}

impl ClipboardContent {
    /// `ClipboardContent.maxBytes`.
    pub const MAX_BYTES: usize = 8 << 20;
}

/// `type` is a UTI (`public.utf8-plain-text`, `public.rtf`, `public.png`, `public.tiff`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardRepresentation {
    #[serde(rename = "type")]
    pub uti: String,
    #[serde(with = "crate::serde_helpers::base64_data")]
    pub data: Vec<u8>,
}

/// A PNG at twice the point size; size and hot spot in points from the top-left corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorImage {
    #[serde(with = "crate::serde_helpers::base64_data")]
    pub png: Vec<u8>,
    pub size: Size,
    pub hot_spot: Point,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteMenuItem {
    pub index: i64,
    pub title: String,
    pub is_enabled: bool,
    pub is_separator: bool,
    pub is_checked: bool,
    pub key_equivalent: String,
    pub key_modifiers: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<RemoteMenuItem>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MenuPathElement {
    pub index: i64,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionState {
    pub is_screen_locked: bool,
    pub is_on_console: bool,
    /// True while an app holds Secure Event Input on the server (a password field or a privileged prompt such as
    /// SecurityAgent has the focus), when injected keys and clicks may be ignored. `None` when the server does not
    /// report it (Windows). Optional, so the protocol version stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_secure_input_active: Option<bool>,
    /// True while Windows shows a secure desktop (a User Account Control prompt, W-104) in the unlocked session: no
    /// injected input reaches it, unless `is_elevated_input_allowed`, and it is answered at the PC. `None` from the Mac server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_secure_desktop_active: Option<bool>,
    /// A system dialog of another process that no window of the list shows (M-21: a Mac's SecurityAgent or
    /// CoreServicesUIAgent): it can be answered only on the entire screen. `None` from the Windows server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_dialog: Option<RemoteSystemDialog>,
    /// True while a Windows PC lets clients control administrator windows and User Account Control prompts (W-136): once
    /// this connection's user agreed (`SetElevatedInput`), that input arrives. `None` from every other server; optional,
    /// so the protocol version stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_elevated_input_allowed: Option<bool>,
}

/// A system dialog on the server's screen that no window of the list shows (M-21).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSystemDialog {
    /// The bundle identifier of the process that shows it (`com.apple.SecurityAgent`).
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    /// The process's name in the server's language.
    pub app_name: String,
    /// The window ID of the entire screen the dialog is on (`WindowInfo.displayWindowID(index:)`).
    #[serde(rename = "displayWindowID")]
    pub display_window_id: u32,
}

impl RemoteSessionState {
    /// Injected keys and clicks reach apps only in an unlocked session on the display (`acceptsInput` in Swift).
    // parity: P-accepts-input
    pub fn accepts_input(&self) -> bool {
        !self.is_screen_locked && self.is_on_console
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioMode {
    Off,
    ViewedApps,
    /// The whole remote computer (the name predates Windows servers).
    EntireMac,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFormat {
    pub codec: AudioCodecKind,
    pub sample_rate: i64,
    pub channel_count: i64,
    pub frames_per_packet: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_nodes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<crate::NormalizedPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<bool>,
    /// Only for display streams with `at`: `window` roots the tree at the window under the point instead of the
    /// deepest element. A window stream ignores it. Optional, so the protocol version stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<ElementScope>,
}

/// What an `ElementQuery` with a point (`at`) is rooted at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ElementScope {
    /// The deepest element under the point (the default).
    Element,
    /// The top-level window that holds the element under the point.
    Window,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementSnapshot {
    pub generation: u64,
    pub nodes: Vec<UIElement>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UIElement {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    pub role: String,
    pub platform_role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub frame: Rect,
    pub is_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_focused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_selected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_checked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_expanded: Option<bool>,
    pub actions: Vec<ElementAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ElementAction {
    Press {},
    Focus {},
    SetValue {
        #[serde(rename = "_0")]
        value: String,
    },
    Toggle {},
    Expand {},
    Collapse {},
    Select {},
    ShowMenu {},
    Increment {},
    Decrement {},
    ScrollIntoView {},
}
