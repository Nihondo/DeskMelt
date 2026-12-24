//! Windows UI Automation element tree reader and action executor.
//! Runs on the server's MTA input thread with short COM timeouts (`100 ms`) and an overall traversal budget (`1.5 s`).

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use dm_protocol::{ElementAction, ElementQuery, ElementScope, ElementSnapshot, Rect, UIElement};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationRangeValuePattern, IUIAutomationScrollItemPattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTogglePattern, IUIAutomationTreeWalker, IUIAutomationValuePattern, TreeScope_Children,
    UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_ExpandCollapsePatternId, UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId, UIA_InvokePatternId, UIA_IsDialogPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsPasswordPropertyId, UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId, UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_RangeValuePatternId, UIA_RangeValueValuePropertyId,
    UIA_ScrollItemPatternId, UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId,
    UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
use windows::core::{BSTR, Interface};

use crate::elements::{
    SnapshotCache, SnapshotWindowKey, effective_max_nodes, normalize_control_type, truncate_value,
};
use crate::win::catalog::Source;
use crate::win::{display, window};

const TOTAL_BUDGET: Duration = Duration::from_millis(1500);
const TIMEOUT_MS: u32 = 100;

struct AutomationContext {
    automation: IUIAutomation,
    cache_request: IUIAutomationCacheRequest,
    control_condition: IUIAutomationCondition,
    walker: IUIAutomationTreeWalker,
}

impl AutomationContext {
    fn new() -> Option<Self> {
        unsafe {
            let automation2: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = automation2.SetConnectionTimeout(TIMEOUT_MS);
            let _ = automation2.SetTransactionTimeout(TIMEOUT_MS);
            let automation: IUIAutomation = automation2.cast().ok()?;
            let cache_request = automation.CreateCacheRequest().ok()?;
            for property in [
                UIA_ControlTypePropertyId,
                UIA_NamePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_HasKeyboardFocusPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_HelpTextPropertyId,
                UIA_IsDialogPropertyId,
                UIA_IsKeyboardFocusablePropertyId,
                UIA_IsInvokePatternAvailablePropertyId,
                UIA_IsTogglePatternAvailablePropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
                UIA_IsValuePatternAvailablePropertyId,
                UIA_IsRangeValuePatternAvailablePropertyId,
                UIA_IsScrollItemPatternAvailablePropertyId,
                UIA_ValueValuePropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_ExpandCollapseExpandCollapseStatePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_RangeValueValuePropertyId,
                UIA_NativeWindowHandlePropertyId,
            ] {
                let _ = cache_request.AddProperty(property);
            }
            let control_condition = automation.ControlViewCondition().ok()?;
            let walker = automation.ControlViewWalker().ok()?;
            Some(Self { automation, cache_request, control_condition, walker })
        }
    }
}

pub struct ElementReader {
    context: Option<AutomationContext>,
    cache: SnapshotCache<IUIAutomationElement>,
}

impl Default for ElementReader {
    fn default() -> Self {
        Self::new()
    }
}

impl ElementReader {
    pub fn new() -> Self {
        Self { context: None, cache: SnapshotCache::new() }
    }

    pub fn invalidate(&mut self, stream_id: u32) {
        self.cache.invalidate(stream_id);
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    pub fn read(
        &mut self,
        stream_id: u32,
        target: Source,
        query: &ElementQuery,
    ) -> Result<ElementSnapshot, String> {
        if self.context.is_none() {
            self.context = AutomationContext::new();
        }
        let ctx = self.context.as_ref().ok_or_else(|| "UI Automation is unavailable on this desktop".to_string())?;
        let deadline = Instant::now() + TOTAL_BUDGET;
        let max_nodes = effective_max_nodes(query.max_nodes);
        let should_cache = query.cache.unwrap_or(true);

        let (key, scale, origin_frame) = target_geometry(target)?;
        let root = match (target, query.at) {
            (Source::Display(_), None) => {
                return Err("Display stream element lookup requires an 'at' coordinate".to_string());
            }
            (Source::Display(_), Some(at)) => {
                let pt = screen_point(origin_frame, at);
                let hit = unsafe { ctx.automation.ElementFromPointBuildCache(pt, &ctx.cache_request) }
                    .map_err(|_| "No accessible element found at the requested coordinate".to_string())?;
                // Verify the hit element resolves cleanly inside a real root window rather than dangling handles.
                let hwnd_val = unsafe { hit.CachedNativeWindowHandle() }.unwrap_or_default();
                if !hwnd_val.is_invalid() && unsafe { GetAncestor(hwnd_val, GA_ROOT) }.is_invalid() {
                    return Err("No accessible element found at the requested coordinate".to_string());
                }
                if query.scope == Some(ElementScope::Window) {
                    let top = top_level_hwnd(&ctx.walker, &hit).ok_or_else(|| {
                        "No window holds the element at the requested coordinate"
                            .to_string()
                    })?;
                    unsafe { ctx.automation.ElementFromHandleBuildCache(top, &ctx.cache_request) }
                        .map_err(|_| "The window at the requested coordinate is not available in UI Automation".to_string())?
                } else {
                    hit
                }
            }
            (Source::Window(hwnd), Some(at)) => {
                let target_hwnd = window::hwnd(hwnd);
                let pt = screen_point(origin_frame, at);
                let hit = unsafe { ctx.automation.ElementFromPointBuildCache(pt, &ctx.cache_request) }
                    .map_err(|_| "No accessible element found at the requested coordinate".to_string())?;
                if !belongs_to_window(&ctx.walker, &hit, target_hwnd) {
                    return Err("No accessible element inside the target window at that coordinate".to_string());
                }
                hit
            }
            (Source::Window(hwnd), None) => {
                let target_hwnd = window::hwnd(hwnd);
                unsafe { ctx.automation.ElementFromHandleBuildCache(target_hwnd, &ctx.cache_request) }
                    .map_err(|_| "Target window is not available in UI Automation".to_string())?
            }
        };

        let mut queue: VecDeque<(IUIAutomationElement, Option<u32>, u32, Vec<IUIAutomationElement>)> = VecDeque::new();
        queue.push_back((root, None, 0, Vec::new()));

        let mut nodes = Vec::new();
        let mut elements = HashMap::new();
        let mut truncated = false;

        while let Some((current, parent_id, depth, mut ancestors)) = queue.pop_front() {
            if Instant::now() >= deadline || nodes.len() >= max_nodes {
                truncated = true;
                break;
            }
            let node_id = nodes.len() as u32;
            let built = build_ui_element(node_id, parent_id, &current, origin_frame, scale);
            nodes.push(built);
            if should_cache {
                elements.insert(node_id, current.clone());
            }

            if query.max_depth.is_some_and(|max| depth >= max) {
                if has_any_child(&ctx.control_condition, &current) {
                    truncated = true;
                }
                continue;
            }
            ancestors.push(current.clone());
            if let Ok(children) =
                unsafe { current.FindAllBuildCache(TreeScope_Children, &ctx.control_condition, &ctx.cache_request) }
                && let Ok(count) = unsafe { children.Length() }
            {
                for idx in 0..count {
                    if let Ok(child) = unsafe { children.GetElement(idx) }
                        && !is_ancestor(&ctx.automation, &ancestors, &child)
                    {
                        queue.push_back((child, Some(node_id), depth + 1, ancestors.clone()));
                    }
                }
            }
        }

        let generation = if should_cache { self.cache.store(stream_id, key, elements) } else { 0 };
        Ok(ElementSnapshot { generation, nodes, truncated })
    }

    pub fn lookup(
        &mut self,
        stream_id: u32,
        generation: u64,
        element_id: u32,
        current_target: Source,
    ) -> Result<IUIAutomationElement, String> {
        let (key, _, _) = target_geometry(current_target)?;
        self.cache.lookup(stream_id, generation, element_id, key).cloned().map_err(|e| e.message().to_string())
    }
}

pub fn perform_action(element: &IUIAutomationElement, action: &ElementAction) -> Result<(), String> {
    if unsafe { element.CurrentIsEnabled() }.is_ok_and(|enabled| !enabled.as_bool()) {
        return Err("Target element is disabled".to_string());
    }
    match action {
        ElementAction::Press {} => {
            if let Ok(pattern) = unsafe { element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) } {
                unsafe { pattern.Invoke() }.map_err(|e| format!("Invoke failed: {e}"))
            } else if let Ok(pattern) =
                unsafe { element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) }
            {
                unsafe { pattern.Toggle() }.map_err(|e| format!("Toggle failed: {e}"))
            } else if let Ok(pattern) =
                unsafe { element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) }
            {
                unsafe { pattern.Select() }.map_err(|e| format!("Select failed: {e}"))
            } else {
                Err("Element does not support Press".to_string())
            }
        }
        ElementAction::Focus {} => unsafe { element.SetFocus() }.map_err(|e| format!("SetFocus failed: {e}")),
        ElementAction::SetValue { value } => {
            if let Ok(pattern) = unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) } {
                let text = BSTR::from(value.as_str());
                unsafe { pattern.SetValue(&text) }.map_err(|e| format!("SetValue failed: {e}"))
            } else if let Ok(num) = value.parse::<f64>()
                && let Ok(pattern) =
                    unsafe { element.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) }
            {
                unsafe { pattern.SetValue(num) }.map_err(|e| format!("Range SetValue failed: {e}"))
            } else {
                Err("Element does not support SetValue".to_string())
            }
        }
        ElementAction::Toggle {} => {
            let pattern = unsafe { element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) }
                .map_err(|_| "Element does not support Toggle".to_string())?;
            unsafe { pattern.Toggle() }.map_err(|e| format!("Toggle failed: {e}"))
        }
        ElementAction::Expand {} => {
            let pattern =
                unsafe { element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) }
                    .map_err(|_| "Element does not support Expand".to_string())?;
            unsafe { pattern.Expand() }.map_err(|e| format!("Expand failed: {e}"))
        }
        ElementAction::Collapse {} => {
            let pattern =
                unsafe { element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) }
                    .map_err(|_| "Element does not support Collapse".to_string())?;
            unsafe { pattern.Collapse() }.map_err(|e| format!("Collapse failed: {e}"))
        }
        ElementAction::Select {} => {
            let pattern =
                unsafe { element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) }
                    .map_err(|_| "Element does not support Select".to_string())?;
            unsafe { pattern.Select() }.map_err(|e| format!("Select failed: {e}"))
        }
        ElementAction::ShowMenu {} => Err("ShowMenu action is not supported directly by Windows UI Automation".to_string()),
        ElementAction::Increment {} => step_range(element, 1.0),
        ElementAction::Decrement {} => step_range(element, -1.0),
        ElementAction::ScrollIntoView {} => {
            let pattern = unsafe { element.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) }
                .map_err(|_| "Element does not support ScrollIntoView".to_string())?;
            unsafe { pattern.ScrollIntoView() }.map_err(|e| format!("ScrollIntoView failed: {e}"))
        }
    }
}

fn step_range(element: &IUIAutomationElement, sign: f64) -> Result<(), String> {
    let pattern = unsafe { element.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) }
        .map_err(|_| "Element does not support RangeValue stepping".to_string())?;
    let current = unsafe { pattern.CurrentValue() }.map_err(|e| format!("RangeValue read failed: {e}"))?;
    let step = unsafe { pattern.CurrentSmallChange() }.unwrap_or(1.0).max(1e-6);
    unsafe { pattern.SetValue(current + sign * step) }.map_err(|e| format!("RangeValue update failed: {e}"))
}

fn target_geometry(target: Source) -> Result<(SnapshotWindowKey, f64, RECT), String> {
    match target {
        Source::Window(hwnd) => {
            let summary = window::WindowSummary::of(window::hwnd(hwnd));
            let frame = summary.frame;
            if frame.right <= frame.left || frame.bottom <= frame.top {
                return Err("Target window has empty bounds".to_string());
            }
            let key = SnapshotWindowKey {
                is_display: false,
                handle: hwnd,
                frame: (frame.left, frame.top, frame.right, frame.bottom),
            };
            Ok((key, summary.scale(), frame))
        }
        Source::Display(monitor) => {
            let found = display::list()
                .into_iter()
                .find(|d| d.monitor == monitor)
                .ok_or_else(|| "Target display is no longer available".to_string())?;
            let key = SnapshotWindowKey {
                is_display: true,
                handle: monitor,
                frame: (found.frame.left, found.frame.top, found.frame.right, found.frame.bottom),
            };
            Ok((key, found.scale, found.frame))
        }
    }
}

fn screen_point(frame: RECT, at: dm_protocol::NormalizedPoint) -> POINT {
    let width = f64::from((frame.right - frame.left).max(1));
    let height = f64::from((frame.bottom - frame.top).max(1));
    POINT {
        x: (f64::from(frame.left) + at.x.clamp(0.0, 1.0) * width).round() as i32,
        y: (f64::from(frame.top) + at.y.clamp(0.0, 1.0) * height).round() as i32,
    }
}

/// The top-level window that holds `element`: the root (`GA_ROOT`) of the nearest ancestor, or of the element itself,
/// that has a native window handle.
fn top_level_hwnd(walker: &IUIAutomationTreeWalker, element: &IUIAutomationElement) -> Option<HWND> {
    let mut current = Some(element.clone());
    for _ in 0..64 {
        let node = current?;
        if let Ok(hwnd) = unsafe { node.CurrentNativeWindowHandle() }
            && !hwnd.is_invalid()
        {
            let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
            if !root.is_invalid() {
                return Some(root);
            }
        }
        current = unsafe { walker.GetParentElement(&node) }.ok();
    }
    None
}

fn belongs_to_window(walker: &IUIAutomationTreeWalker, element: &IUIAutomationElement, target: HWND) -> bool {
    let mut current = Some(element.clone());
    for _ in 0..32 {
        let Some(node) = current else { return false };
        if let Ok(hwnd) = unsafe { node.CurrentNativeWindowHandle() }
            && !hwnd.is_invalid()
        {
            return hwnd == target || unsafe { GetAncestor(hwnd, GA_ROOT) } == target;
        }
        current = unsafe { walker.GetParentElement(&node) }.ok();
    }
    false
}

fn is_ancestor(automation: &IUIAutomation, ancestors: &[IUIAutomationElement], candidate: &IUIAutomationElement) -> bool {
    ancestors.iter().any(|existing| unsafe { automation.CompareElements(existing, candidate) }.is_ok_and(|same| same.as_bool()))
}

fn has_any_child(condition: &IUIAutomationCondition, element: &IUIAutomationElement) -> bool {
    unsafe { element.FindFirst(TreeScope_Children, condition) }.is_ok()
}

fn cached_bool(element: &IUIAutomationElement, id: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID) -> bool {
    unsafe { element.GetCachedPropertyValue(id) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

fn non_empty_bstr(value: windows::core::Result<BSTR>) -> Option<String> {
    let text = value.ok()?.to_string();
    (!text.is_empty()).then_some(text)
}

fn build_ui_element(
    id: u32,
    parent: Option<u32>,
    element: &IUIAutomationElement,
    origin: RECT,
    scale: f64,
) -> UIElement {
    let control_type = unsafe { element.CachedControlType() }.map_or(0, |c| c.0);
    let is_dialog = cached_bool(element, UIA_IsDialogPropertyId);
    let role = normalize_control_type(control_type, is_dialog).to_string();
    let platform_role = format!("UIA_{control_type}");

    let is_password = unsafe { element.CachedIsPassword() }.is_ok_and(|b| b.as_bool());
    let name = non_empty_bstr(unsafe { element.CachedName() });
    let identifier = non_empty_bstr(unsafe { element.CachedAutomationId() });
    let description = non_empty_bstr(unsafe { element.CachedHelpText() });
    let is_enabled = unsafe { element.CachedIsEnabled() }.is_ok_and(|b| b.as_bool());
    let is_focused = unsafe { element.CachedHasKeyboardFocus() }.ok().map(|b| b.as_bool());

    let bounds = unsafe { element.CachedBoundingRectangle() }.unwrap_or_default();
    let frame = Rect::new(
        f64::from(bounds.left - origin.left) / scale,
        f64::from(bounds.top - origin.top) / scale,
        f64::from((bounds.right - bounds.left).max(0)) / scale,
        f64::from((bounds.bottom - bounds.top).max(0)) / scale,
    );

    let has_toggle = cached_bool(element, UIA_IsTogglePatternAvailablePropertyId);
    let has_expand = cached_bool(element, UIA_IsExpandCollapsePatternAvailablePropertyId);
    let has_selection = cached_bool(element, UIA_IsSelectionItemPatternAvailablePropertyId);
    let has_value = cached_bool(element, UIA_IsValuePatternAvailablePropertyId);
    let has_range = cached_bool(element, UIA_IsRangeValuePatternAvailablePropertyId);
    let has_invoke = cached_bool(element, UIA_IsInvokePatternAvailablePropertyId);
    let has_scroll_item = cached_bool(element, UIA_IsScrollItemPatternAvailablePropertyId);
    let is_focusable = cached_bool(element, UIA_IsKeyboardFocusablePropertyId);

    let is_checked = has_toggle
        .then(|| {
            unsafe { element.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId) }
                .ok()
                .and_then(|v| i32::try_from(&v).ok())
                .and_then(|state| match state {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                })
        })
        .flatten();

    let is_expanded = has_expand
        .then(|| {
            unsafe { element.GetCachedPropertyValue(UIA_ExpandCollapseExpandCollapseStatePropertyId) }
                .ok()
                .and_then(|v| i32::try_from(&v).ok())
                .and_then(|state| match state {
                    0 => Some(false),
                    1 | 2 => Some(true),
                    _ => None,
                })
        })
        .flatten();

    let is_selected = has_selection
        .then(|| {
            unsafe { element.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId) }
                .ok()
                .and_then(|v| bool::try_from(&v).ok())
        })
        .flatten();

    let value = if is_password {
        None
    } else if has_value {
        unsafe { element.GetCachedPropertyValue(UIA_ValueValuePropertyId) }
            .ok()
            .and_then(|v| BSTR::try_from(&v).ok())
            .map(|b| b.to_string())
            .filter(|s| !s.is_empty())
            .map(|s| truncate_value(&s))
    } else if has_range {
        unsafe { element.GetCachedPropertyValue(UIA_RangeValueValuePropertyId) }
            .ok()
            .and_then(|v| f64::try_from(&v).ok())
            .map(|n| truncate_value(&n.to_string()))
    } else {
        None
    };

    let mut actions = Vec::new();
    if has_invoke {
        actions.push(ElementAction::Press {});
    }
    if is_focusable {
        actions.push(ElementAction::Focus {});
    }
    if has_value && !is_password {
        actions.push(ElementAction::SetValue { value: String::new() });
    }
    if has_toggle {
        actions.push(ElementAction::Toggle {});
    }
    if has_expand {
        actions.push(ElementAction::Expand {});
        actions.push(ElementAction::Collapse {});
    }
    if has_selection {
        actions.push(ElementAction::Select {});
    }
    if has_range {
        actions.push(ElementAction::Increment {});
        actions.push(ElementAction::Decrement {});
    }
    if has_scroll_item {
        actions.push(ElementAction::ScrollIntoView {});
    }

    UIElement {
        id,
        parent,
        role,
        platform_role,
        name,
        value,
        identifier,
        description,
        frame,
        is_enabled,
        is_focused,
        is_selected,
        is_checked,
        is_expanded,
        actions,
    }
}
