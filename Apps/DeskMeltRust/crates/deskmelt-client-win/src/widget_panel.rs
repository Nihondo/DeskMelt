//! The server's chosen desktop widgets over the screen (G-102 / W-127; the Mac's `WidgetPanelController`, the iPad's
//! overlay on the stage). One layered window covers the work area of the viewer's monitor: dimmed, with the tiles laid
//! out by `dm_client_core::widget_overlay_layout` and drawn with Direct2D into a DIB that `UpdateLayeredWindow` shows
//! with its alpha. It comes up active, so the keyboard hook sends nothing to the remote window; Esc, a click or another
//! window becoming active closes it. Pictures only: nothing is sent to the widgets.

use std::cell::RefCell;
use std::collections::HashMap;

use dm_client_core::main_view;
use dm_client_core::overlay::Language;
use dm_client_core::widget_overlay_layout;
use dm_protocol::Size;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory1,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, ReleaseDC, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IDC_ARROW, LoadCursorW, RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_KEYDOWN,
    WM_KEYUP, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Result, w};

use crate::app::{self, WidgetView};

/// How far one notch of the wheel scrolls the tiles, in DIPs.
const WHEEL_STEP: f32 = 48.0;

struct Panel {
    hwnd: HWND,
    connection: u32,
    /// The token of this panel's `app::show_widgets`.
    token: u64,
    origin: POINT,
    pixels: SIZE,
    scale: f32,
    language: Language,
    wic: IWICImagingFactory,
    format: IDWriteTextFormat,
    /// The decoded picture of each widget and its revision. Before `target`: a bitmap may hold its render target, which
    /// must be gone before `surface` (review aab214b..ccfcede, agy R5).
    pictures: HashMap<u32, (u64, ID2D1Bitmap)>,
    target: ID2D1DCRenderTarget,
    /// After `target`: fields are dropped in order, and the render target bound to the DC goes before it (agy R25).
    surface: Surface,
    view: WidgetView,
    scroll: f32,
    /// Whether a picture of the panel was shown yet.
    has_drawn: bool,
    /// Opened by Ctrl+Alt+Shift+G whose G is still down: its repeats are no new press until the panel sees the G go up.
    /// The viewer's hook kept that press from Windows, so its first repeat comes with bit 30 clear (W-131, 2026-12-20).
    waits_for_g_up: bool,
}

/// The memory DC and its bitmap the panel is drawn into, given back when it is dropped.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Surface {
    /// A top-down 32-bit bitmap of `pixels` selected into a new memory DC; the DC is deleted again when the bitmap cannot
    /// be made (agy R25).
    fn new(pixels: SIZE) -> Result<Self> {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: pixels.cx,
                    // Top-down rows.
                    biHeight: -pixels.cy,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(dc);
                    return Err(error);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, previous })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

pub fn is_shown() -> bool {
    PANEL.with(|slot| slot.borrow().is_some())
}

/// "Show Widgets" (Ctrl+Alt+Shift+G) on a viewer of `connection`: the panel comes, or goes when it is up. With none chosen
/// the picker comes first and the panel after it (as on the Mac and the iPad). `is_g_down`: it came from the keys, whose
/// G is still held.
pub fn toggle(connection: u32, over: HWND, is_g_down: bool) {
    if is_shown() {
        close();
        return;
    }
    // The picker is up: the widgets come after it, not over it.
    if crate::widget_picker::is_open() {
        return;
    }
    let Some(view) = app::widget_view(connection, None) else { return };
    if view.keys.is_empty() {
        crate::widget_picker::show(connection, over, true);
        return;
    }
    open(connection, over, is_g_down);
}

/// Brings the panel up over the monitor of `over`. `is_g_down`: the G of Ctrl+Alt+Shift+G is still held.
pub fn open(connection: u32, over: HWND, is_g_down: bool) {
    close();
    match create(connection, over) {
        Ok(mut panel) => {
            let hwnd = panel.hwnd;
            // Asked again after the window was made: a release the hook kept meanwhile came before the panel was there to
            // be told (`note_g_up`).
            panel.waits_for_g_up = is_g_down && crate::viewer::hook::holds_reserved(u16::from(b'G'));
            panel.token = app::show_widgets(connection, dm_client_core::widget_refresh::Mode::Overlay);
            PANEL.with(|slot| *slot.borrow_mut() = Some(panel));
            refresh();
            // The connection may have gone meanwhile, which closed the panel and destroyed its window.
            if !is_shown() {
                return;
            }
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Err(error) => dm_win::log!("cannot show the widgets: {error}"),
    }
}

pub fn close() {
    // Taken first: destroying the window deactivates it, which calls this again.
    let Some(panel) = PANEL.with(|slot| slot.borrow_mut().take()) else { return };
    app::hide_widgets(panel.connection, panel.token);
    unsafe {
        let _ = DestroyWindow(panel.hwnd);
    }
}

/// The connection changed: new pictures, another list, or the server gone (the panel then closes).
pub fn refresh() {
    let Some((connection, known)) = PANEL.with(|slot| {
        slot.borrow().as_ref().map(|panel| (panel.connection, panel.pictures.iter().map(|(id, (revision, _))| (*id, *revision)).collect()))
    }) else {
        return;
    };
    let Some(view) = app::widget_view(connection, Some(known)) else {
        close();
        return;
    };
    PANEL.with(|slot| {
        if let Some(panel) = slot.borrow_mut().as_mut() {
            // Most changes of the connection (a window list, statistics) change nothing the panel shows: it is drawn
            // again, the whole monitor of it, only for what it shows (agy R25).
            let has_new_pictures = panel.take_pictures(&view);
            let is_drawn_again = has_new_pictures || !panel.has_drawn || shows_otherwise(&panel.view, &view);
            panel.view = view;
            if is_drawn_again {
                panel.render();
            }
        }
    });
}

/// Whether the panel shows something else for `new` than for `old`, pictures aside.
fn shows_otherwise(old: &WidgetView, new: &WidgetView) -> bool {
    old.is_listed != new.is_listed || old.chosen != new.chosen || old.keys != new.keys
}

fn create(connection: u32, over: HWND) -> Result<Panel> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: w!("DeskMeltWidgets"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let monitor = unsafe { MonitorFromWindow(over, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let work = info.rcWork;
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale = dpi_x.max(96) as f32 / 96.0;
    let origin = POINT { x: work.left, y: work.top };
    let pixels = SIZE { cx: (work.right - work.left).max(1), cy: (work.bottom - work.top).max(1) };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("DeskMeltWidgets"),
            w!("DeskMelt"),
            WS_POPUP,
            origin.x,
            origin.y,
            pixels.cx,
            pixels.cy,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    let made = (|| -> Result<Panel> {
        let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let language = crate::add_server::language();
        let locale = match language {
            Language::English => w!("en-us"),
            Language::Japanese => w!("ja-jp"),
        };
        let format = dm_win::d2d::make_format(&write, w!("Segoe UI"), DWRITE_FONT_WEIGHT_NORMAL, 15.0, locale, true)?;
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            ..Default::default()
        };
        let target = unsafe { factory.CreateDCRenderTarget(&properties)? };
        let surface = Surface::new(pixels)?;
        Ok(Panel {
            hwnd,
            connection,
            token: 0,
            origin,
            pixels,
            scale,
            language,
            wic,
            format,
            target,
            surface,
            pictures: HashMap::new(),
            view: WidgetView::default(),
            scroll: 0.0,
            has_drawn: false,
            waits_for_g_up: false,
        })
    })();
    if made.is_err() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    made
}

impl Panel {
    /// The size the tiles are laid out in, in DIPs.
    fn available(&self) -> Size {
        Size { width: f64::from(self.pixels.cx as f32 / self.scale), height: f64::from(self.pixels.cy as f32 / self.scale) }
    }

    fn layout(&self) -> widget_overlay_layout::Layout {
        let sizes: Vec<Size> = self.view.chosen.iter().map(|widget| widget.size).collect();
        widget_overlay_layout::make(&sizes, self.available())
    }

    /// Decodes the pictures that came with `view` (the others are kept, also the last one of a widget whose new one did not
    /// decode: no blank between two pictures); whether any was taken or let go.
    fn take_pictures(&mut self, view: &WidgetView) -> bool {
        let mut is_changed = false;
        for (window_id, jpeg) in &view.pictures {
            let Some(&revision) = view.revisions.get(window_id) else { continue };
            match self.decode(jpeg) {
                Some(bitmap) => {
                    self.pictures.insert(*window_id, (revision, bitmap));
                    is_changed = true;
                }
                None => dm_win::log!("widget {window_id}: the picture did not decode"),
            }
        }
        let count = self.pictures.len();
        self.pictures.retain(|window_id, _| view.all.iter().any(|widget| widget.window_id == *window_id));
        is_changed || self.pictures.len() != count
    }

    fn decode(&self, jpeg: &[u8]) -> Option<ID2D1Bitmap> {
        unsafe {
            let stream = self.wic.CreateStream().ok()?;
            stream.InitializeFromMemory(jpeg).ok()?;
            let decoder = self.wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let converter = self.wic.CreateFormatConverter().ok()?;
            converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            self.target.CreateBitmapFromWicBitmap(&converter, None).ok()
        }
    }

    fn scroll_by(&mut self, delta: f32) {
        let layout = self.layout();
        let most = (layout.content_size.height - self.available().height).max(0.0) as f32;
        let scroll = (self.scroll + delta).clamp(0.0, most);
        if scroll != self.scroll {
            self.scroll = scroll;
            self.render();
        }
    }

    fn render(&mut self) {
        // A failed drawing is not shown: the last picture of the panel stays (agy R25).
        if let Err(error) = self.draw() {
            dm_win::log!("cannot draw the widgets: {error}");
            return;
        }
        self.has_drawn = true;
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let source = POINT { x: 0, y: 0 };
        if let Err(error) = unsafe {
            UpdateLayeredWindow(self.hwnd, None, Some(&self.origin), Some(&self.pixels), Some(self.surface.dc), Some(&source), COLORREF(0), Some(&blend), ULW_ALPHA)
        } {
            dm_win::log!("cannot show the widgets: {error}");
        }
    }

    fn draw(&mut self) -> Result<()> {
        let target = self.target.clone();
        let bounds = RECT { left: 0, top: 0, right: self.pixels.cx, bottom: self.pixels.cy };
        unsafe {
            target.BindDC(self.surface.dc, &bounds)?;
            target.BeginDraw();
            target.Clear(Some(&color(0.0, 0.0, 0.0, 0.55)));
        }
        let available = self.available();
        let message = if !self.view.is_listed {
            Some(main_view::WIDGETS_LOADING)
        } else if self.view.chosen.is_empty() {
            Some(main_view::WIDGETS_NONE_ON_SERVER)
        } else {
            None
        };
        if let Some(message) = message {
            self.card(main_view::pick(self.language, message), available);
        } else {
            let layout = self.layout();
            self.scroll = self.scroll.min((layout.content_size.height - available.height).max(0.0) as f32);
            let radius = layout.corner_radius as f32;
            for (widget, frame) in self.view.chosen.iter().zip(&layout.frames) {
                let rect = D2D_RECT_F {
                    left: frame.origin.x as f32,
                    top: frame.origin.y as f32 - self.scroll,
                    right: (frame.origin.x + frame.size.width) as f32,
                    bottom: (frame.origin.y + frame.size.height) as f32 - self.scroll,
                };
                let rounded = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
                match self.pictures.get(&widget.window_id) {
                    Some((_, bitmap)) => tile(&target, bitmap, rect, &rounded),
                    None => unsafe {
                        if let Ok(brush) = target.CreateSolidColorBrush(&color(0.3, 0.3, 0.32, 0.9), None) {
                            target.FillRoundedRectangle(&rounded, &brush);
                        }
                    },
                }
            }
        }
        unsafe { target.EndDraw(None, None) }
    }

    /// A message in a card in the middle (loading, or none of the chosen widgets there).
    fn card(&self, text: &str, available: Size) {
        let (width, height) = (360.0f32, 96.0f32);
        let left = (available.width as f32 - width) / 2.0;
        let top = (available.height as f32 - height) / 2.0;
        let rect = D2D_RECT_F { left, top, right: left + width, bottom: top + height };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(brush) = self.target.CreateSolidColorBrush(&color(0.13, 0.13, 0.15, 0.96), None) {
                self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 16.0, radiusY: 16.0 }, &brush);
            }
            if let Ok(brush) = self.target.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 1.0), None) {
                let inner = D2D_RECT_F { left: left + 20.0, top, right: left + width - 20.0, bottom: top + height };
                self.target.DrawText(&wide, &self.format, &inner, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            }
        }
    }
}

/// A widget's picture in its frame, cut to the rounded corner (the corners that arrive black are left out).
fn tile(target: &ID2D1DCRenderTarget, bitmap: &ID2D1Bitmap, rect: D2D_RECT_F, rounded: &D2D1_ROUNDED_RECT) {
    let size = unsafe { bitmap.GetSize() };
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    let properties = D2D1_BITMAP_BRUSH_PROPERTIES {
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    };
    let Ok(brush) = (unsafe { target.CreateBitmapBrush(bitmap, Some(&properties), None) }) else { return };
    let transform = windows_numerics::Matrix3x2::scale((rect.right - rect.left) / size.width, (rect.bottom - rect.top) / size.height)
        * windows_numerics::Matrix3x2::translation(rect.left, rect.top);
    unsafe {
        brush.SetTransform(&transform);
        target.FillRoundedRectangle(rounded, &brush);
    }
}

fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

/// The viewer's hook kept the release of the G that opened the panel from Windows: the panel does not see it.
pub fn note_g_up() {
    PANEL.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(panel) = slot.as_mut()
        {
            panel.waits_for_g_up = false;
        }
    });
}

fn waits_for_g_up() -> bool {
    PANEL.with(|slot| slot.borrow().as_ref().is_some_and(|panel| panel.waits_for_g_up))
}

fn is_show_widgets_chord() -> bool {
    let held = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
    held(VK_CONTROL.0) && held(VK_MENU.0) && held(VK_SHIFT.0)
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => {
            close();
            LRESULT(0)
        }
        // Ctrl+Alt+Shift+G again, as on the Mac: the panel has the keys, so the viewer's hook does not see it (with Alt it
        // comes as a system key). Only a new press: the repeats of the press that opened the panel must not close it
        // (bit 30, the key was already down; review 09b174a..aab214b, agy R8-1), nor its first repeat, which comes with
        // bit 30 clear since the hook kept the press from Windows (`waits_for_g_up`, W-131).
        WM_KEYDOWN | WM_SYSKEYDOWN
            if wparam.0 == usize::from(b'G') && lparam.0 & (1 << 30) == 0 && is_show_widgets_chord() && !waits_for_g_up() =>
        {
            close();
            LRESULT(0)
        }
        WM_KEYUP | WM_SYSKEYUP if wparam.0 == usize::from(b'G') => {
            PANEL.with(|slot| {
                if let Some(panel) = slot.borrow_mut().as_mut() {
                    panel.waits_for_g_up = false;
                }
            });
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // Closed by something else than `close` (the system, the app quitting): the connection stops picturing too.
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        WM_DESTROY => {
            let gone = PANEL.with(|slot| {
                let mut slot = slot.borrow_mut();
                if slot.as_ref().is_some_and(|panel| panel.hwnd == hwnd) { slot.take() } else { None }
            });
            if let Some(panel) = gone {
                app::hide_widgets(panel.connection, panel.token);
            }
            LRESULT(0)
        }
        // Any click closes it (the Mac's panel), as another window becoming active does.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            close();
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            close();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            close();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let notches = f32::from(((wparam.0 >> 16) & 0xFFFF) as u16 as i16) / 120.0;
            PANEL.with(|slot| {
                if let Some(panel) = slot.borrow_mut().as_mut() {
                    panel.scroll_by(-notches * WHEEL_STEP);
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
