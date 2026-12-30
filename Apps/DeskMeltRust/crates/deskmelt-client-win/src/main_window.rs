//! The main window: the servers on the left, and on the right the selected server's windows and apps as cards, drawn by
//! hand with Direct2D and DirectWrite (a `NavigationSplitView` and a `LazyVGrid` in the Mac client's words). It follows
//! `MainView` / `ServerDetailView` of `DMClientUI`: the same sections, the brand gradient (`DMTheme`), rounded cards, and
//! the same words, states and menus (what they say is `dm_client_core::main_view`, with the Mac client's translations).
//!
//! The window knows nothing of the connections: `app` hands it copies of what the servers look like (`update`), and it
//! hands clicks back as calls of `app`. Everything is laid out while it is painted, which also records where each thing
//! is (`hits`, and `tips` for the tooltips), so that a click finds what it is on. The icons are drawn from shapes rather
//! than font glyphs, so that they are the same on every Windows.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use dm_client_core::connection::State;
use dm_client_core::main_navigation::{self as navigation, Direction};
use dm_client_core::main_view::{self, AppCommand, LockKind, MenuEntry, ServerCommand, WindowCommand};
use dm_client_core::overlay::Language;
use dm_client_core::peer_discovery::{Peer, ServerState, Snapshot};
use dm_client_core::server_color;
use dm_client_core::sidebar_layout::{self, SidebarLayout};
use dm_client_core::settings_form::Text;
use dm_protocol::{LaunchableApp, ServerPlatform, WindowInfo};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory1, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dwm::{DWM_SYSTEMBACKDROP_TYPE, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW, DWMSBT_NONE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateFontW, DC_BRUSH, DEFAULT_CHARSET, DEFAULT_PITCH,
    DeleteObject, EndPaint, FF_DONTCARE, FW_NORMAL, GetStockObject, HDC, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, ScreenToClient, SetBkColor, SetDCBrushColor, SetTextColor, UpdateWindow,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DrawTextW, SelectObject, SetBkMode, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICFormatConverter, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Controls::{
    BPBF_TOPDOWNDIB, BeginBufferedPaint, BufferedPaintInit, BufferedPaintSetAlpha, EndBufferedPaint, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, SetWindowTheme,
    TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_APPS, VK_CONTROL, VK_DOWN, VK_END, VK_F10,
    VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, EN_CHANGE, ES_AUTOHSCROLL,
    GetClientRect, GetCursorPos, GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW,
    IDC_HAND, IDC_SIZEWE, KillTimer, LoadCursorW, MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, MoveWindow, RegisterClassW, SW_HIDE, SW_MINIMIZE, SW_SHOW, SendMessageW,
    SetCursor, SetTimer, SetWindowTextW, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_STYLE, WM_CLOSE,
    WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_CAPTURECHANGED, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SETFOCUS, WM_SIZE, WM_TIMER, WNDCLASSW, WINDOW_EX_STYLE, WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_CHILD, WS_CLIPCHILDREN, WS_TABSTOP, WM_GETFONT, WM_NCDESTROY, WM_PRINTCLIENT, PRF_CLIENT, PRF_ERASEBKGND,
    WM_CHAR, WM_KEYUP, WM_LBUTTONDBLCLK, WM_PASTE, WM_CUT, WM_CLEAR, WM_UNDO, WM_SETTEXT, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

use crate::add_server;
use crate::app::{self, ServerView};

/// How far from the sidebar's edge the pointer can grab it, on each side, in DIPs.
const SIDEBAR_GRAB: f32 = 4.0;
const CARD_RADIUS: f32 = 16.0;
const HEADER_HEIGHT: f32 = 96.0;
/// A fixed row above the scrolling detail, with the search field at its trailing edge.
const SEARCH_ROW_HEIGHT: f32 = 52.0;
const ID_SEARCH: usize = 101;
/// The first row of the server list, and what is below it (the two buttons).
const ROWS_TOP: f32 = 48.0;
/// The server rows end above the Add Server button (the settings gear is at the top right now, not in the sidebar).
const ROWS_BOTTOM_MARGIN: f32 = 64.0;
const ROW_STRIDE: f32 = 48.0;
/// The Tailnet rows are one line (the Mac client's `PeerRow`).
const PEER_ROW_HEIGHT: f32 = 32.0;
const PEER_STRIDE: f32 = 36.0;
/// The window's size when it is made and the least it can be, in DIPs (the Mac client's 920 × 620 and 640 × 420).
const INITIAL_SIZE: (f32, f32) = (920.0, 620.0);
const MINIMUM_SIZE: (f32, f32) = (640.0, 420.0);

const ANIMATION_TIMER: usize = 1;
const ANIMATION_INTERVAL: u32 = 90;
const TIP_TIMER: usize = 2;
const TIP_DELAY: u32 = 500;
/// Radius of the card-size thumb, in DIPs.
const CARD_SLIDER_THUMB_RADIUS: f32 = 9.0;
const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Select(u32),
    SelectPeer(String),
    RefreshPeers,
    ConnectPeer(String),
    Connect(u32),
    Disconnect(u32),
    AddServer,
    Settings,
    Open(u32, u32),
    Launch(u32, String),
    Refresh(u32),
    SortWindows,
    SortApps,
    /// Native children participate in the same Tab order as the custom controls.
    Search,
    CardSize,
    DismissError(u32),
    Unlock(u32),
    /// Fold the sidebar into its rail, or open it again.
    ToggleSidebar,
    /// The × of an open window's card: stop viewing it here.
    StopViewing(u32, u32),
    /// The × of the search field: empty it.
    ClearSearch,
    ServerMenu(u32),
    /// Right-click menus (never a left-click target): a window card (server, window ID) and an app tile.
    WindowMenu(u32, u32),
    AppMenu(u32, String),
    /// The apps strip by a screen of tiles: -1 left, +1 right.
    ScrollApps(i32),
    /// "Choose…" of the server's desktop widgets (G-102 / W-127).
    ChooseWidgets(u32),
}

impl Action {
    fn is_context(&self) -> bool {
        matches!(self, Action::ServerMenu(_) | Action::WindowMenu(..) | Action::AppMenu(..))
    }

    fn navigation(&self) -> Option<(u16, FocusArea)> {
        Some(match self {
            Self::Select(_) => (0, FocusArea::Sidebar),
            Self::RefreshPeers => (4, FocusArea::Sidebar),
            Self::SelectPeer(_) => (5, FocusArea::Sidebar),
            Self::Settings => (10, FocusArea::Fixed),
            Self::AddServer => (20, FocusArea::Fixed),
            Self::Search => (30, FocusArea::Fixed),
            Self::Refresh(_) => (40, FocusArea::Detail),
            Self::ConnectPeer(_) => (40, FocusArea::Fixed),
            Self::Connect(_) | Self::Disconnect(_) => (50, FocusArea::Detail),
            Self::Unlock(_) => (60, FocusArea::Detail),
            Self::DismissError(_) => (70, FocusArea::Detail),
            Self::SortApps => (80, FocusArea::Detail),
            Self::Launch(..) => (90, FocusArea::Apps),
            Self::ChooseWidgets(_) => (95, FocusArea::Detail),
            Self::CardSize => (100, FocusArea::Detail),
            Self::SortWindows => (110, FocusArea::Detail),
            Self::Open(..) => (120, FocusArea::Detail),
            // Arrow navigation scrolls the apps, and the context menu exposes the card's hover-only ×.
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
enum FocusArea { Fixed, Sidebar, Detail, Apps }

#[derive(Clone)]
struct FocusItem {
    item: navigation::Item<Action>,
    area: FocusArea,
    viewport: Rect,
    clip: Option<Rect>,
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }

    fn inset(&self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }

    fn shifted(&self, dy: f32) -> Rect {
        Rect::new(self.x, self.y + dy, self.w, self.h)
    }

    fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The part of `self` that is inside `other`, if any.
    fn intersect(&self, other: Rect) -> Option<Rect> {
        let (x0, x1) = (self.x.max(other.x), (self.x + self.w).min(other.x + other.w));
        let (y0, y1) = (self.y.max(other.y), (self.y + self.h).min(other.y + other.h));
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

#[derive(Clone, Copy)]
struct Palette {
    background: D2D1_COLOR_F,
    sidebar: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    secondary: D2D1_COLOR_F,
    hover: D2D1_COLOR_F,
    brand: D2D1_COLOR_F,
    /// `DeskMeltTheme.brandLight`: the capsule of the state.
    brand_light: D2D1_COLOR_F,
    success: D2D1_COLOR_F,
    warning: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    selection: D2D1_COLOR_F,
    selection_text: D2D1_COLOR_F,
    disabled: D2D1_COLOR_F,
    button_text: D2D1_COLOR_F,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SystemColors {
    window: u32,
    text: u32,
    highlight: u32,
    highlight_text: u32,
    disabled: u32,
}

impl SystemColors {
    fn current() -> Self {
        use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_GRAYTEXT};
        unsafe { Self { window: GetSysColor(COLOR_WINDOW), text: GetSysColor(COLOR_WINDOWTEXT),
            highlight: GetSysColor(COLOR_HIGHLIGHT), highlight_text: GetSysColor(COLOR_HIGHLIGHTTEXT), disabled: GetSysColor(COLOR_GRAYTEXT) } }
    }
}

fn system_color(rgb: u32) -> D2D1_COLOR_F {
    color((rgb & 255) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, ((rgb >> 16) & 255) as f32 / 255.0, 1.0)
}

fn appearance_palette(dark: bool, contrast: Option<SystemColors>) -> Palette {
    let Some(c) = contrast else { return palette(dark) };
    let (background, text, highlight, highlight_text, disabled) =
        (system_color(c.window), system_color(c.text), system_color(c.highlight), system_color(c.highlight_text), system_color(c.disabled));
    Palette { background, sidebar: background, card: background, border: text, text, secondary: text, hover: background,
        brand: highlight, brand_light: background, success: text, warning: text, danger: text,
        selection: highlight, selection_text: highlight_text, disabled, button_text: highlight_text }
}

const fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    color(c.r, c.g, c.b, a)
}

const WHITE: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 1.0);
/// `DeskMeltTheme.brandGradient`: `#7799dd` to `#5674b9`, the same in the dark.
const GRADIENT_START: D2D1_COLOR_F = color(0.467, 0.600, 0.867, 1.0);
const GRADIENT_END: D2D1_COLOR_F = color(0.337, 0.455, 0.725, 1.0);

/// `DMTheme`: the brand `#5674B9` (`#6A8ECF` in the dark), success `#36B37E`, warning, danger `#DE350B`.
fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            background: color(0.11, 0.11, 0.12, 1.0),
            sidebar: color(0.15, 0.15, 0.17, 1.0),
            card: color(0.18, 0.18, 0.2, 1.0),
            border: color(1.0, 1.0, 1.0, 0.1),
            text: color(1.0, 1.0, 1.0, 1.0),
            secondary: color(0.67, 0.68, 0.72, 1.0),
            hover: color(1.0, 1.0, 1.0, 0.07),
            brand: color(0.416, 0.557, 0.812, 1.0),
            brand_light: color(0.337, 0.455, 0.725, 0.22),
            success: color(0.21, 0.70, 0.49, 1.0),
            warning: color(1.0, 0.69, 0.125, 1.0),
            danger: color(0.87, 0.21, 0.04, 1.0),
            selection: color(0.416, 0.557, 0.812, 0.18),
            selection_text: color(1.0, 1.0, 1.0, 1.0),
            disabled: color(0.67, 0.68, 0.72, 1.0),
            button_text: WHITE,
        }
    } else {
        Palette {
            background: color(0.965, 0.968, 0.975, 1.0),
            sidebar: color(0.925, 0.935, 0.955, 1.0),
            card: color(1.0, 1.0, 1.0, 1.0),
            border: color(0.92, 0.925, 0.94, 1.0),
            text: color(0.09, 0.17, 0.30, 1.0),
            secondary: color(0.42, 0.46, 0.53, 1.0),
            hover: color(0.0, 0.0, 0.0, 0.05),
            brand: color(0.337, 0.455, 0.725, 1.0),
            brand_light: color(0.933, 0.949, 0.980, 1.0),
            success: color(0.21, 0.70, 0.49, 1.0),
            warning: color(0.90, 0.557, 0.0, 1.0),
            danger: color(0.87, 0.21, 0.04, 1.0),
            selection: color(0.337, 0.455, 0.725, 0.18),
            selection_text: color(0.09, 0.17, 0.30, 1.0),
            disabled: color(0.42, 0.46, 0.53, 1.0),
            button_text: WHITE,
        }
    }
}

/// `ServerColor`'s six colours (`DMTheme.serverColors`).
fn server_colour(index: usize, dark: bool) -> D2D1_COLOR_F {
    let (r, g, b) = server_color::rgb(index, dark);
    color(r, g, b, 1.0)
}

struct Cached {
    hash: u64,
    bitmap: ID2D1Bitmap,
}

struct Ui {
    hwnd: HWND,
    search: HWND,
    search_font: HFONT,
    search_bounds: Option<(i32, i32, i32, i32)>,
    search_text: String,
    card_slider_rect: Option<Rect>,
    /// The left button is held on the card-size slider (the window has the mouse captured).
    is_dragging_card_slider: bool,
    /// The left button is held on the sidebar's edge (the window has the mouse captured).
    is_dragging_sidebar: bool,
    language: Language,
    dark: bool,
    contrast: Option<SystemColors>,
    mica: bool,
    appearance_initialized: bool,
    appearance_pending: bool,
    scale: f32,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    wic: IWICImagingFactory,
    target: Option<ID2D1HwndRenderTarget>,
    formats: Formats,
    views: Vec<ServerView>,
    selected: Option<u32>,
    selected_peer: Option<String>,
    discovery: Snapshot,
    /// `ClientSettings.windowBorder == .server`: the servers' colours are shown in the header.
    shows_server_colour: bool,
    scroll: f32,
    content_height: f32,
    /// The server list's scroll, and how far it can go (found while painting).
    sidebar_scroll: f32,
    sidebar_max: f32,
    hits: Vec<(Rect, Action)>,
    navigation: Vec<FocusItem>,
    navigation_needs_paint: bool,
    focus_action: Option<Action>,
    shows_keyboard_focus: bool,
    has_keyboard_focus: bool,
    /// The tooltips: where each is, and what it says.
    tips: Vec<(Rect, String)>,
    hover: Option<usize>,
    /// Where the pointer is in the window (DIPs), while it is over it.
    pointer: Option<(f32, f32)>,
    is_tracking_pointer: bool,
    bitmaps: HashMap<(u32, u32, bool), Cached>,
    /// The apps strip: how far it is scrolled, how far it can be, and where it is (found while painting).
    apps_scroll: f32,
    apps_max: f32,
    apps_strip: Option<Rect>,
    apps_server: Option<u32>,
    /// The tooltip window, what it should say after the delay, and whether it is up.
    tip_window: HWND,
    tip_candidate: Option<String>,
    is_tip_shown: bool,
    is_animating: bool,
}

struct Formats {
    title: IDWriteTextFormat,
    heading: IDWriteTextFormat,
    heading_centered: IDWriteTextFormat,
    body: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_bold: IDWriteTextFormat,
    small_centered: IDWriteTextFormat,
    arrow: IDWriteTextFormat,
    centered: IDWriteTextFormat,
    badge: IDWriteTextFormat,
    wrap: IDWriteTextFormat,
    wrap_centered: IDWriteTextFormat,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// The sidebar's layout, kept apart from `UI` so that the painting (which holds `UI`) can read it.
    static SIDEBAR: Cell<SidebarLayout> = const { Cell::new(SidebarLayout { width: sidebar_layout::DEFAULT_WIDTH, is_folded: false }) };
}

/// The sidebar's width in DIPs at this moment.
fn sidebar_width() -> f32 {
    SIDEBAR.with(|cell| cell.get().effective())
}

fn sidebar_state_path() -> std::path::PathBuf {
    crate::store::roaming().join("ui-state.txt")
}

fn load_sidebar_layout() {
    let layout = std::fs::read_to_string(sidebar_state_path()).map_or(SidebarLayout::default(), |text| SidebarLayout::decode(&text));
    SIDEBAR.with(|cell| cell.set(layout));
}

fn save_sidebar_layout() {
    let path = sidebar_state_path();
    if let Some(folder) = path.parent() { let _ = std::fs::create_dir_all(folder); }
    if let Err(error) = std::fs::write(&path, SIDEBAR.with(|cell| cell.get()).encode()) {
        dm_win::log!("cannot save the sidebar's width: {error}");
    }
}

pub fn exists() -> bool {
    UI.with(|ui| ui.borrow().is_some())
}

/// The main window, as the owner of a dialog (the tutorial, W-101).
pub fn hwnd() -> Option<HWND> {
    UI.with(|slot| slot.borrow().as_ref().map(|ui| ui.hwnd))
}

pub fn show() {
    let hwnd = UI.with(|slot| slot.borrow().as_ref().map(|ui| ui.hwnd));
    if let Some(hwnd) = hwnd { unsafe {
        let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_RESTORE);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
    } }
}

/// `text` in the window's language.
fn say(language: Language, text: Text) -> &'static str {
    main_view::pick(language, text)
}

pub fn update(views: Vec<ServerView>, selected: Option<u32>, shows_server_colour: bool) {
    UI.with(|slot| {
        if let Some(ui) = slot.borrow_mut().as_mut() {
            if ui.focus_action.as_ref().is_some_and(|target| !preserves_catalog_focus(&ui.views, &views, target)) {
                ui.focus_action = None;
            }
            ui.views = views;
            if ui.selected != selected { ui.selected_peer = None; }
            ui.selected = selected;
            ui.shows_server_colour = shows_server_colour;
            if ui.apps_server != ui.selected {
                ui.apps_server = ui.selected;
                ui.apps_scroll = 0.0;
            }
            unsafe {
                let _ = InvalidateRect(Some(ui.hwnd), None, false);
            }
        }
    });
    update_title();
    if lists_server_content() {
        crate::onboarding::offer_server_hint();
    }
}

/// The main window shows a connected server (not a discovered peer) that lists windows or apps: what the server screen's
/// hint explains is there to try (G-80).
pub fn lists_server_content() -> bool {
    UI.with(|slot| {
        let Ok(slot) = slot.try_borrow() else { return false };
        let Some(ui) = slot.as_ref() else { return false };
        ui.selected_peer.is_none()
            && ui.selected.and_then(|id| ui.views.iter().find(|view| view.id == id))
                .is_some_and(|view| view.is_connected() && (!view.windows.is_empty() || !view.apps.is_empty()))
    })
}

fn update_title() {
    let data = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let title = if let Some(host) = ui.selected_peer.as_deref() {
            ui.discovery.peers.iter().find(|peer| peer.host == host).map_or(host, |peer| &peer.name).to_string()
        } else {
            ui.selected.and_then(|id| ui.views.iter().find(|view| view.id == id)).map_or("DeskMelt", |view| view.display_name()).to_string()
        };
        Some((ui.hwnd, HSTRING::from(title)))
    });
    if let Some((window, title)) = data { let _ = unsafe { SetWindowTextW(window, PCWSTR(title.as_ptr())) }; }
}

pub fn update_discovery(snapshot: Snapshot) {
    UI.with(|slot| {
        if let Some(ui) = slot.borrow_mut().as_mut() {
            ui.discovery = snapshot;
            let _ = unsafe { InvalidateRect(Some(ui.hwnd), None, false) };
        }
    });
    update_title();
}

pub(crate) fn can_update_discovery() -> bool { UI.with(|slot| slot.try_borrow_mut().is_ok()) }

/// Explicit server actions leave peer details; unrelated catalog/thumbnail updates keep the user's peer selection.
pub fn select_server_detail() {
    UI.with(|slot| {
        if let Some(ui) = slot.borrow_mut().as_mut() {
            ui.selected_peer = None;
            ui.scroll = 0.0;
            let _ = unsafe { InvalidateRect(Some(ui.hwnd), None, false) };
        }
    });
}

/// A recycled HWND or a restarted server must not inherit the old card's keyboard activation target.
fn preserves_catalog_focus(old: &[ServerView], new: &[ServerView], target: &Action) -> bool {
    match target {
        Action::Open(server, id) => {
            let identity = |views: &[ServerView]| views.iter().find(|view| view.id == *server).and_then(|view| {
                view.windows.iter().find(|window| window.window_id == *id).map(|window| (view.server_instance_id, window.process_id))
            });
            let before = identity(old);
            before.is_some() && before == identity(new)
        }
        Action::Launch(server, bundle_id) => {
            let identity = |views: &[ServerView]| views.iter().find(|view| view.id == *server)
                .filter(|view| view.apps.iter().any(|app| app.bundle_id == *bundle_id)).map(|view| view.server_instance_id);
            let before = identity(old);
            before.is_some() && before == identity(new)
        }
        _ => true,
    }
}

pub fn create(language: Language, dark: bool) {
    if let Err(error) = try_create(language, dark, true) {
        dm_win::log!("cannot make the main window: {error}");
    } else {
        update_discovery(crate::peer_discovery::snapshot());
        crate::peer_discovery::refresh_if_needed();
    }
}

fn format(write: &IDWriteFactory, name: PCWSTR, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT, size: f32, locale: PCWSTR) -> Result<IDWriteTextFormat> {
    let format = unsafe { write.CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, locale)? };
    unsafe {
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        let sign = write.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(&trimming, &sign)?;
    }
    Ok(format)
}

fn try_create(language: Language, dark: bool, is_visible: bool) -> Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: w!("DeskMeltMain"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    load_sidebar_layout();
    let system_scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("DeskMeltMain"),
            w!("DeskMelt"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            (INITIAL_SIZE.0 * system_scale).round() as i32,
            (INITIAL_SIZE.1 * system_scale).round() as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    crate::app_icon::set_window_icons(hwnd);
    let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let ui_font = w!("Segoe UI");
    // The text's language picks the font for the Japanese characters, so it follows the UI's.
    let locale = match language {
        Language::English => w!("en-us"),
        Language::Japanese => w!("ja-jp"),
    };
    let normal = DWRITE_FONT_WEIGHT_NORMAL;
    let semi_bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
    let formats = Formats {
        title: format(&write, ui_font, semi_bold, 22.0, locale)?,
        heading: format(&write, ui_font, semi_bold, 15.0, locale)?,
        heading_centered: format(&write, ui_font, semi_bold, 15.0, locale)?,
        body: format(&write, ui_font, normal, 13.0, locale)?,
        bold: format(&write, ui_font, semi_bold, 13.0, locale)?,
        small: format(&write, ui_font, normal, 11.0, locale)?,
        small_bold: format(&write, ui_font, semi_bold, 11.0, locale)?,
        small_centered: format(&write, ui_font, normal, 11.0, locale)?,
        arrow: format(&write, ui_font, normal, 24.0, locale)?,
        centered: format(&write, ui_font, semi_bold, 13.0, locale)?,
        badge: format(&write, ui_font, semi_bold, 11.0, locale)?,
        wrap: format(&write, ui_font, normal, 13.0, locale)?,
        wrap_centered: format(&write, ui_font, normal, 13.0, locale)?,
    };
    unsafe {
        formats.heading_centered.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        formats.small_centered.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        formats.arrow.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        formats.arrow.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        formats.centered.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        formats.centered.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        formats.badge.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        formats.badge.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        formats.small_bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        formats.wrap.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        formats.wrap_centered.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        formats.wrap_centered.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    }
    let tip_window = make_tip_window(hwnd, instance.into());
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    init_common_controls();
    let (search, search_font) = make_search_field(hwnd, instance.into(), language, dark, scale)?;
    UI.with(|slot| {
        *slot.borrow_mut() = Some(Ui {
            hwnd,
            search,
            search_font,
            search_bounds: None,
            search_text: String::new(),
            card_slider_rect: None,
            is_dragging_card_slider: false,
            is_dragging_sidebar: false,
            language,
            dark,
            contrast: None,
            mica: false,
            appearance_initialized: false,
            appearance_pending: false,
            scale,
            factory,
            write,
            wic,
            target: None,
            formats,
            views: Vec::new(),
            selected: None,
            selected_peer: None,
            discovery: Snapshot::default(),
            shows_server_colour: false,
            scroll: 0.0,
            content_height: 0.0,
            sidebar_scroll: 0.0,
            sidebar_max: 0.0,
            hits: Vec::new(),
            navigation: Vec::new(),
            navigation_needs_paint: true,
            focus_action: None,
            shows_keyboard_focus: false,
            has_keyboard_focus: false,
            tips: Vec::new(),
            hover: None,
            pointer: None,
            is_tracking_pointer: false,
            bitmaps: HashMap::new(),
            apps_scroll: 0.0,
            apps_max: 0.0,
            apps_strip: None,
            apps_server: None,
            tip_window,
            tip_candidate: None,
            is_tip_shown: false,
            is_animating: false,
        })
    });
    apply_appearance(dark, dm_win::theme::high_contrast().then(SystemColors::current));
    if is_visible { unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    } }
    Ok(())
}

const WM_REFRESH_APPEARANCE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 30;

fn invalidate_layout(ui: &mut Ui) {
    ui.hits.clear();
    ui.navigation.clear();
    ui.navigation_needs_paint = true;
    ui.tips.clear();
    ui.hover = None;
    ui.pointer = None;
    ui.apps_strip = None;
    ui.card_slider_rect = None;
    ui.search_bounds = None;
}

/// Only opt into transparent drawing after both public DWM calls succeed; unsupported systems stay opaque.
fn set_backdrop(window: HWND, high_contrast: bool) -> bool {
    use windows::Win32::UI::Controls::MARGINS;
    unsafe {
        if !high_contrast
            && DwmSetWindowAttribute(window, DWMWA_SYSTEMBACKDROP_TYPE, (&DWMSBT_MAINWINDOW as *const DWM_SYSTEMBACKDROP_TYPE).cast(), size_of_val(&DWMSBT_MAINWINDOW) as u32).is_ok()
            && DwmExtendFrameIntoClientArea(window, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 }).is_ok()
        { return true; }
        let _ = DwmSetWindowAttribute(window, DWMWA_SYSTEMBACKDROP_TYPE, (&DWMSBT_NONE as *const DWM_SYSTEMBACKDROP_TYPE).cast(), size_of_val(&DWMSBT_NONE) as u32);
        let _ = DwmExtendFrameIntoClientArea(window, &MARGINS::default());
    }
    false
}

fn apply_appearance(dark: bool, contrast: Option<SystemColors>) {
    hide_tip();
    let data = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut()?;
        let themes_changed = !ui.appearance_initialized || ui.dark != dark || ui.contrast.is_some() != contrast.is_some();
        ui.dark = dark;
        ui.contrast = contrast;
        ui.appearance_initialized = true;
        ui.target = None;
        ui.bitmaps.clear();
        invalidate_layout(ui);
        Some((ui.hwnd, ui.search, ui.tip_window, themes_changed))
    });
    let Some((window, search, tip, themes_changed)) = data else { return };
    // DWM and native controls may send synchronous messages; UI and APP are not borrowed here.
    dm_win::theme::set_dark_title_bar(window, dark && contrast.is_none());
    let mica = set_backdrop(window, contrast.is_some());
    UI.with(|slot| { if let Some(ui) = slot.borrow_mut().as_mut() { ui.mica = mica; } });
    if themes_changed {
        let theme = if contrast.is_some() { PCWSTR::null() } else if dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
        if !tip.is_invalid() { unsafe { let _ = SetWindowTheme(tip, theme, PCWSTR::null()); } }
        // The search EDIT sits in the pill the window draws, borderless: it has no theme and takes the colours of
        // `WM_CTLCOLOREDIT`.
        if !search.is_invalid() { unsafe { let _ = SetWindowTheme(search, w!(""), w!("")); } }
    }
    update_search_field();
    unsafe { let _ = InvalidateRect(Some(window), None, true); }
}

fn queue_appearance(window: HWND) {
    let post = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(ui) = slot.as_mut() else { return false };
        if ui.appearance_pending { return false; }
        ui.appearance_pending = true;
        true
    });
    if post && unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(window), WM_REFRESH_APPEARANCE, WPARAM(0), LPARAM(0)) }.is_err() {
        UI.with(|slot| { if let Some(ui) = slot.borrow_mut().as_mut() { ui.appearance_pending = false; } });
    }
}

fn apply_dpi(window: HWND, dpi: u32, suggested: Option<RECT>) {
    if dpi == 0 { return; }
    hide_tip();
    let scale = dpi as f32 / 96.0;
    let new_font = make_search_font(scale);
    let data = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut().filter(|ui| ui.hwnd == window)?;
        ui.scale = scale;
        ui.bitmaps.clear();
        invalidate_layout(ui);
        let old_font = if new_font.is_invalid() { None } else { Some(std::mem::replace(&mut ui.search_font, new_font)) };
        Some((ui.search, old_font, ui.target.clone()))
    });
    let Some((search, old_font, target)) = data else {
        if !new_font.is_invalid() { unsafe { let _ = DeleteObject(new_font.into()); } }
        return;
    };
    if let Some(target) = target { unsafe { target.SetDpi(dpi as f32, dpi as f32); } }
    if let Some(old_font) = old_font {
        unsafe {
            SendMessageW(search, WM_SETFONT, Some(WPARAM(new_font.0 as usize)), Some(LPARAM(1)));
            let _ = DeleteObject(old_font.into());
        }
    } else { dm_win::log!("cannot update the search font for {dpi} DPI"); }
    if let Some(rect) = suggested {
        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(window, None, rect.left, rect.top,
            rect.right - rect.left, rect.bottom - rect.top,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE); }
    }
    update_search_field();
    unsafe { let _ = InvalidateRect(Some(window), None, true); }
}

// MARK: Painting

struct Painter<'a> {
    target: &'a ID2D1HwndRenderTarget,
    formats: &'a Formats,
    write: &'a IDWriteFactory,
    factory: &'a ID2D1Factory1,
    palette: Palette,
    dark: bool,
    high_contrast: bool,
    language: Language,
    wic: &'a IWICImagingFactory,
    bitmaps: &'a mut HashMap<(u32, u32, bool), Cached>,
    hits: &'a mut Vec<(Rect, Action)>,
    navigation: &'a mut Vec<FocusItem>,
    tips: &'a mut Vec<(Rect, String)>,
    hover: Option<usize>,
    pointer: Option<(f32, f32)>,
    /// What the detail pane shows is clipped to this; clicks outside it are not taken.
    viewport: Rect,
    /// While set, hit regions and tooltips are cut to it (the apps strip, the server list).
    clip: Option<Rect>,
    apps_scroll: f32,
    apps_max: f32,
    apps_strip: Option<Rect>,
    sidebar_max: f32,
    /// Whether something that moves was drawn: the window then repaints on a timer.
    is_animating: bool,
    /// The time the painting is for, for what moves.
    tick: u64,
    card_slider_rect: Option<Rect>,
}

fn hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 14_695_981_039_346_656_037;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash ^ bytes.len() as u64
}

fn decode(wic: &IWICImagingFactory, bytes: &[u8]) -> Result<IWICFormatConverter> {
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        Ok(converter)
    }
}

impl Painter<'_> {
    fn brush(&self, color: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
        let color = if self.high_contrast { with_alpha(color, 1.0) } else { color };
        unsafe { self.target.CreateSolidColorBrush(&color, None) }.ok()
    }

    /// `#7799dd → #5674b9` over `rect`, from its top left to its bottom right.
    fn gradient(&self, rect: Rect, opacity: f32) -> Option<ID2D1LinearGradientBrush> {
        let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: GRADIENT_START }, D2D1_GRADIENT_STOP { position: 1.0, color: GRADIENT_END }];
        let collection = unsafe { self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok()?;
        let properties = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: windows_numerics::Vector2::new(rect.x, rect.y),
            endPoint: windows_numerics::Vector2::new(rect.x + rect.w, rect.y + rect.h),
        };
        let brush = unsafe { self.target.CreateLinearGradientBrush(&properties, None, &collection) }.ok()?;
        unsafe { brush.SetOpacity(opacity) };
        Some(brush)
    }

    fn fill(&self, rect: Rect, radius: f32, color: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(color) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
        }
    }

    fn fill_gradient(&self, rect: Rect, radius: f32, opacity: f32) {
        if self.high_contrast {
            self.fill(rect, radius, self.palette.brand);
            return;
        }
        if let Some(brush) = self.gradient(rect, opacity) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
        }
    }

    fn outline(&self, rect: Rect, radius: f32, color: D2D1_COLOR_F, width: f32) {
        if let Some(brush) = self.brush(color) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            unsafe { self.target.DrawRoundedRectangle(&rounded, &brush, width, None) };
        }
    }

    fn line(&self, from: (f32, f32), to: (f32, f32), color: D2D1_COLOR_F, width: f32) {
        if let Some(brush) = self.brush(color) {
            unsafe { self.target.DrawLine(windows_numerics::Vector2::new(from.0, from.1), windows_numerics::Vector2::new(to.0, to.1), &brush, width, None) };
        }
    }

    fn dot(&self, x: f32, y: f32, radius: f32, color: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(color) {
            unsafe { self.target.FillEllipse(&D2D1_ELLIPSE { point: windows_numerics::Vector2::new(x, y), radiusX: radius, radiusY: radius }, &brush) };
        }
    }

    fn text(&self, text: &str, rect: Rect, format: &IDWriteTextFormat, color: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(color) {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe { self.target.DrawText(&wide, format, &rect.d2d(), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
        }
    }

    /// How wide `text` is in `format`, in DIPs.
    fn measure(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = (unsafe { self.write.CreateTextLayout(&wide, format, 10_000.0, 100.0) }) else { return 0.0 };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => metrics.width,
            Err(_) => 0.0,
        }
    }

    /// How tall `text` is when `format` wraps it at `width`, in DIPs.
    fn measure_wrapped(&self, text: &str, format: &IDWriteTextFormat, width: f32) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = (unsafe { self.write.CreateTextLayout(&wide, format, width.max(1.0), 10_000.0) }) else { return 0.0 };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => metrics.height,
            Err(_) => 0.0,
        }
    }

    /// The part of `rect` that is in view: inside the detail pane's height and the clip, if there is one.
    fn visible(&self, rect: Rect) -> Option<Rect> {
        let rect = match self.clip {
            Some(clip) => rect.intersect(clip)?,
            None => rect,
        };
        rect.intersect(Rect::new(rect.x, self.viewport.y, rect.w, self.viewport.h))
    }

    /// A hit region, if any of it is in view.
    fn hit(&mut self, rect: Rect, action: Action) -> bool {
        self.focusable(rect, &action);
        let Some(rect) = self.visible(rect) else { return false };
        self.hits.push((rect, action));
        self.hover.is_some_and(|index| self.hits.len() == index + 1)
    }

    /// Keyboard targets keep their full rectangle even when no pointer hit is visible.
    fn focusable(&mut self, rect: Rect, action: &Action) {
        let Some((group, area)) = action.navigation() else { return };
        self.navigation.push(FocusItem {
            item: navigation::Item { target: action.clone(), group,
                bounds: navigation::Bounds { x: rect.x, y: rect.y, width: rect.w, height: rect.h } },
            area, viewport: self.viewport, clip: self.clip,
        });
    }

    /// A tooltip for `rect`. The last one registered is the topmost.
    fn tip(&mut self, rect: Rect, text: String) {
        if let Some(rect) = self.visible(rect) {
            self.tips.push((rect, text));
        }
    }

    /// Whether the pointer is over `rect` (what is drawn over it does not matter: a card is lifted while its × is hovered).
    fn over(&self, rect: Rect) -> bool {
        match (self.pointer, self.visible(rect)) {
            (Some((x, y)), Some(rect)) => rect.contains(x, y),
            _ => false,
        }
    }

    fn begin_clip(&mut self, rect: Rect) {
        unsafe { self.target.PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.clip = Some(rect);
    }

    fn end_clip(&mut self) {
        unsafe { self.target.PopAxisAlignedClip() };
        self.clip = None;
    }

    fn bitmap(&mut self, key: (u32, u32, bool), bytes: &[u8]) -> Option<ID2D1Bitmap> {
        let wanted = hash(bytes);
        if let Some(cached) = self.bitmaps.get(&key)
            && cached.hash == wanted
        {
            return Some(cached.bitmap.clone());
        }
        let converter = decode(self.wic, bytes).ok()?;
        let bitmap = unsafe { self.target.CreateBitmapFromWicBitmap(&converter, None) }.ok()?;
        self.bitmaps.insert(key, Cached { hash: wanted, bitmap: bitmap.clone() });
        Some(bitmap)
    }

    /// The picture, fitted inside `target` and centred.
    fn picture(&self, bitmap: &ID2D1Bitmap, target: Rect) {
        let size = unsafe { bitmap.GetSize() };
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        let factor = (target.w / size.width).min(target.h / size.height);
        let (w, h) = (size.width * factor, size.height * factor);
        let dest = Rect::new(target.x + (target.w - w) / 2.0, target.y + (target.h - h) / 2.0, w, h);
        unsafe { self.target.DrawBitmap(bitmap, Some(&dest.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    /// A button in the brand gradient (`.buttonStyle(.brand)`); dimmed and without a click while it is `enabled == false`.
    fn button(&mut self, rect: Rect, label: &str, action: Action, is_enabled: bool) {
        if self.high_contrast {
            if is_enabled { self.hit(rect, action); }
            self.fill(rect, 8.0, if is_enabled { self.palette.brand } else { self.palette.card });
            self.outline(rect, 8.0, if is_enabled { self.palette.brand } else { self.palette.disabled }, 1.0);
            self.text(label, rect, &self.formats.centered, if is_enabled { self.palette.button_text } else { self.palette.disabled });
            return;
        }
        if !is_enabled {
            self.fill_gradient(rect, 8.0, 0.45);
            self.text(label, rect, &self.formats.centered, with_alpha(WHITE, 0.7));
            return;
        }
        let hovered = self.hit(rect, action);
        self.fill_gradient(rect, 8.0, 1.0);
        if hovered {
            self.fill(rect, 8.0, with_alpha(WHITE, 0.14));
        }
        self.text(label, rect, &self.formats.centered, WHITE);
    }

    /// A button with a border (the default style: Refresh and Disconnect).
    fn button_bordered(&mut self, rect: Rect, label: &str, action: Action, is_enabled: bool) {
        let text = if is_enabled { self.palette.text } else if self.high_contrast { self.palette.disabled } else { with_alpha(self.palette.text, 0.4) };
        if is_enabled {
            let hovered = self.hit(rect, action);
            self.fill(rect, 8.0, if hovered { self.palette.hover } else { self.palette.card });
        } else {
            self.fill(rect, 8.0, self.palette.card);
        }
        self.outline(rect, 8.0, self.palette.border, 1.0);
        self.text(label, rect, &self.formats.centered, text);
    }

    /// The card-size slider: a rounded track centred on the row (like the sort button beside it) and a round thumb.
    /// The transparent native trackbar over `rect` handles the input; its thumb length is `CARD_SLIDER_THUMB_RADIUS * 2`.
    fn card_slider(&self, rect: Rect, scale: f64) {
        let radius = CARD_SLIDER_THUMB_RADIUS;
        if rect.w <= radius * 2.0 { return; }
        let centre_y = rect.y + rect.h / 2.0;
        let fraction = card_slider_fraction(scale);
        let thumb_x = rect.x + radius + (rect.w - radius * 2.0) * fraction;
        let track = Rect::new(rect.x, centre_y - 2.0, rect.w, 4.0);
        let empty = if self.high_contrast { self.palette.disabled } else { with_alpha(self.palette.secondary, 0.35) };
        self.fill(track, 2.0, empty);
        let filled = Rect::new(rect.x, centre_y - 2.0, (thumb_x - rect.x).max(0.0), 4.0);
        self.fill(filled, 2.0, self.palette.brand);
        if self.high_contrast {
            self.dot(thumb_x, centre_y, radius, self.palette.text);
        } else {
            self.dot(thumb_x, centre_y + 1.0, radius, color(0.0, 0.0, 0.0, 0.25));
            self.dot(thumb_x, centre_y, radius, WHITE);
        }
    }

    fn button_small(&mut self, rect: Rect, label: &str, action: Action) {
        let hovered = self.hit(rect, action);
        if hovered {
            self.fill(rect, 6.0, self.palette.hover);
        }
        self.text(label, rect, &self.formats.centered, self.palette.secondary);
    }

    fn arrow(&mut self, rect: Rect, label: &str, action: Action) {
        let hovered = self.hit(rect, action);
        if hovered {
            self.fill(rect, 6.0, self.palette.hover);
        }
        self.text(label, rect, &self.formats.arrow, self.palette.text);
    }

    // The icons, drawn from shapes in `rect` (a square, or nearly) in `color`.

    /// A display on a stand (`desktopcomputer`, `display`).
    fn glyph_monitor(&self, rect: Rect, color: D2D1_COLOR_F) {
        let stroke = (rect.w * 0.07).max(1.2);
        let screen = Rect::new(rect.x + rect.w * 0.08, rect.y + rect.h * 0.12, rect.w * 0.84, rect.h * 0.56);
        self.outline(screen, rect.w * 0.07, color, stroke);
        let (cx, _) = rect.center();
        self.fill(Rect::new(cx - rect.w * 0.05, screen.y + screen.h, rect.w * 0.10, rect.h * 0.13), 0.0, color);
        self.fill(Rect::new(cx - rect.w * 0.22, screen.y + screen.h + rect.h * 0.11, rect.w * 0.44, stroke), stroke / 2.0, color);
    }

    /// A window with its title bar (`macwindow`); with `minimized` a minus in it (`minus.rectangle`).
    fn glyph_window(&self, rect: Rect, color: D2D1_COLOR_F, is_minimized: bool) {
        let stroke = (rect.w * 0.07).max(1.2);
        let frame = Rect::new(rect.x + rect.w * 0.06, rect.y + rect.h * 0.14, rect.w * 0.88, rect.h * 0.72);
        self.outline(frame, rect.w * 0.09, color, stroke);
        if is_minimized {
            let (cx, cy) = frame.center();
            self.fill(Rect::new(cx - rect.w * 0.16, cy - stroke / 2.0, rect.w * 0.32, stroke), stroke / 2.0, color);
        } else {
            self.fill(Rect::new(frame.x, frame.y + frame.h * 0.26, frame.w, stroke), 0.0, color);
        }
    }

    /// Two rectangles, one behind the other (`rectangle.on.rectangle`: a server whose system is not known).
    fn glyph_stack(&self, rect: Rect, color: D2D1_COLOR_F) {
        let stroke = (rect.w * 0.08).max(1.2);
        let size = (rect.w * 0.6, rect.h * 0.46);
        self.outline(Rect::new(rect.x + rect.w * 0.08, rect.y + rect.h * 0.1, size.0, size.1), rect.w * 0.08, color, stroke);
        self.outline(Rect::new(rect.x + rect.w * 0.32, rect.y + rect.h * 0.4, size.0, size.1), rect.w * 0.08, color, stroke);
    }

    /// The Windows logo: four squares (`square.grid.2x2.fill`).
    fn glyph_squares(&self, rect: Rect, color: D2D1_COLOR_F) {
        let gap = rect.w * 0.07;
        let side = (rect.w - gap) / 2.0;
        for (column, row) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            self.fill(Rect::new(rect.x + column * (side + gap), rect.y + row * (side + gap), side, side), rect.w * 0.06, color);
        }
    }

    /// The search field's surround (`.searchable`): the native EDIT sits inside it, borderless, between a magnifying glass
    /// and, once something is typed, a × that empties it.
    fn search_pill(&mut self, pill: Rect, has_text: bool, has_focus: bool) {
        self.fill(pill, 8.0, self.palette.card);
        self.outline(pill, 8.0, if has_focus { self.palette.brand } else { self.palette.border }, if has_focus { 1.5 } else { 1.0 });
        self.glyph_magnifier(Rect::new(pill.x + 8.0, pill.y + 7.0, 14.0, 14.0), self.palette.secondary);
        if has_text {
            let clear = Rect::new(pill.x + pill.w - 26.0, pill.y + 2.0, 24.0, 24.0);
            let hovered = self.hit(clear, Action::ClearSearch);
            let (cx, cy) = clear.center();
            self.dot(cx, cy, 7.0, if hovered { with_alpha(self.palette.secondary, 0.9) } else { with_alpha(self.palette.secondary, 0.6) });
            let ink = if self.high_contrast { self.palette.card } else { self.palette.background };
            self.line((cx - 2.6, cy - 2.6), (cx + 2.6, cy + 2.6), ink, 1.4);
            self.line((cx + 2.6, cy - 2.6), (cx - 2.6, cy + 2.6), ink, 1.4);
            self.tip(clear, say(self.language, main_view::CLEAR_SEARCH).to_string());
        }
    }

    /// A magnifying glass (`magnifyingglass`).
    fn glyph_magnifier(&self, rect: Rect, color: D2D1_COLOR_F) {
        let stroke = (rect.w * 0.12).max(1.3);
        self.outline(Rect::new(rect.x + rect.w * 0.04, rect.y + rect.h * 0.04, rect.w * 0.62, rect.h * 0.62), rect.w * 0.31, color, stroke);
        self.line((rect.x + rect.w * 0.58, rect.y + rect.h * 0.58), (rect.x + rect.w * 0.94, rect.y + rect.h * 0.94), color, stroke);
    }

    /// The button that folds the sidebar or opens it again (`sidebar.left`): a frame with a column at its left.
    fn sidebar_toggle(&mut self, rect: Rect, is_folded: bool) {
        let hovered = self.hit(rect, Action::ToggleSidebar);
        if hovered {
            self.fill(rect, 6.0, self.palette.hover);
        }
        let glyph = Rect::new(rect.x + 6.0, rect.y + 8.0, rect.w - 12.0, rect.h - 16.0);
        self.outline(glyph, 3.0, self.palette.secondary, 1.5);
        self.fill(Rect::new(glyph.x + glyph.w * 0.34, glyph.y + 1.0, 1.5, glyph.h - 2.0), 0.0, self.palette.secondary);
        let text = if is_folded { main_view::SHOW_SIDEBAR } else { main_view::HIDE_SIDEBAR };
        self.tip(rect, say(self.language, text).to_string());
    }

    /// The settings gear (`gearshape`) at the top right of the main window.
    fn settings_gear(&mut self, rect: Rect) {
        let hovered = self.hit(rect, Action::Settings);
        if hovered {
            self.fill(rect, 6.0, self.palette.hover);
        }
        self.glyph_gear(Rect::new(rect.x + 5.0, rect.y + 5.0, rect.w - 10.0, rect.h - 10.0), self.palette.secondary);
        self.tip(rect, say(self.language, main_view::SETTINGS).to_string());
    }

    /// A gear (`gearshape`): a ring with eight teeth.
    fn glyph_gear(&self, rect: Rect, color: D2D1_COLOR_F) {
        let (cx, cy) = rect.center();
        let radius = rect.w / 2.0;
        for tooth in 0..8 {
            let angle = tooth as f32 * std::f32::consts::FRAC_PI_4;
            let (sin, cos) = angle.sin_cos();
            self.line((cx + cos * radius * 0.62, cy + sin * radius * 0.62), (cx + cos * radius, cy + sin * radius), color, radius * 0.36);
        }
        let ring = radius * 0.7;
        self.outline(Rect::new(cx - ring, cy - ring, ring * 2.0, ring * 2.0), ring, color, radius * 0.26);
    }

    /// A triangle with an exclamation mark (`exclamationmark.triangle.fill`).
    fn glyph_warning(&self, rect: Rect, color: D2D1_COLOR_F) {
        let Some(brush) = self.brush(color) else { return };
        let Ok(geometry) = (unsafe { self.factory.CreatePathGeometry() }) else { return };
        let Ok(sink) = (unsafe { geometry.Open() }) else { return };
        let point = |x: f32, y: f32| windows_numerics::Vector2::new(rect.x + rect.w * x, rect.y + rect.h * y);
        unsafe {
            sink.BeginFigure(point(0.5, 0.06), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(point(0.97, 0.9));
            sink.AddLine(point(0.03, 0.9));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.target.FillGeometry(&geometry, &brush, None);
        }
        // The mark is cut out of the triangle in the card's colour.
        let ink = if self.high_contrast { self.palette.card } else { self.palette.background };
        self.fill(Rect::new(rect.x + rect.w * 0.46, rect.y + rect.h * 0.34, rect.w * 0.08, rect.h * 0.30), rect.w * 0.04, ink);
        self.dot(rect.x + rect.w * 0.5, rect.y + rect.h * 0.76, rect.w * 0.05, ink);
    }

    /// The Apple logo (`apple.logo`): a body with a bite taken out of its right side, and a leaf.
    fn glyph_apple(&self, rect: Rect, color: D2D1_COLOR_F) {
        let Some(brush) = self.brush(color) else { return };
        let Ok(geometry) = (unsafe { self.factory.CreatePathGeometry() }) else { return };
        let Ok(sink) = (unsafe { geometry.Open() }) else { return };
        let point = |x: f32, y: f32| windows_numerics::Vector2::new(rect.x + rect.w * x, rect.y + rect.h * y);
        let curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| D2D1_BEZIER_SEGMENT {
            point1: point(a.0, a.1), point2: point(b.0, b.1), point3: point(c.0, c.1) };
        unsafe {
            // The body, from the notch at the top, clockwise.
            sink.BeginFigure(point(0.50, 0.30), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&curve((0.58, 0.24), (0.72, 0.22), (0.84, 0.30)));
            sink.AddBezier(&curve((0.70, 0.38), (0.72, 0.58), (0.88, 0.64)));
            sink.AddBezier(&curve((0.84, 0.80), (0.72, 0.96), (0.62, 0.96)));
            sink.AddBezier(&curve((0.56, 0.96), (0.54, 0.92), (0.50, 0.92)));
            sink.AddBezier(&curve((0.46, 0.92), (0.44, 0.96), (0.38, 0.96)));
            sink.AddBezier(&curve((0.26, 0.96), (0.10, 0.76), (0.10, 0.58)));
            sink.AddBezier(&curve((0.10, 0.40), (0.24, 0.26), (0.38, 0.26)));
            sink.AddBezier(&curve((0.43, 0.26), (0.47, 0.30), (0.50, 0.30)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            // The leaf, above the notch.
            sink.BeginFigure(point(0.52, 0.20), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&curve((0.52, 0.10), (0.58, 0.02), (0.68, 0.0)));
            sink.AddBezier(&curve((0.68, 0.10), (0.62, 0.19), (0.52, 0.20)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.target.FillGeometry(&geometry, &brush, None);
        }
    }

    /// A padlock (`lock.fill`).
    fn glyph_lock(&self, rect: Rect, color: D2D1_COLOR_F) {
        let stroke = (rect.w * 0.12).max(1.4);
        self.outline(Rect::new(rect.x + rect.w * 0.26, rect.y + rect.h * 0.06, rect.w * 0.48, rect.h * 0.6), rect.w * 0.24, color, stroke);
        self.fill(Rect::new(rect.x + rect.w * 0.12, rect.y + rect.h * 0.42, rect.w * 0.76, rect.h * 0.52), rect.w * 0.1, color);
    }

    /// Two people (`person.2.fill`: another user is on the display).
    fn glyph_people(&self, rect: Rect, color: D2D1_COLOR_F) {
        for (x, scale) in [(0.34, 1.0), (0.68, 0.8)] {
            let cx = rect.x + rect.w * x;
            self.dot(cx, rect.y + rect.h * (0.3 - (1.0 - scale) * 0.05), rect.w * 0.16 * scale, color);
            self.fill(Rect::new(cx - rect.w * 0.2 * scale, rect.y + rect.h * 0.52, rect.w * 0.4 * scale, rect.h * 0.34 * scale), rect.w * 0.12, color);
        }
    }

    /// The server's icon (`ServerIcon`): the brand gradient in a rounded square with its system's symbol in white.
    fn server_icon(&self, rect: Rect, platform: Option<ServerPlatform>) {
        self.fill_gradient(rect, rect.w * 0.2237, 1.0);
        let glyph = rect.inset(rect.w * 0.27);
        let ink = self.palette.button_text;
        match platform {
            Some(ServerPlatform::Windows) => self.glyph_squares(glyph, ink),
            Some(ServerPlatform::MacOs) => self.glyph_apple(glyph.inset(-rect.w * 0.03), ink),
            None => self.glyph_stack(glyph.inset(-rect.w * 0.02), ink),
        }
    }

    /// A ring of dots that turns (a `ProgressView`). Whatever calls this keeps the window repainting.
    fn spinner(&mut self, cx: f32, cy: f32, radius: f32, color: D2D1_COLOR_F) {
        self.is_animating = true;
        let head = (self.tick / u64::from(ANIMATION_INTERVAL) % 8) as usize;
        for index in 0..8usize {
            let angle = index as f32 * std::f32::consts::TAU / 8.0;
            let age = (head + 8 - index) % 8;
            if self.high_contrast && age > 1 { continue; }
            self.dot(cx + radius * angle.sin(), cy - radius * angle.cos(), radius * 0.2, with_alpha(color, 1.0 - age as f32 * 0.11));
        }
    }
}

fn state_colour(p: &Painter, state: &State) -> D2D1_COLOR_F {
    match state {
        State::Connected => p.palette.success,
        State::Connecting | State::Reconnecting { .. } => p.palette.warning,
        State::Failed(_) => p.palette.danger,
        State::Closed => p.palette.secondary,
    }
}

fn paint_sidebar(p: &mut Painter, views: &[ServerView], selected: Option<u32>, discovery: &Snapshot, selected_peer: Option<&str>, height: f32, scroll: f32) {
    let language = p.language;
    let layout = SIDEBAR.with(|cell| cell.get());
    let side = layout.effective();
    p.fill(Rect::new(0.0, 0.0, side, height), 0.0, p.palette.sidebar);
    if layout.is_folded {
        // Only the button that opens the sidebar again.
        p.sidebar_max = 0.0;
        p.sidebar_toggle(Rect::new((side - 28.0) / 2.0, 12.0, 28.0, 28.0), true);
        return;
    }
    p.text(say(language, main_view::SERVERS), Rect::new(20.0, 18.0, (side - 72.0).max(0.0), 22.0), &p.formats.heading, p.palette.secondary);
    p.sidebar_toggle(Rect::new(side - 40.0, 12.0, 28.0, 28.0), false);
    // The rows scroll between the heading and the buttons.
    let area = Rect::new(0.0, ROWS_TOP, side, (height - ROWS_BOTTOM_MARGIN - ROWS_TOP).max(0.0));
    let saved: Vec<_> = views.iter().filter(|view| view.is_saved).map(|view| view.host.as_str()).collect();
    let peers = discovery.sidebar(&saved);
    let message_height = if discovery.message.is_some() { 84.0 } else { 0.0 };
    p.sidebar_max = (views.len() as f32 * ROW_STRIDE + 48.0 + peers.len() as f32 * PEER_STRIDE + message_height - area.h).max(0.0);
    let scroll = scroll.clamp(0.0, p.sidebar_max);
    p.begin_clip(area);
    for (index, view) in views.iter().enumerate() {
        let row = Rect::new(8.0, ROWS_TOP + index as f32 * ROW_STRIDE - scroll, side - 16.0, 44.0);
        let hovered = p.hit(row, Action::Select(view.id));
        // A right click on the row offers the server's menu; the left click is the `Select` above.
        p.hit(row, Action::ServerMenu(view.id));
        let selected = selected == Some(view.id);
        if selected {
            p.fill(row, 8.0, p.palette.selection);
        } else if hovered {
            p.fill(row, 8.0, p.palette.hover);
            if p.high_contrast { p.outline(row, 8.0, p.palette.text, 1.0); }
        }
        let ink = if selected { p.palette.selection_text } else { p.palette.text };
        let secondary = if selected && p.high_contrast { ink } else { p.palette.secondary };
        p.server_icon(Rect::new(row.x + 8.0, row.y + 8.0, 28.0, 28.0), view.platform);
        p.text(view.display_name(), Rect::new(row.x + 44.0, row.y + 4.0, row.w - 44.0 - 24.0, 20.0), &p.formats.bold, ink);
        p.text(&format!("{}:{}", view.host, view.port), Rect::new(row.x + 44.0, row.y + 23.0, row.w - 44.0 - 24.0, 16.0), &p.formats.small, secondary);
        // The state: a dot, or a padlock while the screen of the server is locked.
        if view.is_connected() && view.lock == Some(LockKind::ScreenLocked) {
            p.glyph_lock(Rect::new(row.x + row.w - 22.0, row.y + 15.0, 12.0, 14.0), if p.high_contrast { ink } else { p.palette.warning });
        } else {
            p.dot(row.x + row.w - 16.0, row.y + 22.0, 4.0, if p.high_contrast { ink } else { state_colour(p, &view.state) });
        }
    }
    let tailnet_y = ROWS_TOP + views.len() as f32 * ROW_STRIDE + 12.0 - scroll;
    p.text(say(language, main_view::TAILNET), Rect::new(20.0, tailnet_y, 160.0, 24.0), &p.formats.heading, p.palette.secondary);
    let refresh = Rect::new(side - 48.0, tailnet_y - 3.0, 28.0, 28.0);
    if discovery.is_refreshing {
        p.spinner(refresh.x + 14.0, refresh.y + 14.0, 6.0, p.palette.secondary);
    } else {
        p.button_bordered(refresh, "↻", Action::RefreshPeers, true);
    }
    p.tip(refresh, say(language, main_view::LOOK_FOR_PEERS).to_string());
    for (index, peer) in peers.iter().enumerate() {
        // The Mac client's `PeerRow`: one line, a plain display symbol, the name and a dot; the address is in the tooltip.
        let row = Rect::new(8.0, tailnet_y + 32.0 + index as f32 * PEER_STRIDE, side - 16.0, PEER_ROW_HEIGHT);
        let hovered = p.hit(row, Action::SelectPeer(peer.host.clone()));
        let selected = selected_peer == Some(peer.host.as_str());
        if selected {
            p.fill(row, 8.0, p.palette.selection);
        } else if hovered {
            p.fill(row, 8.0, p.palette.hover);
            if p.high_contrast { p.outline(row, 8.0, p.palette.text, 1.0); }
        }
        let ink = if selected { p.palette.selection_text } else { p.palette.text };
        let secondary = if selected && p.high_contrast { ink } else { p.palette.secondary };
        p.glyph_monitor(Rect::new(row.x + 8.0, row.y + 6.0, 20.0, 20.0), secondary);
        p.text(&peer.name, Rect::new(row.x + 36.0, row.y + 6.0, row.w - 36.0 - 28.0, 20.0), &p.formats.body, ink);
        let tint = match peer.state { ServerState::Available => p.palette.success, ServerState::Checking => p.palette.warning,
            ServerState::Unavailable | ServerState::Offline => with_alpha(p.palette.secondary, 0.5) };
        p.dot(row.x + row.w - 16.0, row.y + PEER_ROW_HEIGHT / 2.0, 3.5, if p.high_contrast { ink } else { tint });
        p.tip(row, main_view::peer_tooltip(language, peer));
    }
    if let Some(message) = discovery.message {
        p.text(say(language, main_view::discovery_message(message)),
            Rect::new(20.0, tailnet_y + 36.0 + peers.len() as f32 * PEER_STRIDE, side - 40.0, 80.0),
            &p.formats.wrap, p.palette.secondary);
    }
    p.end_clip();
    p.button(Rect::new(16.0, height - 56.0, side - 32.0, 36.0), &format!("+  {}", say(language, main_view::ADD_SERVER)), Action::AddServer, true);
}

fn paint_peer_detail(p: &mut Painter, peer: Option<&Peer>, host: &str, width: f32) {
    let side = sidebar_width();
    let area = Rect::new(side + 24.0, 0.0, width - side - 48.0, p.viewport.h);
    let (cx, cy) = area.center();
    let top = (cy - 130.0).max(24.0);
    p.glyph_monitor(Rect::new(cx - 22.0, top, 44.0, 44.0), p.palette.secondary);
    p.text(peer.map_or(host, |peer| &peer.name), Rect::new(area.x, top + 60.0, area.w, 28.0), &p.formats.heading_centered, p.palette.text);
    p.text(host, Rect::new(area.x, top + 94.0, area.w, 20.0), &p.formats.small_centered, p.palette.secondary);
    let available = peer.is_some_and(|peer| peer.state == ServerState::Available);
    let text = if available { main_view::PEER_AVAILABLE_HINT } else { main_view::PEER_UNAVAILABLE_HINT };
    p.text(say(p.language, text), Rect::new(area.x, top + 126.0, area.w, 66.0), &p.formats.wrap_centered, p.palette.secondary);
    p.button(Rect::new(cx - 60.0, top + 206.0, 120.0, 36.0), say(p.language, main_view::CONNECT_ELLIPSIS), Action::ConnectPeer(host.into()), available);
}

/// What is shown when no server is selected: a placeholder (`ContentUnavailableView`).
fn paint_nothing_selected(p: &mut Painter, width: f32) {
    let language = p.language;
    let side = sidebar_width();
    let area = Rect::new(side, 0.0, width - side, p.viewport.h);
    let (cx, cy) = area.center();
    p.glyph_stack(Rect::new(cx - 28.0, cy - 118.0, 56.0, 56.0), p.palette.secondary);
    p.text(say(language, main_view::NO_SERVER_SELECTED), Rect::new(area.x, cy - 50.0, area.w, 26.0), &p.formats.heading_centered, p.palette.text);
    let text_width = (area.w - 48.0).min(420.0);
    p.text(say(language, main_view::NO_SERVER_HINT), Rect::new(cx - text_width / 2.0, cy - 20.0, text_width, 40.0), &p.formats.wrap_centered, p.palette.secondary);
    p.button(Rect::new(cx - 80.0, cy + 34.0, 160.0, 36.0), say(language, main_view::ADD_SERVER_ELLIPSIS), Action::AddServer, true);
}

/// The header card: the server's icon and name, its state, its address and, while connected, its video; at the right
/// Refresh and Disconnect, or Connect.
fn paint_header(p: &mut Painter, view: &ServerView, shows_server_colour: bool, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let header = Rect::new(left, y, width, HEADER_HEIGHT);
    p.fill(header, CARD_RADIUS, p.palette.card);
    p.outline(header, CARD_RADIUS, p.palette.border, 1.0);
    p.server_icon(Rect::new(header.x + 20.0, header.y + 20.0, 56.0, 56.0), view.platform);

    // The buttons, from the right.
    let right = header.x + header.w - 20.0;
    let is_live = main_view::is_live(&view.state);
    let buttons_width = if is_live { 208.0 } else { 100.0 };
    if is_live {
        p.button_bordered(Rect::new(right - 208.0, header.y + 30.0, 100.0, 36.0), say(language, main_view::REFRESH), Action::Refresh(view.id), view.is_connected());
        p.button_bordered(Rect::new(right - 100.0, header.y + 30.0, 100.0, 36.0), say(language, main_view::DISCONNECT), Action::Disconnect(view.id), true);
    } else {
        let connect = Rect::new(right - 100.0, header.y + 30.0, 100.0, 36.0);
        p.button(connect, say(language, main_view::CONNECT), Action::Connect(view.id), view.has_saved_code);
        p.tip(connect, say(language, main_view::CONNECT_TIP).to_string());
    }

    // The name, the server's colour before it when the windows are bordered in it, and the state after it.
    let text_left = header.x + 92.0;
    let pill_text = say(language, main_view::pill(&view.state, view.lock));
    let is_locked = view.is_connected() && view.lock == Some(LockKind::ScreenLocked);
    let pill_width = 24.0 + p.measure(pill_text, &p.formats.small_bold) + 10.0;
    let mut x = text_left;
    if shows_server_colour {
        let colour = if p.high_contrast { p.palette.text } else { server_colour(server_color::index(&format!("{}:{}", view.host, view.port)), p.dark) };
        p.dot(x + 5.0, header.y + 31.0, 5.0, colour);
        x += 16.0;
    }
    let name_room = (header.x + header.w - 20.0 - buttons_width - 16.0 - x - pill_width - 10.0).max(60.0);
    let name_width = p.measure(view.display_name(), &p.formats.title).min(name_room);
    p.text(view.display_name(), Rect::new(x, header.y + 14.0, name_width + 2.0, 32.0), &p.formats.title, p.palette.text);
    let pill = Rect::new(x + name_width + 10.0, header.y + 21.0, pill_width, 20.0);
    p.fill(pill, 10.0, p.palette.brand_light);
    if is_locked {
        p.glyph_lock(Rect::new(pill.x + 6.0, pill.y + 3.0, 10.0, 13.0), p.palette.warning);
    } else {
        p.dot(pill.x + 11.0, pill.y + 10.0, 3.5, state_colour(p, &view.state));
    }
    p.text(pill_text, Rect::new(pill.x + 20.0, pill.y, pill.w - 20.0, pill.h), &p.formats.small_bold, p.palette.text);

    p.text(&format!("{}:{}", view.host, view.port), Rect::new(text_left, header.y + 48.0, header.w - 92.0 - buttons_width - 40.0, 18.0), &p.formats.body, p.palette.secondary);
    if view.is_connected()
        && let Some(encoding) = &view.encoding
    {
        p.text(&main_view::encoding_line(encoding, language), Rect::new(text_left, header.y + 68.0, header.w - 92.0 - buttons_width - 40.0, 18.0), &p.formats.body, p.palette.secondary);
    }
    y + HEADER_HEIGHT + 20.0
}

/// The banner of a locked screen or an inactive session (`LockBanner`): a card with a warning edge on top.
fn paint_lock(p: &mut Painter, view: &ServerView, lock: LockKind, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let (headline, detail) = main_view::lock_text(lock, view.platform, view.can_unlock, language);
    let card = Rect::new(left, y, width, 84.0);
    p.fill(card, CARD_RADIUS, p.palette.warning);
    p.fill(Rect::new(card.x, card.y + 3.0, card.w, card.h - 3.0), CARD_RADIUS, p.palette.card);
    p.outline(card, CARD_RADIUS, p.palette.border, 1.0);
    let icon = Rect::new(card.x + 22.0, card.y + 29.0, 26.0, 28.0);
    match lock {
        LockKind::ScreenLocked => p.glyph_lock(icon, p.palette.warning),
        LockKind::OtherUser => p.glyph_people(icon, p.palette.warning),
    }
    let can_unlock = lock == LockKind::ScreenLocked && view.can_unlock;
    let text_width = card.w - 64.0 - 20.0 - if can_unlock { 140.0 } else { 0.0 };
    p.text(&headline, Rect::new(card.x + 64.0, card.y + 14.0, text_width, 22.0), &p.formats.heading, p.palette.text);
    p.text(&detail, Rect::new(card.x + 64.0, card.y + 38.0, text_width, 40.0), &p.formats.wrap, p.palette.secondary);
    if can_unlock {
        p.button(Rect::new(card.x + card.w - 20.0 - 120.0, card.y + 24.0, 120.0, 36.0), say(language, main_view::UNLOCK_BUTTON), Action::Unlock(view.id), true);
    }
    y + card.h + 20.0
}

/// The error of the connection, with a button that dismisses it: a warning symbol, then the text wrapped over as many
/// lines as it needs (`Label(error, systemImage: "exclamationmark.triangle.fill")`).
fn paint_error(p: &mut Painter, view: &ServerView, error: &str, left: f32, y: f32, width: f32) -> f32 {
    let has_dismiss = view.error.is_some();
    let text_left = 12.0 + 20.0;
    let room = (width - text_left - if has_dismiss { 52.0 } else { 12.0 }).max(40.0);
    let text_height = p.measure_wrapped(error, &p.formats.wrap, room).max(20.0);
    let line = Rect::new(left, y, width, text_height + 10.0);
    p.fill(line, 8.0, if p.high_contrast { p.palette.card } else { with_alpha(p.palette.danger, 0.12) });
    if p.high_contrast { p.outline(line, 8.0, p.palette.border, 1.0); }
    p.glyph_warning(Rect::new(line.x + 12.0, line.y + 5.0, 16.0, 16.0), p.palette.danger);
    p.text(error, Rect::new(line.x + text_left, line.y + 5.0, room, text_height), &p.formats.wrap, p.palette.danger);
    if has_dismiss {
        let dismiss = Rect::new(line.x + line.w - 44.0, line.y + 2.0, 40.0, 24.0);
        p.button_small(dismiss, "×", Action::DismissError(view.id));
        p.tip(dismiss, say(p.language, main_view::DISMISS).to_string());
    }
    y + line.h + 16.0
}

/// The server's desktop widgets (the Mac's and iPad's `ServerDetailView.widgets`): the heading, what is chosen, "Choose…".
fn paint_widgets(p: &mut Painter, id: u32, widgets: &app::WidgetSummary, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let heading = say(language, main_view::WIDGETS);
    let heading_width = p.measure(heading, &p.formats.heading) + 4.0;
    p.text(heading, Rect::new(left, y + 7.0, heading_width, 22.0), &p.formats.heading, p.palette.text);
    let label = say(language, main_view::WIDGETS_CHOOSE);
    let button_width = (p.measure(label, &p.formats.centered) + 32.0).min(width);
    p.button_bordered(Rect::new(left + width - button_width, y, button_width, 36.0), label, Action::ChooseWidgets(id), true);
    let summary = if !widgets.has_chosen {
        say(language, main_view::WIDGETS_NONE_CHOSEN).to_string()
    } else if widgets.chosen_titles.is_empty() && widgets.is_listed {
        say(language, main_view::WIDGETS_NOT_ON_SERVER).to_string()
    } else if widgets.chosen_titles.is_empty() {
        say(language, main_view::WIDGETS_NOT_LISTED).to_string()
    } else {
        widgets.chosen_titles.join(", ")
    };
    let summary_left = left + heading_width + 12.0;
    let summary_width = (width - button_width - 12.0 - (summary_left - left)).max(0.0);
    p.text(&summary, Rect::new(summary_left, y + 9.0, summary_width, 20.0), &p.formats.body, p.palette.secondary);
    y + 48.0
}

fn paint_apps(p: &mut Painter, view: &ServerView, apps: &[&LaunchableApp], left: f32, mut y: f32, width: f32) -> f32 {
    let language = p.language;
    p.text(say(language, main_view::APPS), Rect::new(left, y, 200.0, 22.0), &p.formats.heading, p.palette.text);
    y += 28.0;
    let (tile_width, tile_height, gap) = (80.0, 96.0, 12.0);
    let total = apps.len() as f32 * (tile_width + gap) - gap;
    // The tiles lift above their row, so the strip has room above and below them.
    let strip = Rect::new(left, y, width, tile_height + 12.0);
    let max = (total - strip.w).max(0.0);
    let offset = p.apps_scroll.clamp(0.0, max);
    p.apps_max = max;
    p.apps_strip = Some(strip);
    let label = format!("{} ▾", say(language, view.app_sort_order.title()));
    let button_width = (p.measure(&label, &p.formats.centered) + 24.0).min(width);
    let sort_x = if max > 0.0 { left + width - 64.0 - 8.0 - button_width } else { left + width - button_width };
    p.button_bordered(Rect::new(sort_x, y - 30.0, button_width, 28.0), &label, Action::SortApps, true);
    if max > 0.0 {
        p.arrow(Rect::new(left + width - 64.0, y - 30.0, 28.0, 28.0), "‹", Action::ScrollApps(-1));
        p.arrow(Rect::new(left + width - 32.0, y - 30.0, 28.0, 28.0), "›", Action::ScrollApps(1));
    }
    p.begin_clip(strip);
    for (index, app) in apps.iter().enumerate() {
        let base = Rect::new(left - offset + index as f32 * (tile_width + gap), y + 6.0, tile_width, tile_height);
        let is_launching = view.launching.contains(&app.bundle_id);
        // A tile that is launching cannot be clicked again; its menu stays.
        if !is_launching {
            p.hit(base, Action::Launch(view.id, app.bundle_id.clone()));
        }
        p.hit(base, Action::AppMenu(view.id, app.bundle_id.clone()));
        if base.x + base.w < strip.x || base.x > strip.x + strip.w {
            continue;
        }
        p.tip(base, main_view::launch_tip(language, &app.name));
        let tile = if p.over(base) { base.shifted(-4.0) } else { base };
        let icon = Rect::new(tile.x + 16.0, tile.y + 4.0, 48.0, 48.0);
        let bitmap = view.icons.get(&app.bundle_id).and_then(|png| p.bitmap((view.id, hash(app.bundle_id.as_bytes()) as u32, true), png));
        match bitmap {
            Some(bitmap) => p.picture(&bitmap, icon),
            None => p.outline(icon.inset(6.0), 10.0, with_alpha(p.palette.secondary, 0.6), 1.5),
        }
        if is_launching {
            let (cx, cy) = icon.center();
            p.spinner(cx, cy, 9.0, p.palette.secondary);
        }
        p.text(&app.name, Rect::new(tile.x + 2.0, tile.y + 56.0, tile.w - 4.0, 16.0), &p.formats.small_centered, p.palette.text);
        if app.is_running {
            p.dot(tile.x + tile.w / 2.0, tile.y + 82.0, 2.0, p.palette.secondary);
        }
    }
    p.end_clip();
    y + strip.h + 8.0
}

/// While the server's list of windows has not come: a spinner and what is being waited for. An empty list that has
/// not come is not "no windows".
fn paint_loading_windows(p: &mut Painter, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let cx = left + width / 2.0;
    p.spinner(cx, y + 44.0, 11.0, p.palette.secondary);
    p.text(say(language, main_view::LOADING_WINDOWS), Rect::new(left, y + 68.0, width, 26.0), &p.formats.centered, p.palette.secondary);
    y + 120.0
}

/// The empty state of the windows: an icon, what is missing and what to do (`ContentUnavailableView`).
fn paint_no_windows(p: &mut Painter, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let cx = left + width / 2.0;
    p.glyph_window(Rect::new(cx - 22.0, y + 20.0, 44.0, 44.0), with_alpha(p.palette.secondary, 0.7), false);
    p.text(say(language, main_view::NO_WINDOWS), Rect::new(left, y + 74.0, width, 26.0), &p.formats.heading_centered, p.palette.text);
    let text_width = width.min(420.0);
    p.text(say(language, main_view::NO_WINDOWS_HINT), Rect::new(cx - text_width / 2.0, y + 104.0, text_width, 40.0), &p.formats.wrap_centered, p.palette.secondary);
    y + 160.0
}

fn paint_no_search_results(p: &mut Painter, query: &str, left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let cx = left + width / 2.0;
    // A magnifying glass, in the same place as the empty catalog's window symbol.
    p.outline(Rect::new(cx - 19.0, y + 23.0, 30.0, 30.0), 15.0, with_alpha(p.palette.secondary, 0.7), 2.5);
    p.line((cx + 7.0, y + 49.0), (cx + 21.0, y + 63.0), p.palette.secondary, 2.5);
    p.text(&main_view::no_search_results(language, query), Rect::new(left, y + 74.0, width, 26.0), &p.formats.heading_centered, p.palette.text);
    let text_width = width.min(420.0);
    p.text(say(language, main_view::NO_SEARCH_RESULTS_HINT), Rect::new(cx - text_width / 2.0, y + 104.0, text_width, 40.0), &p.formats.wrap_centered, p.palette.secondary);
    y + 160.0
}

fn paint_window_cards(p: &mut Painter, view: &ServerView, windows: &[&WindowInfo], left: f32, y: f32, width: f32) -> f32 {
    let language = p.language;
    let (columns, card_width) = main_view::card_columns(width, view.window_card_scale);
    let thumb_width = card_width - 20.0;
    let thumb_height = thumb_width * 10.0 / 16.0;
    let card_height = thumb_height + 70.0;
    for (index, window) in windows.iter().enumerate() {
        let (column, row) = (index % columns, index / columns);
        let base = Rect::new(left + column as f32 * (card_width + main_view::CARD_GAP), y + row as f32 * (card_height + 20.0), card_width, card_height);
        p.hit(base, Action::Open(view.id, window.window_id));
        p.hit(base, Action::WindowMenu(view.id, window.window_id));
        p.tip(base, main_view::window_tip(&window.app_name, &window.title));
        let is_over = p.over(base);
        let card = if is_over { base.shifted(-4.0) } else { base };
        let is_open = view.open.contains(&window.window_id);
        let is_minimized = window.is_minimized == Some(true);
        let is_display = window.display_id.is_some();
        p.fill(card, CARD_RADIUS, p.palette.card);
        if is_open {
            p.outline(card, CARD_RADIUS, with_alpha(p.palette.brand, 0.6), 1.5);
        } else {
            p.outline(card, CARD_RADIUS, p.palette.border, 1.0);
        }
        // The thumbnail in its frame, inset as on the Mac, or a symbol of what it is.
        let frame = Rect::new(card.x + 10.0, card.y + 10.0, thumb_width, thumb_height);
        p.fill(frame, 12.0, p.palette.hover);
        let bitmap = view.thumbnails.get(&window.window_id).and_then(|jpeg| p.bitmap((view.id, window.window_id, false), jpeg));
        match bitmap {
            Some(bitmap) => p.picture(&bitmap, frame.inset(8.0)),
            None => {
                let (cx, cy) = frame.center();
                let symbol = Rect::new(cx - 20.0, cy - 20.0, 40.0, 40.0);
                let tint = with_alpha(p.palette.secondary, 0.55);
                if is_display {
                    p.glyph_monitor(symbol, tint);
                } else {
                    p.glyph_window(symbol, tint, is_minimized);
                }
            }
        }
        // The badges at the top right: Minimized, then Open.
        let mut right = frame.x + frame.w - 8.0;
        if is_open {
            let text = say(language, main_view::OPEN_BADGE);
            let badge = Rect::new(right - (p.measure(text, &p.formats.badge) + 14.0), frame.y + 8.0, p.measure(text, &p.formats.badge) + 14.0, 18.0);
            p.fill_gradient(badge, 9.0, 1.0);
            p.text(text, badge, &p.formats.badge, p.palette.button_text);
            right = badge.x - 4.0;
        }
        if is_minimized {
            let text = say(language, main_view::MINIMIZED);
            let badge_width = (p.measure(text, &p.formats.badge) + 14.0).min(frame.w - 16.0);
            // Small cards put the second badge below Open instead of spilling into the previous card.
            let wraps = is_open && right - badge_width < frame.x + 8.0;
            let badge_right = if wraps { frame.x + frame.w - 8.0 } else { right };
            let badge = Rect::new(badge_right - badge_width, frame.y + if wraps { 30.0 } else { 8.0 }, badge_width, 18.0);
            p.fill(badge, 9.0, with_alpha(p.palette.card, 0.88));
            p.outline(badge, 9.0, p.palette.border, 1.0);
            p.text(text, badge, &p.formats.badge, p.palette.secondary);
        }
        p.text(&window.app_name, Rect::new(card.x + 14.0, card.y + 10.0 + thumb_height + 10.0, card_width - 28.0, 20.0), &p.formats.bold, p.palette.text);
        p.text(&window.title, Rect::new(card.x + 14.0, card.y + 10.0 + thumb_height + 30.0, card_width - 28.0, 18.0), &p.formats.small, p.palette.secondary);
        // The × that stops viewing a window that is open here, over the card's top left while the pointer is on it. It is
        // registered after the card so that it is the one a click finds.
        if is_over && is_open && !is_display {
            let cross = Rect::new(card.x + 18.0, card.y + 18.0, 20.0, 20.0);
            p.hit(cross, Action::StopViewing(view.id, window.window_id));
            p.tip(cross, say(language, main_view::STOP_VIEWING).to_string());
            p.dot(cross.x + 10.0, cross.y + 10.0, 10.0, if p.high_contrast { p.palette.text } else { color(0.0, 0.0, 0.0, 0.65) });
            let (cx, cy) = cross.center();
            for (from, to) in [((cx - 3.5, cy - 3.5), (cx + 3.5, cy + 3.5)), ((cx + 3.5, cy - 3.5), (cx - 3.5, cy + 3.5))] {
                p.line(from, to, if p.high_contrast { p.palette.card } else { WHITE }, 1.6);
            }
        }
    }
    let rows = windows.len().div_ceil(columns);
    y + rows as f32 * (card_height + 20.0)
}

fn paint_detail(p: &mut Painter, view: Option<&ServerView>, search: &main_view::CatalogSearch, shows_server_colour: bool, width: f32, scroll: f32) -> f32 {
    let left = sidebar_width() + 24.0;
    let content_width = (width - left - 24.0).max(200.0);
    let Some(view) = view else {
        paint_nothing_selected(p, width);
        return 0.0;
    };
    let language = p.language;
    let mut y = SEARCH_ROW_HEIGHT + 24.0 - scroll;
    y = paint_header(p, view, shows_server_colour, left, y, content_width);
    if view.is_connected()
        && let Some(lock) = view.lock
    {
        y = paint_lock(p, view, lock, left, y, content_width);
    }
    if let Some(error) = main_view::error_text(view.error.as_deref(), &view.state) {
        y = paint_error(p, view, error, left, y, content_width);
    }
    // While the connection is being made, a spinner; when it is not there, nothing more (the state says why).
    if let Some(text) = main_view::busy_text(&view.state, language) {
        let text_width = p.measure(&text, &p.formats.body);
        let x = left + (content_width - (24.0 + text_width)) / 2.0;
        p.spinner(x + 8.0, y + 52.0, 7.0, p.palette.secondary);
        p.text(&text, Rect::new(x + 24.0, y + 42.0, text_width + 4.0, 20.0), &p.formats.body, p.palette.secondary);
        return y + 100.0 + scroll;
    }
    if !view.is_connected() {
        return y + scroll;
    }
    let apps = search.apps(&view.apps);
    let windows = search.windows(&view.windows);
    if !apps.is_empty() {
        y = paint_apps(p, view, &apps, left, y, content_width);
    }
    if let Some(widgets) = &view.widgets {
        y = paint_widgets(p, view.id, widgets, left, y, content_width);
    }
    let label = format!("{} ▾", say(language, view.window_sort_order.title()));
    let button_width = (p.measure(&label, &p.formats.centered) + 32.0).min(content_width);
    p.button_bordered(Rect::new(left + content_width - button_width, y, button_width, 36.0), &label, Action::SortWindows, true);
    let slider_width = (content_width - button_width - 12.0).clamp(0.0, 160.0);
    let slider_rect = Rect::new(left + content_width - button_width - 12.0 - slider_width, y, slider_width, 36.0);
    p.card_slider_rect = Some(slider_rect);
    p.focusable(slider_rect, &Action::CardSize);
    p.card_slider(slider_rect, view.window_card_scale);
    y += 48.0;
    if view.windows.is_empty() && view.is_loading_windows {
        y = paint_loading_windows(p, left, y, content_width);
    } else if view.windows.is_empty() {
        y = paint_no_windows(p, left, y, content_width);
    } else if windows.is_empty() {
        y = paint_no_search_results(p, search.text(), left, y, content_width);
    } else {
        y = paint_window_cards(p, view, &windows, left, y, content_width);
    }
    y + 24.0 + scroll
}

fn paint(ui: &mut Ui) {
    // If drawing fails, a previous catalog's keyboard targets must not remain activatable.
    ui.navigation.clear();
    ui.navigation_needs_paint = true;
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(ui.hwnd, &mut client);
    }
    let (pixel_width, pixel_height) = (client.right.max(1) as u32, client.bottom.max(1) as u32);
    if ui.target.is_none() {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * ui.scale,
            dpiY: 96.0 * ui.scale,
            ..Default::default()
        };
        let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: ui.hwnd,
            pixelSize: D2D_SIZE_U { width: pixel_width, height: pixel_height },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        match unsafe { ui.factory.CreateHwndRenderTarget(&properties, &window) } {
            Ok(target) => ui.target = Some(target),
            Err(error) => {
                dm_win::log!("cannot make the render target: {error}");
                return;
            }
        }
        ui.bitmaps.clear();
    }
    let Some(target) = ui.target.clone() else { return };
    let (width, height) = (pixel_width as f32 / ui.scale, pixel_height as f32 / ui.scale);
    let palette = appearance_palette(ui.dark, ui.contrast);
    ui.hits.clear();
    ui.tips.clear();
    unsafe {
        target.BeginDraw();
        target.Clear(Some(&if ui.mica { color(0.0, 0.0, 0.0, 0.0) } else { palette.background }));
    }
    let selected_peer = ui.selected_peer.clone();
    let discovery = ui.discovery.clone();
    let selected_view = ui.selected.filter(|_| selected_peer.is_none()).and_then(|id| ui.views.iter().find(|view| view.id == id)).cloned();
    let views = ui.views.clone();
    let (selected, scroll, sidebar_scroll, shows_server_colour) = (ui.selected, ui.scroll, ui.sidebar_scroll, ui.shows_server_colour);
    let mut content_height: f32 = 0.0;
    let ui_apps_scroll = ui.apps_scroll;
    let search = main_view::CatalogSearch::new(&ui.search_text);
    let focus_action = ui.focus_action.clone();
    let search_has_focus = unsafe { GetFocus() } == ui.search;
    let shows_focus = ui.has_keyboard_focus && ui.shows_keyboard_focus;
    let (apps_max, apps_strip, sidebar_max, is_animating);
    {
        let mut painter = Painter {
            target: &target,
            formats: &ui.formats,
            write: &ui.write,
            factory: &ui.factory,
            palette,
            dark: ui.dark,
            high_contrast: ui.contrast.is_some(),
            language: ui.language,
            wic: &ui.wic,
            bitmaps: &mut ui.bitmaps,
            hits: &mut ui.hits,
            navigation: &mut ui.navigation,
            tips: &mut ui.tips,
            hover: ui.hover,
            pointer: ui.pointer,
            viewport: Rect::new(sidebar_width(), 0.0, width - sidebar_width(), height),
            clip: None,
            apps_scroll: ui_apps_scroll,
            apps_max: 0.0,
            apps_strip: None,
            sidebar_max: 0.0,
            is_animating: false,
            tick: unsafe { GetTickCount64() },
            card_slider_rect: None,
        };
        // The detail first, so that the sidebar (drawn over its left edge, as it is opaque) wins the hits of its own area:
        // hits are taken from the end of the list.
        painter.settings_gear(settings_gear_rect(width));
        if selected_view.is_some() {
            let pill = search_field_rect(width);
            painter.focusable(pill, &Action::Search);
            painter.search_pill(pill, !search.text().is_empty(), search_has_focus);
            // Keep the scrolling body, its hits and the card-size slider below the fixed search row. The apps strip has its
            // own nested drawing clip, so the outer drawing clip is managed here rather than in Painter::clip.
            painter.viewport = Rect::new(sidebar_width(), SEARCH_ROW_HEIGHT, width - sidebar_width(), (height - SEARCH_ROW_HEIGHT).max(0.0));
            unsafe { target.PushAxisAlignedClip(&painter.viewport.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        }
        if let Some(host) = selected_peer.as_deref() {
            let peer = discovery.peers.iter().find(|peer| peer.host == host);
            paint_peer_detail(&mut painter, peer, host, width);
        } else {
            content_height = content_height.max(paint_detail(&mut painter, selected_view.as_ref(), &search, shows_server_colour, width, scroll));
        }
        ui.card_slider_rect = painter.card_slider_rect.filter(|rect| rect.y >= SEARCH_ROW_HEIGHT && rect.y + rect.h <= height);
        if selected_view.is_some() {
            unsafe { target.PopAxisAlignedClip() };
        }
        painter.viewport = Rect::new(0.0, 0.0, sidebar_width(), height);
        paint_sidebar(&mut painter, &views, selected.filter(|_| selected_peer.is_none()), &discovery, selected_peer.as_deref(), height, sidebar_scroll);
        if shows_focus
            && let Some(item) = painter.navigation.iter().find(|item| Some(&item.item.target) == focus_action.as_ref()).cloned()
            && !matches!(item.item.target, Action::Search)
        {
            let clip = match item.clip { Some(clip) => clip.intersect(item.viewport), None => Some(item.viewport) };
            if let Some(clip) = clip {
                // The native children draw their own caret/focus. Custom targets get a ring inside their current clip.
                unsafe { target.PushAxisAlignedClip(&clip.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                let b = item.item.bounds;
                let radius = if matches!(item.item.target, Action::Open(..)) { CARD_RADIUS - 2.0 } else { 6.0 };
                let rect = Rect::new(b.x, b.y, b.width, b.height);
                let lifted = matches!(item.item.target, Action::Open(..) | Action::Launch(..))
                    && painter.pointer.is_some_and(|(x, y)| rect.contains(x, y) && clip.contains(x, y));
                let rect = if lifted { rect.shifted(-4.0) } else { rect };
                let ink = if painter.high_contrast {
                    match &item.item.target {
                        Action::Select(id) if selected == Some(*id) && selected_peer.is_none() => painter.palette.selection_text,
                        Action::SelectPeer(host) if selected_peer.as_ref() == Some(host) => painter.palette.selection_text,
                        _ => painter.palette.text,
                    }
                } else { painter.palette.brand };
                painter.outline(rect.inset(2.0), radius, ink, 2.5);
                unsafe { target.PopAxisAlignedClip() };
            }
        }
        (apps_max, apps_strip, sidebar_max, is_animating) = (painter.apps_max, painter.apps_strip, painter.sidebar_max, painter.is_animating);
    }
    ui.navigation.sort_by_key(|item| item.item.group);
    if ui.focus_action.as_ref().is_some_and(|target| !ui.navigation.iter().any(|item| &item.item.target == target)) {
        ui.focus_action = None;
    }
    ui.apps_max = apps_max;
    ui.apps_strip = apps_strip;
    ui.apps_scroll = ui.apps_scroll.clamp(0.0, apps_max);
    ui.sidebar_max = sidebar_max;
    ui.sidebar_scroll = ui.sidebar_scroll.clamp(0.0, sidebar_max);
    ui.content_height = content_height;
    // A catalog update can remove matches while the search remains unchanged. Bring the remaining body back into
    // view instead of leaving the old scroll position beyond its end.
    let scroll = ui.scroll.clamp(0.0, (content_height - height).max(0.0));
    ui.navigation_needs_paint = scroll != ui.scroll;
    if scroll != ui.scroll {
        ui.scroll = scroll;
        unsafe { let _ = InvalidateRect(Some(ui.hwnd), None, false); }
    }
    // What moves (a spinner) needs the window repainted; the timer runs only while something does.
    if is_animating != ui.is_animating {
        ui.is_animating = is_animating;
        unsafe {
            if is_animating {
                SetTimer(Some(ui.hwnd), ANIMATION_TIMER, ANIMATION_INTERVAL, None);
            } else {
                let _ = KillTimer(Some(ui.hwnd), ANIMATION_TIMER);
            }
        }
    }
    let result = unsafe { target.EndDraw(None, None) };
    if let Err(error) = result {
        // The device went away (or the target must be made again): start over at the next paint.
        dm_win::log!("the main window's drawing ended with {error}; it is made again");
        ui.target = None;
        ui.bitmaps.clear();
        ui.navigation.clear();
        ui.navigation_needs_paint = true;
    }
}

// MARK: Search control

/// Where the native EDIT is inside the pill: between the magnifying glass and the ×.
fn search_edit_rect(pill: Rect) -> Rect {
    Rect::new(pill.x + 28.0, pill.y + 5.0, (pill.w - 28.0 - 30.0).max(0.0), (pill.h - 10.0).max(0.0))
}

/// The settings gear at the top right, right of the search field (the same place as the Mac's and the iPad's toolbar).
fn settings_gear_rect(width: f32) -> Rect {
    Rect::new(width - 24.0 - 28.0, 16.0, 28.0, 28.0)
}

fn search_field_rect(width: f32) -> Rect {
    let right = settings_gear_rect(width).x - 8.0;
    let width = (right - sidebar_width() - 24.0).clamp(0.0, 320.0);
    Rect::new(right - width, 16.0, width, 28.0)
}

fn make_search_field(owner: HWND, instance: HINSTANCE, language: Language, dark: bool, scale: f32) -> Result<(HWND, HFONT)> {
    unsafe {
        let field = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0, 0, 320, 28, Some(owner), Some(HMENU(ID_SEARCH as *mut _)), Some(instance), None)?;
        let font = make_search_font(scale);
        if font.is_invalid() {
            let error = windows::core::Error::from_thread();
            let _ = DestroyWindow(field);
            return Err(error);
        }
        SendMessageW(field, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        // The prompt and the opaque painting of the EDIT (the Mica frame leaves GDI output transparent) are done by
        // `search_prompt_proc`; the EDIT has no cue banner.
        let _ = BufferedPaintInit();
        let prompt: Box<Vec<u16>> = Box::new(say(language, main_view::SEARCH_PROMPT).encode_utf16().collect());
        let _ = SetWindowSubclass(field, Some(search_prompt_proc), SEARCH_PROMPT_SUBCLASS, Box::into_raw(prompt) as usize);
        let _ = SetWindowTheme(field, w!(""), w!(""));
        let _ = dark;
        Ok((field, font))
    }
}

/// The prompt over an empty EDIT, at the place of its first character.
unsafe fn draw_search_prompt(window: HWND, dc: HDC, client: RECT, prompt: &[u16]) {
    unsafe {
        let font = HFONT(SendMessageW(window, WM_GETFONT, None, None).0 as *mut _);
        let old = SelectObject(dc, font.into());
        let origin = SendMessageW(window, EM_POSFROMCHAR, Some(WPARAM(0)), None).0 as u32;
        let (x, y) = (i32::from(origin as u16 as i16), i32::from((origin >> 16) as u16 as i16));
        let mut area = RECT { left: x.max(0), top: y.max(0), right: client.right, bottom: client.bottom };
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(SEARCH_PROMPT_COLOUR.with(Cell::get)));
        let mut text = prompt.to_vec();
        DrawTextW(dc, &mut text, &mut area, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
    }
}

const SEARCH_PROMPT_SUBCLASS: usize = 1;
const EM_POSFROMCHAR: u32 = 0x00D6;

thread_local! {
    /// The prompt's colour (`Palette::secondary`, a COLORREF), kept by `WM_CTLCOLOREDIT`, which runs before every paint of
    /// the EDIT with the current palette.
    static SEARCH_PROMPT_COLOUR: Cell<u32> = const { Cell::new(0x0080_8080) };
}

/// Paints the search EDIT into a buffer whose alpha is then set to opaque, and draws its prompt over it (where the first
/// character of an empty text would be, with a transparent background, in the palette's colour).
///
/// The window extends its Mica frame over the whole client area, and GDI leaves alpha 0 in what it draws: the EDIT's
/// own fill showed the backdrop through it as a bluish box that did not match the pill. Buffered painting sets the alpha.
unsafe extern "system" fn search_prompt_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(window, &mut paint) };
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(window, &mut client) };
            let mut buffer = HDC::default();
            let buffered = unsafe { BeginBufferedPaint(dc, &client, BPBF_TOPDOWNDIB, None, &mut buffer) };
            if buffered != 0 {
                unsafe {
                    SendMessageW(window, WM_PRINTCLIENT, Some(WPARAM(buffer.0 as usize)), Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)));
                    if GetWindowTextLengthW(window) == 0 && data != 0 {
                        draw_search_prompt(window, buffer, client, &*(data as *const Vec<u16>));
                    }
                    let _ = BufferedPaintSetAlpha(buffered, None, 255);
                    let _ = EndBufferedPaint(buffered, true);
                }
            } else {
                // No buffered painting: the plain paint, with the prompt on top.
                unsafe {
                    SendMessageW(window, WM_PRINTCLIENT, Some(WPARAM(dc.0 as usize)), Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)));
                    if GetWindowTextLengthW(window) == 0 && data != 0 {
                        draw_search_prompt(window, dc, client, &*(data as *const Vec<u16>));
                    }
                }
            }
            let _ = unsafe { EndPaint(window, &paint) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if data != 0 {
                drop(unsafe { Box::from_raw(data as *mut Vec<u16>) });
            }
            let _ = unsafe { RemoveWindowSubclass(window, Some(search_prompt_proc), SEARCH_PROMPT_SUBCLASS) };
            unsafe { DefSubclassProc(window, message, wparam, lparam) }
        }
        _ => {
            let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            // Typing, the caret and the selection are drawn straight to the window by the EDIT, which leaves alpha 0 again:
            // paint it once more through the buffer.
            if repaints_search_field(message, wparam) {
                unsafe {
                    let _ = InvalidateRect(Some(window), None, false);
                    let _ = UpdateWindow(window);
                }
            }
            result
        }
    }
}

/// The messages after which the EDIT has drawn something itself.
fn repaints_search_field(message: u32, wparam: WPARAM) -> bool {
    const MK_LBUTTON: usize = 0x0001;
    match message {
        WM_CHAR | WM_KEYDOWN | WM_KEYUP | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_SETFOCUS | WM_KILLFOCUS | WM_PASTE
        | WM_CUT | WM_CLEAR | WM_UNDO | WM_SETTEXT | WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION | EM_SETSEL | EM_REPLACESEL => true,
        WM_MOUSEMOVE => wparam.0 & MK_LBUTTON != 0,
        _ => false,
    }
}

const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;

fn make_search_font(scale: f32) -> HFONT {
    unsafe { CreateFontW(-(14.0 * scale).round() as i32, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Segoe UI")) }
}

/// Move/show native children only after releasing UI/APP; the controls can synchronously call their parent.
fn update_search_field() {
    let data = UI.with(|slot| slot.borrow().as_ref().map(|ui| (ui.hwnd, ui.search, ui.scale,
        ui.selected_peer.is_none() && ui.selected.is_some_and(|id| ui.views.iter().any(|view| view.id == id)))));
    let Some((window, field, scale, has_server)) = data else { return };
    let mut client = RECT::default();
    let has_bounds = unsafe { GetClientRect(window, &mut client) }.is_ok();
    let bounds = (has_server && has_bounds).then(|| {
        let rect = search_edit_rect(search_field_rect(client.right as f32 / scale));
        ((rect.x * scale).round() as i32, (rect.y * scale).round() as i32,
            (rect.w * scale).round() as i32, (rect.h * scale).round() as i32)
    });
    let moved = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(ui) = slot.as_mut() else { return false };
        let moved = ui.search_bounds != bounds;
        ui.search_bounds = bounds;
        moved
    });
    unsafe {
        if let Some((x, y, width, height)) = bounds {
            if moved { let _ = MoveWindow(field, x, y, width, height, true); }
            let _ = ShowWindow(field, SW_SHOW);
        } else {
            // Hiding the focused EDIT does not hand keyboard navigation back to its parent.
            if GetFocus() == field { let _ = SetFocus(Some(window)); }
            let _ = ShowWindow(field, SW_HIDE);
        }
    }
}

fn search_text(field: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(field).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(field, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

fn search_changed(field: HWND) {
    let is_search = UI.with(|slot| slot.borrow().as_ref().is_some_and(|ui| ui.search == field));
    if !is_search { return; }
    // A native text query can send messages back to the parent, too.
    let text = search_text(field);
    hide_tip();
    let window = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut()?;
        if ui.search_text == text { return None; }
        ui.search_text = text;
        ui.scroll = 0.0;
        ui.apps_scroll = 0.0;
        ui.hover = None;
        ui.hits.clear();
        ui.tips.clear();
        ui.tip_candidate = None;
        Some(ui.hwnd)
    });
    if let Some(window) = window {
        unsafe {
            let _ = KillTimer(Some(window), TIP_TIMER);
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
}

// MARK: Card size control

/// Position of `scale` in the 50-200% range, 0 to 1.
fn card_slider_fraction(scale: f64) -> f32 {
    (((scale - 0.5) / 1.5).clamp(0.0, 1.0)) as f32
}

/// Tooltips (and the trackbar class, should one return) need the common controls registered.
fn init_common_controls() {
    let _ = unsafe { InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES }) };
}

/// The card-size percentage (50-200, steps of 5) for a pointer at `x` over the slider drawn in `rect`.
fn card_slider_percent(rect: Rect, x: f32) -> i32 {
    let span = (rect.w - CARD_SLIDER_THUMB_RADIUS * 2.0).max(1.0);
    let fraction = ((x - rect.x - CARD_SLIDER_THUMB_RADIUS) / span).clamp(0.0, 1.0);
    ((50.0 + 150.0 * fraction) / 5.0).round() as i32 * 5
}

/// The selected server's card size in percent.
fn current_card_percent() -> i32 {
    UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        ui.selected.and_then(|id| ui.views.iter().find(|view| view.id == id)).map(|view| (view.window_card_scale * 100.0).round() as i32)
    }).unwrap_or(100)
}

/// Preview (`save` false) or keep a new card size. APP is borrowed inside; UI must not be.
fn set_card_percent(percent: i32, save: bool) {
    let percent = percent.clamp(50, 200);
    if save || percent != current_card_percent() {
        app::change_window_card_scale(f64::from(percent) / 100.0, save);
    }
}

/// A press on the slider: take focus (not the focus ring), capture the pointer and follow it.
fn begin_card_slider_drag(window: HWND, x: f32) -> bool {
    let percent = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut()?;
        let rect = ui.card_slider_rect?;
        ui.is_dragging_card_slider = true;
        ui.shows_keyboard_focus = false;
        ui.focus_action = Some(Action::CardSize);
        Some(card_slider_percent(rect, x))
    });
    let Some(percent) = percent else { return false };
    unsafe {
        let _ = SetFocus(Some(window));
        SetCapture(window);
    }
    set_card_percent(percent, false);
    true
}

fn card_slider_drag_to(x: f32) {
    let percent = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        if !ui.is_dragging_card_slider { return None; }
        ui.card_slider_rect.map(|rect| card_slider_percent(rect, x))
    });
    if let Some(percent) = percent { set_card_percent(percent, false); }
}

/// The button went up, or the capture was lost: keep the size the slider shows. [`releases_capture`]: false when the
/// capture is already gone (`WM_CAPTURECHANGED`): another control of this thread may hold it by now.
fn end_card_slider_drag(releases_capture: bool) {
    let was_dragging = UI.with(|slot| slot.borrow_mut().as_mut().is_some_and(|ui| std::mem::replace(&mut ui.is_dragging_card_slider, false)));
    if was_dragging {
        if releases_capture { unsafe { let _ = ReleaseCapture(); } }
        set_card_percent(current_card_percent(), true);
    }
}

/// Keys for the focused slider: Left/Right ±5%, Page Up/Down ±10%, Home/End the ends. Returns whether `key` was one.
fn card_slider_key(key: u16) -> bool {
    let current = current_card_percent();
    let percent = match key {
        k if k == VK_LEFT.0 => current - 5,
        k if k == VK_RIGHT.0 => current + 5,
        k if k == VK_PRIOR.0 => current + 10,
        k if k == VK_NEXT.0 => current - 10,
        k if k == VK_HOME.0 => 50,
        k if k == VK_END.0 => 200,
        _ => return false,
    };
    set_card_percent(percent, true);
    true
}

// MARK: Tooltips

fn make_tip_window(owner: HWND, instance: HINSTANCE) -> HWND {
    let tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WS_POPUP | WINDOW_STYLE(TTS_NOPREFIX | TTS_ALWAYSTIP),
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }
    .unwrap_or_default();
    if !tip.is_invalid() {
        // One tool that is shown where the pointer is: its text and place are set each time.
        let info = tool_info(owner, std::ptr::null_mut());
        unsafe { SendMessageW(tip, TTM_ADDTOOLW, None, Some(LPARAM(&info as *const _ as isize))) };
    }
    tip
}

fn tool_info(owner: HWND, text: *mut u16) -> TTTOOLINFOW {
    TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        hwnd: owner,
        uId: 1,
        lpszText: PWSTR(text),
        ..Default::default()
    }
}

/// What the tooltip at (`x`, `y`) says: the topmost region there that has one.
fn tip_text_at(x: f32, y: f32) -> Option<String> {
    UI.with(|slot| slot.borrow().as_ref().and_then(|ui| ui.tips.iter().rev().find(|(rect, _)| rect.contains(x, y)).map(|(_, text)| text.clone())))
}

/// The pointer moved: a tooltip that is up goes, and one for what is under the pointer comes after a moment.
fn tip_moved(window: HWND, x: f32, y: f32) {
    let text = tip_text_at(x, y);
    let is_new = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(ui) = slot.as_mut() else { return false };
        if ui.tip_candidate == text {
            return false;
        }
        ui.tip_candidate = text.clone();
        true
    });
    if !is_new {
        return;
    }
    hide_tip();
    unsafe {
        if text.is_some() {
            SetTimer(Some(window), TIP_TIMER, TIP_DELAY, None);
        } else {
            let _ = KillTimer(Some(window), TIP_TIMER);
        }
    }
}

fn show_tip(window: HWND) {
    unsafe {
        let _ = KillTimer(Some(window), TIP_TIMER);
    }
    let Some((tip, Some(text))) = UI.with(|slot| slot.borrow().as_ref().map(|ui| (ui.tip_window, ui.tip_candidate.clone()))) else { return };
    if tip.is_invalid() {
        return;
    }
    let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let info = tool_info(window, wide.as_mut_ptr());
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
        SendMessageW(tip, TTM_UPDATETIPTEXTW, None, Some(LPARAM(&info as *const _ as isize)));
        SendMessageW(tip, TTM_TRACKPOSITION, None, Some(LPARAM(((at.y + 24) << 16 | ((at.x + 12) & 0xFFFF)) as isize)));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(LPARAM(&info as *const _ as isize)));
    }
    UI.with(|slot| {
        if let Some(ui) = slot.borrow_mut().as_mut() {
            ui.is_tip_shown = true;
        }
    });
}

fn hide_tip() {
    let Some((window, tip)) = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut()?;
        let was_shown = std::mem::take(&mut ui.is_tip_shown);
        was_shown.then_some((ui.hwnd, ui.tip_window))
    }) else {
        return;
    };
    let info = tool_info(window, std::ptr::null_mut());
    unsafe { SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(0)), Some(LPARAM(&info as *const _ as isize))) };
}

// MARK: Messages

enum FocusMove { Tab(bool), Arrow(Direction) }

/// Flush a pending catalog/search/layout change before choosing a keyboard target. UpdateWindow can reenter us.
fn refresh_navigation(window: HWND) {
    let _ = unsafe { UpdateWindow(window) };
    // A shrinking catalog may clamp the scroll during that paint. Its geometry needs one further paint at the new
    // offset before a key can use it. Do this only when the first paint reports that correction.
    let needs_paint = UI.with(|slot| slot.borrow().as_ref().is_some_and(|ui| ui.navigation_needs_paint));
    if needs_paint {
        unsafe {
            let _ = InvalidateRect(Some(window), None, false);
            let _ = UpdateWindow(window);
        }
    }
}

fn navigate(movement: FocusMove) {
    let target = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let items: Vec<_> = ui.navigation.iter().map(|item| item.item.clone()).collect();
        match movement {
            FocusMove::Tab(backwards) => navigation::tab(&items, ui.focus_action.as_ref(), backwards),
            FocusMove::Arrow(direction) => navigation::arrow(&items, ui.focus_action.as_ref(), direction),
        }.cloned()
    });
    if let Some(target) = target { focus_target(target); }
}

fn focus_target(target: Action) {
    hide_tip();
    let window = UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let ui = slot.as_mut()?;
        let item = ui.navigation.iter().find(|item| item.item.target == target)?.clone();
        let b = item.item.bounds;
        match item.area {
            FocusArea::Fixed => {}
            FocusArea::Sidebar => {
                let viewport = item.clip.unwrap_or(item.viewport);
                ui.sidebar_scroll = navigation::reveal(ui.sidebar_scroll, b.y, b.height, viewport.y, viewport.h, ui.sidebar_max);
            }
            FocusArea::Detail | FocusArea::Apps => {
                let viewport = item.viewport;
                ui.scroll = navigation::reveal(ui.scroll, b.y, b.height, viewport.y, viewport.h,
                    ui.content_height - viewport.y - viewport.h);
                if matches!(item.area, FocusArea::Apps)
                    && let Some(strip) = item.clip
                {
                    ui.apps_scroll = navigation::reveal(ui.apps_scroll, b.x, b.width, strip.x, strip.w, ui.apps_max);
                }
            }
        }
        ui.focus_action = Some(target.clone());
        ui.shows_keyboard_focus = true;
        ui.hover = None;
        ui.tip_candidate = None;
        Some(ui.hwnd)
    });
    let Some(window) = window else { return };
    unsafe {
        let _ = KillTimer(Some(window), TIP_TIMER);
        let _ = InvalidateRect(Some(window), None, false);
    }
    // Bring native controls into their newly visible positions before asking them to take focus.
    refresh_navigation(window);
    let child = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        if ui.focus_action.as_ref() != Some(&target) { return None; }
        match target {
            Action::Search => ui.search_bounds.map(|_| ui.search),
            _ => Some(ui.hwnd),
        }
    });
    if let Some(child) = child {
        unsafe {
            let _ = SetFocus(Some(child));
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
}

fn focused_action() -> Option<Action> {
    UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let target = ui.focus_action.as_ref()?;
        ui.navigation.iter().find(|item| &item.item.target == target).map(|item| item.item.target.clone())
    })
}

fn show_focused_context() {
    let snapshot = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let item = ui.navigation.iter().find(|item| Some(&item.item.target) == ui.focus_action.as_ref())?;
        let b = item.item.bounds;
        let x = i16::try_from((b.x * ui.scale).round() as i32).ok()?;
        let y = i16::try_from(((b.y + b.height) * ui.scale).round() as i32).ok()?;
        let at = LPARAM((u32::from(x as u16) | (u32::from(y as u16) << 16)) as isize);
        Some((ui.hwnd, item.item.target.clone(), at))
    });
    let Some((window, target, at)) = snapshot else { return };
    match target {
        Action::Select(id) => show_server_menu(window, id, at),
        Action::Open(id, window_id) => show_window_menu(window, id, window_id, at),
        Action::Launch(id, bundle_id) => show_app_menu(window, id, &bundle_id, at),
        _ => {}
    }
}

fn search_is_composing(field: HWND) -> bool {
    let context = unsafe { ImmGetContext(field) };
    if context.is_invalid() { return false; }
    let length = unsafe { ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0) };
    let _ = unsafe { ImmReleaseContext(field, context) };
    length > 0
}

/// The main message loop calls this only for local list keys. Native editing/slider keys and all other windows are
/// left to their own procedures; this is not a dialog message loop and never translates a key a second time.
pub fn handle_message(message: &MSG) -> bool {
    let data = UI.with(|slot| slot.borrow().as_ref().map(|ui| (ui.hwnd, ui.search)));
    let Some((window, search)) = data else { return false };
    if message.hwnd != window && message.hwnd != search { return false; }
    if message.message == WM_LBUTTONDOWN && message.hwnd != window {
        UI.with(|slot| {
            if let Some(ui) = slot.borrow_mut().as_mut() {
                ui.shows_keyboard_focus = false;
                ui.focus_action = Some(Action::Search);
            }
        });
        return false;
    }
    if message.message != WM_KEYDOWN || unsafe { GetFocus() } != message.hwnd { return false; }
    let held = |key| unsafe { GetKeyState(key) } < 0;
    if held(VK_CONTROL.0 as i32) || held(VK_MENU.0 as i32) { return false; }
    let key = message.wParam.0 as u16;
    let shift = held(VK_SHIFT.0 as i32);
    if key == VK_TAB.0 {
        if message.hwnd == search && search_is_composing(search) { return false; }
        refresh_navigation(window);
        UI.with(|slot| {
            if let Some(ui) = slot.borrow_mut().as_mut()
                && message.hwnd == search
            {
                ui.focus_action = Some(Action::Search);
            }
        });
        navigate(FocusMove::Tab(shift));
        return true;
    }
    if message.hwnd != window { return false; }
    if focused_action() == Some(Action::CardSize) && card_slider_key(key) { return true; }
    let direction = match key {
        k if k == VK_LEFT.0 => Some(Direction::Left),
        k if k == VK_RIGHT.0 => Some(Direction::Right),
        k if k == VK_UP.0 => Some(Direction::Up),
        k if k == VK_DOWN.0 => Some(Direction::Down),
        k if k == VK_HOME.0 => Some(Direction::First),
        k if k == VK_END.0 => Some(Direction::Last),
        _ => None,
    };
    if let Some(direction) = direction {
        refresh_navigation(window);
        navigate(FocusMove::Arrow(direction));
        return true;
    }
    if key == VK_RETURN.0 || key == VK_APPS.0 || (key == VK_F10.0 && shift) {
        // Repeated Enter must not launch/open repeatedly, or run a newly changed Connect/Disconnect action.
        if message.lParam.0 & (1 << 30) != 0 { return true; }
        refresh_navigation(window);
        if key == VK_RETURN.0 {
            if let Some(action) = focused_action() {
                focus_target(action.clone());
                if focused_action().as_ref() == Some(&action) { act(action); }
            }
        } else {
            if let Some(action) = focused_action() { focus_target(action); }
            show_focused_context();
        }
        return true;
    }
    false
}

fn act(action: Action) {
    match action {
        Action::Select(id) => { select_server_detail(); app::select(id); }
        Action::SelectPeer(host) => {
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut() {
                    ui.selected_peer = Some(host);
                    ui.scroll = 0.0;
                    ui.hits.clear();
                    let _ = unsafe { InvalidateRect(Some(ui.hwnd), None, false) };
                }
            });
            update_title();
        }
        Action::RefreshPeers => crate::peer_discovery::refresh(),
        Action::ConnectPeer(host) => {
            if crate::peer_discovery::snapshot().peers.iter().any(|peer| peer.host == host && peer.state == ServerState::Available) {
                add_server::show_for_host(&host);
            }
        }
        Action::Connect(id) => app::connect_server(id),
        Action::Disconnect(id) => app::disconnect_server(id),
        Action::AddServer => add_server::show(),
        Action::Settings => crate::settings_window::show(),
        Action::Open(id, window_id) => open_window(id, window_id),
        Action::Launch(id, bundle_id) => app::launch_app(id, bundle_id),
        Action::Refresh(id) => app::refresh(id),
        Action::SortWindows => show_sort_menu(),
        Action::SortApps => show_app_sort_menu(),
        Action::Search | Action::CardSize => {}
        Action::DismissError(id) => app::clear_error(id),
        Action::ChooseWidgets(id) => {
            if let Some(owner) = hwnd() {
                crate::widget_picker::show(id, owner, false);
            }
        }
        Action::Unlock(id) => {
            let name = UI.with(|slot| slot.borrow().as_ref().and_then(|ui| ui.views.iter().find(|view| view.id == id)).map(|view| view.display_name().to_string()));
            crate::unlock::show(id, name.as_deref().unwrap_or_default());
        }
        Action::StopViewing(id, window_id) => app::stop_viewing(id, window_id),
        Action::ToggleSidebar => toggle_sidebar(),
        Action::ClearSearch => {
            let field = UI.with(|slot| slot.borrow().as_ref().map(|ui| ui.search));
            // The EDIT tells its parent about the change (`EN_CHANGE`), which filters the catalog.
            if let Some(field) = field { unsafe { let _ = SetWindowTextW(field, w!("")); let _ = SetFocus(Some(field)); } }
        }
        Action::ServerMenu(_) | Action::WindowMenu(..) | Action::AppMenu(..) => {}
        Action::ScrollApps(direction) => scroll_apps(direction as f32 * 320.0),
    }
}

/// Whether `x` (DIPs) is on the sidebar's edge, which the user can drag.
fn is_on_sidebar_edge(x: f32) -> bool {
    let layout = SIDEBAR.with(|cell| cell.get());
    !layout.is_folded && (x - layout.width).abs() <= SIDEBAR_GRAB
}

fn set_sidebar(layout: SidebarLayout) {
    SIDEBAR.with(|cell| cell.set(layout));
    let window = UI.with(|slot| slot.borrow().as_ref().map(|ui| ui.hwnd));
    if let Some(window) = window {
        UI.with(|slot| if let Some(ui) = slot.borrow_mut().as_mut() { invalidate_layout(ui); });
        unsafe { let _ = InvalidateRect(Some(window), None, false); }
    }
}

/// Fold the sidebar into its rail, or open it again.
fn toggle_sidebar() {
    let layout = SIDEBAR.with(|cell| cell.get());
    set_sidebar(SidebarLayout { is_folded: !layout.is_folded, ..layout });
    save_sidebar_layout();
}

/// Follow the pointer while the sidebar's edge is dragged.
fn drag_sidebar_to(x: f32) {
    let is_dragging = UI.with(|slot| slot.borrow().as_ref().is_some_and(|ui| ui.is_dragging_sidebar));
    if is_dragging {
        set_sidebar(SidebarLayout { width: SidebarLayout::clamped(x), is_folded: false });
    }
}

/// See [`end_card_slider_drag`] for [`releases_capture`].
fn end_sidebar_drag(releases_capture: bool) {
    let was_dragging = UI.with(|slot| slot.borrow_mut().as_mut().is_some_and(|ui| std::mem::replace(&mut ui.is_dragging_sidebar, false)));
    if was_dragging {
        save_sidebar_layout();
        if releases_capture { let _ = unsafe { ReleaseCapture() }; }
    }
}

fn open_window(id: u32, window_id: u32) {
    let window = view_of(id, |view| view.windows.iter().find(|w| w.window_id == window_id).cloned()).flatten();
    if let Some(window) = window {
        app::open_window(id, window as WindowInfo);
    }
}

fn scroll_apps(delta: f32) {
    UI.with(|slot| {
        if let Some(ui) = slot.borrow_mut().as_mut() {
            ui.apps_scroll = (ui.apps_scroll + delta).clamp(0.0, ui.apps_max);
            unsafe {
                let _ = InvalidateRect(Some(ui.hwnd), None, false);
            }
        }
    });
}

fn hit_at(x: f32, y: f32) -> Option<(usize, Action)> {
    UI.with(|slot| {
        let ui = slot.borrow();
        let ui = ui.as_ref()?;
        // The last drawn is the topmost.
        ui.hits.iter().enumerate().rev().find(|(_, (rect, action))| rect.contains(x, y) && !action.is_context()).map(|(index, (_, action))| (index, action.clone()))
    })
}

fn context_at(x: f32, y: f32) -> Option<Action> {
    UI.with(|slot| {
        let ui = slot.borrow();
        let ui = ui.as_ref()?;
        ui.hits.iter().rev().find(|(rect, action)| action.is_context() && rect.contains(x, y)).map(|(_, action)| action.clone())
    })
}

fn point(lparam: LPARAM, scale: f32) -> (f32, f32) {
    (f32::from(lparam.0 as i16) / scale, f32::from((lparam.0 >> 16) as i16) / scale)
}

fn scale() -> f32 {
    UI.with(|slot| slot.borrow().as_ref().map_or(1.0, |ui| ui.scale))
}

fn language() -> Language {
    UI.with(|slot| slot.borrow().as_ref().map_or(Language::English, |ui| ui.language))
}

fn view_of<T>(id: u32, read: impl FnOnce(&ServerView) -> T) -> Option<T> {
    UI.with(|slot| slot.borrow().as_ref().and_then(|ui| ui.views.iter().find(|view| view.id == id)).map(read))
}

/// Shows a popup menu at the mouse position and returns the command of the line that was chosen.
fn pop_up<C: Copy>(window: HWND, lparam: LPARAM, entries: &[MenuEntry<C>]) -> Option<C> {
    pop_up_checked(window, lparam, entries, None)
}

fn pop_up_checked<C: Copy>(window: HWND, lparam: LPARAM, entries: &[MenuEntry<C>], checked: Option<usize>) -> Option<C> {
    let mut at = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
    unsafe {
        let _ = ClientToScreen(window, &mut at);
        let Ok(menu) = CreatePopupMenu() else { return None };
        let mut commands = Vec::new();
        for entry in entries {
            match entry {
                MenuEntry::Item(command, label) => {
                    commands.push(*command);
                    let label = HSTRING::from(label.as_str());
                    let flags = if checked == Some(commands.len() - 1) { MF_STRING | windows::Win32::UI::WindowsAndMessaging::MF_CHECKED } else { MF_STRING };
                    let _ = AppendMenuW(menu, flags, commands.len(), PCWSTR(label.as_ptr()));
                }
                MenuEntry::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        let _ = DestroyMenu(menu);
        usize::try_from(chosen.0).ok().and_then(|index| index.checked_sub(1)).and_then(|index| commands.get(index).copied())
    }
}

fn show_sort_menu() {
    use dm_client_core::window_list::WindowListSortOrder;
    // Release both UI and APP borrows before native menu tracking can dispatch messages.
    let snapshot = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let view = ui.views.iter().find(|view| Some(view.id) == ui.selected)?;
        let (rect, _) = ui.hits.iter().find(|(_, action)| *action == Action::SortWindows)?;
        let x = (rect.x * ui.scale) as i16;
        let y = ((rect.y + rect.h) * ui.scale) as i16;
        let at = LPARAM(((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize);
        Some((ui.hwnd, at, ui.language, view.window_sort_order))
    });
    let Some((window, at, language, current)) = snapshot else { return };
    let entries: Vec<_> = WindowListSortOrder::ALL.iter().map(|order| MenuEntry::Item(*order, say(language, order.title()).to_string())).collect();
    let checked = WindowListSortOrder::ALL.iter().position(|order| *order == current);
    if let Some(order) = pop_up_checked(window, at, &entries, checked) {
        app::change_settings(|settings| settings.window_list_sort_order = order);
    }
}

fn show_app_sort_menu() {
    use dm_client_core::app_list::AppListSortOrder;
    let snapshot = UI.with(|slot| {
        let slot = slot.borrow();
        let ui = slot.as_ref()?;
        let view = ui.views.iter().find(|view| Some(view.id) == ui.selected)?;
        let (rect, _) = ui.hits.iter().find(|(_, action)| *action == Action::SortApps)?;
        let x = (rect.x * ui.scale) as i16;
        let y = ((rect.y + rect.h) * ui.scale) as i16;
        let at = LPARAM(((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize);
        Some((ui.hwnd, at, ui.language, view.app_sort_order))
    });
    let Some((window, at, language, current)) = snapshot else { return };
    let entries: Vec<_> = AppListSortOrder::ALL.iter().map(|order| MenuEntry::Item(*order, say(language, order.title()).to_string())).collect();
    let checked = AppListSortOrder::ALL.iter().position(|order| *order == current);
    if let Some(order) = pop_up_checked(window, at, &entries, checked) {
        app::change_settings(|settings| settings.app_list_sort_order = order);
    }
}

/// A server in the sidebar: connect or disconnect it, or forget it.
fn show_server_menu(window: HWND, id: u32, lparam: LPARAM) {
    let Some((state, is_saved, controls_elevated)) = view_of(id, |view| (view.state.clone(), view.is_saved, view.controls_elevated_windows)) else { return };
    let entries = main_view::server_menu(&state, is_saved, controls_elevated, language());
    let checked = (controls_elevated == Some(true))
        .then(|| entries.iter().filter(|entry| matches!(entry, MenuEntry::Item(..))).position(|entry| matches!(entry, MenuEntry::Item(ServerCommand::ControlElevatedWindows, _))))
        .flatten();
    match pop_up_checked(window, lparam, &entries, checked) {
        Some(ServerCommand::Connect) => app::connect_server(id),
        Some(ServerCommand::Disconnect) => app::disconnect_server(id),
        Some(ServerCommand::ControlElevatedWindows) => app::set_elevated_input(id, controls_elevated != Some(true)),
        Some(ServerCommand::Forget) => app::forget(id),
        None => {}
    }
}

/// A window card: open it, stop viewing it, or close it (or quit its app) on the remote machine.
fn show_window_menu(window: HWND, id: u32, window_id: u32, lparam: LPARAM) {
    let Some(info) = view_of(id, |view| view.windows.iter().find(|w| w.window_id == window_id).cloned().map(|info| (info, view.open.contains(&window_id)))).flatten() else { return };
    let (info, is_open) = info;
    let entries = main_view::window_menu(is_open, info.is_minimized == Some(true), info.display_id.is_some(), &info.app_name, info.bundle_id.is_some(), language());
    match pop_up(window, lparam, &entries) {
        Some(WindowCommand::Open) => open_window(id, window_id),
        Some(WindowCommand::StopViewing) => app::stop_viewing(id, window_id),
        Some(WindowCommand::CloseRemote) => app::close_remote(id, window_id),
        Some(WindowCommand::QuitApp) => {
            if let Some(bundle_id) = info.bundle_id {
                app::quit_app(id, bundle_id);
            }
        }
        None => {}
    }
}

/// An app's tile: open it, or quit it while it runs.
fn show_app_menu(window: HWND, id: u32, bundle_id: &str, lparam: LPARAM) {
    let Some(app_info) = view_of(id, |view| view.apps.iter().find(|app| app.bundle_id == bundle_id).map(|app| (app.name.clone(), app.is_running))).flatten() else { return };
    match pop_up(window, lparam, &main_view::app_menu(app_info.1, &app_info.0, language())) {
        Some(AppCommand::Open) => app::launch_app(id, bundle_id.to_string()),
        Some(AppCommand::Quit) => app::quit_app(id, bundle_id.to_string()),
        None => {}
    }
}

/// Whether the pointer of a wheel message (screen coordinates) is over the apps strip.
fn is_over_apps_strip(window: HWND, lparam: LPARAM) -> bool {
    let mut at = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
    unsafe {
        let _ = ScreenToClient(window, &mut at);
    }
    UI.with(|slot| {
        let slot = slot.borrow();
        let Some(ui) = slot.as_ref() else { return false };
        ui.apps_strip.is_some_and(|strip| strip.contains(at.x as f32 / ui.scale, at.y as f32 / ui.scale))
    })
}

/// The first wheel messages of a run, for diagnosing which axis and modifier a pointing device really delivers.
fn log_wheel(kind: &str, wparam: WPARAM, lparam: LPARAM) {
    static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 40 {
        dm_win::log!("main window {kind}: keys 0x{:04X}, delta {}, at {},{}", wparam.0 & 0xffff, (wparam.0 >> 16) as i16, lparam.0 as i16, (lparam.0 >> 16) as i16);
    }
}

/// The wheel over the sidebar scrolls its list, elsewhere the detail.
fn wheel(window: HWND, wparam: WPARAM, lparam: LPARAM) {
    let delta = f32::from((wparam.0 >> 16) as i16) / 120.0;
    let mut at = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
    unsafe {
        let _ = ScreenToClient(window, &mut at);
    }
    UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(ui) = slot.as_mut() else { return };
        if at.x as f32 / ui.scale < sidebar_width() {
            ui.sidebar_scroll = (ui.sidebar_scroll - delta * 48.0).clamp(0.0, ui.sidebar_max);
        } else {
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(ui.hwnd, &mut client);
            }
            let height = client.bottom as f32 / ui.scale;
            let max = (ui.content_height - height).max(0.0);
            ui.scroll = (ui.scroll - delta * 60.0).clamp(0.0, max);
        }
        unsafe {
            let _ = InvalidateRect(Some(window), None, false);
        }
    });
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        windows::Win32::UI::WindowsAndMessaging::WM_DPICHANGED => {
            let suggested = unsafe { (lparam.0 as *const RECT).as_ref() }.copied();
            apply_dpi(window, (wparam.0 & 0xffff) as u32, suggested);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE | windows::Win32::UI::WindowsAndMessaging::WM_THEMECHANGED
        | windows::Win32::UI::WindowsAndMessaging::WM_SYSCOLORCHANGE | windows::Win32::UI::WindowsAndMessaging::WM_DWMCOMPOSITIONCHANGED => {
            queue_appearance(window);
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_REFRESH_APPEARANCE => {
            UI.with(|slot| { if let Some(ui) = slot.borrow_mut().as_mut() { ui.appearance_pending = false; } });
            apply_appearance(crate::store::is_dark_theme(), dm_win::theme::high_contrast().then(SystemColors::current));
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut() {
                    ui.has_keyboard_focus = message == WM_SETFOCUS;
                    if message == WM_KILLFOCUS {
                        let next = HWND(wparam.0 as *mut _);
                        if next == ui.search { ui.focus_action = Some(Action::Search); }
                    }
                }
            });
            let _ = unsafe { InvalidateRect(Some(window), None, false) };
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(window, &mut ps) };
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut() {
                    paint(ui);
                }
            });
            let _ = unsafe { EndPaint(window, &ps) };
            update_search_field();
            LRESULT(0)
        }
        WM_COMMAND if wparam.0 & 0xffff == ID_SEARCH && (wparam.0 >> 16) as u32 == EN_CHANGE => {
            search_changed(HWND(lparam.0 as *mut _));
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            let (dark, contrast) = UI.with(|slot| slot.borrow().as_ref().map_or((false, None), |ui| (ui.dark, ui.contrast)));
            let p = appearance_palette(dark, contrast);
            let background = if message == WM_CTLCOLOREDIT { p.card } else { p.background };
            let rgb = (background.r * 255.0) as u32 | ((background.g * 255.0) as u32) << 8 | ((background.b * 255.0) as u32) << 16;
            unsafe {
                if message == WM_CTLCOLOREDIT {
                    let text = p.text;
                    let foreground = (text.r * 255.0) as u32 | ((text.g * 255.0) as u32) << 8 | ((text.b * 255.0) as u32) << 16;
                    SetTextColor(HDC(wparam.0 as *mut _), COLORREF(foreground));
                    SetBkColor(HDC(wparam.0 as *mut _), COLORREF(rgb));
                    let hint = p.secondary;
                    SEARCH_PROMPT_COLOUR.set((hint.r * 255.0) as u32 | ((hint.g * 255.0) as u32) << 8 | ((hint.b * 255.0) as u32) << 16);
                }
                SetDCBrushColor(HDC(wparam.0 as *mut _), COLORREF(rgb));
                LRESULT(GetStockObject(DC_BRUSH).0 as isize)
            }
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_GETMINMAXINFO => {
            let info = lparam.0 as *mut MINMAXINFO;
            if !info.is_null() {
                let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
                unsafe {
                    (*info).ptMinTrackSize.x = (MINIMUM_SIZE.0 * scale).round() as i32;
                    (*info).ptMinTrackSize.y = (MINIMUM_SIZE.1 * scale).round() as i32;
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut()
                    && let Some(target) = &ui.target
                {
                    let _ = unsafe { target.Resize(&D2D_SIZE_U { width: (lparam.0 & 0xFFFF) as u32, height: ((lparam.0 >> 16) & 0xFFFF) as u32 }) };
                }
            });
            unsafe {
                let _ = InvalidateRect(Some(window), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            end_card_slider_drag(true);
            end_sidebar_drag(true);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            end_card_slider_drag(false);
            end_sidebar_drag(false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam, scale());
            card_slider_drag_to(x);
            drag_sidebar_to(x);
            let hover = hit_at(x, y).map(|(index, _)| index);
            let (changed, must_track) = UI.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(ui) = slot.as_mut() else { return (false, false) };
                let changed = ui.hover != hover;
                ui.hover = hover;
                ui.pointer = Some((x, y));
                let must_track = !std::mem::replace(&mut ui.is_tracking_pointer, true);
                (changed, must_track)
            });
            if must_track {
                // To hear when the pointer leaves, so that nothing stays lifted or hovered.
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            tip_moved(window, x, y);
            if changed {
                unsafe {
                    let _ = InvalidateRect(Some(window), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            hide_tip();
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut() {
                    ui.pointer = None;
                    ui.hover = None;
                    ui.is_tracking_pointer = false;
                    ui.tip_candidate = None;
                }
            });
            unsafe {
                let _ = KillTimer(Some(window), TIP_TIMER);
                let _ = InvalidateRect(Some(window), None, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                ANIMATION_TIMER => unsafe {
                    let _ = InvalidateRect(Some(window), None, false);
                },
                TIP_TIMER => show_tip(window),
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETCURSOR if HWND(wparam.0 as *mut _) == window && (lparam.0 & 0xFFFF) == 1 => {
            let mut at = POINT::default();
            let over = unsafe { GetCursorPos(&mut at) }.is_ok() && {
                unsafe {
                    let _ = ScreenToClient(window, &mut at);
                }
                let s = scale();
                hit_at(at.x as f32 / s, at.y as f32 / s).is_some()
            };
            let is_dragging = UI.with(|slot| slot.borrow().as_ref().is_some_and(|ui| ui.is_dragging_sidebar));
            let on_edge = unsafe { GetCursorPos(&mut at) }.is_ok() && {
                unsafe {
                    let _ = ScreenToClient(window, &mut at);
                }
                is_on_sidebar_edge(at.x as f32 / scale())
            };
            let cursor = if is_dragging || on_edge { IDC_SIZEWE } else if over { IDC_HAND } else { IDC_ARROW };
            unsafe {
                let _ = SetCursor(LoadCursorW(None, cursor).ok());
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            hide_tip();
            let (x, y) = point(lparam, scale());
            if is_on_sidebar_edge(x) {
                UI.with(|slot| if let Some(ui) = slot.borrow_mut().as_mut() { ui.is_dragging_sidebar = true; });
                unsafe { SetCapture(window); }
                return LRESULT(0);
            }
            if UI.with(|slot| slot.borrow().as_ref().and_then(|ui| ui.card_slider_rect).is_some_and(|rect| rect.contains(x, y)))
                && begin_card_slider_drag(window, x)
            {
                let _ = unsafe { InvalidateRect(Some(window), None, false) };
                return LRESULT(0);
            }
            let action = hit_at(x, y).map(|(_, action)| action);
            UI.with(|slot| {
                if let Some(ui) = slot.borrow_mut().as_mut() {
                    ui.shows_keyboard_focus = false;
                    let target = action.as_ref().map(|action| match action {
                        Action::StopViewing(server, window) => Action::Open(*server, *window),
                        _ => action.clone(),
                    }).filter(|target| target.navigation().is_some());
                    if target.is_some() || ui.focus_action == Some(Action::Search) {
                        ui.focus_action = target;
                    }
                }
            });
            // Focusing a native HWND sends synchronous focus notifications. Neither UI nor APP may be borrowed.
            unsafe {
                let _ = SetFocus(Some(window));
                let _ = InvalidateRect(Some(window), None, false);
            }
            if let Some(action) = action { act(action); }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            hide_tip();
            let (x, y) = point(lparam, scale());
            match context_at(x, y) {
                Some(Action::ServerMenu(id)) => show_server_menu(window, id, lparam),
                Some(Action::WindowMenu(id, window_id)) => show_window_menu(window, id, window_id, lparam),
                Some(Action::AppMenu(id, bundle_id)) => show_app_menu(window, id, &bundle_id, lparam),
                _ => {}
            }
            LRESULT(0)
        }
        // Sideways movement (a mouse's horizontal component, as a Magic Mouse adds to every vertical swipe) moves the
        // apps strip only while the pointer is over it; elsewhere it must not do anything.
        WM_MOUSEHWHEEL => {
            log_wheel("hwheel", wparam, lparam);
            if is_over_apps_strip(window, lparam) {
                scroll_apps(f32::from((wparam.0 >> 16) as i16) / 120.0 * 80.0);
            }
            LRESULT(0)
        }
        // Shift + wheel scrolls the apps strip sideways, again only over the strip; anywhere else the wheel is vertical.
        WM_MOUSEWHEEL if wparam.0 & 0x0004 != 0 && is_over_apps_strip(window, lparam) => {
            log_wheel("shift-wheel", wparam, lparam);
            scroll_apps(-f32::from((wparam.0 >> 16) as i16) / 120.0 * 80.0);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            log_wheel("wheel", wparam, lparam);
            hide_tip();
            wheel(window, wparam, lparam);
            LRESULT(0)
        }
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND => {
            app::reconnect_all();
            LRESULT(1)
        }
        WM_CLOSE => {
            // With windows of servers open the program goes on in the background (minimized); otherwise it ends.
            if crate::viewer::count() > 0 {
                unsafe {
                    let _ = ShowWindow(window, SW_MINIMIZE);
                }
            } else {
                unsafe {
                    let _ = DestroyWindow(window);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(ui) = UI.with(|slot| slot.borrow_mut().take()) {
                let _ = unsafe { DeleteObject(ui.search_font.into()) };
            }
            app::quit_if_finished();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgCtrlID, GetWindowRect, IsWindowVisible};

    struct NativeWindow(HWND);

    impl Drop for NativeWindow {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn view() -> ServerView {
        let window = |id, app: &str, title: &str| WindowInfo {
            window_id: id, process_id: 1, bundle_id: Some(app.into()), app_name: app.into(), title: title.into(),
            frame: dm_protocol::Rect::new(0.0, 0.0, 100.0, 100.0), close_button_origin: None, close_button_bounds: None,
            button_background: None, display_id: None, is_minimized: None, is_frontmost: None, is_input_blocked: None,
        };
        ServerView {
            id: 1, host: "server.test".into(), port: 4815, name: None, platform: Some(ServerPlatform::Windows),
            state: State::Connected, encoding: None,
            windows: vec![window(3, "Notes", "メモ 📝"), window(2, "Editor", ""), window(1, "Browser", "EDITOR reference")],
            window_sort_order: Default::default(), app_sort_order: Default::default(), window_card_scale: 1.0, server_instance_id: None,
            thumbnails: HashMap::new(), apps: vec![
                LaunchableApp { bundle_id: "editor".into(), name: "Editor".into(), is_running: false, is_in_dock: true, modified_at: None },
                LaunchableApp { bundle_id: "notes".into(), name: "メモ".into(), is_running: false, is_in_dock: true, modified_at: None },
            ], icons: HashMap::new(), open: BTreeSet::new(), launching: BTreeSet::new(), error: None, is_loading_windows: false, lock: None,
            can_unlock: false, is_saved: false, has_saved_code: true, controls_elevated_windows: None, widgets: None,
        }
    }

    #[test]
    fn card_slider_pointer_maps_to_five_percent_steps_within_the_range() {
        let rect = Rect::new(100.0, 0.0, 160.0, 36.0);
        let r = CARD_SLIDER_THUMB_RADIUS;
        assert_eq!(card_slider_percent(rect, 0.0), 50);
        assert_eq!(card_slider_percent(rect, 1000.0), 200);
        assert_eq!(card_slider_percent(rect, rect.x + r), 50);
        assert_eq!(card_slider_percent(rect, rect.x + rect.w - r), 200);
        let middle = card_slider_percent(rect, rect.x + rect.w / 2.0);
        assert_eq!(middle, 125);
        assert!((50..=200).contains(&card_slider_percent(rect, 170.3)) && card_slider_percent(rect, 170.3) % 5 == 0);
    }

    #[test]
    fn card_slider_thumb_fraction_spans_the_range_and_clamps() {
        assert_eq!(card_slider_fraction(0.5), 0.0);
        assert_eq!(card_slider_fraction(2.0), 1.0);
        assert!((card_slider_fraction(1.0) - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(card_slider_fraction(0.1), 0.0);
        assert_eq!(card_slider_fraction(9.0), 1.0);
    }

    #[test]
    fn native_dpi_changes_keep_search_selection_and_update_font_target_and_child_bounds() {
        use windows::Win32::Graphics::Gdi::{GetObjectW, LOGFONTW};
        use windows::Win32::UI::WindowsAndMessaging::{WM_DPICHANGED, WM_GETFONT};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::Japanese, false, false).unwrap();
        let (window, field) = UI.with(|slot| {
            let slot = slot.borrow(); let ui = slot.as_ref().unwrap();
            (NativeWindow(ui.hwnd), ui.search)
        });
        update(vec![view()], Some(1), false);
        unsafe {
            SetWindowTextW(field, w!("Editor メモ 📝")).unwrap();
            SendMessageW(field, 0x00B1, Some(WPARAM(2)), Some(LPARAM(6))); // EM_SETSEL
        }
        UI.with(|slot| paint(slot.borrow_mut().as_mut().unwrap()));
        for dpi in [96u32, 144, 192, 96] {
            let scale = dpi as f32 / 96.0;
            // A synthetic DPI message does not change the monitor's tracking limits.
            // Keep the suggested rectangle within the 1280x720 test desktop at every DPI.
            let rect = RECT { left: 120, top: 100, right: 1020, bottom: 700 };
            // The main handler must not read APP while swapping the font or moving its native children.
            crate::app::with_menu_creation_borrow(|| unsafe {
                SendMessageW(window.0, WM_DPICHANGED, Some(WPARAM(dpi as usize | ((dpi as usize) << 16))), Some(LPARAM((&rect as *const RECT) as isize)));
            });
            assert_eq!(search_text(field), "Editor メモ 📝");
            let (mut start, mut end) = (0u32, 0u32);
            unsafe { SendMessageW(field, 0x00B0, Some(WPARAM((&mut start as *mut u32) as usize)), Some(LPARAM((&mut end as *mut u32) as isize))); }
            assert_eq!((start, end), (2, 6));
            let font = HFONT(unsafe { SendMessageW(field, WM_GETFONT, None, None) }.0 as *mut _);
            let mut info = LOGFONTW::default();
            assert_ne!(unsafe { GetObjectW(font.into(), size_of::<LOGFONTW>() as i32, Some((&mut info as *mut LOGFONTW).cast())) }, 0);
            assert_eq!(info.lfHeight, -(14.0 * scale).round() as i32);
            let mut actual = RECT::default();
            unsafe { GetWindowRect(window.0, &mut actual) }.unwrap();
            assert_eq!((actual.left, actual.top, actual.right, actual.bottom), (rect.left, rect.top, rect.right, rect.bottom));
            UI.with(|slot| {
                let mut slot = slot.borrow_mut(); let ui = slot.as_mut().unwrap();
                assert_eq!(ui.scale, scale);
                paint(ui);
                let (mut x, mut y) = (0.0, 0.0);
                unsafe { ui.target.as_ref().unwrap().GetDpi(&mut x, &mut y); }
                assert_eq!((x, y), (dpi as f32, dpi as f32));
                assert!(ui.navigation.iter().any(|item| item.item.target == Action::Search));
            });
            update_search_field();
            let expected = UI.with(|slot| slot.borrow().as_ref().unwrap().search_bounds.unwrap());
            let mut child = RECT::default();
            unsafe { GetWindowRect(field, &mut child) }.unwrap();
            assert_eq!((child.right - child.left, child.bottom - child.top), (expected.2, expected.3));
        }
    }

    #[test]
    fn nothing_is_selected_until_the_user_picks_a_server() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, false).unwrap();
        update(vec![view()], None, false);
        UI.with(|slot| {
            let mut slot = slot.borrow_mut(); let ui = slot.as_mut().unwrap();
            assert_eq!(ui.selected, None);
            paint(ui);
        });
        update(vec![view()], Some(1), false);
        UI.with(|slot| assert_eq!(slot.borrow().as_ref().unwrap().selected, Some(1)));
    }

    #[test]
    fn native_appearance_changes_preserve_selection_and_use_system_colours_without_mica_in_high_contrast() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, false).unwrap();
        let window = UI.with(|slot| NativeWindow(slot.borrow().as_ref().unwrap().hwnd));
        let first = view(); let mut second = view(); second.id = 2; second.host = "second.test".into();
        update(vec![first.clone(), second.clone()], Some(1), false);
        UI.with(|slot| { slot.borrow_mut().as_mut().unwrap().focus_action = Some(Action::Select(1)); });
        update(vec![second, first], Some(1), false);
        let colours = SystemColors { window: 0x00FFFFFF, text: 0, highlight: 0x00800000, highlight_text: 0x00FFFFFF, disabled: 0x00808080 };
        for (dark, contrast) in [(true, None), (false, Some(colours)), (true, Some(colours)), (false, None)] {
            crate::app::with_menu_creation_borrow(|| apply_appearance(dark, contrast));
            UI.with(|slot| {
                let mut slot = slot.borrow_mut(); let ui = slot.as_mut().unwrap();
                assert_eq!(ui.selected, Some(1));
                assert_eq!(ui.views.iter().map(|view| view.id).collect::<Vec<_>>(), [2, 1]);
                assert_eq!(ui.focus_action, Some(Action::Select(1)));
                assert_eq!(ui.dark, dark);
                assert!(ui.navigation_needs_paint);
                if let Some(c) = contrast {
                    assert!(!ui.mica);
                    let p = appearance_palette(dark, Some(c));
                    assert_eq!((p.background.r, p.background.g, p.background.b, p.background.a), (1.0, 1.0, 1.0, 1.0));
                    assert_eq!((p.text.r, p.text.g, p.text.b, p.text.a), (0.0, 0.0, 0.0, 1.0));
                    assert_eq!((p.selection.r, p.selection.g, p.selection.b, p.selection.a), (0.0, 0.0, 128.0/255.0, 1.0));
                    assert_eq!((p.selection_text.r, p.selection_text.g, p.selection_text.b), (1.0, 1.0, 1.0));
                }
                paint(ui);
                assert!(!ui.hits.is_empty());
            });
        }
        assert!(!set_backdrop(HWND::default(), false), "unsupported/invalid targets keep an opaque background");
        unsafe {
            SendMessageW(window.0, windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE, None, None);
            SendMessageW(window.0, windows::Win32::UI::WindowsAndMessaging::WM_SYSCOLORCHANGE, None, None);
        }
        assert!(UI.with(|slot| slot.borrow().as_ref().unwrap().appearance_pending));
        unsafe { SendMessageW(window.0, WM_REFRESH_APPEARANCE, None, None); }
        assert!(!UI.with(|slot| slot.borrow().as_ref().unwrap().appearance_pending));
    }

    /// Uses real EDIT/WM_COMMAND and production UI/paint functions, without a connection or visible top-level window.
    #[test]
    fn native_search_notifications_filter_hits_and_preserve_catalogs_across_updates() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        for (language, dark) in [(Language::English, false), (Language::Japanese, true)] {
            try_create(language, dark, false).unwrap();
            let (window, field) = UI.with(|slot| {
                let slot = slot.borrow();
                let ui = slot.as_ref().unwrap();
                (NativeWindow(ui.hwnd), ui.search)
            });
            assert!(!unsafe { IsWindowVisible(window.0) }.as_bool());
            assert_eq!(unsafe { GetDlgCtrlID(field) }, ID_SEARCH as i32);
            assert_eq!(search_text(field), "");
            // The prompt is drawn by `search_prompt_proc` from its subclass data (no cue banner since 4af6ad2).
            let mut data = 0usize;
            assert!(unsafe { windows::Win32::UI::Shell::GetWindowSubclass(field, Some(search_prompt_proc), SEARCH_PROMPT_SUBCLASS, Some(&mut data)) }.as_bool());
            assert_ne!(data, 0);
            let prompt = unsafe { &*(data as *const Vec<u16>) };
            assert_eq!(String::from_utf16_lossy(prompt), say(language, main_view::SEARCH_PROMPT));
            update(vec![view()], Some(1), false);
            update_search_field();
            let mut before = RECT::default();
            unsafe { GetWindowRect(field, &mut before) }.unwrap();

            UI.with(|slot| {
                let mut slot = slot.borrow_mut();
                let ui = slot.as_mut().unwrap();
                ui.scroll = 500.0;
                ui.apps_scroll = 80.0;
                ui.hover = Some(0);
                ui.hits.push((Rect::new(0.0, 0.0, 10.0, 10.0), Action::Open(1, 3)));
            });
            // Sending text synchronously notifies the parent. Search must not read APP or hold UI across native text
            // queries/control updates. ASCII case and non-BMP UTF-16 text use this same production route.
            crate::app::with_menu_creation_borrow(|| unsafe { SetWindowTextW(field, w!("  eDiToR  ")) }.unwrap());
            UI.with(|slot| {
                let mut slot = slot.borrow_mut();
                let ui = slot.as_mut().unwrap();
                assert_eq!(ui.search_text, "  eDiToR  ");
                assert_eq!((ui.scroll, ui.apps_scroll, ui.hover), (0.0, 0.0, None));
                assert!(ui.hits.is_empty());
                paint(ui);
                let windows: Vec<_> = ui.hits.iter().filter_map(|(_, action)| if let Action::Open(_, id) = action { Some(*id) } else { None }).collect();
                assert_eq!(windows, [2, 1]);
                let apps: Vec<_> = ui.hits.iter().filter_map(|(_, action)| if let Action::Launch(_, id) = action { Some(id.as_str()) } else { None }).collect();
                assert_eq!(apps, ["editor"]);
                assert_eq!(ui.views[0].windows.len(), 3);
                assert_eq!(ui.views[0].apps.len(), 2);
                assert!(ui.hits.iter().all(|(rect, action)| matches!(action, Action::Select(_) | Action::ServerMenu(_) | Action::Settings | Action::AddServer | Action::ToggleSidebar | Action::ClearSearch) || rect.y >= SEARCH_ROW_HEIGHT));
                ui.scroll = 200.0;
            });
            update_search_field();
            let mut after = RECT::default();
            unsafe { GetWindowRect(field, &mut after) }.unwrap();
            assert_eq!((before.left, before.top, before.right, before.bottom), (after.left, after.top, after.right, after.bottom));

            unsafe { SetWindowTextW(field, w!("メモ 📝")) }.unwrap();
            let mut replacement = view();
            replacement.id = 2;
            update(vec![replacement], Some(2), false);
            UI.with(|slot| {
                let slot = slot.borrow();
                let ui = slot.as_ref().unwrap();
                assert_eq!(ui.search_text, "メモ 📝");
                let search = main_view::CatalogSearch::new(&ui.search_text);
                assert_eq!(search.windows(&ui.views[0].windows)[0].window_id, 3);
            });
            // The right notification ID from the wrong control must have no effect.
            unsafe { SendMessageW(window.0, WM_COMMAND, Some(WPARAM(((EN_CHANGE as usize) << 16) | ID_SEARCH)), Some(LPARAM(window.0.0 as isize))) };
            assert_eq!(UI.with(|slot| slot.borrow().as_ref().unwrap().search_text.clone()), "メモ 📝");
            unsafe { SetWindowTextW(field, w!("no matches")) }.unwrap();
            UI.with(|slot| {
                let mut slot = slot.borrow_mut();
                let ui = slot.as_mut().unwrap();
                paint(ui);
                assert!(ui.hits.iter().all(|(_, action)| !matches!(action, Action::Open(..) | Action::Launch(..))));
            });
            unsafe { SetWindowTextW(field, w!("")) }.unwrap();
            assert!(UI.with(|slot| slot.borrow().as_ref().unwrap().search_text.is_empty()));
            // NativeWindow destroys the hidden HWND and releases UI and the search font before the next iteration.
            drop(window);
            assert!(!exists());
        }
    }

    fn draw_main() {
        UI.with(|slot| paint(slot.borrow_mut().as_mut().unwrap()));
    }

    fn key_message(window: HWND, key: u16) -> MSG {
        MSG { hwnd: window, message: WM_KEYDOWN, wParam: WPARAM(key as usize), ..Default::default() }
    }

    #[test]
    fn native_hiding_search_returns_only_its_own_focus_to_the_list() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, true).unwrap();
        let (window, search) = UI.with(|slot| {
            let slot = slot.borrow(); let ui = slot.as_ref().unwrap();
            (NativeWindow(ui.hwnd), ui.search)
        });
        update(vec![view()], Some(1), false);
        draw_main();
        focus_target(Action::Search);
        assert_eq!(unsafe { GetFocus() }, search);
        update(Vec::new(), None, false);
        crate::app::with_menu_creation_borrow(update_search_field);
        assert_eq!(unsafe { GetFocus() }, window.0);
        assert!(!unsafe { IsWindowVisible(search) }.as_bool());
        assert!(handle_message(&key_message(window.0, VK_TAB.0)));
        assert_ne!(focused_action(), Some(Action::Search));

        // A peer detail hides the field too; an absent focus must remain absent.
        update(vec![view()], Some(1), false);
        draw_main();
        focus_target(Action::Search);
        UI.with(|slot| slot.borrow_mut().as_mut().unwrap().selected_peer = Some("peer.test".into()));
        crate::app::with_menu_creation_borrow(update_search_field);
        assert_eq!(unsafe { GetFocus() }, window.0);
        unsafe { let _ = SetFocus(None); }
        crate::app::with_menu_creation_borrow(update_search_field);
        assert_eq!(unsafe { GetFocus() }, HWND::default());
    }

    #[test]
    fn native_blank_click_leaves_search_and_arrow_navigation_starts_in_the_sidebar() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, true).unwrap();
        let (window, search) = UI.with(|slot| {
            let slot = slot.borrow(); let ui = slot.as_ref().unwrap();
            (NativeWindow(ui.hwnd), ui.search)
        });
        update(vec![view()], Some(1), false);
        draw_main();
        focus_target(Action::Search);
        assert_eq!(unsafe { GetFocus() }, search);
        let scale = scale();
        let mut client = RECT::default();
        unsafe { GetClientRect(window.0, &mut client) }.unwrap();
        let (x, y) = (client.right - 4, client.bottom - 4);
        assert!(hit_at(x as f32 / scale, y as f32 / scale).is_none());
        crate::app::with_menu_creation_borrow(|| unsafe {
            SendMessageW(window.0, WM_LBUTTONDOWN, None, Some(LPARAM((x | y << 16) as isize)));
        });
        assert_eq!(unsafe { GetFocus() }, window.0);
        assert_eq!(focused_action(), None);
        assert!(handle_message(&key_message(window.0, VK_RETURN.0)));
        assert_eq!(unsafe { GetFocus() }, window.0);
        assert!(handle_message(&key_message(window.0, VK_DOWN.0)));
        assert_eq!(focused_action(), Some(Action::Select(1)));
        assert_eq!(unsafe { GetFocus() }, window.0);
    }

    #[test]
    fn native_keyboard_navigation_reveals_all_lists_and_preserves_child_key_handling() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, true).unwrap();
        let (window, search) = UI.with(|slot| {
            let slot = slot.borrow();
            let ui = slot.as_ref().unwrap();
            (NativeWindow(ui.hwnd), ui.search)
        });
        let mut first = view();
        first.apps = (1..=30).map(|id| LaunchableApp {
            bundle_id: format!("app{id}"), name: format!("App {id}"), is_running: false, is_in_dock: true, modified_at: None,
        }).collect();
        first.windows = (1..=30).map(|id| {
            let mut window = first.windows[0].clone();
            window.window_id = id;
            window.title = format!("Window {id}");
            window
        }).collect();
        let mut views = vec![first];
        for id in 2..=30 {
            let mut server = view();
            server.id = id;
            server.state = State::Closed;
            server.windows.clear();
            server.apps.clear();
            views.push(server);
        }
        update(views, Some(1), false);
        draw_main();
        UI.with(|slot| {
            let slot = slot.borrow();
            let ui = slot.as_ref().unwrap();
            for group in [0, 90, 120] {
                assert_eq!(ui.navigation.iter().filter(|item| item.item.group == group).count(), 30);
            }
            assert!(ui.hits.iter().filter(|(_, action)| matches!(action, Action::Open(..))).count() < 30);
        });
        crate::app::with_menu_creation_borrow(|| focus_target(Action::Select(30)));
        draw_main();
        assert!(UI.with(|slot| slot.borrow().as_ref().unwrap().sidebar_scroll > 0.0));
        focus_target(Action::Launch(1, "app30".into()));
        draw_main();
        UI.with(|slot| {
            let slot = slot.borrow();
            let ui = slot.as_ref().unwrap();
            assert!(ui.apps_scroll > 0.0);
            let item = ui.navigation.iter().find(|item| item.item.target == Action::Launch(1, "app30".into())).unwrap();
            let strip = item.clip.unwrap();
            assert!(item.item.bounds.x + item.item.bounds.width <= strip.x + strip.w + 0.1);
            assert!(item.item.bounds.x >= strip.x - 0.1);
        });
        focus_target(Action::Open(1, 30));
        draw_main();
        UI.with(|slot| {
            let slot = slot.borrow();
            let ui = slot.as_ref().unwrap();
            assert!(ui.scroll > 0.0);
            let item = ui.navigation.iter().find(|item| item.item.target == Action::Open(1, 30)).unwrap();
            assert!(item.item.bounds.y >= SEARCH_ROW_HEIGHT - 0.1);
            assert!(item.item.bounds.y < item.viewport.y + item.viewport.h);
        });
        navigate(FocusMove::Tab(false));
        assert_eq!(focused_action(), Some(Action::Select(1)));
        navigate(FocusMove::Tab(true));
        assert_eq!(focused_action(), Some(Action::Open(1, 1)));

        focus_target(Action::Search);
        assert_eq!(unsafe { GetFocus() }, search);
        assert!(!handle_message(&key_message(search, VK_LEFT.0)));
        assert!(!handle_message(&key_message(search, VK_RETURN.0)));
        crate::app::with_menu_creation_borrow(|| assert!(handle_message(&key_message(search, VK_TAB.0))));
        assert_eq!(focused_action(), Some(Action::Refresh(1)));
        assert_eq!(unsafe { GetFocus() }, window.0);
        focus_target(Action::CardSize);
        // The slider is drawn by the list itself: the window keeps focus, and Left/Right change the size (not the target).
        assert_eq!(unsafe { GetFocus() }, window.0);
        let views = UI.with(|slot| slot.borrow().as_ref().unwrap().views.clone());
        assert!(handle_message(&key_message(window.0, VK_RIGHT.0)));
        // This fixture has no App. Replace its empty publish with the catalog a real App would retain.
        update(views, Some(1), false);
        draw_main();
        assert_eq!(focused_action(), Some(Action::CardSize));
        assert!(handle_message(&key_message(window.0, VK_TAB.0)));
        assert_eq!(focused_action(), Some(Action::SortWindows));
        // Keys addressed to another HWND never become list navigation, even while this list owns focus.
        assert!(!handle_message(&key_message(HWND::default(), VK_TAB.0)));

        focus_target(Action::Open(1, 30));
        let mut repeat = key_message(window.0, VK_RETURN.0);
        repeat.lParam = LPARAM(1 << 30);
        assert!(handle_message(&repeat));
        assert_eq!(focused_action(), Some(Action::Open(1, 30)));
        let mut reordered = UI.with(|slot| slot.borrow().as_ref().unwrap().views.clone());
        reordered[0].windows.reverse();
        update(reordered.clone(), Some(1), false);
        draw_main();
        assert_eq!(focused_action(), Some(Action::Open(1, 30)));
        reordered[0].windows.retain(|window| window.window_id != 30);
        update(reordered, Some(1), false);
        assert_eq!(focused_action(), None);

        focus_target(Action::Launch(1, "app30".into()));
        unsafe { SetWindowTextW(search, w!("no matches")) }.unwrap();
        draw_main();
        assert_eq!(focused_action(), None);
        assert!(UI.with(|slot| slot.borrow().as_ref().unwrap().navigation.iter().all(|item|
            !matches!(item.item.target, Action::Open(..) | Action::Launch(..)))));
        assert!(unsafe { IsWindowVisible(window.0) }.as_bool());
    }

    #[test]
    fn keyboard_focus_rejects_recycled_windows_and_new_server_generations() {
        let old = vec![view()];
        let mut next = old.clone();
        let window = Action::Open(1, 3);
        let app = Action::Launch(1, "editor".into());
        assert!(preserves_catalog_focus(&old, &next, &window));
        assert!(preserves_catalog_focus(&old, &next, &app));
        next[0].windows[0].process_id += 1;
        assert!(!preserves_catalog_focus(&old, &next, &window));
        next = old.clone();
        next[0].server_instance_id = Some(uuid::Uuid::from_u128(1));
        assert!(!preserves_catalog_focus(&old, &next, &window));
        assert!(!preserves_catalog_focus(&old, &next, &app));
        assert!(!preserves_catalog_focus(&old, &[], &window));
        assert!(!preserves_catalog_focus(&old, &[], &app));
    }

    #[test]
    fn native_tailnet_peer_selection_survives_catalog_updates_and_rechecks_availability() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().unwrap();
        let _com = Com;
        try_create(Language::English, false, false).unwrap();
        let window = UI.with(|slot| NativeWindow(slot.borrow().as_ref().unwrap().hwnd));
        let peer = |host: &str| Peer { host: host.into(), name: host.into(), addresses: Vec::new(),
            platform: ServerPlatform::Windows, state: ServerState::Available };
        let mut snapshot = Snapshot { peers: vec![peer("saved.test"), peer("new.test")], ..Default::default() };
        crate::peer_discovery::set_snapshot(snapshot.clone());
        let mut server = view();
        server.host = "saved.test".into();
        server.is_saved = true;
        update(vec![server.clone()], Some(1), false);
        update_discovery(snapshot.clone());
        act(Action::SelectPeer("new.test".into()));
        draw_main();
        UI.with(|slot| {
            let slot = slot.borrow();
            let ui = slot.as_ref().unwrap();
            assert!(ui.navigation.iter().any(|item| item.item.target == Action::SelectPeer("new.test".into())));
            assert!(!ui.navigation.iter().any(|item| item.item.target == Action::SelectPeer("saved.test".into())));
            assert!(ui.navigation.iter().any(|item| item.item.target == Action::ConnectPeer("new.test".into())));
            assert!(!ui.navigation.iter().any(|item| matches!(item.item.target, Action::Search | Action::CardSize)));
        });
        update(vec![server], Some(1), false);
        assert_eq!(UI.with(|slot| slot.borrow().as_ref().unwrap().selected_peer.clone()), Some("new.test".into()));
        focus_target(Action::SelectPeer("new.test".into()));
        assert_eq!(focused_action(), Some(Action::SelectPeer("new.test".into())));
        snapshot.peers[1].state = ServerState::Unavailable;
        crate::peer_discovery::set_snapshot(snapshot.clone());
        update_discovery(snapshot);
        draw_main();
        assert!(!UI.with(|slot| slot.borrow().as_ref().unwrap().navigation.iter().any(|item|
            matches!(item.item.target, Action::ConnectPeer(_)))));
        // An old queued click must also check the provider, rather than merely trusting the last drawing.
        act(Action::ConnectPeer("new.test".into()));
        assert!(!crate::add_server::is_open());
        update_discovery(Snapshot::default());
        draw_main();
        assert_eq!(focused_action(), None);
        assert_eq!(UI.with(|slot| slot.borrow().as_ref().unwrap().selected_peer.clone()), Some("new.test".into()));
        assert!(!unsafe { IsWindowVisible(window.0) }.as_bool());
        crate::peer_discovery::set_snapshot(Snapshot::default());
    }
}
