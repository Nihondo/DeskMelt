//! The application: the UI thread's message loop, the connections to the servers (each a driver on its own thread), the
//! main window and the viewer windows.
//!
//! What a driver reports reaches the UI thread through a queue and a message to a hidden window; video does not: the
//! driver's thread gives each packet straight to the decoder of its stream (`viewer::route_video`). Window keys and stream
//! IDs are numbered per connection, so the connection's number goes with them everywhere.
//!
//! With `--host` on the command line the program connects to that server and, with `--open`/`--open-id`, opens a window
//! without showing the main window (how the tests drive it); without it the main window is shown.

use crate::history::history;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Instant;
use std::sync::{Arc, Mutex, OnceLock};

use dm_client_core::connection::{ClientIdentity, HostConnection, Output, State, WindowEvent};
use dm_client_core::driver::{Driver, DriverConfig, DriverEvent, Handle};
use dm_client_core::main_view::LockKind;
use dm_client_core::overlay::Language;
use dm_client_core::refresh_throttle::{Refresh, RefreshThrottle};
use dm_client_core::saved_servers::SavedServerStore;
use dm_client_core::settings::{ClientSettings, WindowBorder};
use dm_protocol::{ControlMessage, EncodingProfile, LaunchableApp, ServerPlatform, WindowInfo};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFCreateDXGIDeviceManager, MFSTARTUP_FULL, MFStartup};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, KillTimer, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_TIMER, WNDCLASSW,
};
use windows::core::w;

use crate::add_server;
use crate::cli::{self, Arguments};
use crate::main_window;
use crate::notify;
use crate::store::{self, CredentialCodes};
use crate::viewer::{self, ClockShare, Context, Gpu, WM_VIEWER_GONE};

const WM_DRIVER_EVENTS: u32 = WM_APP + 1;
const WM_DISCOVERY_EVENTS: u32 = WM_APP + 3;
/// Posted to the events window when a toast was clicked (W-77); `NOTIFICATION_CLICKS` holds what was clicked.
const WM_NOTIFICATION_CLICKED: u32 = WM_APP + 4;
/// Posted to the events window when an update's installer waits for this app to end (W-133).
const WM_QUIT_FOR_UPDATE: u32 = WM_APP + 6;
const EXIT_TIMER: usize = 1;
/// Tries the driver events again while the app is busy in a call that ran a nested message loop.
const RETRY_TIMER: usize = 2;
const DISCOVERY_RETRY_TIMER: usize = 3;
const LAUNCH_RETRY_TIMER: usize = 4;
/// Rebuilds the views whose changes waited (W-111, `RefreshThrottle`).
const REFRESH_TIMER: usize = 5;

const UPDATES: dm_win::updater::App = dm_win::updater::App {
    name: "DeskMelt",
    version: env!("CARGO_PKG_VERSION"),
    // Another feed only in a build made to test the updates.
    feed_url: match option_env!("DESKMELT_CLIENT_FEED") {
        Some(url) => url,
        None => "https://products.desireforwealth.com/appcast/deskmelt-windows/appcast.xml",
    },
    registry_path: "Software\\DeskMelt\\Client\\Updates",
};

static EVENTS: Mutex<VecDeque<(u32, DriverEvent)>> = Mutex::new(VecDeque::new());
static EVENTS_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// A `WM_DRIVER_EVENTS` is on its way: no other is posted until the UI thread takes the events (W-111: one per event
/// filled the queue during an upload).
static EVENTS_POSTED: AtomicBool = AtomicBool::new(false);
/// The toasts that were clicked and wait for the UI thread: `(connection, notification ID, the app's ID)`.
static NOTIFICATION_CLICKS: Mutex<Vec<(u32, u32, Option<String>)>> = Mutex::new(Vec::new());
static DECODE_CAPABILITIES: OnceLock<viewer::DecodeCapabilities> = OnceLock::new();

/// The startup GPU and video decode probe, for Settings › About › System Information.
pub fn decode_capabilities() -> Option<viewer::DecodeCapabilities> {
    DECODE_CAPABILITIES.get().cloned()
}

/// The hidden window that receives the driver's events; the clipboard's owner.
pub fn events_window() -> HWND {
    HWND(EVENTS_WINDOW.load(Ordering::Relaxed) as *mut _)
}
type Handles = Mutex<HashMap<u32, Handle>>;

/// The handle of each connection, for the driver's thread (a video packet nobody shows is still acknowledged).
fn handles() -> &'static Handles {
    static HANDLES: OnceLock<Handles> = OnceLock::new();
    HANDLES.get_or_init(Default::default)
}

/// What the main window shows of one server: a copy, refreshed when the connection says something changed.
#[derive(Clone, Debug)]
pub struct ServerView {
    pub id: u32,
    pub host: String,
    pub port: u16,
    pub name: Option<String>,
    pub platform: Option<ServerPlatform>,
    pub state: State,
    pub encoding: Option<EncodingProfile>,
    pub windows: Vec<WindowInfo>,
    pub window_sort_order: dm_client_core::window_list::WindowListSortOrder,
    pub app_sort_order: dm_client_core::app_list::AppListSortOrder,
    pub window_card_scale: f64,
    pub server_instance_id: Option<uuid::Uuid>,
    /// The JPEGs of the thumbnails by window ID.
    pub thumbnails: HashMap<u32, Vec<u8>>,
    pub apps: Vec<LaunchableApp>,
    /// The PNGs of the app icons by bundle ID.
    pub icons: HashMap<String, Vec<u8>>,
    pub open: BTreeSet<u32>,
    pub launching: BTreeSet<String>,
    pub error: Option<String>,
    /// Connected and waiting for the first list of windows: an empty `windows` is then not "no windows".
    pub is_loading_windows: bool,
    /// Why the remote computer takes no input: its screen is locked, or another user is on its display.
    pub lock: Option<LockKind>,
    /// The screen is locked and the server can unlock it with a password.
    pub can_unlock: bool,
    /// The server is in the saved list (it has connected once), so that it can be forgotten. Set when published.
    pub is_saved: bool,
    /// A pairing code is saved for it, so that Connect has one to use. Set when published.
    pub has_saved_code: bool,
    /// The server offers its desktop widgets (G-102 / W-127): what is chosen of them. `None` for a server without them.
    pub widgets: Option<WidgetSummary>,
}

/// The main window's row of a server's widgets: whether any are chosen and the titles of those the server has now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetSummary {
    pub has_chosen: bool,
    /// Whether the server's list came: without it no chosen widget can be found yet; with it, none was (agy R24).
    pub is_listed: bool,
    pub chosen_titles: Vec<String>,
}

/// What the widget panel and picker show of a server (W-127). `pictures` has the JPEGs whose revision differs from the
/// ones the caller already has (none for a caller that shows no pictures).
#[derive(Clone, Debug, Default)]
pub struct WidgetView {
    pub is_listed: bool,
    pub all: Vec<dm_protocol::WidgetInfo>,
    pub chosen: Vec<dm_protocol::WidgetInfo>,
    pub keys: Vec<String>,
    pub revisions: HashMap<u32, u64>,
    pub pictures: HashMap<u32, Vec<u8>>,
}

impl ServerView {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.host)
    }

    pub fn is_connected(&self) -> bool {
        self.state == State::Connected
    }
}

struct Server {
    id: u32,
    driver: Option<Driver>,
    handle: Option<Handle>,
    view: ServerView,
    /// `server clock - client clock` of this server, from its pongs, for the latency its windows show. One per server: each
    /// has its own clock, and one shared value was overwritten by whichever server's pong came last.
    clock: Arc<ClockShare>,
}

struct App {
    arguments: Arguments,
    gpu: Arc<Gpu>,
    supports_hevc: bool,
    settings: ClientSettings,
    saved: SavedServerStore,
    language: Language,
    keyboard_is_japanese: bool,
    servers: Vec<Server>,
    next_id: u32,
    selected: Option<u32>,
    /// The server and the window asked for on the command line.
    cli_server: Option<u32>,
    opened: bool,
    had_windows: bool,
    exit_code: i32,
    /// At most one rebuild of a connection's view per interval (W-111): an upload reports a change per 16 KiB.
    refresh_throttle: RefreshThrottle,
}

thread_local! {
    static APP: std::cell::RefCell<Option<App>> = const { std::cell::RefCell::new(None) };
    /// The connections whose server offers its desktop widgets, as of their last view: the keyboard hook asks it for
    /// Ctrl+Alt+Shift+G without waiting on a connection.
    static WIDGET_SERVERS: std::cell::RefCell<BTreeSet<u32>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

pub fn run() -> i32 {
    let arguments = match cli::parse() {
        Ok(arguments) => arguments,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    let mut instance = if arguments.is_automation() {
        None
    } else {
        let request = arguments.launch_app.map_or(crate::single_instance::Request::ShowMain, crate::single_instance::Request::Launch);
        match crate::single_instance::enter(request) {
            Ok(Some(instance)) => Some(instance),
            Ok(None) => return 0,
            Err(error) => {
                eprintln!("cannot forward DeskMelt launch: {error}");
                show_launch_error(&launch_text(dm_client_core::localized::Text("DeskMelt could not receive this request. Try again after it is ready.")));
                return 1;
            }
        }
    };
    let launch_key = arguments.launch_app;
    dm_win::log::open(&store::log_path());
    dm_win::log!("DeskMelt for Windows {} starts", env!("CARGO_PKG_VERSION"));
    // A panic inside a window procedure cannot unwind and ends the process at once (exception 0xC0000409): its message
    // is written to the log first.
    std::panic::set_hook(Box::new(|info| dm_win::log!("panic: {info}\n{}", std::backtrace::Backtrace::force_capture())));
    let _ = dm_win::dpi::become_aware();
    notify::register();
    // An automation run skips the single-instance lock, so a running client may be using these folders.
    if instance.is_some() {
        store::remove_misplaced_folder();
        crate::picture::clean_stale();
        crate::viewer::clean_stale_drops();
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Remote windows take dropped files (`viewer::drop`).
        let _ = OleInitialize(None);
        if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
            dm_win::log!("Media Foundation did not start: {error}");
            return 1;
        }
    }
    let gpu = match make_gpu() {
        Ok(gpu) => Arc::new(gpu),
        Err(error) => {
            dm_win::log!("no Direct3D device: {error}");
            return 1;
        }
    };
    let decode_caps = viewer::probe_capabilities(gpu.clone());
    let supports_hevc = decode_caps.supports_hevc();
    let _ = DECODE_CAPABILITIES.set(decode_caps);
    let Some(events_window) = create_event_window() else { return 1 };
    EVENTS_WINDOW.store(events_window.0 as isize, Ordering::Relaxed);
    viewer::set_gone_notice(events_window);

    let settings = ClientSettings::load(&store::settings_path());
    let saved = SavedServerStore::load(&store::servers_path());
    let has_command_line_server = arguments.host.is_some();
    let exit_after = arguments.exit_after;
    let language = store::language();
    // The pairing form can also be opened from a viewer started on the command line, before the main window exists.
    add_server::set_language(language);
    let mut app = App {
        arguments,
        gpu,
        supports_hevc,
        settings,
        saved,
        language,
        keyboard_is_japanese: store::keyboard_is_japanese(),
        servers: Vec::new(),
        next_id: 1,
        selected: None,
        cli_server: None,
        opened: false,
        had_windows: false,
        exit_code: 0,
        refresh_throttle: RefreshThrottle::default(),
    };
    for server in app.saved.servers().to_vec() {
        app.add_entry(&server.host, server.port, server.name.clone(), server.server_platform);
    }
    if let Some(host) = app.arguments.host.clone() {
        let port = app.arguments.port;
        let id = app.entry_for(&host, port);
        app.cli_server = Some(id);
        let code = app.arguments.code.clone();
        app.connect_with(id, code);
    }
    let show_main = !has_command_line_server;
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    if show_main {
        main_window::create(language, store::is_dark_theme());
        publish();
        // The tutorial (G-76), then, for a keyboard that was never asked about, "Identify Keyboard" (skipping it is kept too).
        // Not for a start that opens a remote app.
        if launch_key.is_none() {
            crate::onboarding::offer_at_launch(true);
        }
    }
    if let Some(instance) = instance.as_mut() {
        if let Err(error) = instance.listen(events_window) {
            dm_win::log!("cannot receive app launch requests: {error}");
            show_launch_error(&launch_text(dm_client_core::localized::Text("Quit DeskMelt and try opening the app again.")));
            return 1;
        }
    }
    // Not in an automation run: it must neither show a dialog nor be replaced.
    if instance.is_some() {
        dm_win::updater::start(&UPDATES, || {
            let _ = unsafe { PostMessageW(Some(self::events_window()), WM_QUIT_FOR_UPDATE, WPARAM(0), LPARAM(0)) };
        });
    }
    if let Some(key) = launch_key {
        crate::single_instance::enqueue(crate::single_instance::Request::Launch(key), events_window);
    }
    if let Some(seconds) = exit_after {
        unsafe {
            SetTimer(Some(events_window), EXIT_TIMER, (seconds * 1000) as u32, None);
        }
    }

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        if add_server::handle_message(&message) || crate::unlock::handle_message(&message) || crate::settings_window::handle_message(&message)
            || main_window::handle_message(&message)
        {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    dm_win::updater::stop();
    drop(instance);
    crate::widget_panel::close();
    viewer::destroy_all();
    // The last history writes are on their thread: let them reach the disk before the process ends.
    if !history().flush() {
        dm_win::log!("the history was not all written before quitting");
    }
    // Stop the drivers (each joins its thread) outside the borrow.
    let servers: Vec<Server> = APP.with(|slot| slot.borrow_mut().as_mut().map(|app| std::mem::take(&mut app.servers)).unwrap_or_default());
    for server in servers {
        if let Some(driver) = server.driver {
            driver.stop();
        }
    }
    crate::viewer::clean_stale_drops();
    notify::clear();
    crate::peer_discovery::stop();
    let code = APP.with(|app| app.borrow().as_ref().map_or(0, |app| app.exit_code));
    APP.with(|app| *app.borrow_mut() = None);
    dm_win::log!("DeskMelt for Windows ends ({code})");
    code
}

fn make_gpu() -> windows::core::Result<Gpu> {
    let device = dm_win::d3d::create_device()?;
    let mut token = 0u32;
    let mut manager = None;
    unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
    let manager = manager.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    unsafe { manager.ResetDevice(&device, token)? };
    Ok(Gpu { device, manager })
}

/// Tells the main window what the servers look like now.
fn publish() {
    let (views, selected, shows_server_colour) = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return (Vec::new(), None, false) };
        let mut views = app
            .servers
            .iter()
            .map(|server| {
                let mut view = server.view.clone();
                view.window_sort_order = app.settings.window_list_sort_order;
                view.window_card_scale = app.settings.window_card_scale;
                let host_key = format!("{}:{}", view.host, view.port);
                view.windows = history().sorted_windows(&view.windows, view.window_sort_order,
                    &host_key, view.server_instance_id);
                view.app_sort_order = app.settings.app_list_sort_order;
                view.apps = history().sorted_apps(&view.apps, view.app_sort_order, &host_key);
                view.is_saved = app.saved.servers().iter().any(|saved| saved.host == view.host && saved.port == view.port);
                view.has_saved_code = app.saved.has_pairing_code(&CredentialCodes, &view.host, view.port);
                view
            })
            .collect::<Vec<_>>();
        app.saved.sort_recent(&mut views, |view| (&view.host, view.port));
        // Keep the chosen identity across live reordering. Nothing is selected until the user picks a server (as on
        // the Mac and iPad), also after the selected one was forgotten.
        app.selected = app.selected.filter(|id| views.iter().any(|view| view.id == *id));
        (views, app.selected, app.settings.window_border == WindowBorder::Server)
    });
    main_window::update(views, selected, shows_server_colour);
    crate::widget_panel::refresh();
    crate::widget_picker::refresh();
}

/// The connected servers' launchable apps, without holding App's borrow while a native menu is built.
pub fn menu_servers() -> Vec<dm_client_core::client_menu::Server> {
    APP.with(|slot| slot.borrow().as_ref().map(|app| app.servers.iter().filter(|server| server.view.is_connected()).map(|server| {
        let view = &server.view;
        let host_key = format!("{}:{}", view.host, view.port);
        let sorted_apps = history().sorted_apps(&view.apps, app.settings.app_list_sort_order, &host_key);
        dm_client_core::client_menu::Server { connection: view.id, name: view.display_name().to_string(), apps: sorted_apps.iter().map(|app| dm_client_core::client_menu::App { name: app.name.clone(), bundle_id: app.bundle_id.clone(), launching: view.launching.contains(&app.bundle_id) }).collect() }
    }).collect()).unwrap_or_default())
}

/// Reproduces the borrow held across App::output -> viewer::create, without a remote connection.
#[cfg(test)]
pub(crate) fn with_menu_creation_borrow<T>(create: impl FnOnce() -> T) -> T {
    APP.with(|slot| {
        let _app = slot.borrow_mut();
        create()
    })
}

/// Also works after command-line startup, which initially has no main window.
pub fn show_servers() {
    if !main_window::exists() {
        let language = APP.with(|slot| slot.borrow().as_ref().map(|app| app.language));
        if let Some(language) = language { main_window::create(language, store::is_dark_theme()); }
    }
    publish();
    main_window::show();
}

/// A saved server as the settings window lists it.
#[derive(Clone, Debug)]
pub struct SavedServerRow {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// Seconds since 1970.
    pub last_connected: u64,
    /// The server's system, once it has said so (its icon).
    pub platform: Option<dm_protocol::ServerPlatform>,
}

/// The saved servers, most recently connected first.
pub fn saved_servers() -> Vec<SavedServerRow> {
    APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|app| {
                app.saved
                    .servers()
                    .iter()
                    .map(|server| SavedServerRow {
                        name: server.display_name().to_string(),
                        host: server.host.clone(),
                        port: server.port,
                        last_connected: server.last_connected,
                        platform: server.server_platform,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Whether a pairing code is saved for `host:port` (the Add Server window then says "Saved" in its code field).
pub fn has_saved_code(host: &str, port: u16) -> bool {
    APP.with(|slot| slot.borrow().as_ref().is_some_and(|app| app.saved.has_pairing_code(&CredentialCodes, host, port)))
}

/// Forgets the saved server `host:port` (the settings window's Servers page).
pub fn forget_saved(host: &str, port: u16) {
    let id = APP.with(|slot| slot.borrow().as_ref().and_then(|app| app.servers.iter().find(|server| server.view.host == host && server.view.port == port).map(|server| server.id)));
    match id {
        Some(id) => forget(id),
        None => {
            APP.with(|slot| {
                if let Some(app) = slot.borrow_mut().as_mut() {
                    store::forget_launchers(&format!("{host}:{port}"));
                    store::forget_widget_keys(&format!("{host}:{port}"));
                    app.saved.forget(&CredentialCodes, &format!("{host}:{port}"));
                    history().forget(&format!("{host}:{port}"));
                    app.share_window_history();
                    if let Err(error) = app.saved.save(&store::servers_path()) {
                        dm_win::log!("cannot save the servers: {error}");
                    }
                }
            });
            crate::settings_window::refresh_servers();
        }
    }
}

// MARK: Actions of the main window

pub fn select(id: u32) {
    let connect = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return false };
        app.selected = Some(id);
        // Selecting a saved server with a pairing code connects, as on the Mac.
        app.servers.iter().find(|server| server.id == id).is_some_and(|server| {
            server.driver.is_none() && app.saved.has_pairing_code(&CredentialCodes, &server.view.host, server.view.port)
        })
    });
    if connect {
        connect_server(id);
    }
    publish();
}

pub fn connect_server(id: u32) {
    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            app.connect_with(id, None);
        }
    });
    publish();
}

pub fn disconnect_server(id: u32) {
    APP.with(|slot| {
        if let Some(app) = slot.borrow().as_ref()
            && let Some(handle) = app.servers.iter().find(|server| server.id == id).and_then(|server| server.handle.clone())
        {
            handle.call(|connection| connection.disconnect());
        }
    });
}

/// Whether a server's menu offers to control its administrator windows, and whether that is on (W-136). Asked of the
/// connection each time: the consent changes on this side, which no message of the server announces.
pub fn controls_elevated_windows(id: u32) -> Option<bool> {
    handle_of(id)?.query(|connection| connection.controls_elevated_windows()).flatten()
}

/// Agrees to control administrator windows and User Account Control prompts of a server, or takes it back (W-136).
pub fn set_elevated_input(id: u32, is_enabled: bool) {
    with_handle(id, move |handle| handle.call(move |connection| connection.set_elevated_input(is_enabled)));
}

pub fn open_window(id: u32, window: WindowInfo) {
    with_handle(id, move |handle| handle.call(move |connection| connection.open(&window)));
}

pub fn launch_app(id: u32, bundle_id: String) {
    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            if let Some(server) = app.servers.iter().find(|s| s.id == id) {
                let host_key = format!("{}:{}", server.view.host, server.view.port);
                history().record_app(&host_key, &bundle_id);
            }
        }
    });
    with_handle(id, move |handle| handle.call(move |connection| connection.launch(&bundle_id)));
}

pub fn stop_viewing(id: u32, window_id: u32) {
    with_handle(id, move |handle| handle.call(move |connection| connection.stop_viewing_listed(window_id)));
}

/// Presses the remote window's close button (the app may ask to save).
pub fn close_remote(id: u32, window_id: u32) {
    with_handle(id, move |handle| {
        handle.call(move |connection| {
            if let Some(window) = connection.windows().iter().find(|w| w.window_id == window_id).cloned() {
                connection.close_remote(&window);
            }
        })
    });
}

// MARK: Desktop widgets (G-102 / W-127)

/// Whether the server of `id` offers its desktop widgets, as of the connection's last view.
pub fn supports_widgets(id: u32) -> bool {
    WIDGET_SERVERS.with(|servers| servers.borrow().contains(&id))
}

/// The widgets of `id` for the panel and the picker; JPEGs only for the windows whose revision is not in `known`.
/// `known`: the picture revisions the caller has; `None` for one that shows no pictures, so that none is copied
/// (agy R26).
pub fn widget_view(id: u32, known: Option<HashMap<u32, u64>>) -> Option<WidgetView> {
    handle_of(id)?.query(move |connection| {
        if !connection.supports_widgets() {
            return None;
        }
        let list = connection.widget_list();
        let mut view = WidgetView {
            is_listed: list.is_some(),
            all: list.map(|list| list.widgets.clone()).unwrap_or_default(),
            chosen: connection.chosen_widgets().into_iter().cloned().collect(),
            keys: connection.widget_keys().to_vec(),
            ..WidgetView::default()
        };
        let Some(known) = known else { return Some(view) };
        for widget in &view.all {
            if let Some((jpeg, revision)) = connection.widget_picture(widget.window_id) {
                view.revisions.insert(widget.window_id, revision);
                if known.get(&widget.window_id) != Some(&revision) {
                    view.pictures.insert(widget.window_id, jpeg.to_vec());
                }
            }
        }
        Some(view)
    }).flatten()
}

/// The widgets come on screen: the panel's pictures, kept fresh, or the picker's list (it shows titles only, so no picture
/// is asked for, Codex R7), until `hide_widgets` with the token returned here (0 when the connection is gone).
pub fn show_widgets(id: u32, mode: dm_client_core::widget_refresh::Mode) -> u64 {
    handle_of(id).and_then(|handle| handle.query(move |connection| connection.show_widgets(mode))).unwrap_or(0)
}

/// The widgets of the show `token` leave the screen; a later show of the same connection goes on.
pub fn hide_widgets(id: u32, token: u64) {
    with_handle(id, move |handle| handle.call(move |connection| connection.hide_widgets(token)));
}

/// A change of the chosen widgets the picker asks for.
pub enum WidgetChange {
    /// A widget is chosen, or no longer.
    Toggle(String),
    /// A chosen widget moves up (-1) or down (+1) among the chosen ones the server has.
    Move(String, isize),
    /// The chosen widgets the server lacks are let go.
    ForgetMissing,
}

/// Applies `change` to the chosen widgets of `id` as the connection has them now, not as the picker last showed them:
/// two clicks before the picker's list is filled again both count (agy R26).
pub fn change_widget_keys(id: u32, change: WidgetChange) {
    update_widget_keys(id, move |connection| {
        // No list (a lost connection forgot it): nothing is known to be missing or where (Codex R2).
        let present: Option<Vec<String>> =
            connection.widget_list().map(|_| connection.chosen_widgets().iter().map(|widget| widget.key.clone()).collect());
        change.apply(connection.widget_keys(), present.as_deref())
    });
}

impl WidgetChange {
    /// The chosen keys after the change, from the chosen `keys` and those of them the server has (`present`, in order;
    /// `None` before a list came or after the connection was lost, when a move and forgetting change nothing, review
    /// 09b174a..aab214b, Codex R2): a move keeps the ones it lacks after the others (as on the other clients).
    pub fn apply(self, keys: &[String], present: Option<&[String]>) -> Vec<String> {
        if !matches!(self, WidgetChange::Toggle(_)) && present.is_none() {
            return keys.to_vec();
        }
        let present = present.unwrap_or_default();
        match self {
            WidgetChange::Toggle(key) => dm_client_core::widget_selection::toggled(keys, &key),
            WidgetChange::Move(key, offset) => {
                let Some(row) = present.iter().position(|chosen| *chosen == key) else { return keys.to_vec() };
                let mut moved = dm_client_core::widget_selection::moved(present, row, offset);
                moved.extend(keys.iter().filter(|key| !present.contains(key)).cloned());
                moved
            }
            WidgetChange::ForgetMissing => present.to_vec(),
        }
    }
}

/// Keeps the chosen widgets `choose` makes of the connection's, in their order, for this connection and the next
/// (`widgets.json`), and shows them in the main window.
fn update_widget_keys(id: u32, choose: impl FnOnce(&HostConnection) -> Vec<String> + Send + 'static) {
    let Some(handle) = handle_of(id) else { return };
    let changed = handle.query(move |connection| {
        let keys = choose(connection);
        connection.set_widget_keys(keys.clone());
        let summary = connection.supports_widgets().then(|| WidgetSummary {
            has_chosen: !connection.widget_keys().is_empty(),
            is_listed: connection.widget_list().is_some(),
            chosen_titles: connection.chosen_widgets().iter().map(|widget| widget.title.clone()).collect(),
        });
        (connection.host_key(), keys, summary)
    });
    let Some((host_key, keys, summary)) = changed else { return };
    store::save_widget_keys(&host_key, &keys);
    // The main window's row of the server's widgets follows at once: a choice sends nothing that would refresh it.
    APP.with(|slot| {
        if let Some(server) = slot.borrow_mut().as_mut().and_then(|app| app.servers.iter_mut().find(|server| server.id == id)) {
            server.view.widgets = summary;
        }
    });
    publish();
}

/// Requests normal termination of an app on the remote machine.
pub fn quit_app(id: u32, bundle_id: String) {
    with_handle(id, move |handle| handle.call(move |connection| connection.quit(&bundle_id)));
}

/// Types the password into the server's lock screen (it is not kept).
pub fn unlock(id: u32, password: String) {
    with_handle(id, move |handle| handle.call(move |connection| connection.unlock(password)));
}

/// Opens the password dialog for `id`, called from either the main window or a locked viewer window.
pub fn open_unlock(id: u32) {
    let name = APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|app| app.servers.iter().find(|server| server.id == id))
            .map(|server| server.view.display_name().to_string())
    });
    if let Some(name) = name {
        crate::unlock::show(id, &name);
    }
}

/// Asks every connection waiting to reconnect to try immediately (after the PC wakes from sleep).
pub fn reconnect_all() {
    let handles: Vec<Handle> = APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|app| app.servers.iter().filter_map(|server| server.handle.clone()).collect())
            .unwrap_or_default()
    });
    for handle in handles {
        handle.call(|connection| connection.reconnect_now());
    }
}

pub fn refresh(id: u32) {
    with_handle(id, |handle| handle.call(|connection| connection.refresh_windows()));
}

pub fn clear_error(id: u32) {
    with_handle(id, |handle| handle.call(|connection| connection.clear_error()));
}

/// Adds a server (or finds the saved one), remembers the code for it and connects.
pub fn add_server(host: &str, port: u16, code: &str) {
    let id = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let app = slot.as_mut()?;
        let id = app.entry_for(host, port);
        app.selected = Some(id);
        let code = (!code.is_empty()).then(|| code.to_string());
        app.connect_with(id, code);
        Some(id)
    });
    if id.is_some() {
        main_window::select_server_detail();
        publish();
    }
}

/// The settings as they are now.
/// The layout this PC's keyboard has now (`windows_layout`): the setting, a key only a Japanese keyboard has, what "Identify
/// Keyboard" found, or what Windows says. The key mapping page and its hint ask this.
pub fn pc_layout() -> dm_client_core::keyboard_identification::ResolvedLayout {
    APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|app| {
                dm_client_core::keyboard_identification::windows_layout(
                    app.settings.keyboard_layout,
                    app.keyboard_is_japanese,
                    dm_client_core::keys::japanese_keyboard_seen(),
                    app.settings.pc_keyboard_identification(),
                )
            })
            .unwrap_or_default()
    })
}

/// Whether "Identify Keyboard" is to come up by itself (a normal start, not a test run): the layout is left to the program, the
/// keyboard was never asked about, and Windows does not say it is a Japanese one (then there is nothing to find out).
pub fn should_ask_which_keyboard() -> bool {
    APP.with(|slot| {
        slot.borrow().as_ref().is_some_and(|app| {
            !app.arguments.is_automation()
                && app.settings.keyboard_layout == dm_client_core::keys::KeyboardLayout::Automatic
                && app.settings.pc_keyboard_identification().is_none()
                && !app.keyboard_is_japanese
        })
    })
}

/// A run driven by the command line (a server, a window to open, an exit time): no tutorial and no hints over it.
pub fn is_automation() -> bool {
    APP.with(|slot| slot.borrow().as_ref().is_some_and(|app| app.arguments.is_automation()))
}

pub fn current_settings() -> Option<ClientSettings> {
    APP.with(|slot| slot.borrow().as_ref().map(|app| app.settings.clone()))
}

/// Changes the settings: saved, given to every connection (which applies what it can to what is open) and to every
/// viewer window, and shown by the settings window if it is open. The settings window, the windows' system menus and
/// whatever else changes a setting come here, so that they cannot disagree.
pub fn change_settings(change: impl FnOnce(&mut ClientSettings)) {
    let settings = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let app = slot.as_mut()?;
        change(&mut app.settings);
        if let Err(error) = app.settings.save(&store::settings_path()) {
            dm_win::log!("cannot save the settings: {error}");
        }
        for server in &app.servers {
            if let Some(handle) = &server.handle {
                let settings = app.settings.clone();
                handle.call(move |connection| connection.apply_settings(settings));
            }
        }
        Some(app.settings.clone())
    });
    if let Some(settings) = settings {
        viewer::apply_settings_all(&settings);
        crate::settings_window::refresh(&settings);
        // The main window shows some settings too (the servers' colours).
        publish();
    }
}

/// Card sizing is local to the main list. Preview continuously, save when the native slider stops.
pub fn change_window_card_scale(value: f64, save: bool) {
    APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return };
        app.settings.window_card_scale = ClientSettings::clamped_window_card_scale(value);
        if save && let Err(error) = app.settings.save(&store::settings_path()) {
            dm_win::log!("cannot save the settings: {error}");
        }
    });
    publish();
}

/// A setting is on its way (a slider being dragged): the windows show it, but it is neither kept nor saved until it
/// is let go (`change_settings`).
pub fn preview_settings(change: impl FnOnce(&mut ClientSettings)) {
    let Some(mut settings) = current_settings() else { return };
    change(&mut settings);
    viewer::apply_settings_all(&settings);
}

/// Forgets a server and its pairing code.
pub fn forget(id: u32) {
    disconnect_server(id);
    APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return };
        let Some(position) = app.servers.iter().position(|server| server.id == id) else { return };
        let server = app.servers.remove(position);
        let key = format!("{}:{}", server.view.host, server.view.port);
        store::forget_launchers(&key);
        store::forget_widget_keys(&key);
        app.saved.forget(&CredentialCodes, &key);
        history().forget(&key);
        app.share_window_history();
        if let Err(error) = app.saved.save(&store::servers_path()) {
            dm_win::log!("cannot save the servers: {error}");
        }
        if app.selected == Some(id) {
            app.selected = None;
        }
        if let Some(driver) = server.driver {
            driver.stop();
        }
    });
    publish();
    crate::settings_window::refresh_servers();
}

/// A toast of `connection` was clicked. Called on a pool thread (the toast's `Activated` event): the work is done on the UI
/// thread, which owns the connections.
pub fn notification_clicked(connection: u32, id: u32, app_id: Option<String>) {
    NOTIFICATION_CLICKS.lock().expect("notification clicks").push((connection, id, app_id));
    let _ = unsafe { PostMessageW(Some(events_window()), WM_NOTIFICATION_CLICKED, WPARAM(0), LPARAM(0)) };
}

/// The server is asked to open the window of the clicked notification. A toast outlives its connection (it stays in the
/// action center while the client runs), so a connection that is down is made again first; the click waits for it in the
/// core (`HostConnection::open_notification`), as the Mac client's `ConnectionManager.openNotification` does (W-77).
fn open_clicked_notifications() {
    let clicks = std::mem::take(&mut *NOTIFICATION_CLICKS.lock().expect("notification clicks"));
    for (connection, id, app_id) in clicks {
        if handle_of(connection).is_none() {
            connect_server(connection);
        }
        match handle_of(connection) {
            Some(handle) => handle.call(move |c| c.open_notification(id, app_id)),
            None => dm_win::log!("notification {id} of connection {connection} was clicked, and the server cannot be reached"),
        }
    }
}

/// The driver handle of a connection, from any thread.
pub fn handle_of(connection: u32) -> Option<Handle> {
    handles().lock().expect("handles").get(&connection).cloned()
}

fn with_handle(id: u32, action: impl FnOnce(&Handle)) {
    let handle = APP.with(|slot| slot.borrow().as_ref().and_then(|app| app.servers.iter().find(|s| s.id == id).and_then(|s| s.handle.clone())));
    if let Some(handle) = handle {
        action(&handle);
    }
}

// MARK: Events

/// Runs on a driver's thread.
fn on_driver_event(connection: u32, event: DriverEvent) {
    match event {
        DriverEvent::Video(packet) => {
            let (stream_id, frame_sequence) = (packet.stream_id, packet.frame_sequence);
            if !viewer::route_video(connection, packet) {
                // No window shows this stream (any more): the server still counts on the acknowledgement.
                let handle = handles().lock().expect("handles").get(&connection).cloned();
                if let Some(handle) = handle {
                    handle.send_control(ControlMessage::FrameAck { stream_id, frame_sequence });
                }
            }
        }
        DriverEvent::Audio(packet) => crate::audio::packet(connection, &packet),
        DriverEvent::Output(Output::Notification { notification, server_name, icon }) => crate::notify::show(connection, notification, server_name, icon),
        // Taken on the driver's thread: the drop that waits for the files of a drag holds the UI thread.
        DriverEvent::Output(Output::DragOutReceived { drag_id, result }) => {
            let handle = handles().lock().expect("handles").get(&connection).cloned();
            if let Some(handle) = handle {
                crate::picture::drag_out_received(connection, &handle, drag_id, result);
            }
        }
        DriverEvent::Output(Output::PictureReceived { action, png, .. }) => {
            let handle = handles().lock().expect("handles").get(&connection).cloned();
            if let Some(handle) = handle {
                crate::picture::picture_received(connection, &handle, action, png);
            }
        }
        DriverEvent::Output(Output::PictureFailed { reason, .. }) => {
            let handle = handles().lock().expect("handles").get(&connection).cloned();
            if let Some(handle) = handle {
                crate::picture::picture_failed(connection, &handle, reason);
            }
        }
        // The sound is played from the driver's thread, in order with its packets.
        DriverEvent::Output(Output::AudioStarted(format)) => crate::audio::started(connection, format),
        DriverEvent::Output(Output::AudioEnded) => crate::audio::forget(connection),
        // Kept by a thread of its own (G-46): the UI has nothing to do for it.
        DriverEvent::Output(Output::AppIconChanged { host_key, bundle_id, png, modified_at }) => {
            history().icon_changed(&host_key, &bundle_id, png, modified_at)
        }
        other => {
            if let DriverEvent::State(state) = &other
                && !matches!(state, State::Connected)
            {
                crate::audio::forget(connection);
                crate::audio::set_clock_offset(connection, None);
                crate::picture::forget(connection);
            }
            post_to_ui(connection, other);
        }
    }
}

/// Hands an event to the UI thread, as the driver does for the events it does not deal with itself.
pub fn post_to_ui(connection: u32, event: DriverEvent) {
    EVENTS.lock().expect("events").push_back((connection, event));
    let window = EVENTS_WINDOW.load(Ordering::Relaxed);
    if window != 0 && !EVENTS_POSTED.swap(true, Ordering::SeqCst) {
        let posted = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_DRIVER_EVENTS, WPARAM(0), LPARAM(0)) };
        if posted.is_err() {
            EVENTS_POSTED.store(false, Ordering::SeqCst);
        }
    }
}

fn create_event_window() -> Option<HWND> {
    let instance = unsafe { GetModuleHandleW(None) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(event_window_proc),
        hInstance: instance.into(),
        lpszClassName: w!("DeskMeltClientEvents"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DeskMeltClientEvents"),
            w!("DeskMelt"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()
}

/// A worker wakes the UI without borrowing APP or owning an HWND's lifetime.
pub fn post_discovery_event() {
    let window = EVENTS_WINDOW.load(Ordering::Relaxed);
    if window != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_DISCOVERY_EVENTS, WPARAM(0), LPARAM(0)) };
    }
}

fn drain_discovery(window: HWND) {
    if APP.with(|slot| slot.try_borrow_mut().is_err()) || !main_window::can_update_discovery() || !add_server::can_update_peers() {
        unsafe { SetTimer(Some(window), DISCOVERY_RETRY_TIMER, 20, None) };
        return;
    }
    if let Some(snapshot) = crate::peer_discovery::poll() {
        main_window::update_discovery(snapshot.clone());
        add_server::update_peers(&snapshot);
    }
}

/// The program ends when the main window is gone (or never was) and so is every viewer.
pub fn quit_if_finished() {
    let finished = APP.with(|slot| {
        let slot = slot.borrow();
        let Some(app) = slot.as_ref() else { return false };
        let main_gone = !main_window::exists();
        main_gone && viewer::count() == 0 && (app.had_windows || app.arguments.host.is_none())
    });
    if finished {
        unsafe { PostQuitMessage(0) };
    }
}

unsafe extern "system" fn event_window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        crate::single_instance::WM_REQUESTS => {
            drain_launch_requests(window);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == LAUNCH_RETRY_TIMER => {
            let _ = unsafe { KillTimer(Some(window), LAUNCH_RETRY_TIMER) };
            drain_launch_requests(window);
            LRESULT(0)
        }
        WM_DISCOVERY_EVENTS => {
            drain_discovery(window);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == DISCOVERY_RETRY_TIMER => {
            let _ = unsafe { KillTimer(Some(window), DISCOVERY_RETRY_TIMER) };
            drain_discovery(window);
            LRESULT(0)
        }
        WM_DRIVER_EVENTS => {
            drain_events(window);
            LRESULT(0)
        }
        WM_NOTIFICATION_CLICKED => {
            open_clicked_notifications();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RETRY_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), RETRY_TIMER);
            }
            drain_events(window);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REFRESH_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), REFRESH_TIMER);
            }
            refresh_due(window);
            LRESULT(0)
        }
        WM_QUIT_FOR_UPDATE => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_VIEWER_GONE => {
            quit_if_finished();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == EXIT_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), EXIT_TIMER);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn drain_launch_requests(window: HWND) {
    // Native menu/drag operations may pump messages while APP is borrowed.
    if APP.with(|slot| slot.try_borrow_mut().is_err()) {
        unsafe { SetTimer(Some(window), LAUNCH_RETRY_TIMER, 20, None); }
        return;
    }
    while let Some(request) = crate::single_instance::next_request() {
        match request {
            crate::single_instance::Request::ShowMain => show_servers(),
            crate::single_instance::Request::Launch(key) => launch_saved_app(key),
        }
        if APP.with(|slot| slot.try_borrow_mut().is_err()) { break; }
    }
}

fn launch_text(sentence: dm_client_core::localized::Text) -> String {
    sentence.get(store::language()).to_string()
}

fn show_launch_error(message: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    unsafe { MessageBoxW(None, &windows::core::HSTRING::from(message), w!("DeskMelt"), MB_ICONERROR | MB_OK); }
}

fn prepare_list_for_app_launch() {
    if main_window::exists() { publish(); } else { show_servers(); }
}

fn launch_saved_app(key: uuid::Uuid) {
    let target = store::load_launchers().target(key).cloned();
    let Some(target) = target else {
        prepare_list_for_app_launch();
        show_launch_error(&launch_text(dm_client_core::localized::Text("This app shortcut is no longer available. Open the remote app and pin it again.")));
        return;
    };
    let result = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let app = slot.as_mut()?;
        let saved = app.saved.servers().iter().find(|server| server.id() == target.server_id).cloned()?;
        let id = app.entry_for(&saved.host, saved.port);
        app.selected = Some(id);
        app.connect_with(id, None);
        let handle = app.servers.iter().find(|server| server.id == id).and_then(|server| server.handle.clone());
        if handle.is_some() {
            history().record_app(&target.server_id, &target.bundle_id);
        }
        Some(handle)
    });
    // Keep an existing list in the background; create one only when it does not exist.
    main_window::select_server_detail();
    prepare_list_for_app_launch();
    match result {
        Some(Some(handle)) => handle.call(move |connection| {
            connection.request_launch(&target.bundle_id);
            connection.reconnect_now();
        }),
        Some(None) => {} // connect_with put the missing-code/connection error in this server's view.
        None => show_launch_error(&launch_text(dm_client_core::localized::Text("This shortcut's server is no longer saved. Add the server and pin the app again."))),
    }
}

/// Handles the queued driver events. While the app is inside one of its own calls (`App::output` → a window command whose
/// Win32 call ran a nested message loop: a window drag, a drag and drop), this message arrives inside it and the app
/// cannot be borrowed again: the events wait and are tried again shortly (the double borrow aborted the process).
fn drain_events(window: HWND) {
    // Cleared before the events are taken: one that comes after this posts the message again.
    EVENTS_POSTED.store(false, Ordering::SeqCst);
    loop {
        if APP.with(|slot| slot.try_borrow_mut().is_err()) {
            unsafe {
                SetTimer(Some(window), RETRY_TIMER, 20, None);
            }
            return;
        }
        let event = EVENTS.lock().expect("events").pop_front();
        let Some((connection, event)) = event else { return };
        handle_event(connection, event);
    }
}

fn handle_event(connection: u32, event: DriverEvent) {
    let changed = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return false };
        match event {
            DriverEvent::Output(output) => {
                let history_changed = matches!(&output, Output::WindowHistorySession(_) | Output::WindowPresented { .. } | Output::RecordServer(_));
                app.output(connection, output);
                history_changed
            }
            DriverEvent::State(state) => {
                dm_win::log!("connection {connection}: {state:?}");
                let ended = matches!(state, State::Failed(_) | State::Closed);
                if let Some(server) = app.servers.iter_mut().find(|server| server.id == connection) {
                    server.view.state = state;
                }
                if ended {
                    app.connection_ended(connection);
                }
                true
            }
            DriverEvent::Changed => match app.refresh_throttle.changed(connection, Instant::now()) {
                Refresh::Now => {
                    app.refresh_view(connection);
                    app.open_requested_window(connection);
                    true
                }
                Refresh::After(wait) => {
                    schedule_refresh(wait);
                    false
                }
                Refresh::Waiting => false,
            },
            DriverEvent::Log(line) => {
                dm_win::log!("{line}");
                false
            }
            DriverEvent::Video(_) | DriverEvent::Audio(_) => false,
        }
    });
    if changed {
        publish();
    }
}

/// Asks for the rebuild of the views that wait, after `wait`.
fn schedule_refresh(wait: std::time::Duration) {
    let milliseconds = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX).max(1);
    unsafe {
        SetTimer(Some(events_window()), REFRESH_TIMER, milliseconds, None);
    }
}

/// Rebuilds the views whose changes waited for `RefreshThrottle` (W-111). While the app is inside one of its own calls
/// (see `drain_events`) it tries again shortly.
fn refresh_due(window: HWND) {
    if APP.with(|slot| slot.try_borrow_mut().is_err()) {
        unsafe {
            SetTimer(Some(window), REFRESH_TIMER, 20, None);
        }
        return;
    }
    let changed = APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(app) = slot.as_mut() else { return false };
        let (connections, next) = app.refresh_throttle.due(Instant::now());
        for &connection in &connections {
            app.refresh_view(connection);
            app.open_requested_window(connection);
        }
        if let Some(wait) = next {
            schedule_refresh(wait);
        }
        !connections.is_empty()
    });
    if changed {
        publish();
    }
}

impl App {
    fn add_entry(&mut self, host: &str, port: u16, name: Option<String>, platform: Option<ServerPlatform>) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.servers.push(Server {
            id,
            driver: None,
            handle: None,
            clock: Arc::new(ClockShare::default()),
            view: ServerView {
                id,
                host: host.to_string(),
                port,
                name,
                platform,
                state: State::Closed,
                encoding: None,
                windows: Vec::new(),
                window_sort_order: self.settings.window_list_sort_order,
                app_sort_order: self.settings.app_list_sort_order,
                window_card_scale: self.settings.window_card_scale,
                server_instance_id: None,
                thumbnails: HashMap::new(),
                apps: Vec::new(),
                icons: HashMap::new(),
                open: BTreeSet::new(),
                launching: BTreeSet::new(),
                error: None,
                is_loading_windows: false,
                lock: None,
                can_unlock: false,
                is_saved: false,
                has_saved_code: false,
                widgets: None,
            },
        });
        id
    }

    fn entry_for(&mut self, host: &str, port: u16) -> u32 {
        match self.servers.iter().find(|server| server.view.host == host && server.view.port == port) {
            Some(server) => server.id,
            None => self.add_entry(host, port, None, None),
        }
    }

    fn context(&self, connection: u32, handle: Handle) -> Context {
        Context {
            connection,
            gpu: self.gpu.clone(),
            clock: self.servers.iter().find(|server| server.id == connection).map(|server| server.clock.clone()).unwrap_or_default(),
            handle,
            settings: self.settings.clone(),
            language: self.language,
            keyboard_is_japanese: self.keyboard_is_japanese,
        }
    }

    /// Opens the connection of a server entry (with `code`, else the saved one).
    fn connect_with(&mut self, id: u32, code: Option<String>) {
        let Some(index) = self.servers.iter().position(|server| server.id == id) else { return };
        if self.servers[index].driver.is_some() {
            return;
        }
        let (host, port) = (self.servers[index].view.host.clone(), self.servers[index].view.port);
        let code = code.or_else(|| self.saved.pairing_code(&CredentialCodes, &host, port));
        let Some(code) = code else {
            self.servers[index].view.error = Some(dm_client_core::localized::tr(self.language, "Enter the pairing code of this server (Add Server).").to_string());
            return;
        };
        let identity = ClientIdentity {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            device_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into()),
            // The setting, a key only a Japanese keyboard has (pressed in another connection's window), what "Identify Keyboard" found, or what Windows says.
            keyboard_type: Some(dm_client_core::keyboard_identification::windows_keyboard_type(
                self.settings.keyboard_layout,
                self.keyboard_is_japanese,
                dm_client_core::keys::japanese_keyboard_seen(),
                self.settings.pc_keyboard_identification(),
            )),
            accepts_video_canvas: true,
            max_video_size: None,
            draws_remote_pointer: true,
            main_display_scale: f64::from(unsafe { GetDpiForSystem() }) / 96.0,
            language: self.language,
            plays_audio: true,
            supports_hevc: self.supports_hevc,
            incoming_root: Some(crate::picture::incoming_root(id)),
            free_bytes: Some(dm_win::disk::free_bytes),
            opens_windows_from_input: true,
        };
        let mut connection = HostConnection::new(&host, port, &code, identity, self.settings.clone());
        // The icons of earlier connections, shown until the server's come (G-46).
        connection.seed_app_icons(history().load_icons(&connection.host_key()));
        // The toasts show the app's icon: a notification waits a moment for it (W-77).
        connection.wait_for_notification_icons();
        // The order the window cards are shown in (the last opened), for the order the thumbnails are asked for in.
        connection.set_window_history(history().window_history());
        // The desktop widgets chosen for this server (G-102 / W-127).
        connection.set_widget_keys(store::widget_keys(&connection.host_key()));
        match Driver::start(connection, DriverConfig::default(), move |event| on_driver_event(id, event)) {
            Ok(driver) => {
                let handle = driver.handle();
                handles().lock().expect("handles").insert(id, handle.clone());
                let server = &mut self.servers[index];
                server.view.state = State::Connecting;
                server.view.error = None;
                server.handle = Some(handle);
                server.driver = Some(driver);
            }
            Err(error) => {
                dm_win::log!("cannot start the connection to {host}:{port}: {error}");
                self.servers[index].view.error = Some(error.to_string());
            }
        }
    }

    /// The connection ended for good (closed, or given up): the thread is done.
    fn connection_ended(&mut self, id: u32) {
        handles().lock().expect("handles").remove(&id);
        WIDGET_SERVERS.with(|servers| servers.borrow_mut().remove(&id));
        self.refresh_throttle.forget(id);
        let Some(server) = self.servers.iter_mut().find(|server| server.id == id) else { return };
        server.handle = None;
        let driver = server.driver.take();
        server.view.windows.clear();
        server.view.thumbnails.clear();
        server.view.apps.clear();
        server.view.open.clear();
        if let Some(driver) = driver {
            // Joining from the UI thread while the driver may be posting events is safe: posting does not wait.
            driver.stop();
        }
        if self.cli_server == Some(id) {
            self.exit_code = 1;
            unsafe { PostQuitMessage(0) };
        }
    }

    /// A fresh copy of what the connection shows.
    fn refresh_view(&mut self, id: u32) {
        let Some(handle) = self.servers.iter().find(|server| server.id == id).and_then(|server| server.handle.clone()) else { return };
        let snapshot = handle.query(|connection| {
            let icons = connection
                .apps()
                .iter()
                .filter_map(|app| connection.app_icon(&app.bundle_id).map(|png| (app.bundle_id.clone(), png.to_vec())))
                .collect::<HashMap<_, _>>();
            let thumbnails = connection
                .windows()
                .iter()
                .filter_map(|window| connection.thumbnail(window.window_id).map(|jpeg| (window.window_id, jpeg.to_vec())))
                .collect::<HashMap<_, _>>();
            (
                connection.server_name().map(str::to_string),
                connection.server_platform(),
                connection.default_encoding().copied(),
                connection.windows().to_vec(),
                thumbnails,
                connection.apps().to_vec(),
                icons,
                connection.open_window_ids(),
                connection.launching_apps().clone(),
                connection.last_error().map(str::to_string),
                connection.is_loading_windows(),
                connection.session_state().and_then(|state| {
                    if state.is_screen_locked {
                        Some(LockKind::ScreenLocked)
                    } else if !state.is_on_console {
                        Some(LockKind::OtherUser)
                    } else {
                        None
                    }
                }),
                connection.session_state().is_some_and(|state| state.is_screen_locked) && connection.supports(dm_protocol::ServerCapability::ScreenUnlock),
            )
        });
        let Some((name, platform, encoding, windows, thumbnails, apps, icons, open, launching, error, is_loading_windows, lock, can_unlock)) = snapshot
        else {
            return;
        };
        let widgets = handle.query(|connection| {
            connection.supports_widgets().then(|| WidgetSummary {
                has_chosen: !connection.widget_keys().is_empty(),
                is_listed: connection.widget_list().is_some(),
                chosen_titles: connection.chosen_widgets().iter().map(|widget| widget.title.clone()).collect(),
            })
        }).flatten();
        if let Some(server) = self.servers.iter_mut().find(|server| server.id == id) {
            let view = &mut server.view;
            if name.is_some() {
                view.name = name;
            }
            view.platform = Some(platform);
            view.encoding = encoding;
            view.windows = windows;
            view.thumbnails = thumbnails;
            view.apps = apps;
            view.icons = icons;
            view.open = open;
            view.launching = launching;
            view.error = error;
            view.is_loading_windows = is_loading_windows;
            view.lock = lock;
            view.can_unlock = can_unlock;
            WIDGET_SERVERS.with(|servers| {
                let mut servers = servers.borrow_mut();
                if widgets.is_some() { servers.insert(id) } else { servers.remove(&id) }
            });
            view.widgets = widgets;
        }
    }

    /// Hands the history to the connections too: they ask for the thumbnails in the order the cards are shown in.
    fn share_window_history(&self) {
        for server in &self.servers {
            if let Some(handle) = &server.handle {
                let window_history = history().window_history();
                handle.call(move |connection| connection.set_window_history(window_history));
            }
        }
    }


    fn output(&mut self, connection: u32, output: Output) {
        let handle = self.servers.iter().find(|server| server.id == connection).and_then(|server| server.handle.clone());
        // Commands to the windows (closing them above all) are carried out also when the connection is gone: its end is
        // reported before the closes it causes, and `connection_ended` has taken the handle by then.
        if let Output::Window { key, command } = output {
            if let Some(viewer) = viewer::find(connection, key) {
                viewer.apply(command);
            }
            return;
        }
        let Some(handle) = handle else { return };
        match output {
            Output::OpenWindow(open) => {
                let key = open.key;
                match viewer::create(&open, &self.context(connection, handle.clone())) {
                    Ok(_) => {
                        self.had_windows = true;
                        dm_win::log!("window {key} of connection {connection} opened for stream {}{}", open.started.stream_id, open.parent.map_or(String::new(), |parent| format!(" (a dialog of window {parent})")));
                    }
                    Err(error) => {
                        dm_win::log!("cannot open a window for stream {}: {error}", open.started.stream_id);
                        handle.call(move |connection| connection.window_event(key, WindowEvent::Closed));
                    }
                }
            }
            Output::Window { .. } => {}
            Output::WindowHistorySession(instance) => {
                if let Some(server) = self.servers.iter_mut().find(|server| server.id == connection) {
                    server.view.server_instance_id = instance;
                    history().begin(&format!("{}:{}", server.view.host, server.view.port), instance);
                    self.share_window_history();
                }
            }
            Output::WindowPresented { key, window_id, process_id } => {
                // The preceding OpenWindow/Present must have succeeded. Failed native creation has no viewer.
                if viewer::find(connection, key).is_some()
                    && let Some(server) = self.servers.iter().find(|server| server.id == connection) {
                    let host_key = format!("{}:{}", server.view.host, server.view.port);
                    history().record_window(&host_key,
                        server.view.server_instance_id, window_id, process_id);
                    self.share_window_history();
                    if let Some(window) = server.view.windows.iter().find(|w| w.window_id == window_id) {
                        if let Some(bundle_id) = &window.bundle_id {
                            history().record_app(&host_key, bundle_id);
                        }
                    }
                }
            }
            Output::RecordServer(server) => {
                self.saved.record(
                    &CredentialCodes,
                    &server.host,
                    server.port,
                    &server.pairing_code,
                    &server.name,
                    server.server_id,
                    Some(server.server_platform),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                );
                if let Err(error) = self.saved.save(&store::servers_path()) {
                    dm_win::log!("cannot save the servers: {error}");
                }
                // Only posts a message: the settings window rebuilds its Servers page when it gets to it.
                crate::settings_window::refresh_servers();
            }
            Output::ClockOffset(offset) => {
                crate::audio::set_clock_offset(connection, offset);
                if let Some(server) = self.servers.iter().find(|server| server.id == connection) {
                    server.clock.set(offset);
                }
            }
            Output::Clipboard(content) => crate::clipboard::apply(connection, &content),
            Output::Connect | Output::Disconnect | Output::Send(_) | Output::SendFile(_) | Output::SetTimer { .. } | Output::CancelTimer(_) => {}
            Output::ElementTree { .. }
            | Output::ElementsFailed { .. }
            | Output::ElementActionResult { .. }
            | Output::Logs { .. }
            | Output::LogsFailed { .. } => {}
            // A window picture that could not be taken (the server's reason, or the receiving side's, W-78).
            Output::ScreenshotFailed { reason, .. } => crate::picture::show_failure(&reason),
            // Played from the driver's thread (`on_driver_event`).
            Output::AudioStarted(_) | Output::AudioEnded | Output::AppIconChanged { .. } | Output::PictureReceived { .. } | Output::PictureFailed { .. } | Output::DragOutReceived { .. } | Output::Notification { .. } | Output::NotificationOpened { .. }
            // The connection has asked for the window itself (G-100); it shows like any window that opens.
            | Output::WindowOpenedByInput { .. } => {}
        }
    }

    /// The window asked for on the command line, once the list has it.
    fn open_requested_window(&mut self, id: u32) {
        if self.opened || self.cli_server != Some(id) || (self.arguments.open_id.is_none() && self.arguments.open_match.is_none()) {
            return;
        }
        let Some(handle) = self.servers.iter().find(|server| server.id == id).and_then(|server| server.handle.clone()) else { return };
        let Some((state, windows)) = handle.query(|connection| (connection.state().clone(), connection.windows().to_vec())) else { return };
        if state != State::Connected || windows.is_empty() {
            return;
        }
        let wanted = match (&self.arguments.open_id, &self.arguments.open_match) {
            (Some(window_id), _) => windows.iter().find(|window| window.window_id == *window_id),
            (None, Some(text)) => {
                let text = text.to_lowercase();
                windows.iter().find(|window| window.app_name.to_lowercase().contains(&text) || window.title.to_lowercase().contains(&text))
            }
            (None, None) => None,
        };
        self.opened = true;
        match wanted.cloned() {
            Some(window) => {
                dm_win::log!("opening {} — {}", window.app_name, window.title);
                handle.call(move |connection| connection.open(&window));
            }
            None => {
                dm_win::log!("no window matches; the server lists {}", windows.len());
                for window in &windows {
                    dm_win::log!("  {} (id {}): {} — {}", window.window_id, window.process_id, window.app_name, window.title);
                }
                self.exit_code = 3;
                unsafe { PostQuitMessage(0) };
            }
        }
    }
}


#[cfg(test)]
mod launcher_tests {
    use super::*;

    #[test]
    fn native_launcher_queue_waits_while_app_is_borrowed() {
        let _serial = crate::single_instance::TEST_LOCK.lock().unwrap();
        // No App/GPU/network is constructed. A nested native message must leave the owned request intact.
        let window = create_event_window().unwrap();
        let key = uuid::Uuid::new_v4();
        crate::single_instance::enqueue(crate::single_instance::Request::Launch(key), window);
        APP.with(|slot| {
            let _borrow = slot.borrow_mut();
            drain_launch_requests(window);
        });
        assert_eq!(crate::single_instance::next_request(), Some(crate::single_instance::Request::Launch(key)));
        let _ = unsafe { KillTimer(Some(window), LAUNCH_RETRY_TIMER) };
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window) };
    }
}
