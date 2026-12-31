//! A local window for one remote window or display: a top-level window whose client area is two DirectComposition
//! visuals (spike S22): the video, drawn by the stream's decoder thread (`decoder`), and above it the overlay (`overlay`).
//! The window turns the mouse into `InputEvent`s; the keyboard goes through the low-level hook (`hook`) while the window
//! is active; size changes, focus, minimizing and closing are told to the connection as `WindowEvent`s.
//!
//! Everything here runs on the UI thread. The windows are found by their `HWND` (the window procedure) or by the key the
//! connection numbered them with.

mod cursor;
mod remote_pointer;
mod drop;
mod dragout;
mod taskbar;
mod decoder;
pub(crate) mod hook;
mod ime;
mod key_recorder;
pub(crate) mod menu;
mod overlay;
mod chrome;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dm_client_core::composition::{CharAssembler, Composition};
use dm_client_core::connection::{OpenWindow, PictureAction, WindowCommand, WindowEvent, WindowKey, WindowStatus};
use dm_client_core::driver::Handle;
use dm_client_core::keys::KeyRouter;
use dm_client_core::minimize::PendingMinimize;
use dm_client_core::overlay::{Language, OverlayContent, Severity};
use dm_client_core::transfers::{Direction, Phase, TransferUpdate};
use dm_client_core::settings::{ClientSettings, OverlayCorner};
use dm_client_core::video_geometry::VideoGeometry;
use dm_client_core::wheel::{DEFAULT_LINES_PER_NOTCH, PHASE_ENDED, PHASE_NONE, continuous_phase, wheel_scroll};
use dm_protocol::{
    InputEvent, MouseButton, NormalizedPoint, Scroll, ServerPlatform, Size, StreamStarted, VideoPacket, WindowChanged,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice3, IDCompositionDesktopDevice, IDCompositionTarget, IDCompositionVisual2, IDCompositionVisual3,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice,
    IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_LBUTTON, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_COMMAND, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION, IsZoomed, GetWindowRect, AppendMenuW, GetSystemMenu, HMENU, HWND_NOTOPMOST, HWND_TOPMOST, MF_SEPARATOR, MF_STRING,
    WM_ENTERMENULOOP, WM_EXITMENULOOP, WM_INITMENUPOPUP, WM_SYSCOMMAND, WM_UNINITMENUPOPUP,
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetMessageTime, GetSystemMetrics,
    HTCAPTION, HTCLIENT, IDC_ARROW, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SIZE_MINIMIZED, SM_CXDOUBLECLK, SM_CYDOUBLECLK,
    SPI_GETWHEELSCROLLLINES, SPI_GETWORKAREA, SW_MINIMIZE, SW_RESTORE, SWP_NOSIZE, SetCursor, WM_MOVE, WM_SETCURSOR, WS_POPUP, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetTimer,
    SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW, WA_INACTIVE, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SIZE, WM_TIMER,
    WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

pub use decoder::{ClockShare, DecodeCapabilities, DecodeSupport, Gpu, probe_capabilities};

/// Posted to the window that gets `set_gone_notice` when a viewer window has been destroyed.
pub const WM_VIEWER_GONE: u32 = WM_APP + 2;
/// Posted to a viewer window to start the local drag of files pulled out of the remote window (`DoDragDrop` runs a message
/// loop, so it is not started from inside the handling of a driver event).
const WM_START_DRAGOUT: u32 = WM_APP + 3;
/// Posted to a viewer window to move it with the pointer, as the server asked (`beginWindowDrag`).
const WM_BEGIN_WINDOW_DRAG: u32 = WM_APP + 4;
/// Posted to a viewer window to minimize or restore it as the remote window was (`wparam` 1 = minimize).
const WM_APPLY_MINIMIZED: u32 = WM_APP + 5;
const WM_CLIENT_MENU: u32 = WM_APP + 6;
const WM_RESERVED_SHORTCUT: u32 = WM_APP + 7;
/// `wparam` of `WM_RESERVED_SHORTCUT` for F11 on a display (a code that is not a `ReservedShortcut`'s).
const FULL_SCREEN_SHORTCUT: usize = 0xF11;
/// Posted by the worker thread of `drop` when the virtual files of a drop are staged: the window takes them with
/// `drop::take_staged` and sends them (W-76).
const WM_FILES_STAGED: u32 = WM_APP + 8;
const MENU_BUTTON_ID: usize = 0x1061;
const RESIZE_TIMER: usize = 1;
/// Looks again at whether the window is on another virtual desktop (DWM sends no message of the window itself).
const ACTIVITY_TIMER: usize = 3;
/// How often the window looks at whether it is on another virtual desktop or covered by other windows. A window is called covered
/// after `CoverTracker::REQUIRED` looks in a row, so it takes 0.5 to 1 s to be called hidden, and at most 0.5 s to be watched again.
const ACTIVITY_INTERVAL_MS: u32 = 500;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;
const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;
/// `GUID_CONSOLE_DISPLAY_STATE`: whether the monitors are on.
const CONSOLE_DISPLAY_STATE: windows::core::GUID = windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
/// Takes the rows of finished file transfers off the window once they have been shown long enough.
const TRANSFER_TIMER: usize = 2;
/// File transfers shown as rows; the others are summarized.
const RESIZE_DELAY_MS: u32 = 100;
/// After the user resized the window, what the server says about the size is left alone for this long.
const USER_RESIZE_QUIET: Duration = Duration::from_millis(600);
/// Ends a continuous scroll gesture (a touchpad's, a free-spinning wheel's) once no message has come for this long.
const SCROLL_END_TIMER: usize = 4;
const SCROLL_END_DELAY_MS: u32 = 120;
/// A change among the windows of the desktop (a window raised, moved, closed, cloaked) was seen: look at what covers this
/// one soon, instead of waiting for the next of the 500 ms looks (those stay, in case an event is missed). The events of a
/// burst share one look: setting the timer again moves it.
const COVER_EVENT_TIMER: usize = 5;
const COVER_EVENT_DELAY_MS: u32 = 100;
/// The hook that hears of them (`HWINEVENTHOOK`, 0 when there is none yet).
static WINDOW_EVENT_HOOK: AtomicIsize = AtomicIsize::new(0);
/// How long after a quick drag the server's `BeginWindowDrag` still moves the window by that drag (the Mac's `lateWindowDragInterval`).
const LATE_WINDOW_DRAG: Duration = Duration::from_millis(500);
/// The registered message the shell posts when a window's taskbar button has been made; 0 until it is registered.
static TASKBAR_BUTTON_CREATED: AtomicU32 = AtomicU32::new(0);

/// What a window needs to know about the application.
pub struct Context {
    /// The connection the window belongs to: window keys and stream IDs are numbered per connection.
    pub connection: u32,
    pub gpu: Arc<Gpu>,
    pub clock: Arc<ClockShare>,
    pub handle: Handle,
    pub settings: ClientSettings,
    pub language: Language,
    pub keyboard_is_japanese: bool,
}

/// The decoder of each stream, with the window (its handle) that owns it: a window must only change its own entries.
type Routes = Mutex<HashMap<(u32, u32), (isize, Sender<decoder::Message>)>>;

fn routes() -> &'static Routes {
    static ROUTES: OnceLock<Routes> = OnceLock::new();
    ROUTES.get_or_init(Default::default)
}

/// Gives a video packet to the decoder of its stream on that connection; false when no window shows that stream (the
/// caller acknowledges it).
pub fn route_video(connection: u32, packet: VideoPacket) -> bool {
    let sender = routes().lock().expect("routes").get(&(connection, packet.stream_id)).map(|(_, sender)| sender.clone());
    match sender {
        Some(sender) => sender.send(decoder::Message::Packet(packet)).is_ok(),
        None => false,
    }
}

static GONE_NOTICE: AtomicIsize = AtomicIsize::new(0);

pub fn set_gone_notice(window: HWND) {
    GONE_NOTICE.store(window.0 as isize, Ordering::Relaxed);
}

thread_local! {
    static BY_WINDOW: RefCell<HashMap<isize, Rc<Viewer>>> = RefCell::new(HashMap::new());
}

pub fn find(connection: u32, key: WindowKey) -> Option<Rc<Viewer>> {
    BY_WINDOW.with(|map| map.borrow().values().find(|viewer| viewer.connection == connection && viewer.key == key).cloned())
}

pub fn count() -> usize {
    BY_WINDOW.with(|map| map.borrow().len())
}

// The system menu hands `WM_SYSCOMMAND` the command with its low four bits used by the system (`& 0xFFF0`): the
// commands are multiples of 16.
const COMMAND_CLOSE_REMOTE: usize = 0x1050;
const COMMAND_FULL_SCREEN: usize = 0x1060;
/// New settings reach every open window.
pub fn apply_settings_all(settings: &ClientSettings) {
    let viewers: Vec<Rc<Viewer>> = BY_WINDOW.with(|map| map.borrow().values().cloned().collect());
    for viewer in viewers {
        viewer.apply_settings(settings.clone());
    }
}

/// Keep remote closing available separately from the local viewing commands.
fn add_system_menu(window: HWND, language: Language, is_display: bool) {
    unsafe {
        let menu = GetSystemMenu(window, false);
        if menu.is_invalid() {
            return;
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let close_remote = HSTRING::from(dm_client_core::localized::tr(language, "Close Window on Remote Machine"));
        let _ = AppendMenuW(menu, MF_STRING, COMMAND_CLOSE_REMOTE, PCWSTR(close_remote.as_ptr()));
        if is_display {
            // The whole screen of the remote machine can fill this PC's screen (F11 does it from the keyboard).
            let full_screen = HSTRING::from(format!("{}\tF11", dm_client_core::localized::tr(language, "Full Screen")));
            let _ = AppendMenuW(menu, MF_STRING, COMMAND_FULL_SCREEN, PCWSTR(full_screen.as_ptr()));
        }
    }
}

fn lookup(window: HWND) -> Option<Rc<Viewer>> {
    BY_WINDOW.with(|map| map.borrow().get(&(window.0 as isize)).cloned())
}

struct Scene {
    device: ID3D11Device,
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    _video_visual: IDCompositionVisual2,
    _overlay_visual: IDCompositionVisual2,
    /// The server's pointer while another client moves it (W-137).
    pointer: remote_pointer::RemotePointer,
    overlay: overlay::Overlay,
    decoder: decoder::Running,
}

impl Drop for Scene {
    /// In a defined order: the decoder thread stops first, then the Direct2D target is released and the context flushed.
    /// (Left alone, the process stayed in the exit spinning: spike S22.)
    fn drop(&mut self) {
        self.decoder.stop();
        if let Ok(context) = unsafe { self.device.GetImmediateContext() } {
            unsafe {
                context.ClearState();
                context.Flush();
            }
        }
    }
}

struct State {
    stream_id: u32,
    scale: f32,
    /// The client area in physical pixels.
    client: (u32, u32),
    /// The remote content and optional encoded canvas, in window points.
    geometry: VideoGeometry,
    status: Option<WindowStatus>,
    /// The status has an Open Entire Screen button beside its own (M-20: Locked with the lock screen on the main display).
    can_open_display: bool,
    overlay_content: Option<OverlayContent>,
    shows_statistics: bool,
    corner: OverlayCorner,
    border: Option<dm_client_core::connection::BorderColor>,
    minimized: bool,
    pending_minimize: PendingMinimize,
    buttons: u8,
    close_bounds: Option<dm_protocol::Rect>,
    close_press: dm_client_core::window_controls::CloseButtonPress,
    clicks: Clicks,
    last_user_resize: Option<Instant>,
    /// The text the local input method is composing.
    composition: Option<Composition>,
    /// The caret of the remote window (points of the remote window) and the size of its text, while the server tracks it.
    caret: Option<(dm_protocol::Rect, Option<f64>)>,
    /// Files being sent from this window (dropped on it), and those that have just ended.
    transfers: dm_client_core::transfer_list::TransferList,
    /// The forwarded left drag has left the window and the server was asked whether it carries files.
    has_probed_drag_out: bool,
    /// The pointer (screen) and the window's top left when a left button press was forwarded, until it is let go.
    forwarded_left_down: Option<((i32, i32), (i32, i32))>,
    /// Where a quick forwarded drag would have put the window, for a `BeginWindowDrag` that arrives after the release.
    released_drag: Option<((i32, i32), Instant)>,
    /// True while a local `DoDragDrop` from this viewer is active (prevents dropping back onto self).
    is_dragging_out: bool,
    /// Files the remote drag holds, waiting for the local drag to start: the drag ID and the items.
    drag_out: Option<(u32, Vec<dm_protocol::FileItem>)>,
}


#[derive(Default)]
struct Clicks {
    time: u32,
    x: i32,
    y: i32,
    button: u8,
    count: i64,
}

pub struct Viewer {
    pub connection: u32,
    pub key: WindowKey,
    hwnd: HWND,
    handle: Handle,
    gamepad: crate::gamepad::Forwarder,
    language: Language,
    platform: ServerPlatform,
    is_display: bool,
    host_name: String,
    settings: RefCell<ClientSettings>,
    keyboard_is_japanese: bool,
    /// "Keep Window on Top" and "Fade Window While Inactive" (the window options of the Mac client).
    pinned: Cell<bool>,
    launch_key: Option<uuid::Uuid>,
    ghosted: Cell<bool>,
    /// "Use Local Input Method": typing goes through this PC's input method (`ime`, `KeyRouter::set_local_input`).
    local_input: Cell<bool>,
    /// The first half of a surrogate pair of `WM_CHAR`.
    chars: Cell<CharAssembler>,
    /// The remote app's icon, in the title bar and the taskbar.
    icons: RefCell<Option<taskbar::Icons>>,
    /// The Mac server's menu bar for this window (None for windows that show their menus in the picture).
    menu: RefCell<Option<menu::RemoteMenu>>,
    client_menu: RefCell<Option<crate::client_menu::ClientMenu>>,
    /// Fixed at creation; taking the popup menu during tracking must not change the opacity path.
    has_redirection_surface: bool,
    popup_controls: bool,
    hidden_title_bar: bool,
    /// What a saved picture of this window is named after: its title, else its app (W-78).
    picture_name: RefCell<String>,
    menu_button: Cell<HWND>,
    active: Cell<bool>,
    /// What is known about the window being seen, and what the server was last told (a dialog says nothing: it follows its window).
    visibility: Cell<dm_client_core::window_activity::Visibility>,
    activity: Cell<dm_protocol::StreamActivity>,
    /// How long other windows have covered this one (looks in a row), so that a moment of it is not called hidden.
    cover_tracker: Cell<dm_client_core::window_activity::CoverTracker>,
    /// A continuous scroll gesture is under way, and where it last was (so that its end can be sent there).
    scroll_in_progress: Cell<Option<NormalizedPoint>>,
    /// The registration for the monitors' on/off notifications (an `HPOWERNOTIFY`), 0 when there is none.
    power_notification: Cell<isize>,
    programmatic: Cell<bool>,
    /// A display that fills the screen: the window style and place to go back to.
    full_screen: RefCell<Option<(isize, windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT)>>,
    cursor: RefCell<Option<(dm_protocol::CursorImage, cursor::Cursor)>>,
    /// The window this one is a dialog of.
    parent: Option<WindowKey>,
    /// Where the remote window is, in points, on the server's screen: a dialog is placed relative to its parent's.
    frame_origin: Cell<(f64, f64)>,
    state: RefCell<State>,
    scene: RefCell<Option<Scene>>,
}

/// Where this PC's pointer is on the screen.
fn screen_pointer() -> (i32, i32) {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    (point.x, point.y)
}

fn swap_chain(factory: &IDXGIFactory2, device: &ID3D11Device, size: (u32, u32), premultiplied: bool) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: size.0,
        Height: size.1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: if premultiplied { DXGI_ALPHA_MODE_PREMULTIPLIED } else { DXGI_ALPHA_MODE_IGNORE },
        Flags: 0,
    };
    unsafe { factory.CreateSwapChainForComposition(device, &desc, None) }
}

fn register_class() {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(|| {
        let instance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
            lpszClassName: w!("DeskMeltViewer"),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        install_window_event_hook();
        TASKBAR_BUTTON_CREATED.store(unsafe { windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(w!("TaskbarButtonCreated")) }, Ordering::Relaxed);
    });
}

/// Hears of the changes among the windows of the desktop that can change what covers a viewer: the foreground window, a
/// window that moves or is resized, the z order, a window cloaked or shown again. Out of context: the calls come on this
/// thread, between its messages.
fn install_window_event_hook() {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    use windows::Win32::UI::WindowsAndMessaging::WINEVENT_OUTOFCONTEXT;
    const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
    // Not one range from REORDER to LOCATIONCHANGE: it would take in the focus, selection and state changes of every
    // window of the system too.
    const EVENT_OBJECT_REORDER: u32 = 0x8004;
    const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
    const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
    const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;
    for (first, last) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
        let hook = unsafe { SetWinEventHook(first, last, None, Some(on_window_event), 0, 0, WINEVENT_OUTOFCONTEXT) };
        if hook.is_invalid() {
            dm_win::log!("cannot hear of changes among the windows ({first:#x}..{last:#x}): the 500 ms looks do it");
        } else {
            // The first hook stands for them all in the static; the others stay installed for the life of the process.
            let _ = WINDOW_EVENT_HOOK.compare_exchange(0, hook.0 as isize, Ordering::Relaxed, Ordering::Relaxed);
        }
    }
}

unsafe extern "system" fn on_window_event(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Only whole windows (`OBJID_WINDOW`, no child): the cursor, carets and controls report themselves here too.
    if window.0.is_null() || object != 0 || child != 0 {
        return;
    }
    let _ = event;
    let viewers: Vec<HWND> = BY_WINDOW.with(|map| map.borrow().values().filter(|viewer| viewer.parent.is_none()).map(|viewer| viewer.hwnd).collect());
    for hwnd in viewers {
        unsafe { SetTimer(Some(hwnd), COVER_EVENT_TIMER, COVER_EVENT_DELAY_MS, None) };
    }
}

/// The name a saved picture of the window carries: its title, or its app when it has none.
fn picture_name(window: &dm_protocol::WindowInfo) -> String {
    if window.title.is_empty() { window.app_name.clone() } else { window.title.clone() }
}

fn title_text(window: &dm_protocol::WindowInfo, host_name: &str) -> String {
    if window.display_id.is_some() {
        return format!("{} — {host_name}", window.title);
    }
    if window.title.is_empty() { format!("{} — {host_name}", window.app_name) } else { format!("{} — {} ({host_name})", window.app_name, window.title) }
}

/// Opens the local window of a stream that has started.
pub fn create(open: &OpenWindow, context: &Context) -> Result<Rc<Viewer>> {
    register_class();
    let window = &open.started.window;
    let parent_viewer = open.parent.and_then(|parent| find(context.connection, parent));
    let is_dialog = parent_viewer.is_some();
    let system_dpi = unsafe { GetDpiForSystem() };
    let scale = system_dpi as f32 / 96.0;
    let is_display = window.display_id.is_some();
    let popup_controls = open.server_platform == ServerPlatform::Windows && !is_dialog && !is_display;
    let hidden_title_bar = popup_controls && context.settings.windows_title_bar == dm_client_core::settings::WindowsTitleBar::RemoteOnly;
    // The client area at the remote window's size; smaller if the screen is not large enough (the remote window is then
    // asked to follow, below).
    let (mut width, mut height) = ((f64::from(scale) * window.frame.size.width).round(), (f64::from(scale) * window.frame.size.height).round());
    let mut work = RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _), Default::default()) };
    let (limit_w, limit_h) = (f64::from(work.right - work.left) * 0.92, f64::from(work.bottom - work.top) * 0.88);
    let mut shrunk = false;
    if !is_dialog && limit_w > 0.0 && limit_h > 0.0 && (width > limit_w || height > limit_h) {
        let factor = (limit_w / width).min(limit_h / height);
        width = (width * factor).round();
        height = (height * factor).round();
        shrunk = true;
    }
    // An IME child can be smaller than a normal viewer; enlarging its initial client would scale its content.
    let (width, height) = if is_dialog {
        (width.max(1.0) as i32, height.max(1.0) as i32)
    } else {
        (width.max(160.0) as i32, height.max(120.0) as i32)
    };
    // A dialog is a frameless window owned by its parent, placed where it is relative to the parent on the server.
    let style = if is_dialog { WS_POPUP } else { WS_OVERLAPPEDWINDOW };
    // A window with a menu bar keeps the system's redirection surface: the menu bar is painted into it, and with
    // WS_EX_NOREDIRECTIONBITMAP it stayed blank. The picture is composed over it all the same.
    let has_menu = !is_dialog && !popup_controls;
    let mut extended = if has_menu {
        windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0)
    } else {
        windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP
    };
    if is_dialog {
        extended |= windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW;
    }
    let (x, y) = parent_viewer.as_ref().map_or((CW_USEDEFAULT, CW_USEDEFAULT), |parent| parent.dialog_origin(window.frame.origin.x, window.frame.origin.y, scale));
    let mut rect = RECT { left: 0, top: 0, right: width, bottom: height };
    if !hidden_title_bar { unsafe { AdjustWindowRectExForDpi(&mut rect, style, has_menu, extended, system_dpi)? }; }
    let title = HSTRING::from(title_text(window, &open.host_name));
    let instance = unsafe { GetModuleHandleW(None)? };
    let hwnd = unsafe {
        CreateWindowExW(
            extended,
            w!("DeskMeltViewer"),
            PCWSTR(title.as_ptr()),
            style,
            x,
            y,
            rect.right - rect.left,
            rect.bottom - rect.top,
            parent_viewer.as_ref().map(|parent| parent.hwnd),
            None,
            Some(instance.into()),
            None,
        )?
    };

    let client_menu = if is_dialog { None } else if popup_controls { Some(crate::client_menu::ClientMenu::popup(context.language)?) } else { Some(crate::client_menu::ClientMenu::new(hwnd, context.language)?) };
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client)? };
    let size = if hidden_title_bar { (width as u32, height as u32) } else { (client.right.max(1) as u32, client.bottom.max(1) as u32) };
    let device = &context.gpu.device;
    let dxgi: IDXGIDevice = device.cast()?;
    let factory: IDXGIFactory2 = unsafe { dxgi.GetAdapter()?.GetParent()? };
    let dcomp: IDCompositionDesktopDevice = unsafe { DCompositionCreateDevice3(&dxgi)? };
    let target = unsafe { dcomp.CreateTargetForHwnd(hwnd, !popup_controls)? };
    let root = unsafe { dcomp.CreateVisual()? };
    let video_chain = swap_chain(&factory, device, size, false)?;
    let overlay_chain = swap_chain(&factory, device, size, true)?;
    let video_visual = unsafe { dcomp.CreateVisual()? };
    let overlay_visual = unsafe { dcomp.CreateVisual()? };
    let pointer = remote_pointer::RemotePointer::new(&dcomp)?;
    unsafe {
        video_visual.SetContent(&video_chain)?;
        overlay_visual.SetContent(&overlay_chain)?;
        root.AddVisual(&video_visual, false, None)?;
        root.AddVisual(pointer.visual(), true, &video_visual)?;
        root.AddVisual(&overlay_visual, true, pointer.visual())?;
        target.SetRoot(&root)?;
        dcomp.Commit()?;
    }
    let overlay = overlay::Overlay::new(device, overlay_chain, size, scale)?;
    let running = decoder::spawn(
        open.started.stream_id,
        context.gpu.clone(),
        context.clock.clone(),
        context.handle.clone(),
        video_chain,
        size,
        VideoGeometry::new(window.frame.size, open.started.video_canvas_size),
    )
    .map_err(|error| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string()))?;
    routes().lock().expect("routes").insert((context.connection, open.started.stream_id), (hwnd.0 as isize, running.sender.clone()));

    let launch_key = if !is_dialog && !is_display {
        window.bundle_id.as_deref().and_then(|id| crate::store::register_launcher(&open.host_key, id, &window.app_name))
    } else { None };
    if !is_dialog {
        add_system_menu(hwnd, context.language, is_display);
        // One taskbar group per remote app, named and drawn as the app.
        if context.settings.shows_remote_apps_in_taskbar {
            let app_key = window.bundle_id.clone().unwrap_or_else(|| window.app_name.clone());
            // "Notes (mac-server)": the group is told by its app and by the machine it runs on.
            taskbar::set_identity(hwnd, &open.host_key, &app_key, &format!("{} ({})", window.app_name, open.host_name), launch_key);
        }
    }
    let viewer = Rc::new(Viewer {
        connection: context.connection,
        key: open.key,
        hwnd,
        handle: context.handle.clone(),
        gamepad: crate::gamepad::Forwarder::new(context.handle.clone(), open.key, open.started.stream_id,
            window.bundle_id.clone().unwrap_or_else(|| format!("name:{}", window.app_name)), window.app_name.clone()),
        language: context.language,
        platform: open.server_platform,
        is_display,
        host_name: open.host_name.clone(),
        settings: RefCell::new(context.settings.clone()),
        keyboard_is_japanese: context.keyboard_is_japanese,
        pinned: Cell::new(false),
        launch_key,
        ghosted: Cell::new(false),
        // A dialog starts as its parent types, not with the default for new windows (the Mac client's `attach(to:)`).
        local_input: Cell::new(parent_viewer.as_ref().map_or(context.settings.uses_local_input_method, |parent| parent.local_input.get())),
        chars: Cell::new(CharAssembler::default()),
        icons: RefCell::new(None),
        client_menu: RefCell::new(client_menu),
        has_redirection_surface: has_menu,
        popup_controls,
        hidden_title_bar,
        picture_name: RefCell::new(picture_name(window)),
        menu_button: Cell::new(HWND::default()),
        menu: RefCell::new((open.server_platform == ServerPlatform::MacOs && !is_display && !is_dialog).then(|| menu::RemoteMenu::new(dm_client_core::localized::tr(context.language, "Loading…")))),
        active: Cell::new(true),
        visibility: Cell::new(Default::default()),
        activity: Cell::new(dm_protocol::StreamActivity::Active),
        cover_tracker: Cell::new(Default::default()),
        scroll_in_progress: Cell::new(None),
        power_notification: Cell::new(0),
        programmatic: Cell::new(false),
        full_screen: RefCell::new(None),
        cursor: RefCell::new(None),
        parent: open.parent.filter(|_| is_dialog),
        frame_origin: Cell::new((window.frame.origin.x, window.frame.origin.y)),
        state: RefCell::new(State {
            stream_id: open.started.stream_id,
            scale,
            client: size,
            geometry: VideoGeometry::new(window.frame.size, open.started.video_canvas_size),
            status: open.status,
            can_open_display: open.can_open_display,
            overlay_content: None,
            shows_statistics: open.shows_statistics,
            corner: open.statistics_corner,
            border: open.border,
            minimized: false,
            pending_minimize: PendingMinimize::default(),
            buttons: 0,
            close_bounds: if popup_controls { window.close_button_bounds.as_deref().copied().and_then(|b| dm_client_core::window_controls::valid_close_bounds(b, window.frame.size)) } else { None },
            close_press: Default::default(),
            clicks: Clicks::default(),
            last_user_resize: None,
            composition: None,
            caret: None,
            transfers: Default::default(),
            has_probed_drag_out: false,
            forwarded_left_down: None,
            released_drag: None,
            is_dragging_out: false,
            drag_out: None,
        }),
        scene: RefCell::new(Some(Scene {
            device: device.clone(),
            dcomp,
            _target: target,
            root,
            _video_visual: video_visual,
            _overlay_visual: overlay_visual,
            pointer,
            overlay,
            decoder: running,
        })),
    });
    BY_WINDOW.with(|map| map.borrow_mut().insert(hwnd.0 as isize, viewer.clone()));
    if let Some(parent) = &parent_viewer {
        if parent.pinned.get() {
            viewer.set_pinned(true);
        }
        for member in viewer.group_members() {
            member.apply_opacity();
        }
    }
    if popup_controls {
        match chrome::create_button(hwnd, MENU_BUTTON_ID) {
            Ok(button) => viewer.menu_button.set(button),
            Err(error) => { viewer.destroy(); return Err(error); }
        }
        viewer.place_menu_button();
    }
    if hidden_title_bar {
        viewer.programmatic.set(true);
        let _ = unsafe { SetWindowPos(hwnd, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_FRAMECHANGED) };
        viewer.programmatic.set(false);
    }
    drop::register(hwnd);
    viewer.watch_visibility();
    viewer.redraw_overlay();
    if viewer.local_input.get() {
        viewer.event(WindowEvent::CaretTracking(true));
    }
    if !is_dialog && let Some(png) = &open.app_icon {
        viewer.set_app_icon(png);
    }
    if let Some(image) = &open.cursor {
        viewer.set_cursor(image.clone());
    }
    // Showing the window sizes it; that is not the user's doing.
    viewer.programmatic.set(true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    viewer.programmatic.set(false);
    // The first remote window's hint (G-76 / W-101), not over a dialog.
    if !is_dialog {
        crate::onboarding::offer_window_hint(hwnd);
    }
    // The window may have landed on a monitor with another scale, or been made smaller than the remote window.
    let dpi_scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    if (dpi_scale - scale).abs() > 0.01 {
        viewer.set_scale(dpi_scale);
        viewer.event(WindowEvent::DisplayScaleChanged(f64::from(dpi_scale)));
    }
    if shrunk && !is_display && !is_dialog {
        viewer.send_size();
    }
    Ok(viewer)
}

impl Viewer {
    fn place_menu_button(&self) {
        let button = self.menu_button.get();
        if button.is_invalid() { return; }
        let (width, height, scale) = {
            let state = self.state.borrow();
            (state.client.0 as i32, state.client.1 as i32, state.scale)
        };
        let corner = self.settings.borrow().viewer_menu_button_corner;
        let (x, y, side) = dm_client_core::window_controls::menu_button_bounds(width, height, scale, corner);
        let _ = unsafe { SetWindowPos(button, None, x, y, side, side, SWP_NOZORDER | SWP_NOACTIVATE) };
        unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(button), None, true); }
    }

    fn close_from_button(&self) {
        if self.scene.borrow().is_none() { return; }
        if self.closes_remote_window() { self.event(WindowEvent::CloseRemote); }
        else { self.event(WindowEvent::Closed); self.destroy(); }
    }

    fn client_menu_state(&self) -> dm_client_core::client_menu::WindowState {
        let (supports_virtual_gamepad, sends_controller_directly, profile) = self.gamepad.menu_state();
        // A dialog's viewer has no client menu of its own; only a top-level window asks the connection.
        let has_widgets = self.parent.is_none() && crate::app::supports_widgets(self.connection);
        dm_client_core::client_menu::WindowState { pinned: self.pinned.get(), ghosted: self.ghosted.get(), local_input: self.local_input.get(),
            supports_virtual_gamepad, sends_controller_directly, gamepad_profile: Some(profile), has_widgets }
    }

    fn show_client_menu(&self) {
        if !self.popup_controls || self.scene.borrow().is_none() { return; }
        let servers = crate::app::menu_servers();
        let Some(mut menu) = self.client_menu.borrow_mut().take() else { return };
        let state = self.client_menu_state();
        menu.prepare_popup(state, &servers, self.language, self.settings.borrow().viewer_menu_button_corner, unsafe { GetDpiForWindow(self.hwnd) });
        let mut rect = RECT::default();
        let _ = unsafe { GetWindowRect(self.menu_button.get(), &mut rect) };
        hook::set_menu_open(true);
        // TrackPopupMenu runs a nested message loop. No APP, menu, state or settings borrow spans it.
        let id = unsafe { windows::Win32::UI::WindowsAndMessaging::TrackPopupMenuEx(menu.handle(),
            (windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD | windows::Win32::UI::WindowsAndMessaging::TPM_NONOTIFY).0,
            rect.left, rect.bottom, self.hwnd, None) }.0 as u32;
        hook::set_menu_open(false);
        let command = menu.command(id);
        if self.scene.borrow().is_none() { return; }
        *self.client_menu.borrow_mut() = Some(menu);
        let _ = unsafe { SetFocus(Some(self.hwnd)) };
        if (0xFFF0..=0xFFF3).contains(&id) {
            let corner = [OverlayCorner::TopLeading, OverlayCorner::TopTrailing, OverlayCorner::BottomLeading, OverlayCorner::BottomTrailing][(id-0xFFF0) as usize];
            crate::app::change_settings(|settings| settings.viewer_menu_button_corner = corner);
        } else if let Some(command) = command { self.client_command(command); }
    }

    /// Starts following whether the window can be seen (protocol 24): the user's session locking, the monitors going off, and
    /// the window being on another virtual desktop. A dialog follows its window on the server.
    fn watch_visibility(&self) {
        if self.parent.is_some() {
            return;
        }
        unsafe {
            let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
                self.hwnd,
                windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
            );
            if let Ok(registration) = windows::Win32::System::Power::RegisterPowerSettingNotification(
                windows::Win32::Foundation::HANDLE(self.hwnd.0),
                &CONSOLE_DISPLAY_STATE,
                windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE,
            ) {
                self.power_notification.set(registration.0);
            }
            SetTimer(Some(self.hwnd), ACTIVITY_TIMER, ACTIVITY_INTERVAL_MS, None);
        }
    }

    fn stop_watching_visibility(&self) {
        unsafe {
            let _ = windows::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(self.hwnd);
            let registration = self.power_notification.replace(0);
            if registration != 0 {
                let _ = windows::Win32::System::Power::UnregisterPowerSettingNotification(
                    windows::Win32::System::Power::HPOWERNOTIFY(registration as _),
                );
            }
        }
    }

    /// Changes what is known about the window being seen and, when that changes whether it is watched, tells the server.
    fn update_visibility(&self, change: impl FnOnce(&mut dm_client_core::window_activity::Visibility)) {
        if self.parent.is_some() {
            return;
        }
        let mut visibility = self.visibility.get();
        change(&mut visibility);
        self.visibility.set(visibility);
        let activity = visibility.activity();
        if self.activity.replace(activity) != activity {
            self.event(WindowEvent::Activity(activity));
        }
    }

    /// A window on another virtual desktop is cloaked by the desktop manager.
    fn check_cloaked(&self) {
        let mut cloaked = 0u32;
        let is_known = unsafe {
            windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                self.hwnd,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        }
        .is_ok();
        self.update_visibility(|visibility| visibility.is_cloaked = is_known && cloaked != 0);
    }

    /// Whether other windows hide all of this one (phase B of `docs/done/stream-activity-clients-20261119.md`). Only windows
    /// above it that certainly hide what is behind them count; a doubt means not covered, because a window that is seen
    /// and not watched is the worst mistake.
    fn check_covered(&self) {
        if self.parent.is_some() {
            return;
        }
        let looks_covered = unsafe { self.is_covered_by_other_windows() };
        let mut tracker = self.cover_tracker.get();
        let is_covered = tracker.look(looks_covered);
        self.cover_tracker.set(tracker);
        self.update_visibility(|visibility| visibility.is_covered = is_covered);
    }

    /// The server applies this window's activity to its dialogs too. Each one must be covered in its own z order:
    /// a dialog may extend beyond its parent, or be above a window that covers only the parent.
    unsafe fn is_covered_by_other_windows(&self) -> bool {
        let children: Vec<Rc<Viewer>> =
            BY_WINDOW.with(|map| map.borrow().values().filter(|viewer| viewer.connection == self.connection && viewer.parent == Some(self.key)).cloned().collect());
        (unsafe { Self::is_window_covered(self.hwnd) })
            && children.iter().all(|child| unsafe { Self::is_window_covered(child.hwnd) })
    }

    /// One look: the windows above `hwnd` in the z order, and whether the solid ones among them cover all of it.
    unsafe fn is_window_covered(hwnd: HWND) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow, IsIconic, IsWindowVisible};
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return false;
            }
            let Some(own) = visible_bounds(hwnd) else { return false };
            let mut covers = Vec::new();
            let mut above = GetWindow(hwnd, GW_HWNDPREV).ok();
            // The z order is a list of a few dozen windows; a loop that does not end is not to be believed.
            for _ in 0..4000 {
                let Some(window) = above.filter(|window| !window.0.is_null()) else {
                    return dm_client_core::window_activity::is_fully_covered(own, &covers);
                };
                if is_solid(window) {
                    covers.extend(visible_bounds(window));
                }
                above = GetWindow(window, GW_HWNDPREV).ok();
            }
            false
        }
    }

    fn event(&self, event: WindowEvent) {
        if matches!(event, WindowEvent::Closed | WindowEvent::CloseRemote) { self.gamepad.activate(false); }
        let key = self.key;
        self.handle.call(move |connection| connection.window_event(key, event));
    }

    fn input(&self, event: InputEvent) {
        self.event(WindowEvent::Input(event));
    }

    fn set_scale(&self, scale: f32) {
        self.state.borrow_mut().close_press.cancel();
        self.state.borrow_mut().scale = scale;
        self.place_menu_button();
        let image = self.cursor.borrow().as_ref().map(|(image, _)| image.clone());
        if let Some(image) = image {
            self.set_cursor(image);
        }
        if let Some(scene) = self.scene.borrow_mut().as_mut() {
            scene.overlay.set_scale(scale);
        }
        self.redraw_overlay();
        self.place_candidates();
    }

    /// The client area in points (DIPs), what the server resizes the remote window to.
    fn send_size(&self) {
        let state = self.state.borrow();
        let scale = f64::from(state.scale);
        let size = Size::new((f64::from(state.client.0) / scale).round(), (f64::from(state.client.1) / scale).round());
        // Already the remote window's size (within a point of rounding): nothing to ask for.
        let remote = state.geometry.window_size();
        if (size.width - remote.width).abs() < 1.5 && (size.height - remote.height).abs() < 1.5 {
            return;
        }
        drop(state);
        dm_win::log!("window {}: the user's size is {}x{} pt, asked of the server", self.key, size.width, size.height);
        self.event(WindowEvent::Resized(size));
    }

    fn redraw_overlay(&self) {
        let is_dark = crate::store::is_dark_theme();
        let state = self.state.borrow();
        let mut lines: Vec<(String, Severity)> = Vec::new();
        if state.shows_statistics && let Some(content) = &state.overlay_content {
            let compact = content.is_compact;
            for line in content.lines() {
                lines.push((if compact { line.text.clone() } else { format!("{}  {}", line.label, line.text) }, line.severity));
            }
        }
        let status = state.status.map(|status| status.message(self.language));
        let action_label = match state.status {
            Some(WindowStatus::Locked) => Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::UNLOCK_BUTTON)),
            Some(WindowStatus::InputBlocked) => Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::OK)),
            Some(status) if status.asks_for_consent() => Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::ALLOW)),
            Some(WindowStatus::SystemDialog) => {
                Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::OPEN_ENTIRE_SCREEN))
            }
            Some(WindowStatus::ElevatedPromptOnDisplay) if state.can_open_display => {
                Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::OPEN_ENTIRE_SCREEN))
            }
            _ => None,
        };
        // M-20: Locked keeps Unlock… as its button and offers the entire screen with the lock screen beside it. W-136: Not Now
        // beside Allow.
        let secondary_label = match state.status {
            Some(WindowStatus::Locked) if state.can_open_display => {
                Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::OPEN_ENTIRE_SCREEN))
            }
            Some(WindowStatus::ElevatedWindowConsent) => Some(dm_client_core::main_view::pick(self.language, dm_client_core::main_view::NOT_NOW)),
            _ => None,
        };
        let composing = state.composition.as_ref().map(|composition| {
            let pixels_per_point = {
                let video = state.geometry.content_rect(state.client);
                f64::from(video.right - video.left) / state.geometry.window_size().width
            };
            overlay::Composing {
                composition,
                caret: self.caret_in_overlay(&state),
                font_size: state.caret.as_ref().and_then(|(_, size)| *size).map(|size| (size * pixels_per_point / f64::from(state.scale)) as f32),
                is_dark,
            }
        });
        let transfers = self.transfer_rows(&state);
        let content = overlay::Content { lines: &lines, corner: state.corner, status, action_label, secondary_label, composing, transfers: &transfers, border: state.border, corner_radius: if self.full_screen.borrow().is_some() { 0.0 } else { window_corner_radius(self.hwnd) }, is_dark };
        let corner = state.corner;
        let _ = corner;
        if let Some(scene) = self.scene.borrow_mut().as_mut() {
            scene.overlay.draw(&content);
        }
    }

    /// Unclamped coordinates: a release outside the video must not become a click at its top edge.
    fn remote_point(&self, x: i32, y: i32) -> (f64, f64) {
        let state = self.state.borrow();
        state.geometry.remote_point(state.client, x, y)
    }

    fn normalize(&self, x: i32, y: i32) -> NormalizedPoint {
        let state = self.state.borrow();
        state.geometry.normalize(state.client, x, y)
    }

    /// Only canvas content accepts a new pointer operation; captured drags/releases still reach the server.
    fn accepts_pointer(&self, x: i32, y: i32) -> bool {
        let state = self.state.borrow();
        !state.geometry.has_canvas() || state.geometry.content_rect(state.client).contains(x, y)
    }

    fn update_geometry(&self, geometry: VideoGeometry) {
        {
            let mut state = self.state.borrow_mut();
            state.geometry = geometry;
            state.close_press.cancel();
        }
        if let Some(scene) = self.scene.borrow().as_ref() {
            let _ = scene.decoder.sender.send(decoder::Message::Geometry(geometry));
        }
        self.place_remote_pointer();
        self.redraw_overlay();
        self.place_candidates();
    }

    fn set_cursor(&self, image: dm_protocol::CursorImage) {
        let scale = self.state.borrow().scale;
        let made = cursor::make(&image, scale);
        dm_win::log!("window {}: the remote cursor is {}x{} pt, {} bytes of PNG: {}", self.key, image.size.width, image.size.height, image.png.len(), if made.is_some() { "made" } else { "cannot be made" });
        *self.cursor.borrow_mut() = made.map(|made| (image, made));
        // The new shape shows at once if the pointer is over this window.
        self.apply_cursor();
        self.place_remote_pointer();
    }

    /// Another client moved the server's pointer over this window, or it went away.
    fn set_remote_pointer(&self, position: Option<NormalizedPoint>) {
        if let Some(scene) = self.scene.borrow_mut().as_mut() {
            scene.pointer.set_position(position, screen_pointer());
        }
        self.place_remote_pointer();
    }

    /// This PC's own mouse does something here: the other client's pointer is not drawn until it moves again. False when the
    /// mouse has not moved at all: Windows also reports it when a window changes under it, which must not move the server's
    /// pointer away from where the other client has it.
    fn takes_over_pointer(&self, is_move: bool) -> bool {
        let mut scene = self.scene.borrow_mut();
        let Some(scene) = scene.as_mut() else { return true };
        if scene.pointer.position().is_none() {
            return true;
        }
        let local = screen_pointer();
        if is_move && scene.pointer.is_repeat(local) {
            return false;
        }
        scene.pointer.set_position(None, local);
        self.place_pointer_of(scene);
        true
    }

    fn place_remote_pointer(&self) {
        if let Some(scene) = self.scene.borrow_mut().as_mut() {
            self.place_pointer_of(scene);
        }
    }

    fn place_pointer_of(&self, scene: &mut Scene) {
        let (geometry, client) = {
            let state = self.state.borrow();
            (state.geometry, state.client)
        };
        let cursor = self.cursor.borrow();
        let placed = scene.pointer.place(&scene.device, cursor.as_ref().map(|(image, _)| image), |position, image| geometry.cursor_rect(client, position, image));
        if let Err(error) = placed.and_then(|()| unsafe { scene.dcomp.Commit() }) {
            dm_win::log!("window {}: cannot draw the server's pointer: {error}", self.key);
        }
    }

    fn apply_cursor(&self) {
        if let Some((_, cursor)) = self.cursor.borrow().as_ref() {
            unsafe {
                let _ = SetCursor(Some(cursor.handle()));
            }
        }
    }

    /// Where a dialog whose frame starts at (`x`, `y`) points on the server goes on this PC, if this is its parent.
    fn dialog_origin(&self, x: f64, y: f64, scale: f32) -> (i32, i32) {
        let mut origin = POINT { x: 0, y: 0 };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut origin);
        }
        let (parent_x, parent_y) = self.frame_origin.get();
        (origin.x + ((x - parent_x) * f64::from(scale)).round() as i32, origin.y + ((y - parent_y) * f64::from(scale)).round() as i32)
    }

    /// A dialog follows its parent when that moves.
    fn place_dialog(&self) {
        let Some(parent) = self.parent.and_then(|parent| find(self.connection, parent)) else { return };
        let (x, y) = self.frame_origin.get();
        let scale = self.state.borrow().scale;
        let (left, top) = parent.dialog_origin(x, y, scale);
        self.programmatic.set(true);
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.programmatic.set(false);
    }

    fn on_move(&self) {
        let children: Vec<Rc<Viewer>> =
            BY_WINDOW.with(|map| map.borrow().values().filter(|viewer| viewer.connection == self.connection && viewer.parent == Some(self.key)).cloned().collect());
        for child in children {
            child.place_dialog();
        }
    }

    /// Does what the connection says to the window.
    pub fn apply(&self, command: WindowCommand) {
        match command {
            WindowCommand::Present => unsafe {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(self.hwnd);
            },
            WindowCommand::ShowStatus { status, can_open_display } => {
                {
                    let mut state = self.state.borrow_mut();
                    if state.status != status { state.close_press.cancel(); }
                    state.status = status;
                    state.can_open_display = can_open_display;
                }
                self.gamepad.activate(self.active.get() && status.is_none());
                self.redraw_overlay();
            }
            WindowCommand::SetAppIcon(png) => {
                if self.parent.is_none() {
                    self.set_app_icon(&png);
                }
            }
            WindowCommand::SetMenus(items) => self.install_menus(items),
            WindowCommand::UpdateMenu { path, items } => {
                let mapping = self.settings.borrow().mac_modifier_mapping;
                if let Some(menu) = self.menu.borrow_mut().as_mut() {
                    let (update, waited) = menu.update(&path, items, mapping);
                    if let Some(waited) = waited {
                        let title = path.iter().map(|step| step.title.as_str()).collect::<Vec<_>>().join(" > ");
                        dm_win::log!("window {}: open menu {} read again after {} ms: {:?}", self.key, title, waited.as_millis(), update);
                    }
                }
            }
            WindowCommand::Rebind(started) => self.rebind(started),
            WindowCommand::ApplyChange(change) => self.apply_change(change),
            // The drag is a modal loop of the system: started from a message of its own, not inside the app's call that
            // carries out this command (the loop would dispatch the app's own messages into it).
            WindowCommand::BeginWindowDrag => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_BEGIN_WINDOW_DRAG, WPARAM(0), LPARAM(0));
            },
            WindowCommand::ShowOverlay(content) => {
                self.state.borrow_mut().overlay_content = Some(content);
                self.redraw_overlay();
            }
            WindowCommand::SetStatisticsVisible(shows) => {
                self.state.borrow_mut().shows_statistics = shows;
                self.redraw_overlay();
            }
            WindowCommand::SetStatisticsCorner(corner) => {
                self.state.borrow_mut().corner = corner;
                self.redraw_overlay();
            }
            WindowCommand::SetCursor(image) => self.set_cursor(image),
            WindowCommand::SetRemotePointer(position) => self.set_remote_pointer(position),
            WindowCommand::ShowCaret { rect, font_size } => {
                self.state.borrow_mut().caret = rect.map(|rect| (rect, font_size));
                if self.state.borrow().composition.is_some() {
                    self.redraw_overlay();
                }
            }
            WindowCommand::SetBorder(border) => {
                self.state.borrow_mut().border = border;
                self.redraw_overlay();
            }
            WindowCommand::ShowTransfer(update) => self.show_transfer(update),
            WindowCommand::DragOutOffered { drag_id, items } => self.drag_out_offered(drag_id, items),
            WindowCommand::Close => self.destroy(),
        }
    }

    /// The window of a stream that came back after a reconnect gets the new stream. It uses its own decoder, never the
    /// one the old ID points to now: after a reconnect the IDs are numbered again, and another window's old ID can be
    /// this window's new one (A=1, B=2 becoming B=1, A=3).
    fn rebind(&self, started: StreamStarted) {
        self.state.borrow_mut().close_press.cancel();
        self.set_remote_pointer(None);
        let geometry = VideoGeometry::new(started.window.frame.size, started.video_canvas_size);
        {
            let mut state = self.state.borrow_mut();
            state.geometry = geometry;
            state.caret = None;
        }
        let old = self.state.borrow().stream_id;
        let new = started.stream_id;
        let own = self.hwnd.0 as isize;
        let sender = self.scene.borrow().as_ref().map(|scene| scene.decoder.sender.clone());
        if let Some(sender) = sender {
            let _ = sender.send(decoder::Message::Rebind(new, geometry));
            let mut routes = routes().lock().expect("routes");
            if routes.get(&(self.connection, old)).is_some_and(|(owner, _)| *owner == own) {
                routes.remove(&(self.connection, old));
            }
            routes.insert((self.connection, new), (own, sender));
        }
        self.state.borrow_mut().stream_id = new;
        self.gamepad.rebind(new);
        self.gamepad.activate(self.active.get() && self.state.borrow().status.is_none());
        // What the server says of the window now: it may have been moved, resized or renamed while the connection was down,
        // and the picture of the new stream follows its size, so the input must too (the Mac client's `rebind(to:)`). The
        // local minimized state stays as it is.
        let is_minimized = self.state.borrow().minimized;
        self.apply_change(WindowChanged { stream_id: new, window: started.window.clone(), is_minimized, video_canvas_size: started.video_canvas_size });
        // The new stream does not track the caret until it is asked to.
        if self.local_input.get() {
            self.event(WindowEvent::CaretTracking(true));
        }
    }

    /// Takes this window's entry for `stream_id` out of the routes (another window's entry of the same ID stays).
    fn remove_route(&self, stream_id: u32) {
        let own = self.hwnd.0 as isize;
        let mut routes = routes().lock().expect("routes");
        if routes.get(&(self.connection, stream_id)).is_some_and(|(owner, _)| *owner == own) {
            routes.remove(&(self.connection, stream_id));
        }
    }

    fn apply_change(&self, change: WindowChanged) {
        let window = &change.window;
        let geometry = {
            let state = self.state.borrow();
            let size = if change.is_minimized { state.geometry.window_size() } else { window.frame.size };
            state.geometry.changed(size, change.video_canvas_size)
        };
        // Apply even when the local size stays the same, the user is resizing, or the window is minimized.
        self.update_geometry(geometry);
        {
            let mut state = self.state.borrow_mut();
            state.close_press.cancel();
            state.close_bounds = if self.popup_controls { window.close_button_bounds.as_deref().copied().and_then(|b| dm_client_core::window_controls::valid_close_bounds(b, window.frame.size)) } else { None };
        }
        let title = HSTRING::from(title_text(window, &self.host_name));
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr()));
        }
        *self.picture_name.borrow_mut() = picture_name(window);
        self.frame_origin.set((window.frame.origin.x, window.frame.origin.y));
        if self.is_display {
            return;
        }
        if self.parent.is_none() {
            // The remote window was minimized or restored: this one follows. A minimized window has no usable frame, so
            // nothing else is applied while it is.
            let should_post = {
                let mut state = self.state.borrow_mut();
                let local = state.minimized;
                state.pending_minimize.receive(change.is_minimized, local)
            };
            if should_post {
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_APPLY_MINIMIZED, WPARAM(0), LPARAM(0));
                }
            }
            if change.is_minimized {
                return;
            }
        }
        let (width, height) = (geometry.window_size().width, geometry.window_size().height);
        if self.parent.is_some() {
            // A dialog is exactly where and as large as it is on the server.
            let scale = self.state.borrow().scale;
            self.programmatic.set(true);
            unsafe {
                let _ = SetWindowPos(self.hwnd, None, 0, 0, (width * f64::from(scale)).round() as i32, (height * f64::from(scale)).round() as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            self.programmatic.set(false);
            self.place_dialog();
            return;
        }
        let (scale, client, quiet) = {
            let state = self.state.borrow();
            (state.scale, state.client, state.last_user_resize.is_some_and(|at| at.elapsed() < USER_RESIZE_QUIET))
        };
        if quiet {
            return;
        }
        let wanted = ((width * f64::from(scale)).round() as i32, (height * f64::from(scale)).round() as i32);
        dm_win::log!("window {}: the remote window is {width}x{height} pt", self.key);
        if (wanted.0 - client.0 as i32).abs() <= 2 && (wanted.1 - client.1 as i32).abs() <= 2 {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let mut rect = RECT { left: 0, top: 0, right: wanted.0, bottom: wanted.1 };
        let style = windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0);
        let extended = windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0);
        let has_menu = self.client_menu.borrow().as_ref().is_some_and(|menu| !menu.is_standalone());
        if self.hidden_title_bar || unsafe { AdjustWindowRectExForDpi(&mut rect, style, has_menu, extended, dpi) }.is_ok() {
            // The window changes size at the server's word: that is not the user's resize, which is told to the server.
            self.programmatic.set(true);
            unsafe {
                let _ = SetWindowPos(self.hwnd, None, 0, 0, rect.right - rect.left, rect.bottom - rect.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            self.programmatic.set(false);
        }
    }

    /// Minimizes or restores this window because the remote one was. The state is set first, so that the size message this
    /// causes finds nothing changed and does not tell the server what it just told us.
    fn apply_remote_minimized(&self, is_minimized: bool) {
        if self.state.borrow().minimized == is_minimized {
            return;
        }
        self.state.borrow_mut().minimized = is_minimized;
        self.programmatic.set(true);
        unsafe {
            let _ = ShowWindow(self.hwnd, if is_minimized { SW_MINIMIZE } else { SW_RESTORE });
        }
        self.programmatic.set(false);
    }

    pub fn destroy(&self) {
        self.gamepad.activate(false);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    // MARK: Window messages

    fn on_size(&self, kind: u32, width: u32, height: u32) {
        self.state.borrow_mut().close_press.cancel();
        if !self.programmatic.get() && self.state.borrow().minimized != (kind == SIZE_MINIMIZED) {
            self.state.borrow_mut().pending_minimize.cancel();
        }
        if kind == SIZE_MINIMIZED {
            let changed = !std::mem::replace(&mut self.state.borrow_mut().minimized, true);
            if changed {
                self.event(WindowEvent::Minimized(true));
                self.update_visibility(|visibility| visibility.is_minimized = true);
            }
            return;
        }
        let was_minimized = std::mem::replace(&mut self.state.borrow_mut().minimized, false);
        if was_minimized {
            self.event(WindowEvent::Minimized(false));
            self.update_visibility(|visibility| visibility.is_minimized = false);
        }
        if width == 0 || height == 0 {
            return;
        }
        self.state.borrow_mut().client = (width, height);
        self.place_menu_button();
        if let Some(scene) = self.scene.borrow_mut().as_mut() {
            scene.overlay.resize(width, height);
            let _ = scene.decoder.sender.send(decoder::Message::Resize(width, height));
        }
        self.place_remote_pointer();
        self.redraw_overlay();
        if !self.programmatic.get() && !self.is_display && self.parent.is_none() {
            self.state.borrow_mut().last_user_resize = Some(Instant::now());
            unsafe {
                SetTimer(Some(self.hwnd), RESIZE_TIMER, RESIZE_DELAY_MS, None);
            }
        }
        self.place_candidates();
    }

    fn root_key(&self) -> WindowKey {
        self.parent.unwrap_or(self.key)
    }

    fn group_members(&self) -> Vec<Rc<Viewer>> {
        let root = self.root_key();
        BY_WINDOW.with(|map| {
            map.borrow()
                .values()
                .filter(|viewer| viewer.connection == self.connection && viewer.root_key() == root)
                .cloned()
                .collect()
        })
    }

    fn on_activate(&self, active: bool, other: HWND) {
        self.active.set(active);
        self.gamepad.activate(active && self.state.borrow().status.is_none());
        let switching_within_group = !active
            && !other.is_invalid()
            && lookup(other).is_some_and(|peer| peer.connection == self.connection && peer.root_key() == self.root_key());
        if !switching_within_group {
            for member in self.group_members() {
                member.apply_opacity();
            }
        }
        if active {
            let platform = self.platform;
            let policy = self.settings.borrow().key_policy(platform, self.is_display);
            let policy_shortcuts = policy.sent_shortcuts.clone();
            let mut router = KeyRouter::new(platform, self.settings.borrow().mac_modifier_mapping, self.keyboard_is_japanese_layout(), policy);
            // A layout the user chose is not overridden by a key only a Japanese keyboard has (review R4, 2026-11-25).
            router.set_detects_japanese_keyboard(self.settings.borrow().keyboard_layout == dm_client_core::keys::KeyboardLayout::Automatic);
            let remap_rules = crate::key_remap::rules(platform);
            router.set_remap_rules(&remap_rules);
            router.set_local_input(self.local_input.get());
            router.set_composing(self.state.borrow().composition.is_some());
            // What the router was made with, for the key recorder of the replay tests (G-89; off unless a test turns it on).
            let recording = (!self.is_display).then(|| dm_client_core::key_recording::WindowsContext {
                server: platform,
                mapping: self.settings.borrow().mac_modifier_mapping,
                layout_is_jis: self.keyboard_is_japanese_layout(),
                detects_japanese_keyboard: self.settings.borrow().keyboard_layout == dm_client_core::keys::KeyboardLayout::Automatic,
                sent_shortcuts: Some(policy_shortcuts),
                local_input: self.local_input.get(),
                composing: self.state.borrow().composition.is_some(),
                accepts_injected: hook::accepts_injected(),
                is_dialog: self.parent.is_some(),
                remap_rules,
            });
            hook::activate(self.connection, self.key, router, self.handle.clone(), recording);
            self.event(WindowEvent::Focused);
            // Reading the clipboard stays out of the activation itself, as on the Mac: after it.
            crate::clipboard::send_if_changed(self.connection, &self.handle, self.settings.borrow().shares_clipboard);
        } else {
            // What is being composed is committed here, as the Mac client's `unmarkText` does when the focus goes.
            if self.state.borrow().composition.is_some() {
                ime::complete(self.hwnd);
            }
            hook::deactivate_for(self.connection, self.key);
            self.event(WindowEvent::Unfocused);
        }
    }

    /// The fade of an inactive window. A window without the system's redirection surface (`WS_EX_NOREDIRECTIONBITMAP`)
    /// fades by the root visual's opacity. One with it (a Mac server's window, for its menu bar) would blend the picture
    /// with that black surface, and not with the desktop: it fades as a whole through the window's own alpha.
    fn apply_opacity(&self) {
        let members = self.group_members();
        let is_ghosted = members.iter().any(|member| member.parent.is_none() && member.ghosted.get());
        let group_active = members.iter().any(|member| member.active.get());
        let opacity = if is_ghosted && !group_active { self.settings.borrow().ghosted_window_opacity as f32 } else { 1.0 };
        if self.has_redirection_surface {
            use windows::Win32::Foundation::COLORREF;
            use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED};
            unsafe {
                let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                if opacity < 1.0 || style & WS_EX_LAYERED.0 as isize != 0 {
                    SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
                    let alpha = (opacity * 255.0).round().clamp(0.0, 255.0) as u8;
                    if let Err(error) = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA) {
                        dm_win::log!("window {}: cannot set the window's alpha: {error}", self.key);
                    }
                }
            }
            return;
        }
        if let Some(scene) = self.scene.borrow().as_ref() {
            // IDCompositionVisual3 has the opacity as a plain number.
            if let Ok(root) = scene.root.cast::<IDCompositionVisual3>() {
                unsafe {
                    let _ = root.SetOpacity2(opacity);
                    let _ = scene.dcomp.Commit();
                }
            }
        }
    }

    /// The server's menu bar becomes the window's menu. A menu bar takes room from the client area: the window grows by
    /// that much so that the picture keeps its size (and the server is not told of a resize).
    fn install_menus(&self, items: Vec<dm_protocol::RemoteMenuItem>) {
        let mapping = self.settings.borrow().mac_modifier_mapping;
        let mut menu = self.menu.borrow_mut();
        let Some(menu) = menu.as_mut() else { return };
        dm_win::log!("window {}: the remote menu bar has {} menus: {}", self.key, items.len(), items.iter().map(|item| item.title.as_str()).collect::<Vec<_>>().join(" | "));
        let had_menus = menu.has_menus();
        let client_height = |hwnd: HWND| {
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rect);
            }
            rect.bottom
        };
        let before = client_height(self.hwnd);
        let was_programmatic = self.programmatic.replace(true);
        let Some(bar) = self.client_menu.borrow().as_ref().map(|menu| menu.bar) else { return };
        menu.install(self.hwnd, bar, items, mapping);
        let lost = before - client_height(self.hwnd);
        if !had_menus && lost > 0 && !unsafe { IsZoomed(self.hwnd) }.as_bool() {
            let mut frame = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut frame);
                let _ = SetWindowPos(self.hwnd, None, 0, 0, frame.right - frame.left, frame.bottom - frame.top + lost, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.programmatic.set(was_programmatic);
    }

    /// A menu of the remote app is about to open: the server reads it again.
    fn menu_opening(&self, menu: HMENU) {
        if let Some(client) = self.client_menu.borrow_mut().as_mut() && !client.is_standalone() && client.is_popup(menu) {
            let servers = crate::app::menu_servers();
            client.refresh(Some(self.client_menu_state()), &servers, self.language);
            return;
        }
        let path = self.menu.borrow().as_ref().and_then(|remote| remote.popup_path(menu));
        if let Some(path) = path {
            if let Some(remote) = self.menu.borrow_mut().as_mut() {
                remote.opened(menu);
            }
            let key = self.key;
            self.handle.call(move |connection| connection.refresh_menu(key, path));
        }
    }

    /// A menu left the screen: a remote menu read again with other items while it was open is filled now.
    fn menu_closed(&self, menu: HMENU) {
        let mapping = self.settings.borrow().mac_modifier_mapping;
        if let Some(remote) = self.menu.borrow_mut().as_mut() {
            remote.closed(menu, mapping);
        }
    }

    /// An item of the remote app's menu was chosen.
    fn menu_command(&self, id: u32) -> bool {
        let command = self.client_menu.borrow().as_ref().and_then(|menu| menu.command(id));
        if let Some(command) = command {
            self.client_command(command);
            return true;
        }
        let path = self.menu.borrow().as_ref().and_then(|remote| remote.command_path(id));
        let Some(path) = path else { return false };
        let key = self.key;
        self.handle.call(move |connection| connection.press_menu_item(key, path));
        true
    }

    fn client_command(&self, command: dm_client_core::client_menu::Command) {
        use dm_client_core::client_menu::Command;
        match command {
            Command::StopViewing => { self.event(WindowEvent::Closed); self.destroy(); }
            Command::CopyPicture | Command::SavePicture => {
                let action = if command == Command::CopyPicture { PictureAction::Copy } else { PictureAction::Save { name: self.picture_name.borrow().clone() } };
                let key = self.key;
                self.handle.call(move |connection| connection.request_picture(key, action));
            }
            Command::Pin => self.set_pinned(!self.pinned.get()),
            Command::Ghost => {
                self.ghosted.set(!self.ghosted.get());
                for member in self.group_members() {
                    member.apply_opacity();
                }
            }
            Command::LocalInput => self.set_local_input(!self.local_input.get()),
            Command::GamepadDirect => { self.gamepad.choose(None); self.gamepad.activate(self.active.get() && self.state.borrow().status.is_none()); }
            Command::GamepadProfile(id) => { self.gamepad.choose(Some(id)); self.gamepad.activate(self.active.get() && self.state.borrow().status.is_none()); }
            Command::ShowWidgets => crate::widget_panel::toggle(self.connection, self.hwnd, false),
            navigation => { crate::client_menu::perform_navigation(navigation); }
        }
    }

    pub(super) fn accepts_reserved_shortcut(&self, shortcut: dm_client_core::keys::ReservedShortcut) -> bool {
        // Ctrl+Alt+Shift+G stays the remote's own on a server without widgets (the Mac's menu has no item there).
        let offers = shortcut != dm_client_core::keys::ReservedShortcut::ShowWidgets || crate::app::supports_widgets(self.connection);
        offers && shortcut.is_enabled_for(self.parent.is_some(), self.popup_controls)
    }

    /// Executes a local `Ctrl+Alt+Shift+<key>` shortcut posted from `WH_KEYBOARD_LL` outside hook/state borrows.
    fn perform_reserved_shortcut(&self, shortcut: dm_client_core::keys::ReservedShortcut) {
        use dm_client_core::client_menu::Command;
        use dm_client_core::keys::ReservedShortcut;
        if self.scene.borrow().is_none() || !self.accepts_reserved_shortcut(shortcut) {
            return;
        }
        match shortcut {
            ReservedShortcut::ShowMenu => self.show_client_menu(),
            ReservedShortcut::ToggleStatistics => {
                crate::app::change_settings(|settings| settings.shows_statistics = !settings.shows_statistics);
            }
            ReservedShortcut::StopViewing => self.client_command(Command::StopViewing),
            ReservedShortcut::CopyPicture => self.client_command(Command::CopyPicture),
            ReservedShortcut::SavePicture => self.client_command(Command::SavePicture),
            ReservedShortcut::Pin => self.client_command(Command::Pin),
            ReservedShortcut::LocalInput => self.client_command(Command::LocalInput),
            // While its G is still down the panel waits for it to go up (W-131). A G let go before this message came is no
            // longer held by the hook: the panel would wait for a release that never comes (review aab214b..ccfcede, Codex
            // R4 / agy R1).
            ReservedShortcut::ShowWidgets => {
                crate::widget_panel::toggle(self.connection, self.hwnd, hook::holds_reserved(u16::from(b'G')))
            }
        }
    }


    fn set_app_icon(&self, png: &[u8]) {
        if let Some(key) = self.launch_key { taskbar::cache_icon(self.hwnd, key, png); }
        let scale = self.state.borrow().scale;
        *self.icons.borrow_mut() = taskbar::Icons::set(self.hwnd, png, scale);
    }

    fn set_pinned(&self, pinned: bool) {
        for member in self.group_members() {
            member.pinned.set(pinned);
            unsafe {
                let _ = SetWindowPos(member.hwnd, Some(if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    /// A command of the window's system menu (the Mac client's Remote menu).
    fn on_system_command(&self, command: usize) -> bool {
        match command {
            COMMAND_CLOSE_REMOTE => {
                // The remote window's close button is pressed (the app may ask to save); this window ends with its stream.
                self.event(WindowEvent::CloseRemote);
            }
            COMMAND_FULL_SCREEN => self.toggle_full_screen(),
            _ => return false,
        }
        true
    }

    /// A display (the entire screen of the remote machine) fills this PC's screen, or goes back to its window: the frame is
    /// taken off and the window is made as large as the monitor it is on; its size and place are kept for the way back.
    fn toggle_full_screen(&self) {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, GetWindowPlacement, HWND_TOP, SWP_FRAMECHANGED, SWP_NOOWNERZORDER, SetWindowLongPtrW,
            SetWindowPlacement, WINDOWPLACEMENT,
        };
        if !self.is_display {
            return;
        }
        let saved = self.full_screen.borrow_mut().take();
        self.programmatic.set(true);
        unsafe {
            match saved {
                Some((style, placement)) => {
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                    let _ = SetWindowPlacement(self.hwnd, &placement);
                    let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
                }
                None => {
                    let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
                    let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    if GetWindowPlacement(self.hwnd, &mut placement).is_ok()
                        && GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor).as_bool()
                    {
                        let area = monitor.rcMonitor;
                        SetWindowLongPtrW(self.hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
                        let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), area.left, area.top, area.right - area.left, area.bottom - area.top,
                            SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
                        *self.full_screen.borrow_mut() = Some((style, placement));
                    }
                }
            }
        }
        self.programmatic.set(false);
    }

    /// While a display is resized by its edges the window keeps the shape of the remote screen (the Mac client's
    /// `contentAspectRatio`). `edge` is the `WMSZ_*` value of `WM_SIZING`; `bounds` is the rectangle the system proposes,
    /// changed here.
    fn keep_display_aspect(&self, edge: u32, bounds: &mut RECT) {
        let remote = self.state.borrow().geometry.window_size();
        if !self.is_display || remote.width <= 0.0 || remote.height <= 0.0 || self.full_screen.borrow().is_some() {
            return;
        }
        let (mut frame, mut client) = (RECT::default(), RECT::default());
        if unsafe { GetWindowRect(self.hwnd, &mut frame) }.is_err() || unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        // What the frame adds to the client area, in pixels.
        let (extra_width, extra_height) = ((frame.right - frame.left) - client.right, (frame.bottom - frame.top) - client.bottom);
        let aspect = remote.width / remote.height;
        let (width, height) = ((bounds.right - bounds.left - extra_width).max(1), (bounds.bottom - bounds.top - extra_height).max(1));
        const WMSZ_TOP: u32 = 3;
        const WMSZ_TOPLEFT: u32 = 4;
        const WMSZ_TOPRIGHT: u32 = 5;
        const WMSZ_BOTTOM: u32 = 6;
        // The sides and the corners set the width and the height follows; the top and the bottom set the height.
        if matches!(edge, WMSZ_TOP | WMSZ_BOTTOM) {
            let wanted = (f64::from(height) * aspect).round() as i32 + extra_width;
            bounds.right = bounds.left + wanted;
        } else {
            let wanted = (f64::from(width) / aspect).round() as i32 + extra_height;
            if matches!(edge, WMSZ_TOPLEFT | WMSZ_TOPRIGHT) { bounds.top = bounds.bottom - wanted } else { bounds.bottom = bounds.top + wanted }
        }
    }

    /// New settings (a toggle from any window): the key policy and the fade follow.
    fn apply_settings(&self, settings: ClientSettings) {
        *self.settings.borrow_mut() = settings;
        self.apply_opacity();
        self.place_menu_button();
    }

    /// Files were dropped on the window at the screen point (`x`, `y`): they go to the server, which drops them on the
    /// remote app there or keeps them.
    fn on_files_dropped(&self, paths: Vec<std::path::PathBuf>, x: i32, y: i32) {
        let mut point = POINT { x, y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        if !self.accepts_pointer(point.x, point.y) { return; }
        let position = self.normalize(point.x, point.y);
        let key = self.key;
        dm_win::log!("window {key}: {} file(s) dropped", paths.len());
        self.handle.call(move |connection| connection.send_files(key, position, paths));
    }

    /// A file transfer of this window made progress or ended.
    fn show_transfer(&self, update: TransferUpdate) {
        {
            let mut state = self.state.borrow_mut();
            state.transfers.show(update, Instant::now());
            if state.transfers.next_expiry().is_some() {
                unsafe {
                    SetTimer(Some(self.hwnd), TRANSFER_TIMER, 500, None);
                }
            }
        }
        self.redraw_overlay();
    }

    /// Takes the rows that have been shown long enough off the window.
    fn expire_transfers(&self) {
        let now = Instant::now();
        let has_expiring = {
            let mut state = self.state.borrow_mut();
            state.transfers.remove_expired(now);
            state.transfers.next_expiry().is_some()
        };
        if !has_expiring {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TRANSFER_TIMER);
            }
        }
        self.redraw_overlay();
    }

    /// The rows of the transfers: the first few, then a summary of the rest.
    fn transfer_rows(&self, state: &State) -> Vec<overlay::TransferRow> {
        let mut rows: Vec<overlay::TransferRow> = state
            .transfers
            .visible()
            .into_iter()
            .map(|entry| {
                let update = &entry.update;
                overlay::TransferRow {
                    text: transfer_text(update, self.language),
                    fraction: (!update.is_final() && update.phase != Phase::Queued).then_some(update.fraction() as f32),
                    cancels: if update.is_final() { Vec::new() } else { vec![update.transfer_id] },
                    kind: match (&update.phase, update.direction) {
                        (Phase::Queued, _) => overlay::TransferKind::Queued,
                        (Phase::Waiting | Phase::Transferring, Direction::Sending) => overlay::TransferKind::Sending,
                        (Phase::Waiting | Phase::Transferring, Direction::Receiving) => overlay::TransferKind::Receiving,
                        (Phase::Finished(dm_protocol::FileTransferOutcome::Cancelled {}), _) => overlay::TransferKind::Cancelled,
                        (Phase::Finished(_), _) => overlay::TransferKind::Finished,
                        (Phase::Failed(_), _) => overlay::TransferKind::Failed,
                    },
                }
            })
            .collect();
        let hidden: Vec<u32> = state.transfers.hidden_to_cancel();
        let hidden_count = state.transfers.hidden().len();
        if hidden_count > 0 {
            let sentence = if hidden_count == 1 { "{count} more transfer" } else { "{count} more transfers" };
            let text = dm_client_core::localized::text(self.language, sentence, &[("count", hidden_count.to_string())]);
            rows.push(overlay::TransferRow { text, fraction: None, cancels: hidden, kind: overlay::TransferKind::Summary });
        }
        rows
    }

    /// Types with this PC's input method instead of the remote machine's. The server reports the remote caret meanwhile,
    /// so that the text being composed appears there.
    fn set_local_input(&self, is_enabled: bool) {
        self.local_input.set(is_enabled);
        hook::set_local_input(self.connection, self.key, is_enabled);
        self.event(WindowEvent::CaretTracking(is_enabled));
        if !is_enabled {
            if self.state.borrow().composition.is_some() {
                ime::cancel(self.hwnd);
            }
            self.end_composition();
            self.state.borrow_mut().caret = None;
        } else {
            unsafe {
                let _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// Nothing is being composed any more.
    fn end_composition(&self) {
        let had_composition = self.state.borrow_mut().composition.take().is_some();
        hook::set_composing(self.connection, self.key, false);
        if had_composition {
            self.redraw_overlay();
        }
    }

    /// `WM_IME_COMPOSITION`: the text being composed changed and/or some text was committed.
    fn on_composition(&self, flags: u32) {
        if let Some(text) = ime::result(self.hwnd, flags) {
            self.input(InputEvent::Text { value: text });
        }
        let composition = ime::composition(self.hwnd);
        hook::set_composing(self.connection, self.key, composition.is_some());
        self.state.borrow_mut().composition = composition;
        self.redraw_overlay();
        self.place_candidates();
    }

    /// `WM_CHAR` of a key the input method did not take (it is not composing): the typed character.
    fn on_char(&self, unit: u16) {
        let mut chars = self.chars.get();
        let text = chars.push(unit);
        self.chars.set(chars);
        if let Some(value) = text {
            self.input(InputEvent::Text { value });
        }
    }

    /// The candidate list of the input method goes under the box of the text being composed.
    fn place_candidates(&self) {
        let Some((left, top, right, bottom)) = self.scene.borrow().as_ref().and_then(|scene| scene.overlay.composing_box()) else { return };
        ime::place_candidates(self.hwnd, RECT { left, top, right, bottom });
    }

    /// The remote caret in DIPs of the client area (the overlay draws in DIPs), following the video's scale and place.
    fn caret_in_overlay(&self, state: &State) -> Option<overlay::Caret> {
        let (rect, _) = state.caret.as_ref()?;
        let rect = state.geometry.client_rect(state.client, *rect);
        let to_dips = |pixels: f64| (pixels / f64::from(state.scale)) as f32;
        Some(overlay::Caret {
            left: to_dips(rect.origin.x),
            top: to_dips(rect.origin.y),
            height: to_dips(rect.size.height),
        })
    }

    /// Whether the close button closes the window on the remote machine too (the setting "Close Button"): not for a
    /// display, which has nothing to close there, nor for a dialog.
    fn closes_remote_window(&self) -> bool {
        use dm_client_core::settings::CloseButtonAction;
        // Alt held while the button is clicked closes the remote window whatever the setting says (the Mac's Option).
        let is_alt_down = unsafe { GetKeyState(i32::from(VK_MENU.0)) } < 0;
        dm_client_core::window_close_action::resolve(self.settings.borrow().close_button_action, !self.popup_controls || self.state.borrow().status.is_none(), is_alt_down) == CloseButtonAction::CloseRemote && !self.is_display && self.parent.is_none()
    }

    /// The keyboard type to tell a Mac server now (W-89): see `windows_keyboard_type`. The key hook asks it after each key press,
    /// since a key only a Japanese keyboard has may have just settled it.
    fn keyboard_type_to_tell(&self) -> u32 {
        self.pc_layout().keyboard_type.unwrap_or(40)
    }

    /// The layout of this PC's keyboard (`windows_layout`): the setting, a key only a Japanese keyboard has (pressed in any window
    /// of this run), what "Identify Keyboard" found, or what Windows says.
    fn pc_layout(&self) -> dm_client_core::keyboard_identification::ResolvedLayout {
        let settings = self.settings.borrow();
        dm_client_core::keyboard_identification::windows_layout(
            settings.keyboard_layout,
            self.keyboard_is_japanese,
            dm_client_core::keys::japanese_keyboard_seen(),
            settings.pc_keyboard_identification(),
        )
    }

    fn keyboard_is_japanese_layout(&self) -> bool {
        self.pc_layout().is_jis
    }

    fn mouse_position(&self, lparam: LPARAM) -> (i32, i32) {
        (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16))
    }

    fn button_down(&self, bit: u8, button: MouseButton, lparam: LPARAM) {
        self.takes_over_pointer(false);
        let (x, y) = self.mouse_position(lparam);
        if bit == 1 && self.popup_controls {
            let (rx, ry) = self.remote_point(x, y);
            let mut state = self.state.borrow_mut();
            let (bounds, buttons) = (state.close_bounds, state.buttons);
            if state.close_press.begin(bounds, rx, ry, buttons) {
                drop(state);
                unsafe { let _ = SetCapture(self.hwnd); }
                return;
            }
        }
        // The button of a transfer's row cancels it; the click is not the remote window's.
        if bit == 1 && let Some(ids) = self.scene.borrow().as_ref().and_then(|scene| scene.overlay.cancel_at(x, y).map(<[u32]>::to_vec)) {
            self.handle.call(move |connection| {
                for id in ids {
                    connection.cancel_transfer(id);
                }
            });
            return;
        }
        if bit == 1 && self.scene.borrow().as_ref().is_some_and(|scene| scene.overlay.secondary_action_at(x, y)) {
            // Open Entire Screen beside Unlock… (M-20), Not Now beside Allow (W-136).
            self.event(WindowEvent::StatusAction);
            return;
        }
        if bit == 1 && self.scene.borrow().as_ref().is_some_and(|scene| scene.overlay.action_at(x, y)) {
            let status = self.state.borrow().status;
            match status {
                Some(WindowStatus::InputBlocked | WindowStatus::SystemDialog | WindowStatus::ElevatedPromptOnDisplay) => self.event(WindowEvent::StatusAction),
                Some(status) if status.asks_for_consent() => self.event(WindowEvent::ElevatedConsent),
                _ => crate::app::open_unlock(self.connection),
            }
            return;
        }
        if !self.accepts_pointer(x, y) { return; }
        let count = {
            let mut state = self.state.borrow_mut();
            let (time, distance) = (unsafe { GetMessageTime() } as u32, unsafe { GetSystemMetrics(SM_CXDOUBLECLK) } / 2);
            let distance_y = unsafe { GetSystemMetrics(SM_CYDOUBLECLK) } / 2;
            let clicks = &mut state.clicks;
            let again = clicks.button == bit
                && time.wrapping_sub(clicks.time) <= unsafe { GetDoubleClickTime() }
                && (x - clicks.x).abs() <= distance
                && (y - clicks.y).abs() <= distance_y;
            clicks.count = if again { clicks.count + 1 } else { 1 };
            (clicks.time, clicks.x, clicks.y, clicks.button) = (time, x, y, bit);
            if state.buttons == 0 {
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
            }
            state.buttons |= bit;
            state.clicks.count
        };
        if bit == 1 {
            let mut cursor = POINT::default();
            let mut frame = RECT::default();
            let is_known = unsafe { GetCursorPos(&mut cursor) }.is_ok() && unsafe { GetWindowRect(self.hwnd, &mut frame) }.is_ok();
            let mut state = self.state.borrow_mut();
            state.forwarded_left_down = is_known.then_some(((cursor.x, cursor.y), (frame.left, frame.top)));
            state.released_drag = None;
            state.has_probed_drag_out = false;
        }
        let position = self.normalize(x, y);
        self.input(InputEvent::MouseDown { button, position, click_count: count, modifiers: hook::modifier_flags() });
    }

    fn button_up(&self, bit: u8, button: MouseButton, lparam: LPARAM) {
        let (x, y) = self.mouse_position(lparam);
        if bit == 1 {
            let (rx, ry) = self.remote_point(x, y);
            let local = {
                let mut state = self.state.borrow_mut();
                state.close_press.end(rx, ry)
            };
            if let Some(close) = local {
                unsafe { let _ = ReleaseCapture(); }
                if close { self.close_from_button(); }
                return;
            }
        }
        if bit == 1 {
            // Where this drag would have put the window: the server may hand a window drag over only after the button is up.
            let mut cursor = POINT::default();
            let is_known = unsafe { GetCursorPos(&mut cursor) }.is_ok();
            let mut state = self.state.borrow_mut();
            if let (true, Some((down_cursor, down_origin))) = (is_known, state.forwarded_left_down.take()) {
                let moved = (cursor.x - down_cursor.0, cursor.y - down_cursor.1);
                if moved != (0, 0) {
                    state.released_drag = Some(((down_origin.0 + moved.0, down_origin.1 + moved.1), Instant::now()));
                }
            }
        }
        let (count, release) = {
            let mut state = self.state.borrow_mut();
            if state.buttons & bit == 0 {
                return;
            }
            state.buttons &= !bit;
            (state.clicks.count, state.buttons == 0)
        };
        if release {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        let position = self.normalize(x, y);
        self.input(InputEvent::MouseUp { button, position, click_count: count, modifiers: hook::modifier_flags() });
    }

    fn on_mouse_move(&self, lparam: LPARAM) {
        if !self.takes_over_pointer(true) { return; }
        let (x, y) = self.mouse_position(lparam);
        let position = self.normalize(x, y);
        self.gamepad.pointer(position);
        {
            let (rx, ry) = self.remote_point(x, y);
            self.state.borrow_mut().close_press.moved(rx, ry);
        }
        let buttons = self.state.borrow().buttons;
        if buttons == 0 && !self.accepts_pointer(x, y) { return; }
        let modifiers = hook::modifier_flags();
        let dragging = if buttons & 1 != 0 {
            Some(MouseButton::Left)
        } else if buttons & 2 != 0 {
            Some(MouseButton::Right)
        } else if buttons & 4 != 0 {
            Some(MouseButton::Other)
        } else {
            None
        };
        match dragging {
            Some(button) => self.input(InputEvent::MouseDrag { button, position, modifiers }),
            None => self.input(InputEvent::MouseMove { position, modifiers }),
        }
        if buttons & 1 != 0 {
            self.probe_drag_out_if_left(x, y, position);
        }
    }

    /// The first time a forwarded left drag leaves the window, asks the server whether it carries files. The drag keeps
    /// being forwarded meanwhile; if files come, `drag_out_offered` takes the mouse over with a local drag.
    fn probe_drag_out_if_left(&self, x: i32, y: i32, position: NormalizedPoint) {
        if self.is_display {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            let (width, height) = (state.client.0 as i32, state.client.1 as i32);
            if state.has_probed_drag_out || (x >= 0 && y >= 0 && x < width && y < height) {
                return;
            }
            state.has_probed_drag_out = true;
        }
        self.event(WindowEvent::ProbeDragOut(position));
    }

    /// The server's answer to the probe: the files the remote drag holds, or None when it holds none.
    fn drag_out_offered(&self, drag_id: u32, items: Option<Vec<dm_protocol::FileItem>>) {
        let Some(items) = items else { return };
        // The button may have been let go while the question travelled; then the remote drag has ended by itself.
        let is_down = self.state.borrow().buttons & 1 != 0 && unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) } < 0;
        if !is_down {
            self.event(WindowEvent::EndDragOut(drag_id));
            return;
        }
        // The rest of this press belongs to the local drag: its release is not sent, the server waits for the drop.
        let has_no_button = {
            let mut state = self.state.borrow_mut();
            state.buttons &= !1;
            state.drag_out = Some((drag_id, items));
            state.buttons == 0
        };
        // Not inside the borrow above: letting go of the capture sends `WM_CAPTURECHANGED` to this window at once, whose
        // handler borrows the state too (a double borrow aborted the process).
        if has_no_button {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_START_DRAGOUT, WPARAM(0), LPARAM(0));
        }
    }

    pub(super) fn is_dragging_out(&self) -> bool {
        self.state.borrow().is_dragging_out
    }

    /// Runs the local drag of the pulled-out files, and tells the server when it ended without a drop.
    fn run_drag_out(&self) {
        let Some((drag_id, items)) = self.state.borrow_mut().drag_out.take() else { return };
        self.state.borrow_mut().is_dragging_out = true;
        // Escape cancels the local drag: it must not be taken for the remote machine while this drag runs.
        hook::set_menu_open(true);
        let is_dropped = dragout::run(self.connection, drag_id, &items, self.handle.clone());
        hook::set_menu_open(false);
        self.state.borrow_mut().is_dragging_out = false;
        if !is_dropped {
            self.event(WindowEvent::EndDragOut(drag_id));
        }
    }

    fn on_wheel(&self, wparam: WPARAM, lparam: LPARAM, horizontal: bool) {
        // The position is in screen coordinates here.
        let mut point = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        if !self.accepts_pointer(point.x, point.y) { return; }
        self.takes_over_pointer(false);
        // A notched wheel scrolls by lines, as the Mac client's does; a touchpad or a wheel that reports finer steps scrolls by
        // points, and its messages make a gesture with a beginning and an end (the phases).
        let mut lines = DEFAULT_LINES_PER_NOTCH as u32;
        let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some((&mut lines as *mut u32).cast()), Default::default()) };
        let lines = if lines == u32::MAX { DEFAULT_LINES_PER_NOTCH } else { i32::try_from(lines).unwrap_or(DEFAULT_LINES_PER_NOTCH) };
        let Some(scroll) = wheel_scroll((wparam.0 >> 16) as i16, lines) else { return };
        // Positive is up, and to the left.
        let (delta_x, delta_y) = if horizontal { (-scroll.amount, 0) } else { (0, scroll.amount) };
        let position = self.normalize(point.x, point.y);
        let scroll_phase = if scroll.is_continuous {
            let phase = continuous_phase(self.scroll_in_progress.get().is_some());
            self.scroll_in_progress.set(Some(position));
            unsafe { SetTimer(Some(self.hwnd), SCROLL_END_TIMER, SCROLL_END_DELAY_MS, None) };
            phase
        } else {
            // A notch in the middle of a gesture ends it first.
            self.end_scroll_gesture();
            PHASE_NONE
        };
        self.input(InputEvent::Scroll {
            value: Scroll {
                position,
                delta_x,
                delta_y,
                is_continuous: scroll.is_continuous,
                scroll_phase,
                momentum_phase: 0,
                modifiers: hook::modifier_flags(),
            },
        });
    }

    /// No scroll message has come for a moment: the gesture that was under way ends where it was.
    fn end_scroll_gesture(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SCROLL_END_TIMER);
        }
        let Some(position) = self.scroll_in_progress.take() else { return };
        self.input(InputEvent::Scroll {
            value: Scroll {
                position,
                delta_x: 0,
                delta_y: 0,
                is_continuous: true,
                scroll_phase: PHASE_ENDED,
                momentum_phase: 0,
                modifiers: hook::modifier_flags(),
            },
        });
    }

    /// The capture was taken from us (another window, a menu): the buttons that are down are up for the server.
    fn on_capture_lost(&self) {
        self.state.borrow_mut().close_press.release_capture();
        let buttons = std::mem::take(&mut self.state.borrow_mut().buttons);
        let position = self.normalize(0, 0);
        let _ = position;
        for (bit, button) in [(1, MouseButton::Left), (2, MouseButton::Right), (4, MouseButton::Other)] {
            if buttons & bit != 0 {
                let count = self.state.borrow().clicks.count;
                let position = self.last_position();
                self.input(InputEvent::MouseUp { button, position, click_count: count, modifiers: hook::modifier_flags() });
            }
        }
    }

    fn last_position(&self) -> NormalizedPoint {
        let state = self.state.borrow();
        state.geometry.normalize(state.client, state.clicks.x, state.clicks.y)
    }

    fn on_destroy(&self) {
        self.stop_watching_visibility();
        drop::revoke(self.hwnd);
        // Files staged for this window that no `WM_FILES_STAGED` will ever pick up.
        drop(drop::take_staged(self.hwnd));
        hook::deactivate_for(self.connection, self.key);
        let stream_id = self.state.borrow().stream_id;
        self.remove_route(stream_id);
        // Dropping the scene stops the decoder and releases the graphics objects while the window still exists.
        let scene = self.scene.borrow_mut().take();
        drop(scene);
        BY_WINDOW.with(|map| map.borrow_mut().remove(&(self.hwnd.0 as isize)));
        let notice = GONE_NOTICE.load(Ordering::Relaxed);
        if notice != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(notice as *mut _)), WM_VIEWER_GONE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn clean_stale_drops() {
    drop::clean_stale();
}

/// The row of a file transfer (the Mac client's `TransferBadge`).
fn transfer_text(update: &TransferUpdate, language: Language) -> String {
    use dm_client_core::localized::text;
    use dm_protocol::FileTransferOutcome as Outcome;
    let name = ("name", update.name.clone());
    let percent = ("percent", ((update.fraction() * 100.0) as u32).to_string());
    match (&update.phase, update.direction) {
        (Phase::Queued, Direction::Sending) => text(language, "Waiting to send {name}", &[name]),
        (Phase::Queued, Direction::Receiving) => text(language, "Waiting to receive {name}", &[name]),
        (Phase::Waiting, Direction::Sending) => text(language, "Sending {name}…", &[name]),
        (Phase::Waiting, Direction::Receiving) => text(language, "Receiving {name}…", &[name]),
        (Phase::Transferring, Direction::Sending) => text(language, "Sending {name}… {percent}%", &[name, percent]),
        (Phase::Transferring, Direction::Receiving) => text(language, "Receiving {name}… {percent}%", &[name, percent]),
        (Phase::Finished(Outcome::Dropped {}), _) => text(language, "Dropped {name}", &[name]),
        (Phase::Finished(Outcome::Saved { folder_name }), _) => {
            text(language, "Saved {name} in {folder}", &[name, ("folder", folder_name.clone())])
        }
        (Phase::Finished(Outcome::Cancelled {}), _) => text(language, "Cancelled", &[]),
        (Phase::Finished(Outcome::Received {}), _) | (Phase::Finished(_), Direction::Receiving) => text(language, "Received {name}", &[name]),
        (Phase::Finished(_), Direction::Sending) => text(language, "Sent {name}", &[name]),
        (Phase::Failed(reason), Direction::Sending) => text(language, "Could not send {name}: {reason}", &[name, ("reason", reason.to_string())]),
        (Phase::Failed(reason), Direction::Receiving) => {
            text(language, "Could not receive {name}: {reason}", &[name, ("reason", reason.to_string())])
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(viewer) = lookup(window) else {
        // Messages before the viewer is registered (creation) and after it is gone.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    match message {
        windows::Win32::UI::WindowsAndMessaging::WM_NCCALCSIZE if viewer.hidden_title_bar && wparam.0 != 0 => LRESULT(0),
        windows::Win32::UI::WindowsAndMessaging::WM_NCHITTEST if viewer.hidden_title_bar => chrome::hit_test(window, lparam),
        windows::Win32::UI::WindowsAndMessaging::WM_GETMINMAXINFO if viewer.hidden_title_bar => {
            unsafe { chrome::min_max(window, lparam); } LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_MEASUREITEM => {
            if unsafe { crate::menu_theme::measure(&mut *(lparam.0 as *mut windows::Win32::UI::Controls::MEASUREITEMSTRUCT)) } { LRESULT(1) }
            else { unsafe { DefWindowProcW(window, message, wparam, lparam) } }
        }
        windows::Win32::UI::WindowsAndMessaging::WM_DRAWITEM => {
            let info = unsafe { &*(lparam.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) };
            if info.hwndItem == viewer.menu_button.get() && viewer.popup_controls { chrome::draw_button(info); LRESULT(1) }
            else if unsafe { crate::menu_theme::draw(info) } { LRESULT(1) }
            else { unsafe { DefWindowProcW(window, message, wparam, lparam) } }
        }
        windows::Win32::UI::WindowsAndMessaging::WM_THEMECHANGED | windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE | windows::Win32::UI::WindowsAndMessaging::WM_SYSCOLORCHANGE => {
            if viewer.popup_controls { viewer.place_menu_button(); }
            viewer.redraw_overlay();
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_CLIENT_MENU => { viewer.show_client_menu(); LRESULT(0) }
        WM_RESERVED_SHORTCUT => {
            if wparam.0 == FULL_SCREEN_SHORTCUT {
                viewer.toggle_full_screen();
            } else if let Some(shortcut) = dm_client_core::keys::ReservedShortcut::from_code(wparam.0) {
                viewer.perform_reserved_shortcut(shortcut);
            }
            LRESULT(0)
        }
        WM_COMMAND if viewer.popup_controls && wparam.0 >> 16 == 0 && lparam.0 == viewer.menu_button.get().0 as isize && wparam.0 & 0xFFFF == MENU_BUTTON_ID => {
            let _ = unsafe { PostMessageW(Some(window), WM_CLIENT_MENU, WPARAM(0), LPARAM(0)) }; LRESULT(0)
        }
        WM_SIZE => {
            viewer.on_size(wparam.0 as u32, (lparam.0 & 0xFFFF) as u32, ((lparam.0 >> 16) & 0xFFFF) as u32);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RESIZE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), RESIZE_TIMER);
            }
            viewer.send_size();
            LRESULT(0)
        }
        WM_BEGIN_WINDOW_DRAG => {
            unsafe {
                // Only while the left button is still down: the drag may have ended before this message came.
                if windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(VK_LBUTTON.0)) < 0 {
                    let _ = ReleaseCapture();
                    SendMessageW(window, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                } else if let Some((origin, _)) = viewer.state.borrow_mut().released_drag.take().filter(|(_, at)| at.elapsed() < LATE_WINDOW_DRAG) {
                    // The drag ended before the server's answer came: the window goes where the drag would have put it.
                    let _ = SetWindowPos(window, None, origin.0, origin.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            LRESULT(0)
        }
        WM_APPLY_MINIMIZED => {
            let target = viewer.state.borrow_mut().pending_minimize.take();
            if let Some(target) = target {
                viewer.apply_remote_minimized(target);
            }
            LRESULT(0)
        }
        WM_START_DRAGOUT => {
            viewer.run_drag_out();
            LRESULT(0)
        }
        WM_FILES_STAGED => {
            for (paths, x, y) in drop::take_staged(window) {
                viewer.on_files_dropped(paths, x, y);
            }
            LRESULT(0)
        }
        // A display keeps the shape of the remote screen while it is resized by its edges.
        windows::Win32::UI::WindowsAndMessaging::WM_SIZING if viewer.is_display => {
            if let Some(bounds) = unsafe { (lparam.0 as *mut RECT).as_mut() } {
                viewer.keep_display_aspect(wparam.0 as u32, bounds);
            }
            LRESULT(1)
        }
        WM_TIMER if wparam.0 == COVER_EVENT_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), COVER_EVENT_TIMER);
            }
            viewer.check_cloaked();
            viewer.check_covered();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ACTIVITY_TIMER => {
            viewer.check_cloaked();
            viewer.check_covered();
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            match wparam.0 {
                WTS_SESSION_LOCK => viewer.update_visibility(|visibility| visibility.is_session_locked = true),
                WTS_SESSION_UNLOCK => viewer.update_visibility(|visibility| visibility.is_session_locked = false),
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST if wparam.0 == PBT_POWERSETTINGCHANGE => {
            // The display state arrives as one byte: 0 off, 1 on, 2 dimmed.
            let setting = unsafe { &*(lparam.0 as *const windows::Win32::System::Power::POWERBROADCAST_SETTING) };
            if setting.PowerSetting == CONSOLE_DISPLAY_STATE && setting.DataLength >= 1 {
                let is_off = dm_client_core::window_activity::is_display_off(setting.Data[0]);
                viewer.update_visibility(|visibility| visibility.is_display_off = is_off);
            }
            LRESULT(1)
        }
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND => {
            crate::app::reconnect_all();
            LRESULT(1)
        }
        WM_TIMER if wparam.0 == TRANSFER_TIMER => {
            viewer.expire_transfers();
            LRESULT(0)
        }
        // The shell made the taskbar button: the DeskMelt badge goes on it.
        message if message != 0 && message == TASKBAR_BUTTON_CREATED.load(Ordering::Relaxed) => {
            if viewer.parent.is_none() && viewer.settings.borrow().shows_remote_apps_in_taskbar {
                taskbar::set_badge(window, viewer.state.borrow().scale);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SCROLL_END_TIMER => {
            viewer.end_scroll_gesture();
            LRESULT(0)
        }
        WM_ACTIVATE => {
            viewer.on_activate((wparam.0 & 0xFFFF) as u32 != WA_INACTIVE, HWND(lparam.0 as *mut _));
            LRESULT(0)
        }
        WM_SYSCOMMAND if viewer.on_system_command(wparam.0 & 0xFFF0) => LRESULT(0),
        // Alt let go of after a key went with it to the remote: Windows saw Alt alone and would open the menu bar, which then
        // eats the next key (W-118). Alt pressed and let go of alone (the lparam is 0, no key) still opens it.
        WM_SYSCOMMAND if wparam.0 & 0xFFF0 == windows::Win32::UI::WindowsAndMessaging::SC_KEYMENU as usize && lparam.0 == 0 && hook::alt_chord_sent() => LRESULT(0),
        WM_INITMENUPOPUP if (lparam.0 >> 16) & 0xFFFF != 0 => {
            LRESULT(0)
        }
        // A local menu (the menu bar of a Mac server's window, the system menu, a popup) has the keyboard while it is open.
        WM_ENTERMENULOOP => {
            hook::set_menu_open(true);
            LRESULT(0)
        }
        WM_EXITMENULOOP => {
            hook::set_menu_open(false);
            LRESULT(0)
        }
        WM_INITMENUPOPUP => {
            viewer.menu_opening(HMENU(wparam.0 as *mut _));
            LRESULT(0)
        }
        WM_UNINITMENUPOPUP => {
            viewer.menu_closed(HMENU(wparam.0 as *mut _));
            LRESULT(0)
        }
        // A chosen item of the remote menu (not an accelerator or a control: the high word of `wparam` is 0).
        WM_COMMAND if (wparam.0 >> 16) & 0xFFFF == 0 && lparam.0 == 0 && viewer.menu_command((wparam.0 & 0xFFFF) as u32) => LRESULT(0),
        // Typing with this PC's input method: the composition is drawn by the overlay, not by the input method.
        WM_IME_SETCONTEXT if viewer.local_input.get() => unsafe {
            DefWindowProcW(window, message, wparam, LPARAM(ime::without_composition_window(lparam.0)))
        },
        WM_IME_STARTCOMPOSITION if viewer.local_input.get() => LRESULT(0),
        WM_IME_COMPOSITION if viewer.local_input.get() => {
            viewer.on_composition(lparam.0 as u32);
            LRESULT(0)
        }
        WM_IME_ENDCOMPOSITION if viewer.local_input.get() => {
            viewer.end_composition();
            LRESULT(0)
        }
        WM_CHAR if viewer.local_input.get() => {
            viewer.on_char(wparam.0 as u16);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOVE => {
            viewer.on_move();
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
            if viewer.cursor.borrow().is_some() {
                viewer.apply_cursor();
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_MOUSEMOVE => {
            viewer.on_mouse_move(lparam);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            viewer.button_down(1, MouseButton::Left, lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            viewer.button_up(1, MouseButton::Left, lparam);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            viewer.button_down(2, MouseButton::Right, lparam);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            viewer.button_up(2, MouseButton::Right, lparam);
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            viewer.button_down(4, MouseButton::Other, lparam);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            viewer.button_up(4, MouseButton::Other, lparam);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            viewer.on_wheel(wparam, lparam, false);
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            viewer.on_wheel(wparam, lparam, true);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            viewer.on_capture_lost();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let scale = f32::from((wparam.0 >> 16) as u16) / 96.0;
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            viewer.programmatic.set(true);
            unsafe {
                let _ = SetWindowPos(
                    window,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            viewer.programmatic.set(false);
            viewer.set_scale(scale);
            viewer.event(WindowEvent::DisplayScaleChanged(f64::from(scale)));
            LRESULT(0)
        }
        WM_CLOSE => {
            viewer.close_from_button();
            LRESULT(0)
        }
        WM_DESTROY => {
            viewer.on_destroy();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Closes every viewer window (the application is ending).
pub fn destroy_all() {
    let all: Vec<Rc<Viewer>> = BY_WINDOW.with(|map| map.borrow().values().cloned().collect());
    for viewer in all {
        viewer.destroy();
    }
}

/// The radius, in DIPs, of the corners Windows gives the window: 8 on Windows 11 (4 where the corners are asked to be small),
/// none when they are asked not to be round, when the window is maximized, or on a Windows that has no round corners (the
/// attribute does not exist there). A window in full screen is square: the caller passes 0 for it without asking.
fn window_corner_radius(hwnd: HWND) -> f32 {
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmGetWindowAttribute};
    if unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd) }.as_bool() {
        return 0.0;
    }
    let mut preference = 0i32;
    let is_known = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&mut preference as *mut i32).cast(), std::mem::size_of::<i32>() as u32)
    }
    .is_ok();
    match (is_known, preference) {
        (false, _) | (_, 1) => 0.0,
        (true, 3) => 4.0,
        (true, _) => 8.0,
    }
}

/// The part of a window that shows (without the invisible resize borders), in screen pixels.
unsafe fn visible_bounds(hwnd: HWND) -> Option<dm_client_core::window_activity::Rect> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut rect = RECT::default();
    let from_dwm = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut rect as *mut RECT).cast(), std::mem::size_of::<RECT>() as u32)
    }
    .is_ok();
    if !from_dwm && unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    Some(dm_client_core::window_activity::Rect::new(rect.left, rect.top, rect.right, rect.bottom))
}

/// Whether a window certainly hides what is behind it: shown, not minimized, not on another virtual desktop, not layered or
/// transparent (it may be see-through: the fade of a window that is not in front is one), not a tool window (palettes may be
/// partly see-through), without a region (it may have holes) and without an acrylic backdrop (it blurs what is behind it).
/// Anything that cannot be asked counts as not solid.
unsafe fn is_solid(hwnd: HWND) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::core::BOOL;
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_HOSTBACKDROPBRUSH, DwmGetWindowAttribute};
    use windows::Win32::Graphics::Gdi::GetWindowRgnBox;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, IsIconic, IsWindowVisible, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let is_cloak_known =
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), std::mem::size_of::<u32>() as u32).is_ok();
        if !is_cloak_known || cloaked != 0 {
            return false;
        }
        // 0 is "no region": a window with a region (even a plain one) is not trusted.
        let mut region = RECT::default();
        if GetWindowRgnBox(hwnd, &mut region).0 != 0 {
            return false;
        }
        // Windows before 11 do not know these two: the question fails and the window stays solid.
        let mut backdrop = 0i32;
        if DwmGetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, (&mut backdrop as *mut i32).cast(), std::mem::size_of::<i32>() as u32).is_ok()
            && backdrop == 3
        {
            return false;
        }
        let mut host_backdrop = BOOL(0);
        if DwmGetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&mut host_backdrop as *mut BOOL).cast(), std::mem::size_of::<BOOL>() as u32)
            .is_ok()
            && host_backdrop.as_bool()
        {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_text_distinguishes_sending_and_receiving_in_both_languages() {
        let recv_prog = TransferUpdate::receiving(0x8000_0001, 2, "report.pdf".into(), 1, 100, 42, Phase::Transferring);
        assert_eq!(transfer_text(&recv_prog, Language::English), "Receiving report.pdf… 42%");
        assert_eq!(transfer_text(&recv_prog, Language::Japanese), "report.pdfを受信中… 42%");
        let recv_done = TransferUpdate::receiving(
            0x8000_0001,
            2,
            "report.pdf".into(),
            1,
            100,
            100,
            Phase::Finished(dm_protocol::FileTransferOutcome::Received {}),
        );
        assert_eq!(transfer_text(&recv_done, Language::English), "Received report.pdf");
        assert_eq!(transfer_text(&recv_done, Language::Japanese), "report.pdfを受信しました");
        let recv_fail = TransferUpdate::receiving(0x8000_0001, 2, "report.pdf".into(), 1, 100, 10, Phase::Failed("Cancelled".into()));
        assert_eq!(transfer_text(&recv_fail, Language::English), "Could not receive report.pdf: Cancelled");
        assert_eq!(transfer_text(&recv_fail, Language::Japanese), "report.pdfを受信できませんでした: Cancelled");
        let send_wait = TransferUpdate {
            transfer_id: 1,
            stream_id: 2,
            direction: Direction::Sending,
            name: "note.txt".into(),
            item_count: 1,
            total_bytes: 10,
            done_bytes: 0,
            phase: Phase::Queued,
        };
        assert_eq!(transfer_text(&send_wait, Language::English), "Waiting to send note.txt");
        assert_eq!(transfer_text(&send_wait, Language::Japanese), "note.txtの送信待ち");
    }
}
