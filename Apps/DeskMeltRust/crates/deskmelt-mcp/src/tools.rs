//! MCP tool schemas and execution handlers backed by `RemoteManager`.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dm_client_core::connection::WindowEvent;
use dm_core::clipboard::{PNG as UTI_PNG, TEXT as UTI_TEXT};
use dm_protocol::{
    ClipboardContent, ClipboardRepresentation, ElementScope, InputEvent, MouseButton, NormalizedPoint, Scroll, Size,
    WindowInfo,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::elements::{self, ElementSelector, ElementWaitSpec};
use crate::geometry::{self, PixelRegion, ScreenshotMapping};
use crate::image;
use crate::keys;
use crate::mcp::{McpHandler, ToolDefinition, ToolOutcome};
use crate::regex::Regex;
use crate::remote::{MenuSelector, Remote, RemoteManager, StableWaitQuery, WaitQuery};

/// Upper bound for `screenshot_delay_ms`, so that one call cannot stall the single-threaded server for long.
const MAX_SCREENSHOT_DELAY_MS: u64 = 5_000;

struct ConfigReloader {
    path: PathBuf,
    last_raw: String,
}

/// `McpHandler` exposing DeskMelt's Phase 1 remote window automation tools.
pub struct ToolsHandler {
    manager: RemoteManager,
    default_max_dimension: u32,
    config_reloader: Option<ConfigReloader>,
}

impl ToolsHandler {
    pub fn new(manager: RemoteManager, default_max_dimension: u32) -> Self {
        Self {
            manager,
            default_max_dimension,
            config_reloader: None,
        }
    }

    pub fn from_config_path(config_path: PathBuf) -> Result<(Self, Vec<String>), String> {
        let (loaded, raw) = crate::config::load_from_path_with_raw(&config_path)?;
        let manager = RemoteManager::from_config(&loaded.config)?;
        let handler = Self {
            manager,
            default_max_dimension: loaded.config.max_image_dimension,
            config_reloader: Some(ConfigReloader {
                path: config_path,
                last_raw: raw,
            }),
        };
        Ok((handler, loaded.warnings))
    }

    pub fn manager(&self) -> &RemoteManager {
        &self.manager
    }

    fn reload_if_changed(&mut self) -> Result<(), String> {
        let Some(reloader) = &mut self.config_reloader else {
            return Ok(());
        };
        let raw = std::fs::read_to_string(&reloader.path)
            .map_err(|e| format!("failed to read {}: {e}", reloader.path.display()))?;
        if raw == reloader.last_raw {
            return Ok(());
        }
        let loaded = crate::config::load_from_path_and_raw(&reloader.path, &raw)?;
        self.manager.apply_config(&loaded.config)?;
        self.default_max_dimension = loaded.config.max_image_dimension;
        reloader.last_raw = raw;
        for warning in &loaded.warnings {
            eprintln!("[deskmelt-mcp] warning: {warning}");
        }
        Ok(())
    }
}

impl McpHandler for ToolsHandler {
    fn server_name(&self) -> &str {
        "deskmelt-mcp"
    }

    fn server_version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn instructions(&self) -> Option<&str> {
        Some(
            "Remote Mac/Windows GUI automation scoped to configured DeskMelt allowlists. \
             Start by calling `servers` and `windows` to discover allowed targets. \
             Prefer `snapshot` (to read the accessible UI element tree with refs, roles, names, and actions) \
             followed by `element_action` or `click`/`move` with `ref` or `selector` ({role, name, identifier}) \
             rather than pixel coordinates. \
             When a coordinate `click`, `move`, or `drag` identifies the control at that point, it returns \
             `hitElement` (with `selector` and `hint`); reuse that `selector` or `snapshot` + `element_action` \
             for subsequent interactions with that control instead of repeating pixel clicks. \
             When using pixel coordinates (`x`, `y`), call `screenshot` first. \
             Each returned screenshot includes a `shotId`; pass two IDs to `compare` to inspect pixel diffs \
             or color shifts, and use `record` to capture Annex B H.264/HEVC video for `ffmpeg` frame inspection.",
        )
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        tool_definitions()
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> ToolOutcome {
        if let Err(err) = self.reload_if_changed() {
            return ToolOutcome::error(err);
        }
        match dispatch_tool(&self.manager, self.default_max_dimension, name, arguments) {
            Ok(outcome) => outcome,
            Err(err) => ToolOutcome::error(err),
        }
    }
}

fn dispatch_tool(
    manager: &RemoteManager,
    default_max_dim: u32,
    name: &str,
    args: Value,
) -> Result<ToolOutcome, String> {
    match name {
        "servers" => Ok(ToolOutcome::ok_json(&json!({
            "servers": manager.list_summaries()
        }))),
        "windows" => handle_windows(manager, parse(args)?),
        "apps" => handle_apps(manager, parse(args)?),
        "launch_app" => handle_launch_app(manager, parse(args)?),
        "screenshot" => handle_screenshot(manager, default_max_dim, parse(args)?),
        "compare" => handle_compare(manager, parse(args)?),
        "record" => handle_record(manager, parse(args)?),
        "snapshot" => handle_snapshot(manager, parse(args)?),
        "element_action" => handle_element_action(manager, default_max_dim, parse(args)?),
        "server_logs" => handle_server_logs(manager, parse(args)?),
        "click" => handle_click(manager, default_max_dim, parse(args)?),
        "move" => handle_move(manager, default_max_dim, parse(args)?),
        "drag" => handle_drag(manager, default_max_dim, parse(args)?),
        "scroll" => handle_scroll(manager, default_max_dim, parse(args)?),
        "resize_window" => handle_resize_window(manager, parse(args)?),
        "type" => handle_type(manager, default_max_dim, parse(args)?),
        "key" => handle_key(manager, default_max_dim, parse(args)?),
        "menu" => handle_menu(manager, parse(args)?),
        "press_menu" => handle_press_menu(manager, parse(args)?),
        "wait" => handle_wait(manager, parse(args)?),
        "clipboard" => handle_clipboard(manager, parse(args)?),
        "notifications" => handle_notifications(manager, parse(args)?),
        "open_notification" => handle_open_notification(manager, parse(args)?),
        "send_files" => handle_send_files(manager, parse(args)?),
        "stats" => handle_stats(manager, parse(args)?),
        "close_window" => handle_close_window(manager, parse(args)?),
        "quit_app" => handle_quit_app(manager, parse(args)?),
        "unlock" => handle_unlock(manager, parse(args)?),
        "request_key_frame" => handle_request_key_frame(manager, parse(args)?),
        "release" => handle_release(manager, parse(args)?),
        other => Err(format!("unknown tool: {other}")),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("invalid arguments: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
struct ServerArg {
    #[serde(default)]
    server: Option<String>,
}

#[derive(Deserialize)]
struct WindowsArgs {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    title_regex: Option<String>,
}

fn handle_windows(manager: &RemoteManager, args: WindowsArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let title_re = args.title_regex.as_deref().map(Regex::new).transpose()?;
    let listed = remote.list_windows()?;
    // Taken before the app/title filters so that it names the front window whatever the query. The list already holds
    // only allowed windows, so a front window outside the allowlist shows up as null, never by name.
    let front_window_id = listed.iter().find(|w| w.is_frontmost == Some(true)).map(|w| w.window_id);
    let windows: Vec<WindowInfo> = listed
        .into_iter()
        .filter(|w| {
            let app_ok = args.app.as_deref().is_none_or(|needle| {
                let q = needle.to_ascii_lowercase();
                w.app_name.to_ascii_lowercase().contains(&q)
                    || w.bundle_id
                        .as_deref()
                        .is_some_and(|b| b.to_ascii_lowercase().contains(&q))
            });
            let title_ok = title_re.as_ref().is_none_or(|re| re.is_match(&w.title));
            app_ok && title_ok
        })
        .collect();
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "frontWindowID": front_window_id,
        "windows": windows,
    })))
}

fn handle_apps(manager: &RemoteManager, args: ServerArg) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let apps = remote.list_apps()?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "apps": apps,
    })))
}

#[derive(Deserialize)]
struct LaunchAppArgs {
    #[serde(default)]
    server: Option<String>,
    app: String,
    #[serde(default = "default_true")]
    wait_window: bool,
}

fn default_true() -> bool {
    true
}

fn handle_launch_app(manager: &RemoteManager, args: LaunchAppArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let outcome = remote.launch_app(&args.app, args.wait_window)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "launched": outcome,
    })))
}

#[derive(Deserialize)]
struct RegionArg {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct ScreenshotArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    max_dimension: Option<u32>,
    #[serde(default)]
    region: Option<RegionArg>,
    #[serde(default)]
    include_deskmelt: Option<bool>,
    /// `false` keeps the picture inside the helper (for `compare` by `shotId`) and returns only its metadata.
    #[serde(default)]
    return_image: Option<bool>,
}

fn handle_screenshot(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: ScreenshotArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let max_dim = args.max_dimension.unwrap_or(default_max_dim);
    let region = args.region.map(|r| PixelRegion {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    capture_screenshot_outcome(
        manager,
        &remote,
        args.window_id,
        max_dim,
        region,
        args.include_deskmelt,
        None,
        args.return_image.unwrap_or(true),
    )
}

#[allow(clippy::too_many_arguments)]
fn capture_screenshot_outcome(
    manager: &RemoteManager,
    remote: &Remote,
    window_id: u32,
    max_dimension: u32,
    region: Option<PixelRegion>,
    include_deskmelt: Option<bool>,
    extra_meta: Option<Value>,
    return_image: bool,
) -> Result<ToolOutcome, String> {
    let (raw_png, _key, window, _is_child) =
        remote.request_screenshot_with_options(window_id, include_deskmelt)?;
    let decoded = image::decode_png(&raw_png)?;
    let (full_w, full_h) = (decoded.width, decoded.height);
    let prev = remote.last_screenshot(window_id);

    let crop_norm = match region {
        Some(r) => Some(geometry::region_to_normalized_rect(
            r,
            prev.as_ref(),
            full_w,
            full_h,
        )?),
        None => None,
    };

    let processed = image::process_rgba_screenshot(decoded, crop_norm, max_dimension)?;
    let mapping = ScreenshotMapping {
        image_width: processed.width,
        image_height: processed.height,
        full_width: processed.full_width,
        full_height: processed.full_height,
        norm_origin_x: processed.norm_origin_x,
        norm_origin_y: processed.norm_origin_y,
        norm_width: processed.norm_width,
        norm_height: processed.norm_height,
        window_size: window.frame.size,
    };
    remote.set_last_screenshot(window_id, mapping);
    let shot_id = manager.store_screenshot(&remote.name, window.window_id, processed.rgba);

    let mut meta = json!({
        "shotId": shot_id,
        "server": remote.name,
        "windowID": window.window_id,
        "title": window.title,
        "imageWidth": processed.width,
        "imageHeight": processed.height,
        "fullWidth": processed.full_width,
        "fullHeight": processed.full_height,
        "normRegion": {
            "x": processed.norm_origin_x,
            "y": processed.norm_origin_y,
            "width": processed.norm_width,
            "height": processed.norm_height,
        },
        "windowSizePoints": window.frame.size,
    });
    if window.display_id.is_some() {
        // A display stream hides DeskMelt's own windows unless asked: say so, since they are simply missing otherwise.
        meta["deskmeltWindowsHidden"] = json!(!remote.display_shows_deskmelt(window_id));
    }
    if let Some(extra) = extra_meta {
        meta["action"] = extra;
    }

    if !return_image {
        // The picture stays stored under `shotId` for `compare`; nothing image-shaped goes to the model.
        meta["imageReturned"] = json!(false);
        return Ok(ToolOutcome::ok_json(&meta));
    }

    Ok(ToolOutcome::ok_json_and_png(
        &meta,
        image::encode_base64(&processed.png),
    ))
}

#[derive(Deserialize)]
struct CompareArgs {
    shot_a: String,
    shot_b: String,
    #[serde(default)]
    region: Option<RegionArg>,
    #[serde(default)]
    threshold: Option<u8>,
}

fn handle_compare(manager: &RemoteManager, args: CompareArgs) -> Result<ToolOutcome, String> {
    let a = manager.get_screenshot(&args.shot_a)?;
    let b = manager.get_screenshot(&args.shot_b)?;
    let region = args.region.map(|r| PixelRegion {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    let report = image::compare_rgba(&a.rgba, &b.rgba, region, args.threshold.unwrap_or(0))?;
    Ok(ToolOutcome::ok_json(&json!({
        "shotA": a.id,
        "shotB": b.id,
        "serverA": a.server,
        "windowIdA": a.window_id,
        "serverB": b.server,
        "windowIdB": b.window_id,
        "diff": report,
    })))
}

#[derive(Deserialize)]
struct RecordArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    seconds: Option<f64>,
    #[serde(default)]
    include_deskmelt: Option<bool>,
    #[serde(default)]
    output_path: Option<String>,
}

fn handle_record(manager: &RemoteManager, args: RecordArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let outcome = remote.record_window(
        args.window_id,
        args.seconds.unwrap_or(3.0),
        args.include_deskmelt,
        args.output_path.as_deref(),
    )?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "windowID": args.window_id,
        "recording": outcome,
    })))
}

#[derive(Deserialize)]
struct SnapshotArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    max_depth: Option<u32>,
    #[serde(default)]
    max_nodes: Option<u32>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    nx: Option<f64>,
    #[serde(default)]
    ny: Option<f64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    filter: Option<elements::NodeFilter>,
}

fn handle_snapshot(manager: &RemoteManager, args: SnapshotArgs) -> Result<ToolOutcome, String> {
    let fmt = args.format.as_deref().unwrap_or("text");
    if !matches!(fmt, "text" | "tree" | "json") {
        return Err(format!("unsupported snapshot format '{fmt}'; use 'text' or 'json'"));
    }
    let scope = match args.scope.as_deref() {
        None | Some("element") => None,
        Some("window") => Some(ElementScope::Window),
        Some(other) => return Err(format!("unsupported snapshot scope '{other}'; use 'element' or 'window'")),
    };
    let remote = manager.resolve(args.server.as_deref())?;
    let has_point = args.x.is_some() || args.y.is_some() || args.nx.is_some() || args.ny.is_some();
    let basis = pixel_basis(&remote, args.window_id, args.x.is_some());
    let at = if has_point {
        Some(resolve_point(&remote, args.window_id, args.x, args.y, args.nx, args.ny, false)?)
    } else {
        None
    };
    let (window, generation, nodes, truncated) =
        remote.snapshot_elements(args.window_id, args.max_depth, args.max_nodes, at, scope)?;
    let total_nodes = nodes.len();
    let (nodes, matches) = match args.filter.as_ref().filter(|f| !f.is_empty()) {
        Some(filter) => {
            let (kept, matched) = elements::filter_nodes(&nodes, filter)?;
            (kept, Some(matched))
        }
        None => (nodes, None),
    };
    let tree = elements::format_tree_text(&nodes);
    let mut payload = json!({
        "server": remote.name,
        "windowID": window.window_id,
        "title": window.title,
        "at": at,
        "scope": args.scope,
        "pixelBasis": basis,
        "generation": generation,
        "nodeCount": total_nodes,
        "truncated": truncated,
        "tree": tree,
    });
    if let Some(matches) = matches {
        // The refs of the kept nodes are those of the whole snapshot, so they work with `element_action` / `click`.
        payload["filter"] = json!(args.filter);
        payload["matches"] = json!(matches);
        payload["shownNodes"] = json!(nodes.len());
        if matches == 0 && truncated {
            payload["note"] = json!(
                "No node matched, but the tree was cut off at its node limit, so the element may be further down: \
                 raise `max_nodes`, or point `x`/`y` closer to it (a point roots the tree at the element under it)."
            );
        }
    }
    if fmt == "json" {
        payload["nodes"] = json!(elements::node_views(&nodes));
    }
    Ok(ToolOutcome::ok_json(&payload))
}

#[derive(Deserialize)]
struct ElementActionArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default, rename = "ref", alias = "ref_id")]
    ref_id: Option<String>,
    #[serde(default)]
    selector: Option<ElementSelector>,
    action: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_element_action(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: ElementActionArgs,
) -> Result<ToolOutcome, String> {
    if args.ref_id.is_some() == args.selector.is_some() {
        return Err("provide either `ref` or `selector` (not both)".into());
    }
    let remote = manager.resolve(args.server.as_deref())?;
    let elem_action = elements::parse_action(&args.action, args.value.clone())?;
    let (window, generation, el) = remote.perform_element_action(
        args.window_id,
        args.ref_id.as_deref(),
        args.selector.as_ref(),
        elem_action,
    )?;
    let mut action = json!({
        "ok": true,
        "windowID": window.window_id,
        "generation": generation,
        "elementID": el.id,
        "role": el.role,
        "name": el.name,
        "action": args.action,
    });
    if let Some(id) = el.identifier {
        action["identifier"] = json!(id);
    }
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct ClickArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    nx: Option<f64>,
    #[serde(default)]
    ny: Option<f64>,
    #[serde(default, rename = "ref", alias = "ref_id")]
    ref_id: Option<String>,
    #[serde(default)]
    selector: Option<ElementSelector>,
    #[serde(default)]
    button: Option<String>,
    #[serde(default, alias = "click_count")]
    clicks: Option<i64>,
    #[serde(default)]
    modifiers: Vec<String>,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_click(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: ClickArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let basis = pixel_basis(&remote, args.window_id, args.x.is_some());
    let target = resolve_pointer_target(
        &remote,
        args.window_id,
        args.x,
        args.y,
        args.nx,
        args.ny,
        args.ref_id.as_deref(),
        args.selector.as_ref(),
    )?;
    let pos = target.point;
    let button = parse_button(args.button.as_deref())?;
    let clicks = args.clicks.unwrap_or(1);
    if !(1..=3).contains(&clicks) {
        return Err("clicks must be between 1 and 3".into());
    }
    let platform = remote.server_platform()?;
    let modifiers = keys::parse_modifiers(&args.modifiers, platform)?;

    let mut events = Vec::with_capacity(1 + (clicks as usize) * 2);
    events.push(WindowEvent::Input(InputEvent::MouseMove {
        position: pos,
        modifiers,
    }));
    for count in 1..=clicks {
        events.push(WindowEvent::Input(InputEvent::MouseDown {
            button,
            position: pos,
            click_count: count,
            modifiers,
        }));
        events.push(WindowEvent::Input(InputEvent::MouseUp {
            button,
            position: pos,
            click_count: count,
            modifiers,
        }));
    }

    remote.send_window_events(args.window_id, events, Duration::ZERO)?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "position": pos,
        "clicks": clicks,
    });
    if let Some(b) = basis {
        action["pixelBasis"] = b;
    }
    if let Some(hit) = target.hit_element {
        action["hitElement"] = json!(hit);
    }
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct MoveArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    nx: Option<f64>,
    #[serde(default)]
    ny: Option<f64>,
    #[serde(default, rename = "ref", alias = "ref_id")]
    ref_id: Option<String>,
    #[serde(default)]
    selector: Option<ElementSelector>,
    #[serde(default)]
    modifiers: Vec<String>,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_move(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: MoveArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let basis = pixel_basis(&remote, args.window_id, args.x.is_some());
    let target = resolve_pointer_target(
        &remote,
        args.window_id,
        args.x,
        args.y,
        args.nx,
        args.ny,
        args.ref_id.as_deref(),
        args.selector.as_ref(),
    )?;
    let pos = target.point;
    let platform = remote.server_platform()?;
    let modifiers = keys::parse_modifiers(&args.modifiers, platform)?;
    remote.send_window_events(
        args.window_id,
        vec![WindowEvent::Input(InputEvent::MouseMove {
            position: pos,
            modifiers,
        })],
        Duration::ZERO,
    )?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "position": pos,
    });
    if let Some(b) = basis {
        action["pixelBasis"] = b;
    }
    if let Some(hit) = target.hit_element {
        action["hitElement"] = json!(hit);
    }
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct DragArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    from_x: Option<f64>,
    #[serde(default)]
    from_y: Option<f64>,
    #[serde(default)]
    from_nx: Option<f64>,
    #[serde(default)]
    from_ny: Option<f64>,
    #[serde(default)]
    to_x: Option<f64>,
    #[serde(default)]
    to_y: Option<f64>,
    #[serde(default)]
    to_nx: Option<f64>,
    #[serde(default)]
    to_ny: Option<f64>,
    #[serde(default)]
    button: Option<String>,
    #[serde(default)]
    steps: Option<usize>,
    #[serde(default)]
    modifiers: Vec<String>,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_drag(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: DragArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let basis = pixel_basis(&remote, args.window_id, args.from_x.is_some() || args.to_x.is_some());
    let from = resolve_point(
        &remote,
        args.window_id,
        args.from_x,
        args.from_y,
        args.from_nx,
        args.from_ny,
        false,
    )?;
    let to = resolve_point(
        &remote,
        args.window_id,
        args.to_x,
        args.to_y,
        args.to_nx,
        args.to_ny,
        false,
    )?;
    let button = parse_button(args.button.as_deref())?;
    let steps = args.steps.unwrap_or(8).clamp(1, 60);
    let platform = remote.server_platform()?;
    let modifiers = keys::parse_modifiers(&args.modifiers, platform)?;

    let mut events = Vec::with_capacity(3 + steps);
    events.push(WindowEvent::Input(InputEvent::MouseMove {
        position: from,
        modifiers,
    }));
    events.push(WindowEvent::Input(InputEvent::MouseDown {
        button,
        position: from,
        click_count: 1,
        modifiers,
    }));
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        events.push(WindowEvent::Input(InputEvent::MouseDrag {
            button,
            position: NormalizedPoint {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            },
            modifiers,
        }));
    }
    events.push(WindowEvent::Input(InputEvent::MouseUp {
        button,
        position: to,
        click_count: 1,
        modifiers,
    }));

    let hit_element = remote.probe_element_at(args.window_id, from);
    remote.send_window_events(args.window_id, events, Duration::from_millis(8))?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "from": from,
        "to": to,
        "steps": steps,
    });
    if let Some(b) = basis {
        action["pixelBasis"] = b;
    }
    if let Some(hit) = hit_element {
        action["hitElement"] = json!(hit);
    }
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct ScrollArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    dx: i32,
    #[serde(default)]
    dy: i32,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    nx: Option<f64>,
    #[serde(default)]
    ny: Option<f64>,
    #[serde(default)]
    continuous: bool,
    #[serde(default)]
    modifiers: Vec<String>,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_scroll(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: ScrollArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let basis = pixel_basis(&remote, args.window_id, args.x.is_some());
    let pos = resolve_point(&remote, args.window_id, args.x, args.y, args.nx, args.ny, true)?;
    let platform = remote.server_platform()?;
    let modifiers = keys::parse_modifiers(&args.modifiers, platform)?;
    remote.send_window_events(
        args.window_id,
        vec![WindowEvent::Input(InputEvent::Scroll {
            value: Scroll {
                position: pos,
                delta_x: args.dx,
                delta_y: args.dy,
                is_continuous: args.continuous,
                scroll_phase: 0,
                momentum_phase: 0,
                modifiers,
            },
        })],
        Duration::ZERO,
    )?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "position": pos,
        "dx": args.dx,
        "dy": args.dy,
    });
    if let Some(b) = basis {
        action["pixelBasis"] = b;
    }
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct ResizeWindowArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    width: f64,
    height: f64,
}

/// Asks the server to resize the remote window, as a client window's resize (a Fit on a tablet) does.
fn handle_resize_window(manager: &RemoteManager, args: ResizeWindowArgs) -> Result<ToolOutcome, String> {
    const MAX_POINTS: f64 = 16384.0;
    for (name, value) in [("width", args.width), ("height", args.height)] {
        if !value.is_finite() || value < 1.0 || value > MAX_POINTS {
            return Err(format!("{name} must be between 1 and {MAX_POINTS} points"));
        }
    }
    let remote = manager.resolve(args.server.as_deref())?;
    let is_display = remote
        .list_windows()?
        .iter()
        .any(|w| w.window_id == args.window_id && w.display_id.is_some());
    if is_display {
        return Err("a display stream cannot be resized".into());
    }
    remote.send_window_events(
        args.window_id,
        vec![WindowEvent::Resized(Size::new(args.width, args.height))],
        Duration::ZERO,
    )?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "requestedSize": [args.width, args.height],
    });
    add_input_warning(&remote, &mut action);
    Ok(ToolOutcome::ok_json(&action))
}

#[derive(Deserialize)]
struct TypeArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    text: String,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_type(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: TypeArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let len = args.text.chars().count();
    remote.send_window_events(
        args.window_id,
        vec![WindowEvent::Input(InputEvent::Text { value: args.text })],
        Duration::ZERO,
    )?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "typedChars": len,
    });
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct KeyArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    chord: String,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    screenshot_delay_ms: Option<u64>,
}

fn handle_key(
    manager: &RemoteManager,
    default_max_dim: u32,
    args: KeyArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let platform = remote.server_platform()?;
    let input_events = keys::chord_to_events(&args.chord, platform)?;
    let window_events = input_events.into_iter().map(WindowEvent::Input).collect();
    remote.send_window_events(args.window_id, window_events, Duration::ZERO)?;
    let mut action = json!({
        "ok": true,
        "windowID": args.window_id,
        "chord": args.chord,
    });
    add_input_warning(&remote, &mut action);
    maybe_capture(manager, remote.as_ref(), args.window_id, args.screenshot, args.screenshot_delay_ms, default_max_dim, action)
}

#[derive(Deserialize)]
struct MenuArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    path: Vec<MenuSelector>,
}

fn handle_menu(manager: &RemoteManager, args: MenuArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let items = remote.get_menus(args.window_id, &args.path)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "windowID": args.window_id,
        "items": items,
    })))
}

fn handle_press_menu(manager: &RemoteManager, args: MenuArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let pressed = remote.press_menu(args.window_id, &args.path)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "windowID": args.window_id,
        "pressed": pressed,
    })))
}

#[derive(Deserialize)]
struct WaitArgs {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    window_id: Option<u32>,
    #[serde(default)]
    idle_ms: Option<u64>,
    #[serde(default)]
    title_regex: Option<String>,
    #[serde(default)]
    window_appears_app: Option<String>,
    #[serde(default)]
    window_appears_title_regex: Option<String>,
    #[serde(default)]
    window_gone: bool,
    #[serde(default)]
    element: Option<ElementWaitSpec>,
    /// A transfer started by `send_files` with `wait: false`.
    #[serde(default)]
    transfer_id: Option<u32>,
    /// Wait until the picture of `window_id` has been unchanged for this long.
    #[serde(default)]
    stable_ms: Option<u64>,
    #[serde(default)]
    stable_ratio: Option<f64>,
    #[serde(default)]
    stable_threshold: Option<u8>,
    #[serde(default)]
    stable_region: Option<StableRegionArg>,
    #[serde(default = "default_wait_timeout")]
    timeout_ms: u64,
}

#[derive(Deserialize)]
struct StableRegionArg {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn default_wait_timeout() -> u64 {
    10_000
}

fn handle_wait(manager: &RemoteManager, args: WaitArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    if let Some(stable_ms) = args.stable_ms {
        let window_id = args.window_id.ok_or_else(|| "stable_ms requires window_id".to_string())?;
        let outcome = remote.wait_visually_stable(StableWaitQuery {
            window_id,
            stable_ms,
            max_changed_ratio: args.stable_ratio.unwrap_or(0.0),
            pixel_threshold: args.stable_threshold.unwrap_or(8),
            region: args.stable_region.map(|r| [r.x, r.y, r.width, r.height]),
            timeout_ms: args.timeout_ms,
        })?;
        return Ok(ToolOutcome::ok_json(&json!({
            "server": remote.name,
            "windowID": window_id,
            "wait": outcome,
        })));
    }
    if let Some(transfer_id) = args.transfer_id {
        let (satisfied, waited_ms, transfer) = remote.wait_transfer(transfer_id, args.timeout_ms)?;
        return Ok(ToolOutcome::ok_json(&json!({
            "server": remote.name,
            "wait": { "satisfied": satisfied, "waitedMs": waited_ms, "transfer": transfer },
        })));
    }
    let outcome = remote.wait(WaitQuery {
        window_id: args.window_id,
        idle_ms: args.idle_ms,
        title_regex: args.title_regex.as_deref(),
        appears_app: args.window_appears_app.as_deref(),
        appears_title_regex: args.window_appears_title_regex.as_deref(),
        window_gone: args.window_gone,
        element: args.element.as_ref(),
        timeout_ms: args.timeout_ms,
    })?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "wait": outcome,
    })))
}

#[derive(Deserialize)]
struct ClipboardArgs {
    #[serde(default)]
    server: Option<String>,
    action: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    png_base64: Option<String>,
}

fn handle_clipboard(manager: &RemoteManager, args: ClipboardArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    match args.action.as_str() {
        "get" => {
            let content = remote.get_clipboard()?;
            let Some(c) = content else {
                return Ok(ToolOutcome::ok_json(&json!({
                    "server": remote.name,
                    "hasContent": false,
                })));
            };
            let types: Vec<&str> = c.representations.iter().map(|r| r.uti.as_str()).collect();
            let text = c
                .representations
                .iter()
                .find(|r| r.uti == UTI_TEXT)
                .and_then(|r| std::str::from_utf8(&r.data).ok())
                .map(str::to_string);
            let png_rep = c.representations.iter().find(|r| r.uti == UTI_PNG);
            let meta = json!({
                "server": remote.name,
                "hasContent": true,
                "types": types,
                "text": text,
                "hasPng": png_rep.is_some(),
            });
            if let Some(png) = png_rep {
                Ok(ToolOutcome::ok_json_and_png(
                    &meta,
                    STANDARD.encode(&png.data),
                ))
            } else {
                Ok(ToolOutcome::ok_json(&meta))
            }
        }
        "set" => {
            let mut reps = Vec::new();
            if let Some(text) = args.text {
                reps.push(ClipboardRepresentation {
                    uti: UTI_TEXT.to_string(),
                    data: text.into_bytes(),
                });
            }
            if let Some(b64) = args.png_base64 {
                let bytes = STANDARD
                    .decode(b64.trim())
                    .map_err(|e| format!("invalid png_base64: {e}"))?;
                reps.push(ClipboardRepresentation {
                    uti: UTI_PNG.to_string(),
                    data: bytes,
                });
            }
            if reps.is_empty() {
                return Err("clipboard set requires text and/or png_base64".into());
            }
            let total_bytes: usize = reps.iter().map(|r| r.data.len()).sum();
            if total_bytes > ClipboardContent::MAX_BYTES {
                return Err(format!(
                    "clipboard payload ({total_bytes} bytes) exceeds limit ({} bytes)",
                    ClipboardContent::MAX_BYTES
                ));
            }
            let types: Vec<String> = reps.iter().map(|r| r.uti.clone()).collect();
            remote.set_clipboard(ClipboardContent {
                representations: reps,
            })?;
            Ok(ToolOutcome::ok_json(&json!({
                "server": remote.name,
                "ok": true,
                "types": types,
            })))
        }
        other => Err(format!("clipboard action must be \"get\" or \"set\" (got {other:?})")),
    }
}

fn handle_notifications(manager: &RemoteManager, args: ServerArg) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let notifications = remote.list_notifications()?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "notifications": notifications,
    })))
}

#[derive(Deserialize)]
struct OpenNotificationArgs {
    #[serde(default)]
    server: Option<String>,
    id: u32,
    /// How long to wait for the server's answer, in milliseconds (0: do not wait). Default 20000: the server waits up to
    /// 8 s for the app after pressing the toast and up to 15 s for a launched app's window.
    #[serde(default)]
    timeout_ms: Option<u64>,
}

fn handle_open_notification(
    manager: &RemoteManager,
    args: OpenNotificationArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let timeout = std::time::Duration::from_millis(args.timeout_ms.unwrap_or(20_000).min(60_000));
    let outcome = remote.open_notification(args.id, timeout)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "opened": outcome.notification,
        "result": {
            "answered": outcome.answered,
            "windowID": outcome.window_id,
        },
    })))
}

#[derive(Deserialize)]
struct SendFilesArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    paths: Vec<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    nx: Option<f64>,
    #[serde(default)]
    ny: Option<f64>,
    #[serde(default = "default_true")]
    wait: bool,
}

fn handle_send_files(manager: &RemoteManager, args: SendFilesArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let basis = pixel_basis(&remote, args.window_id, args.x.is_some());
    let pos = resolve_point(&remote, args.window_id, args.x, args.y, args.nx, args.ny, true)?;
    let paths: Vec<PathBuf> = args.paths.into_iter().map(PathBuf::from).collect();
    let outcome = remote.send_files(args.window_id, pos, paths, args.wait)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "position": pos,
        "pixelBasis": basis,
        "transfer": outcome,
    })))
}

#[derive(Deserialize)]
struct StatsArgs {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    window_id: Option<u32>,
    #[serde(default)]
    recent_packets: bool,
}

fn handle_stats(manager: &RemoteManager, args: StatsArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let stats = remote.stats(args.window_id, args.recent_packets)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "streams": stats,
    })))
}

#[derive(Deserialize)]
struct ServerLogsArgs {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    since_seconds: Option<f64>,
    #[serde(default)]
    max_lines: Option<u32>,
    #[serde(default)]
    contains: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

fn handle_server_logs(manager: &RemoteManager, args: ServerLogsArgs) -> Result<ToolOutcome, String> {
    if let Some(seconds) = args.since_seconds
        && (!seconds.is_finite() || seconds < 0.0)
    {
        return Err("since_seconds must be a number of seconds, zero or more".into());
    }
    let remote = manager.resolve(args.server.as_deref())?;
    let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(15_000).clamp(1_000, 20_000));
    let query = dm_protocol::LogQuery { max_lines: args.max_lines, since_seconds: args.since_seconds, contains: args.contains.clone() };
    let (lines, truncated) = remote.server_logs(query, timeout)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "lineCount": lines.len(),
        "truncated": truncated,
        "sinceSeconds": args.since_seconds,
        "contains": args.contains,
        "lines": lines,
    })))
}

#[derive(Deserialize)]
struct CloseWindowArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
}

fn handle_close_window(
    manager: &RemoteManager,
    args: CloseWindowArgs,
) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let closed = remote.close_window(args.window_id)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "closed": closed,
    })))
}

#[derive(Deserialize)]
struct QuitAppArgs {
    #[serde(default)]
    server: Option<String>,
    app: String,
}

fn handle_quit_app(manager: &RemoteManager, args: QuitAppArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let app = remote.quit_app(&args.app)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "quit": app,
    })))
}

#[derive(Deserialize)]
struct RequestKeyFrameArgs {
    #[serde(default)]
    server: Option<String>,
    window_id: u32,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

fn handle_request_key_frame(manager: &RemoteManager, args: RequestKeyFrameArgs) -> Result<ToolOutcome, String> {
    let remote = manager.resolve(args.server.as_deref())?;
    let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(3_000).clamp(100, 20_000));
    let (_, latency) = remote.request_key_frame(args.window_id, timeout)?;
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "windowID": args.window_id,
        "keyFrameArrived": latency.is_some(),
        "latencyMs": latency,
    })))
}

#[derive(Deserialize)]
struct UnlockArgs {
    #[serde(default)]
    server: Option<String>,
    password: String,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

fn handle_unlock(manager: &RemoteManager, args: UnlockArgs) -> Result<ToolOutcome, String> {
    if args.password.is_empty() {
        return Err("password must not be empty".into());
    }
    let remote = manager.resolve(args.server.as_deref())?;
    let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(10_000).clamp(1_000, 30_000));
    let state = remote.unlock(&args.password, timeout)?;
    let is_unlocked = state.as_ref().is_some_and(|s| !s.is_screen_locked);
    Ok(ToolOutcome::ok_json(&json!({
        "server": remote.name,
        "unlocked": is_unlocked,
        "sessionState": state,
    })))
}

fn handle_release(manager: &RemoteManager, args: ServerArg) -> Result<ToolOutcome, String> {
    let released = manager.release(args.server.as_deref())?;
    Ok(ToolOutcome::ok_json(&json!({
        "released": released,
    })))
}

/// Adds the server's input caution (Secure Event Input) to the result of an action that injects keys or clicks.
fn add_input_warning(remote: &Remote, action: &mut Value) {
    let Some(window_id) = action["windowID"].as_u64().and_then(|id| u32::try_from(id).ok()) else { return };
    if let Some(warning) = remote.input_warning(window_id) {
        action["warning"] = json!(warning);
    }
}

/// The size of the picture whose pixel grid `x`/`y` were read against (the window's last screenshot, whose size
/// follows `max_dimension` and any `region`), echoed so that a mismatch with the picture the caller looked at shows.
fn pixel_basis(remote: &Remote, window_id: u32, used_pixels: bool) -> Option<Value> {
    if !used_pixels {
        return None;
    }
    remote
        .last_screenshot(window_id)
        .map(|m| json!({ "imageWidth": m.image_width, "imageHeight": m.image_height }))
}

fn resolve_point(
    remote: &Remote,
    window_id: u32,
    x: Option<f64>,
    y: Option<f64>,
    nx: Option<f64>,
    ny: Option<f64>,
    default_center: bool,
) -> Result<NormalizedPoint, String> {
    match (x, y, nx, ny) {
        (None, None, Some(nxf), Some(nyf)) => geometry::validate_normalized(nxf, nyf),
        (Some(px), Some(py), None, None) => {
            let mapping = remote.last_screenshot(window_id).ok_or_else(|| {
                format!(
                    "no screenshot mapping cached for window {window_id}; call screenshot first or pass nx/ny"
                )
            })?;
            geometry::pixel_to_normalized(px, py, &mapping)
        }
        (None, None, None, None) if default_center => Ok(NormalizedPoint { x: 0.5, y: 0.5 }),
        (None, None, None, None) => Err("coordinates (x, y) or (nx, ny) are required".into()),
        _ => Err("provide either (x, y) pixel coordinates OR (nx, ny) normalized coordinates".into()),
    }
}

struct PointerTarget {
    point: NormalizedPoint,
    hit_element: Option<elements::HitElementInfo>,
}

#[allow(clippy::too_many_arguments)]
fn resolve_pointer_target(
    remote: &Remote,
    window_id: u32,
    x: Option<f64>,
    y: Option<f64>,
    nx: Option<f64>,
    ny: Option<f64>,
    ref_id: Option<&str>,
    selector: Option<&ElementSelector>,
) -> Result<PointerTarget, String> {
    let has_coords = x.is_some() || y.is_some() || nx.is_some() || ny.is_some();
    let modes = (has_coords as u8) + (ref_id.is_some() as u8) + (selector.is_some() as u8);
    if modes != 1 {
        return Err(
            "provide exactly one of coordinates (x/y or nx/ny), `ref`, or `selector`".into(),
        );
    }
    if ref_id.is_some() || selector.is_some() {
        let (window, _gen, el) = remote.resolve_element(window_id, ref_id, selector)?;
        let point = geometry::rect_center_to_normalized(el.frame, window.frame.size)?;
        return Ok(PointerTarget {
            point,
            hit_element: None,
        });
    }
    let point = resolve_point(remote, window_id, x, y, nx, ny, false)?;
    let hit_element = remote.probe_element_at(window_id, point);
    Ok(PointerTarget { point, hit_element })
}

fn parse_button(button: Option<&str>) -> Result<MouseButton, String> {
    match button.unwrap_or("left").to_ascii_lowercase().as_str() {
        "left" => Ok(MouseButton::Left),
        "right" => Ok(MouseButton::Right),
        "other" | "middle" => Ok(MouseButton::Other),
        other => Err(format!("unsupported mouse button: {other}")),
    }
}

fn maybe_capture(
    manager: &RemoteManager,
    remote: &Remote,
    window_id: u32,
    take_screenshot: bool,
    delay_ms: Option<u64>,
    max_dimension: u32,
    action: Value,
) -> Result<ToolOutcome, String> {
    if take_screenshot {
        if let Some(ms) = delay_ms {
            // Let hover fades and other transitions finish before the picture is taken.
            thread::sleep(Duration::from_millis(ms.min(MAX_SCREENSHOT_DELAY_MS)));
        }
        capture_screenshot_outcome(
            manager,
            remote,
            window_id,
            max_dimension,
            None,
            None,
            Some(action),
            true,
        )
    } else {
        Ok(ToolOutcome::ok_json(&action))
    }
}

fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "servers",
            description: "List configured DeskMelt servers, connection state, and safety policy flags. `serverBuild` (once connected, when the server reports it) names the running build: `appVersion`, the running executable's `executableSize` and `executableModifiedAt`, and `startedAt` (Unix seconds), so a stale deployment can be told from a current one.",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "windows",
            description: "List allowlisted remote windows on a DeskMelt server. `frontWindowID` is the window in front of the others (the topmost window of the frontmost app on a Mac, the foreground window on Windows); it is null when the front window is not an allowed one, when DeskMelt itself is in front, or when the server is too old to say. Each window in the list also carries `isFrontmost: true` when it is that one.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "app": { "type": "string", "description": "Case-insensitive substring match on appName or bundleID." },
                    "title_regex": { "type": "string" }
                }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "apps",
            description: "List launchable apps permitted by the server's allow.apps policy.",
            input_schema: json!({
                "type": "object",
                "properties": { "server": { "type": "string" } }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "launch_app",
            description: "Launch an allowlisted app on the remote machine and optionally wait for a window.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "app": { "type": "string", "description": "Bundle ID or app name matching allow.apps." },
                    "wait_window": { "type": "boolean", "default": true }
                },
                "required": ["app"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "screenshot",
            description: "Capture a lossless PNG screenshot of an allowlisted window (auto-opens stream if needed). On a display stream DeskMelt's own windows are hidden unless `include_deskmelt: true`; `deskmeltWindowsHidden` in the result says which it was. Pass `return_image: false` to keep the picture inside the helper and get only its `shotId` and sizes (`imageReturned: false`): use it for before/after comparisons with `compare`, where looking at every picture would cost tokens for nothing.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "max_dimension": { "type": "integer" },
                    "region": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "number" },
                            "y": { "type": "number" },
                            "width": { "type": "number" },
                            "height": { "type": "number" }
                        },
                        "required": ["x", "y", "width", "height"]
                    },
                    "include_deskmelt": {
                        "type": "boolean",
                        "description": "Display streams only (requires allowDisplays): include DeskMelt's own windows in the capture instead of hiding them."
                    },
                    "return_image": {
                        "type": "boolean",
                        "description": "Default true. false: do not return the PNG; the picture stays stored under the returned `shotId` for `compare`."
                    }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "compare",
            description: "Compare two stored screenshots (`shotId` from `screenshot` or `screenshot: true`) pixel-by-pixel over the full image or an optional `region`, returning changed pixel ratio, diff bounding box, and average RGB shift.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "shot_a": { "type": "string", "description": "Baseline screenshot ID (e.g. \"s1\" or \"previous\")." },
                    "shot_b": { "type": "string", "description": "Target screenshot ID (e.g. \"s2\" or \"latest\")." },
                    "region": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "number" },
                            "y": { "type": "number" },
                            "width": { "type": "number" },
                            "height": { "type": "number" }
                        },
                        "required": ["x", "y", "width", "height"]
                    },
                    "threshold": { "type": "integer", "minimum": 0, "maximum": 255, "default": 0, "description": "Max per-channel difference tolerated as unchanged." }
                },
                "required": ["shot_a", "shot_b"]
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "record",
            description: "Record H.264/HEVC Annex B video packets from an allowlisted window or display stream to disk for the requested duration and return ffmpeg frame-extraction commands.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "seconds": { "type": "number", "minimum": 0.1, "maximum": 60.0, "default": 3.0 },
                    "include_deskmelt": {
                        "type": "boolean",
                        "description": "Display streams only (requires allowDisplays): include DeskMelt's own windows instead of hiding them."
                    },
                    "output_path": { "type": "string", "description": "Optional output file path (defaults to a temporary .h264/.h265 file)." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "snapshot",
            description: "Read the accessible UI element tree of a window and assign `ref` IDs (`e1`, `e2`, ...) for `element_action`, `click`, or `move`. Read-only; does not activate the window. With a point (`x`/`y` pixels from the last screenshot, or `nx`/`ny` normalized) the tree is rooted at the deepest element under that point instead of the whole window; this is the only way to read inside a display stream (`max_depth` then counts from that element, so a leaf control gives a single node). Add `scope: \"window\"` on a display stream to get the whole window under the point instead.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "max_depth": { "type": "integer", "minimum": 0 },
                    "max_nodes": { "type": "integer", "minimum": 1, "maximum": 2000 },
                    "format": { "type": "string", "enum": ["text", "json"], "default": "text" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nx": { "type": "number" },
                    "ny": { "type": "number" },
                    "filter": {
                        "type": "object",
                        "description": "Keep only the nodes that match every given field, plus the ancestors leading to them (their `ref`s stay valid). Makes a big window readable: `{\"role\":\"button\",\"nameRegex\":\"Save|保存\"}`. `matches` and `shownNodes` in the result say what was kept; `nodeCount` is the whole snapshot.",
                        "properties": {
                            "role": { "type": "string" },
                            "nameRegex": { "type": "string", "description": "Searched in the name, description and value." },
                            "identifier": { "type": "string" }
                        }
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["element", "window"],
                        "default": "element",
                        "description": "With a point on a display stream: `window` returns the whole tree of the window under the point (the way to read a window through a display), instead of only the element under it. Needs a display stream and a point; a point on something that is not in a window, such as the macOS menu bar, fails. A point on the Windows taskbar returns the taskbar window."
                    }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "element_action",
            description: "Perform an accessibility action (`press`, `toggle`, `expand`, `collapse`, `select`, `focus`, `setValue`, `increment`, `decrement`, `scrollIntoView`) on a UI element identified by `ref` or `selector`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "ref": { "type": "string", "description": "Element ref from the latest `snapshot`, e.g. \"e1\"." },
                    "selector": {
                        "type": "object",
                        "description": "Match an element without a prior `snapshot` (or use `selector` returned by `hitElement`).",
                        "properties": {
                            "role": { "type": "string" },
                            "name": { "type": "string" },
                            "identifier": { "type": "string" }
                        }
                    },
                    "action": {
                        "type": "string",
                        "enum": ["press", "toggle", "expand", "collapse", "select", "focus", "setValue", "increment", "decrement", "scrollIntoView"]
                    },
                    "value": { "type": "string", "description": "Required when action is `setValue`." },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id", "action"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "click",
            description: "Click inside a window using `ref`, `selector`, last-screenshot pixels (x, y), or normalized coordinates (nx, ny). Pixel/normalized clicks return `hitElement` when an accessible control is identified under the cursor so follow-up calls can use its selector/name. `x`/`y` are pixels of this window's last screenshot, so they follow its `max_dimension` and `region`; the result's `pixelBasis` gives the picture size they were read against (use `nx`/`ny` to avoid depending on a screenshot).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nx": { "type": "number" },
                    "ny": { "type": "number" },
                    "ref": { "type": "string", "description": "Element ref from `snapshot` (clicks element center)." },
                    "selector": {
                        "type": "object",
                        "description": "Accessible selector (`role`, `name`, `identifier`) to resolve and click element center.",
                        "properties": {
                            "role": { "type": "string" },
                            "name": { "type": "string" },
                            "identifier": { "type": "string" }
                        }
                    },
                    "button": { "type": "string", "enum": ["left", "right", "other"] },
                    "clicks": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "modifiers": { "type": "array", "items": { "type": "string" } },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "move",
            description: "Move the remote pointer within a window using `ref`, `selector`, (x, y), or (nx, ny). Coordinate moves return `hitElement` when an accessible control is under the pointer. `x`/`y` are pixels of this window's last screenshot, so they follow its `max_dimension` and `region`; the result's `pixelBasis` gives the picture size they were read against (use `nx`/`ny` to avoid depending on a screenshot).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nx": { "type": "number" },
                    "ny": { "type": "number" },
                    "ref": { "type": "string" },
                    "selector": {
                        "type": "object",
                        "properties": {
                            "role": { "type": "string" },
                            "name": { "type": "string" },
                            "identifier": { "type": "string" }
                        }
                    },
                    "modifiers": { "type": "array", "items": { "type": "string" } },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "drag",
            description: "Drag the mouse from (from_x/y or from_nx/ny) to (to_x/y or to_nx/ny) inside a window. Pixel coordinates are read against the window's last screenshot; the result's `pixelBasis` gives its size.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "from_x": { "type": "number" },
                    "from_y": { "type": "number" },
                    "from_nx": { "type": "number" },
                    "from_ny": { "type": "number" },
                    "to_x": { "type": "number" },
                    "to_y": { "type": "number" },
                    "to_nx": { "type": "number" },
                    "to_ny": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "other"] },
                    "steps": { "type": "integer", "minimum": 1, "maximum": 60 },
                    "modifiers": { "type": "array", "items": { "type": "string" } },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "scroll",
            description: "Send a scroll event inside a window (defaults to center if coordinates omitted). `x`/`y` are pixels of this window's last screenshot, so they follow its `max_dimension` and `region`; the result's `pixelBasis` gives the picture size they were read against (use `nx`/`ny` to avoid depending on a screenshot).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "dx": { "type": "integer", "default": 0 },
                    "dy": { "type": "integer", "default": 0 },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nx": { "type": "number" },
                    "ny": { "type": "number" },
                    "continuous": { "type": "boolean" },
                    "modifiers": { "type": "array", "items": { "type": "string" } },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "type",
            description: "Type text (Unicode/IME supported) into an allowed window. The text is sent as Unicode key events, which a text field that has only just been focused (for example with cmd+f) may not accept: if nothing appears, send a plain key first (such as cmd+a) and type again. Observed in System Settings' search field; it happens without any DeskMelt client in between. A `warning` in the result means Secure Event Input is active on the server, so the text may have been ignored.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "text": { "type": "string" },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id", "text"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "key",
            description: "Send a key or chord (e.g. \"cmd+c\", \"ctrl+shift+p\", \"enter\", \"f5\") to an allowed window.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "chord": { "type": "string" },
                    "screenshot": { "type": "boolean" },
                    "screenshot_delay_ms": { "type": "integer", "minimum": 0, "maximum": 5000, "description": "With `screenshot: true`: wait this long after the input before taking the picture (hover/fade animations, e.g. 300)." }
                },
                "required": ["window_id", "chord"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "menu",
            description: "Inspect a remote window's menu bar or submenu at `path`. Limitation on Windows servers: the top level is read without touching the window, but a submenu that the app only lists while it is open (WinUI apps such as Notepad) is read by bringing the window to the front and opening that menu; reading the menu is preferred over leaving the foreground alone, and this also happens in `readOnly` mode. Close it afterwards with `key` `escape` if it matters. macOS servers read menus without activating anything.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "path": { "type": "array", "items": {} }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "press_menu",
            description: "Press a menu item along `path` on a remote window.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "path": { "type": "array", "items": {}, "minItems": 1 }
                },
                "required": ["window_id", "path"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "wait",
            description: "Wait for idle frames, a visually stable picture (`stable_ms`), window title regex match, allowlisted window appearance, window close, UI element appearance/disappearance, or a `send_files` transfer to finish (`transfer_id`).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "idle_ms": { "type": "integer" },
                    "title_regex": { "type": "string" },
                    "window_appears_app": { "type": "string" },
                    "window_appears_title_regex": { "type": "string" },
                    "window_gone": { "type": "boolean" },
                    "stable_ms": { "type": "integer", "minimum": 1, "description": "Wait until the picture of `window_id` has stayed unchanged this long (compares consecutive screenshots; unlike `idle_ms` it works where the video never stops, e.g. vibrancy or animated icons). Takes a lossless picture about every 100 ms plus its round trip, so it is heavier than `idle_ms`. By default any changed pixel counts, so the blinking caret of a focused text field never lets it settle: pass `stable_ratio` around 0.001 (a caret changed about 0.00006 of the window on a 722x708 window). Returns `satisfied: false` on timeout, together with what kept changing: `changedComparisons`, `maxChangedRatio`, `unionDiffRegion` (bounding box in `imageSize` pixels) and its `unionDiffShape` (`tall_narrow` is typical of a blinking caret or a scroll bar, `wide_flat` of a progress bar, `compact` of a spinner or icon, `large` of an animation or video) and a `hint` with the `stable_ratio` or `stable_region` to retry with." },
                    "stable_ratio": { "type": "number", "minimum": 0, "maximum": 1, "default": 0, "description": "With `stable_ms`: largest changed-pixel ratio between two consecutive pictures that still counts as unchanged (e.g. 0.001 tolerates a blinking cursor)." },
                    "stable_threshold": { "type": "integer", "minimum": 0, "maximum": 255, "default": 8, "description": "With `stable_ms`: per-channel difference a pixel needs to count as changed." },
                    "stable_region": {
                        "type": "object",
                        "description": "With `stable_ms`: watch only this part of the window, as fractions (0..1) of its width and height.",
                        "properties": {
                            "x": { "type": "number" }, "y": { "type": "number" },
                            "width": { "type": "number" }, "height": { "type": "number" }
                        },
                        "required": ["x", "y", "width", "height"]
                    },
                    "transfer_id": { "type": "integer", "description": "Wait until this `send_files` transfer (started with `wait: false`) finishes. Other conditions are ignored." },
                    "element": {
                        "type": "object",
                        "description": "Wait for a matching UI element inside `window_id` to appear (or disappear when `gone: true`).",
                        "properties": {
                            "role": { "type": "string" },
                            "name": { "type": "string" },
                            "identifier": { "type": "string" },
                            "gone": { "type": "boolean", "default": false }
                        }
                    },
                    "timeout_ms": { "type": "integer", "default": 10000 }
                }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "clipboard",
            description: "Get or set remote clipboard text/PNG.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "action": { "type": "string", "enum": ["get", "set"] },
                    "text": { "type": "string" },
                    "png_base64": { "type": "string" }
                },
                "required": ["action"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "notifications",
            description: "List received remote notifications filtered by allow.apps.",
            input_schema: json!({
                "type": "object",
                "properties": { "server": { "type": "string" } }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "open_notification",
            description: "Activate a notification by ID on the remote machine. Waits (up to `timeout_ms`, default 20000, 0 = do not wait) for the server's answer and returns it as `result`: `answered` and the `windowID` it chose to show (null: the app has no window to show, or no answer yet).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "id": { "type": "integer" },
                    "timeout_ms": { "type": "integer" }
                },
                "required": ["id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "send_files",
            description: "Send local files into an allowed remote window at drop coordinates. Blocks until the transfer finishes unless `wait: false`, which returns the `transferId` as soon as the transfer starts and leaves the source files in use until it finishes (do not delete them early; use it when the drop can open a dialog, e.g. a name collision, that must be handled before it completes; then call `wait` with `transfer_id`).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nx": { "type": "number" },
                    "ny": { "type": "number" },
                    "wait": { "type": "boolean", "default": true }
                },
                "required": ["window_id", "paths"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "stats",
            description: "Read fps, kbps, packet age, and server stream stats for viewed windows. With `recent_packets: true` each stream also lists its newest 128 video packets (`ageMs`, `bytes`, `frameSequence`, `isKeyFrame`, oldest first), which shows when a still picture's refine (a higher-quality resend about 0.35 s after the picture stopped changing) arrived.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "recent_packets": { "type": "boolean", "description": "Default false." }
                }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "server_logs",
            description: "Read recent lines of the DeskMelt server's own log (what the server did and any errors), e.g. to find out why a window would not open or an action failed. Needs allowServerLogs=true for the server in the MCP config (off by default) and a server on protocol 23 or newer. Returns the newest matching lines, oldest first, with `truncated` true when older matching lines were left out (limits: 1000 lines, 2000 characters per line, 256 KiB). Mac: the server's unified log entries of this run, with private values redacted by the system. Windows: the end of server.log. Pairing codes are redacted. Narrow with `since_seconds` and `contains` (case-insensitive) rather than raising max_lines. The first call on a Mac server can take several seconds.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "since_seconds": { "type": "number", "minimum": 0, "description": "Only lines logged within this many seconds before now." },
                    "max_lines": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "The newest this many matching lines (default 200)." },
                    "contains": { "type": "string", "description": "Only lines containing this text, case-insensitive." },
                    "timeout_ms": { "type": "integer", "minimum": 1000, "maximum": 20000, "description": "Default 15000." }
                }
            }),
            annotations: Some(json!({ "readOnlyHint": true })),
        },
        ToolDefinition {
            name: "resize_window",
            description: "Ask the server to resize a remote window to `width` x `height` points (DIPs on Windows), as a client window's resize does (for example a Fit on a tablet). The server may place the window and settle on another size: read the result back with `windows`. Not for display streams. Requires !readOnly.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "width": { "type": "number", "minimum": 1, "maximum": 16384 },
                    "height": { "type": "number", "minimum": 1, "maximum": 16384 }
                },
                "required": ["window_id", "width", "height"]
            }),
            annotations: Some(json!({ "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "close_window",
            description: "Close a remote window (requires allowDestructive and !readOnly).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "destructiveHint": true, "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "quit_app",
            description: "Quit an allowlisted app on the remote machine (requires allowDestructive and !readOnly).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "app": { "type": "string" }
                },
                "required": ["app"]
            }),
            annotations: Some(json!({ "destructiveHint": true, "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "request_key_frame",
            description: "Ask the server for a fresh key frame on a window's video stream (what a client's decoder does to recover) and wait for the next key frame: `keyFrameArrived` and `latencyMs` (request to arrival, as seen by the helper). A window that is still and not captured, as on a virtual machine, gets it from the server's fallback about 150 ms later (G-52). `stats` with `recent_packets` lists the packets. Needs read access to the window.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "window_id": { "type": "integer" },
                    "timeout_ms": { "type": "integer", "minimum": 100, "maximum": 20000, "description": "Default 3000." }
                },
                "required": ["window_id"]
            }),
            annotations: Some(json!({ "readOnlyHint": false, "idempotentHint": true })),
        },
        ToolDefinition {
            name: "unlock",
            description: "Type `password` into a Mac server's lock screen through the server's unlock path (the client's Unlock), and wait for the server to report the screen unlocked. Result: `unlocked` and the last `sessionState`. To lock the screen first, send `ctrl+cmd+q` with `key` on a display stream. Not supported by Windows servers. The password is redacted from results and errors but is a tool argument: use a throwaway account. Requires allowDestructive and !readOnly.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "password": { "type": "string" },
                    "timeout_ms": { "type": "integer", "minimum": 1000, "maximum": 30000, "description": "Default 10000." }
                },
                "required": ["password"]
            }),
            annotations: Some(json!({ "destructiveHint": true, "readOnlyHint": false })),
        },
        ToolDefinition {
            name: "release",
            description: "Disconnect from one or all DeskMelt servers cleanly to free remote streams.",
            input_schema: json!({
                "type": "object",
                "properties": { "server": { "type": "string" } }
            }),
            annotations: Some(json!({ "idempotentHint": true })),
        },
    ]
}
