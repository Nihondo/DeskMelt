//! Where a window's text caret is (`CaretLocator` on the Mac), for clients that keep it above their software
//! keyboard or put the text being composed with their own input method there. Apps that draw text with Win32
//! controls or RichEdit (Notepad, Office, dialogs) show the system caret, which `GetGUIThreadInfo` reports; apps that
//! draw their own are asked through UI Automation's `TextPattern2` caret range (Explorer's address and search boxes,
//! XAML text boxes), the MSAA caret object (`OBJID_CARET`, which Chromium keeps for magnifiers), and `TextPattern`'s
//! selection (M-43). Terminals that do none of these get none.

use std::cell::OnceCell;

use dm_core::caret::{self as pick, Bounds};
use dm_protocol::Rect;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, SAFEARRAY};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{VARIANT, VT_R8};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, CUIAutomation8, IAccessible, IUIAutomation, IUIAutomation2, IUIAutomationElement,
    IUIAutomationTextPattern, IUIAutomationTextPattern2, IUIAutomationTextRange, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_EditControlTypeId, UIA_FontSizeAttributeId,
    UIA_TEXTATTRIBUTE_ID, UIA_TextPattern2Id, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, GA_ROOT, GUITHREADINFO, GetAncestor, GetGUIThreadInfo, OBJID_CARET,
};
use windows::core::{BOOL, Interface};

use super::window;

/// How far up from the focused element its window is looked for.
const MAX_ANCESTORS: usize = 64;

thread_local! {
    /// Created on the input thread (MTA) the first time a caret is asked for and kept there.
    static AUTOMATION: OnceCell<Option<IUIAutomation>> = const { OnceCell::new() };
}

/// Where the caret is and the size of the text there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    /// Points from the top-left corner of the window's visible frame.
    pub rect: Rect,
    /// Points (as the client's), from UI Automation; None when the app does not tell.
    pub font_size: Option<f64>,
}

/// The caret, or None when nothing tells where it is in this window. Without a caret, a small focused text field
/// stands for it as a whole (an empty field: the characters around the caret are what usually tell where it is).
pub fn caret(target: HWND) -> Option<Caret> {
    let summary = window::WindowSummary::of(target);
    let element = OnceCell::new();
    let element = || element.get_or_init(|| focused_text(&summary, target)).as_ref();
    // Measured on 2026-11-04 with a throwaway probe: Explorer's boxes answer `TextPattern2` only; Edge has no
    // `TextPattern2`, and its address bar's `TextPattern` selection stays at the start while the MSAA caret follows.
    let (x, y, width, height) = system_caret(&summary, target)
        .or_else(|| element().and_then(pattern2_caret))
        .or_else(|| msaa_caret(&summary, target))
        .or_else(|| element().and_then(selection_caret))
        .or_else(|| element().and_then(|element| field_bounds(element, &summary)))?;
    let frame = summary.frame;
    let inside = x + width >= f64::from(frame.left)
        && x <= f64::from(frame.right)
        && y + height >= f64::from(frame.top)
        && y <= f64::from(frame.bottom);
    if !inside || height <= 0.0 {
        return None;
    }
    let scale = summary.scale();
    let points = |pixels: f64| (pixels / scale).round();
    let rect = Rect::new(
        points(x - f64::from(frame.left)),
        points(y - f64::from(frame.top)),
        points(width.max(1.0)),
        points(height),
    );
    Some(Caret { rect, font_size: element().and_then(font_size).map(pick::font_points) })
}

/// The GUI state of the window's thread (focus and system caret).
fn thread_info(summary: &window::WindowSummary) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(summary.thread_id, &mut info) }.ok()?;
    Some(info)
}

/// The system caret of the window's thread, in screen pixels, when it is in this window.
fn system_caret(summary: &window::WindowSummary, target: HWND) -> Option<Bounds> {
    let info = thread_info(summary)?;
    let caret_window = info.hwndCaret;
    if caret_window.is_invalid() || unsafe { GetAncestor(caret_window, GA_ROOT) } != target {
        return None;
    }
    let mut origin = POINT { x: info.rcCaret.left, y: info.rcCaret.top };
    if !unsafe { ClientToScreen(caret_window, &mut origin) }.as_bool() {
        return None;
    }
    let (width, height) = (info.rcCaret.right - info.rcCaret.left, info.rcCaret.bottom - info.rcCaret.top);
    (height > 0).then(|| (f64::from(origin.x), f64::from(origin.y), f64::from(width), f64::from(height)))
}

/// The focused UI Automation element, when it is in this window.
fn focused_text(summary: &window::WindowSummary, target: HWND) -> Option<IUIAutomationElement> {
    let automation = AUTOMATION.with(|cell| cell.get_or_init(make_automation).clone())?;
    unsafe {
        let element = automation.GetFocusedElement().ok()?;
        (u32::try_from(element.CurrentProcessId().ok()?).ok()? == summary.process_id
            && is_in_window(&automation, &element, target))
        .then_some(element)
    }
}

/// `TextPattern2`'s caret range, in screen pixels.
fn pattern2_caret(element: &IUIAutomationElement) -> Option<Bounds> {
    unsafe {
        let pattern = element.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id).ok()?;
        let mut is_active = BOOL::default();
        range_caret(&pattern.GetCaretRange(&mut is_active).ok()?)
    }
}

/// The start of `TextPattern`'s selection, in screen pixels.
fn selection_caret(element: &IUIAutomationElement) -> Option<Bounds> {
    unsafe {
        let pattern = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        let selection = pattern.GetSelection().ok()?;
        if selection.Length().ok()? < 1 {
            return None;
        }
        let range = selection.GetElement(0).ok()?;
        // The caret is at the selection's start: an empty range there.
        range.MoveEndpointByRange(TextPatternRangeEndpoint_End, &range, TextPatternRangeEndpoint_Start).ok()?;
        range_caret(&range)
    }
}

/// An empty range's place: its own bounds, else those of the characters next to it.
fn range_caret(range: &IUIAutomationTextRange) -> Option<Bounds> {
    let rects = rectangles(range);
    if !rects.is_empty() {
        return pick::pick(&rects, None, None);
    }
    unsafe { pick::pick(&[], character(range, 1), character(range, -1)) }
}

/// A text element as a whole, in screen pixels, when it is no more than a third of the window high (a field, not a
/// document: there the caret could be anywhere).
fn field_bounds(element: &IUIAutomationElement, summary: &window::WindowSummary) -> Option<Bounds> {
    unsafe {
        let is_text = element.CurrentControlType().ok() == Some(UIA_EditControlTypeId)
            || element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).is_ok();
        let bounds = element.CurrentBoundingRectangle().ok()?;
        let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        let window_height = summary.frame.bottom - summary.frame.top;
        (is_text && width > 0 && height > 0 && height * 3 < window_height)
            .then(|| (f64::from(bounds.left), f64::from(bounds.top), 1.0, f64::from(height)))
    }
}

/// The font size at the caret in typographic points (`UIA_FontSizeAttributeId` of the selection's start, else of
/// the character there).
fn font_size(element: &IUIAutomationElement) -> Option<f64> {
    unsafe {
        let pattern = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        let selection = pattern.GetSelection().ok()?;
        if selection.Length().ok()? < 1 {
            return None;
        }
        let range = selection.GetElement(0).ok()?;
        range.MoveEndpointByRange(TextPatternRangeEndpoint_End, &range, TextPatternRangeEndpoint_Start).ok()?;
        double_attribute(&range, UIA_FontSizeAttributeId).or_else(|| {
            range.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
            double_attribute(&range, UIA_FontSizeAttributeId)
        })
    }
}

/// A text attribute that is one number (not mixed, not unsupported).
unsafe fn double_attribute(range: &IUIAutomationTextRange, attribute: UIA_TEXTATTRIBUTE_ID) -> Option<f64> {
    let value = unsafe { range.GetAttributeValue(attribute) }.ok()?;
    let inner = unsafe { &value.Anonymous.Anonymous };
    (inner.vt == VT_R8).then(|| unsafe { inner.Anonymous.dblVal }).filter(|size| *size > 0.0)
}

/// The MSAA caret object of the window's focused child window, in screen pixels.
fn msaa_caret(summary: &window::WindowSummary, target: HWND) -> Option<Bounds> {
    let focus = thread_info(summary)?.hwndFocus;
    if focus.is_invalid() || unsafe { GetAncestor(focus, GA_ROOT) } != target {
        return None;
    }
    unsafe {
        let mut object = std::ptr::null_mut();
        AccessibleObjectFromWindow(focus, OBJID_CARET.0 as u32, &IAccessible::IID, &mut object).ok()?;
        if object.is_null() {
            return None;
        }
        let caret = IAccessible::from_raw(object);
        let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
        caret.accLocation(&mut left, &mut top, &mut width, &mut height, &VARIANT::from(CHILDID_SELF as i32)).ok()?;
        (height > 0).then(|| (f64::from(left), f64::from(top), f64::from(width), f64::from(height)))
    }
}

/// Each way of finding the caret on its own, in screen pixels, for diagnostics.
pub fn sources(target: HWND) -> Vec<(&'static str, Option<Bounds>)> {
    let summary = window::WindowSummary::of(target);
    let element = focused_text(&summary, target);
    vec![
        ("system", system_caret(&summary, target)),
        ("TextPattern2", element.as_ref().and_then(pattern2_caret)),
        ("TextPattern", element.as_ref().and_then(selection_caret)),
        ("MSAA", msaa_caret(&summary, target)),
        ("field", element.as_ref().and_then(|element| field_bounds(element, &summary))),
        ("font size", element.as_ref().and_then(font_size).map(|size| (size, 0.0, 0.0, 0.0))),
    ]
}

fn make_automation() -> Option<IUIAutomation> {
    unsafe {
        CoCreateInstance::<_, IUIAutomation2>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            .and_then(|automation| {
                // A hung app must not hold the input thread.
                automation.SetConnectionTimeout(100)?;
                automation.SetTransactionTimeout(100)?;
                automation.cast::<IUIAutomation>()
            })
            .ok()
    }
}

/// Whether the element's nearest window (Chromium's web content has none of its own) belongs to `target`.
unsafe fn is_in_window(automation: &IUIAutomation, element: &IUIAutomationElement, target: HWND) -> bool {
    let Ok(walker) = (unsafe { automation.RawViewWalker() }) else { return false };
    let mut current = element.clone();
    for _ in 0..MAX_ANCESTORS {
        if let Ok(hwnd) = unsafe { current.CurrentNativeWindowHandle() }
            && !hwnd.is_invalid()
        {
            return unsafe { GetAncestor(hwnd, GA_ROOT) } == target;
        }
        match unsafe { walker.GetParentElement(&current) } {
            Ok(parent) => current = parent,
            Err(_) => return false,
        }
    }
    false
}

/// The bounds of the character after (`direction` 1) or before (-1) an empty range, if it has one.
unsafe fn character(caret: &IUIAutomationTextRange, direction: i32) -> Option<Bounds> {
    let range = unsafe { caret.Clone() }.ok()?;
    let (endpoint, count) =
        if direction > 0 { (TextPatternRangeEndpoint_End, 1) } else { (TextPatternRangeEndpoint_Start, -1) };
    if unsafe { range.MoveEndpointByUnit(endpoint, TextUnit_Character, count) }.ok()? == 0 {
        return None;
    }
    rectangles(&range).first().copied()
}

/// `GetBoundingRectangles` as rectangles (doubles in fours; the array is freed here).
fn rectangles(range: &IUIAutomationTextRange) -> Vec<Bounds> {
    let Ok(array) = (unsafe { range.GetBoundingRectangles() }) else { return Vec::new() };
    if array.is_null() {
        return Vec::new();
    }
    let values = unsafe { doubles(array) };
    let _ = unsafe { SafeArrayDestroy(array) };
    pick::rectangles(&values)
}

unsafe fn doubles(array: *mut SAFEARRAY) -> Vec<f64> {
    let (Ok(lower), Ok(upper)) = (unsafe { SafeArrayGetLBound(array, 1) }, unsafe { SafeArrayGetUBound(array, 1) })
    else {
        return Vec::new();
    };
    let Ok(count) = usize::try_from(upper - lower + 1) else { return Vec::new() };
    let mut data = std::ptr::null_mut();
    if count == 0 || unsafe { SafeArrayAccessData(array, &mut data) }.is_err() {
        return Vec::new();
    }
    let values = unsafe { std::slice::from_raw_parts(data.cast::<f64>(), count) }.to_vec();
    let _ = unsafe { SafeArrayUnaccessData(array) };
    values
}
