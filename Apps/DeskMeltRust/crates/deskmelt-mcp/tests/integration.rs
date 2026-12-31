//! End-to-end integration tests for `deskmelt-mcp` using an in-process fake DeskMelt server.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use deskmelt_mcp::config::{AllowConfig, CodeSource, Config, ServerConfig};
use deskmelt_mcp::image::{RgbaImage, encode_png};
use deskmelt_mcp::mcp::{McpHandler, ToolContent};
use deskmelt_mcp::remote::RemoteManager;
use deskmelt_mcp::tools::ToolsHandler;
use dm_protocol::{
    ClipboardContent, ClipboardRepresentation, ControlMessage, ElementAction, ElementScope, ElementSnapshot,
    EncodingProfile, FileItem, FileItemKind, FileOffer, FilePacket, FilePurpose,
    FileTransferOutcome, HEADER_SIZE, HelloAck, InputEvent, LaunchableApp, MenuPathElement,
    NormalizedPoint, PROTOCOL_VERSION, Point, Rect, RemoteMenuItem, RemoteNotification, RemoteSessionState, RemoteSystemDialog, Scale,
    ServerCapability, ServerPlatform, ServerStreamStats, Size, StreamStarted, UIElement,
    VideoCodec, VideoPacket, WindowInfo, WireMessage, decode, encode, parse_header,
};
use serde_json::{Value, json};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PictureScenario {
    #[default]
    Normal,
    OmitFirst,
    CurrentBeforeOld,
    LateFailure,
    HoldFirstTransfer,
    CorruptFirstTransfer,
}

#[derive(Default)]
struct ServerLog {
    picture_scenario: PictureScenario,
    cancelled_picture_transfers: Vec<u32>,
    received_inputs: Vec<InputEvent>,
    pressed_menus: Vec<Vec<MenuPathElement>>,
    focus_requests: Vec<u32>,
    menu_bar_requests: Vec<u32>,
    refreshed_menus: Vec<(u32, Vec<MenuPathElement>)>,
    sent_clipboards: Vec<ClipboardContent>,
    opened_notifications: Vec<u32>,
    closed_windows: Vec<u32>,
    quit_apps: Vec<String>,
    /// Every `ResizeWindow` as (stream ID, width, height).
    resize_requests: Vec<(u32, f64, f64)>,
    /// Every `UnlockScreen` password.
    unlock_passwords: Vec<String>,
    received_files: Vec<String>,
    opened_includes_own_apps: Vec<(u32, Option<bool>)>,
    element_queries: Vec<Option<bool>>,
    /// Every `RequestLogs` query, in order.
    log_queries: Vec<dm_protocol::LogQuery>,
    /// Answer `RequestLogs` with `LogsFailed`.
    fail_logs: bool,
    /// The `scope` of every element query, in order.
    element_scopes: Vec<Option<ElementScope>>,
    performed_element_actions: Vec<(u32, ElementAction)>,
    key_frame_requests: Vec<u32>,
    /// Answer the next `RequestScreenshot` with `ScreenshotFailed` (sets the connection's `last_error`).
    fail_next_screenshot: bool,
    /// Receive uploaded files but withhold `FileTransferEnded` until `release_held_transfers` is set
    /// and the next message arrives.
    hold_transfer_end: bool,
    release_held_transfers: bool,
    /// Answer screenshots with a 40x80 picture that alternates between having a 2x16 white bar and not
    /// (a blinking text caret), instead of the usual 4x4 one.
    alternate_screenshots: bool,
    /// Report `isSecureInputActive: true` in a `sessionState` right after the hello ack.
    secure_input: bool,
    /// Report `isSecureDesktopActive: true` (a Windows User Account Control prompt, W-104) the same way.
    secure_desktop: bool,
    /// Report a SecurityAgent `systemDialog` (M-21) the same way.
    system_dialog: bool,
    /// Report the TextEdit window (101) as one the server cannot send input to (`isInputBlocked`, W-45).
    input_blocked: bool,
    /// Sleep this many milliseconds before answering the n-th (1-based) picture request.
    delay_screenshot: Option<(usize, u64)>,
    picture_requests: usize,
    /// When window 101 is opened, also deliver a child dialog (303) and the child's own child (404): windows of an
    /// app that is not in the allowlist, usable only through the parent.
    emit_children: bool,
}

struct Peer {
    stream: TcpStream,
}

impl Peer {
    fn read(&mut self) -> Option<WireMessage> {
        self.stream.set_read_timeout(Some(WAIT)).ok()?;
        let mut header = [0u8; HEADER_SIZE];
        if self.stream.read_exact(&mut header).is_err() {
            return None;
        }
        let (kind, length) = parse_header(&header).ok()?;
        let mut payload = vec![0u8; length];
        self.stream.read_exact(&mut payload).ok()?;
        decode(kind, &payload).ok()
    }

    fn send(&mut self, msg: ControlMessage) {
        let bytes = encode(&WireMessage::Control(msg)).unwrap();
        let _ = self.stream.write_all(&bytes);
    }

    fn send_wire(&mut self, msg: WireMessage) {
        let bytes = encode(&msg).unwrap();
        let _ = self.stream.write_all(&bytes);
    }
}

/// A 40x80 picture with, when `bar` is set, a 2x16 white bar at (20, 30): a blinking caret.
fn test_png_caret(bar: bool) -> Vec<u8> {
    let (w, h) = (40usize, 80usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let is_bar = bar && (20..22).contains(&x) && (30..46).contains(&y);
            rgba.extend_from_slice(if is_bar { &[255, 255, 255, 255] } else { &[30, 30, 30, 255] });
        }
    }
    encode_png(&RgbaImage { width: w as u32, height: h as u32, rgba }).unwrap()
}

fn test_png_4x4() -> Vec<u8> {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[20, 120, 220, 255]);
    }
    encode_png(&RgbaImage {
        width: 4,
        height: 4,
        rgba,
    })
    .unwrap()
}

fn test_png_4x4_with_red_corner() -> Vec<u8> {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for idx in 0..16 {
        if idx == 0 {
            rgba.extend_from_slice(&[255, 20, 20, 255]);
        } else {
            rgba.extend_from_slice(&[20, 120, 220, 255]);
        }
    }
    encode_png(&RgbaImage {
        width: 4,
        height: 4,
        rgba,
    })
    .unwrap()
}

fn spawn_fake_server(
    log: Arc<Mutex<ServerLog>>,
    close_removes_window: bool,
) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let join = thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut peer = Peer { stream };

        let textedit_win = WindowInfo {
            window_id: 101,
            process_id: 1001,
            bundle_id: Some("com.apple.TextEdit".into()),
            app_name: "TextEdit".into(),
            title: "Untitled.txt".into(),
            frame: Rect {
                origin: Point { x: 10.0, y: 20.0 },
                size: Size {
                    width: 400.0,
                    height: 300.0,
                },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None, is_frontmost: Some(true), is_input_blocked: log.lock().unwrap().input_blocked.then_some(true),
        };
        let safari_win = WindowInfo {
            window_id: 202,
            process_id: 2002,
            bundle_id: Some("com.apple.Safari".into()),
            app_name: "Safari".into(),
            title: "Private Inbox".into(),
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 800.0,
                    height: 600.0,
                },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None, is_frontmost: Some(true), is_input_blocked: None,
        };
        let display_win = WindowInfo {
            window_id: WindowInfo::display_window_id(0),
            process_id: 1,
            bundle_id: None,
            app_name: "Display 1".into(),
            title: "Built-in Display".into(),
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 1440.0,
                    height: 900.0,
                },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: Some(1),
            is_minimized: None, is_frontmost: None, is_input_blocked: None,
        };

        let mut windows = vec![textedit_win.clone(), safari_win, display_win];
        let png_bytes = test_png_4x4();
        let banner_png_bytes = test_png_4x4_with_red_corner();
        let mut next_stream_id = 10u32;
        let mut open_streams = std::collections::HashMap::new();
        let mut incoming_files: std::collections::HashMap<u32, String> =
            std::collections::HashMap::new();
        let mut cached_generation = 0u64;
        let mut filename_value = "Untitled".to_string();
        let mut saved_banner_visible = false;

        let build_tree = |filename: &str, banner: bool| -> Vec<UIElement> {
            let mut nodes = vec![
                UIElement {
                    id: 1,
                    parent: None,
                    role: "window".into(),
                    platform_role: "AXWindow".into(),
                    name: Some("Untitled.txt".into()),
                    value: None,
                    identifier: None,
                    description: None,
                    frame: Rect {
                        origin: Point { x: 0.0, y: 0.0 },
                        size: Size {
                            width: 400.0,
                            height: 300.0,
                        },
                    },
                    is_enabled: true,
                    is_focused: Some(false),
                    is_selected: None,
                    is_checked: None,
                    is_expanded: None,
                    actions: vec![],
                },
                UIElement {
                    id: 2,
                    parent: Some(1),
                    role: "button".into(),
                    platform_role: "AXButton".into(),
                    name: Some("Save".into()),
                    value: None,
                    identifier: Some("save-btn".into()),
                    description: None,
                    frame: Rect {
                        origin: Point { x: 280.0, y: 240.0 },
                        size: Size {
                            width: 80.0,
                            height: 30.0,
                        },
                    },
                    is_enabled: true,
                    is_focused: Some(false),
                    is_selected: None,
                    is_checked: None,
                    is_expanded: None,
                    actions: vec![ElementAction::Press {}],
                },
                UIElement {
                    id: 3,
                    parent: Some(1),
                    role: "textField".into(),
                    platform_role: "AXTextField".into(),
                    name: Some("Filename".into()),
                    value: Some(filename.to_string()),
                    identifier: Some("filename-field".into()),
                    description: None,
                    frame: Rect {
                        origin: Point { x: 40.0, y: 80.0 },
                        size: Size {
                            width: 200.0,
                            height: 24.0,
                        },
                    },
                    is_enabled: true,
                    is_focused: Some(true),
                    is_selected: None,
                    is_checked: None,
                    is_expanded: None,
                    actions: vec![
                        ElementAction::Focus {},
                        ElementAction::SetValue {
                            value: String::new(),
                        },
                    ],
                },
                UIElement {
                    id: 4,
                    parent: Some(1),
                    role: "textField".into(),
                    platform_role: "AXSecureTextField".into(),
                    name: Some("Secret".into()),
                    value: None,
                    identifier: Some("secret-field".into()),
                    description: None,
                    frame: Rect {
                        origin: Point { x: 40.0, y: 120.0 },
                        size: Size {
                            width: 200.0,
                            height: 24.0,
                        },
                    },
                    is_enabled: true,
                    is_focused: Some(false),
                    is_selected: None,
                    is_checked: None,
                    is_expanded: None,
                    actions: vec![ElementAction::Focus {}],
                },
            ];
            if banner {
                nodes.push(UIElement {
                    id: 5,
                    parent: Some(1),
                    role: "staticText".into(),
                    platform_role: "AXStaticText".into(),
                    name: Some("Saved Banner".into()),
                    value: Some("Saved".into()),
                    identifier: Some("saved-banner".into()),
                    description: None,
                    frame: Rect {
                        origin: Point { x: 40.0, y: 40.0 },
                        size: Size {
                            width: 160.0,
                            height: 20.0,
                        },
                    },
                    is_enabled: true,
                    is_focused: Some(false),
                    is_selected: None,
                    is_checked: None,
                    is_expanded: None,
                    actions: vec![],
                });
            }
            nodes
        };

        let mut held_transfers: Vec<u32> = Vec::new();
        let mut chosen_pngs: std::collections::HashMap<u32, Vec<u8>> = std::collections::HashMap::new();
        let mut caret_on = false;
        let mut held_picture_request = None;
        let mut held_picture_transfer = None;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            let Some(wire) = peer.read() else {
                break;
            };
            if log.lock().unwrap().release_held_transfers {
                for transfer_id in held_transfers.drain(..) {
                    peer.send(ControlMessage::FileTransferEnded {
                        transfer_id,
                        outcome: FileTransferOutcome::Dropped {},
                    });
                }
            }
            match wire {
                WireMessage::Control(ControlMessage::Hello { .. }) => {
                    peer.send(ControlMessage::HelloAck {
                        value: HelloAck {
                            protocol_version: PROTOCOL_VERSION,
                            server_id: Uuid::from_u128(11),
                            server_name: "fake-mac".into(),
                            default_encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            supported_codecs: vec![VideoCodec::H264],
                            server_platform: Some(ServerPlatform::MacOs),
                            capabilities: Some(vec![
                                ServerCapability::RemoteMenus,
                                ServerCapability::AppLaunch,
                                ServerCapability::Clipboard,
                                ServerCapability::Displays,
                                ServerCapability::FileDrop,
                                ServerCapability::Screenshot,
                                ServerCapability::Notifications,
                                ServerCapability::UiElements,
                                ServerCapability::ServerLogs,
                            ]),
                            server_instance_id: Some(Uuid::from_u128(22)),
                            server_build: Some(dm_protocol::ServerBuild {
                                app_version: "9.9.9 (7)".into(),
                                executable_size: Some(1234),
                                executable_modified_at: Some(1_700_000_000.5),
                                started_at: Some(1_700_000_100.0),
                            }),
                            pairing_code: None,
                            supports_controls_only: None,
                        },
                    });
                    let (secure_input, secure_desktop, system_dialog) = {
                        let log = log.lock().unwrap();
                        (log.secure_input, log.secure_desktop, log.system_dialog)
                    };
                    if secure_input || secure_desktop || system_dialog {
                        peer.send(ControlMessage::SessionState {
                            value: RemoteSessionState {
                                is_screen_locked: false,
                                is_on_console: true,
                                is_secure_input_active: secure_input.then_some(true),
                                is_secure_desktop_active: secure_desktop.then_some(true),
                                is_elevated_input_allowed: None,
                                system_dialog: system_dialog.then(|| RemoteSystemDialog {
                                    bundle_id: "com.apple.SecurityAgent".into(),
                                    app_name: "SecurityAgent".into(),
                                    display_window_id: u32::MAX,
                                }),
                            },
                        });
                    }
                    peer.send(ControlMessage::WindowList {
                        value: windows.clone(),
                    });
                    peer.send(ControlMessage::AppList {
                        value: vec![
                            LaunchableApp {
                                bundle_id: "com.apple.TextEdit".into(),
                                name: "TextEdit".into(),
                                is_running: true,
                                is_in_dock: true,
                                modified_at: None,
                            },
                            LaunchableApp {
                                bundle_id: "com.apple.Safari".into(),
                                name: "Safari".into(),
                                is_running: true,
                                is_in_dock: true,
                                modified_at: None,
                            },
                        ],
                    });
                    peer.send(ControlMessage::Clipboard {
                        value: ClipboardContent {
                            representations: vec![ClipboardRepresentation {
                                uti: "public.utf8-plain-text".into(),
                                data: b"hello from remote".to_vec(),
                            }],
                        },
                    });
                    peer.send(ControlMessage::RemoteNotification {
                        value: RemoteNotification {
                            id: 1,
                            app_id: Some("com.apple.TextEdit".into()),
                            app_name: "TextEdit".into(),
                            title: "Saved".into(),
                            body: "Untitled.txt saved".into(),
                        },
                    });
                    peer.send(ControlMessage::RemoteNotification {
                        value: RemoteNotification {
                            id: 2,
                            app_id: Some("com.apple.Safari".into()),
                            app_name: "Safari".into(),
                            title: "Secret".into(),
                            body: "Private message".into(),
                        },
                    });
                }
                WireMessage::Control(ControlMessage::ListWindows {}) => {
                    peer.send(ControlMessage::WindowList {
                        value: windows.clone(),
                    });
                }
                WireMessage::Control(ControlMessage::OpenStream { value }) => {
                    log.lock()
                        .unwrap()
                        .opened_includes_own_apps
                        .push((value.window_id, value.includes_own_apps));
                    let sid = next_stream_id;
                    next_stream_id += 1;
                    let win = windows
                        .iter()
                        .find(|w| w.window_id == value.window_id)
                        .cloned()
                        .unwrap_or_else(|| textedit_win.clone());
                    open_streams.insert(sid, win.window_id);
                    peer.send(ControlMessage::StreamStarted {
                        value: StreamStarted {
                            stream_id: sid,
                            window: win,
                            encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            parent_stream_id: None,
                            video_canvas_size: None,
                        },
                    });
                    if value.window_id == 101 && log.lock().unwrap().emit_children {
                        let mut parent_sid = sid;
                        for child_id in [303u32, 404] {
                            let mut child = textedit_win.clone();
                            child.window_id = child_id;
                            child.bundle_id = Some("com.apple.appkit.xpc.openAndSavePanelService".into());
                            child.app_name = "Open and Save Panel".into();
                            child.title = format!("Panel {child_id}");
                            let child_sid = next_stream_id;
                            next_stream_id += 1;
                            open_streams.insert(child_sid, child_id);
                            peer.send(ControlMessage::StreamStarted {
                                value: StreamStarted {
                                    stream_id: child_sid,
                                    window: child,
                                    encoding: EncodingProfile {
                                        codec: VideoCodec::H264,
                                        low_latency: true,
                                        scale: Scale::Native,
                                        max_frame_rate: 60,
                                    },
                                    parent_stream_id: Some(parent_sid),
                                    video_canvas_size: None,
                                },
                            });
                            parent_sid = child_sid;
                        }
                    }
                    peer.send(ControlMessage::MenuBar {
                        stream_id: sid,
                        menus: vec![RemoteMenuItem {
                            index: 0,
                            title: "File".into(),
                            is_enabled: true,
                            is_separator: false,
                            is_checked: false,
                            key_equivalent: String::new(),
                            key_modifiers: 0,
                            children: None,
                        }],
                    });
                    peer.send(ControlMessage::ServerStats {
                        value: ServerStreamStats {
                            stream_id: sid,
                            interval: 1.0,
                            captured_frames: 5,
                            skipped_frames: 0,
                            sent_frames: 5,
                            average_encode_milliseconds: 1.2,
                            max_encode_milliseconds: 2.0,
                            changed_area: 0.1,
                            pixel_width: 800,
                            pixel_height: 600,
                            scale: 2.0,
                            bit_rate: 500_000,
                            base_round_trip_milliseconds: Some(0.5),
                            queue_delay_milliseconds: Some(0.1),
                            unchanged_frames: 0,
                            last_dirty_union: None,
                            last_dirty_count: 1,
                            source_rect: None,
                        },
                    });
                    peer.send_wire(WireMessage::Video(VideoPacket {
                        stream_id: sid,
                        frame_sequence: 1,
                        capture_time: 1_000_000,
                        codec: VideoCodec::H264,
                        is_key_frame: true,
                        nal_unit_header_length: 4,
                        parameter_sets: vec![vec![1, 2, 3]],
                        data: vec![0, 0, 0, 1, 0x65],
                    }));
                }
                WireMessage::Control(ControlMessage::RequestKeyFrame { stream_id }) => {
                    log.lock().unwrap().key_frame_requests.push(stream_id);
                    peer.send_wire(WireMessage::Video(VideoPacket {
                        stream_id,
                        frame_sequence: 2,
                        capture_time: 2_000_000,
                        codec: VideoCodec::H264,
                        is_key_frame: true,
                        nal_unit_header_length: 4,
                        parameter_sets: vec![vec![0x67, 0x42, 0x00, 0x1E], vec![0x68, 0xCE, 0x3C, 0x80]],
                        data: vec![0, 0, 0, 2, 0x65, 0x88],
                    }));
                    peer.send_wire(WireMessage::Video(VideoPacket {
                        stream_id,
                        frame_sequence: 3,
                        capture_time: 3_000_000,
                        codec: VideoCodec::H264,
                        is_key_frame: false,
                        nal_unit_header_length: 4,
                        parameter_sets: vec![],
                        data: vec![0, 0, 0, 2, 0x41, 0x9A],
                    }));
                }
                WireMessage::Control(ControlMessage::RequestScreenshot {
                    request_id, ..
                }) => {
                    if std::mem::take(&mut log.lock().unwrap().fail_next_screenshot) {
                        peer.send(ControlMessage::ScreenshotFailed {
                            request_id,
                            reason: "synthetic screenshot failure".into(),
                        });
                        continue;
                    }
                    let delay = {
                        let mut l = log.lock().unwrap();
                        l.picture_requests += 1;
                        l.delay_screenshot.filter(|(n, _)| *n == l.picture_requests).map(|(_, ms)| ms)
                    };
                    if let Some(ms) = delay {
                        thread::sleep(Duration::from_millis(ms));
                    }
                    let (number, scenario) = {
                        let l = log.lock().unwrap();
                        (l.picture_requests, l.picture_scenario)
                    };
                    if number == 1 {
                        match scenario {
                            PictureScenario::OmitFirst => continue,
                            PictureScenario::CurrentBeforeOld | PictureScenario::LateFailure => {
                                held_picture_request = Some(request_id);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if scenario == PictureScenario::LateFailure
                        && let Some(old_request_id) = held_picture_request.take()
                    {
                        peer.send(ControlMessage::ScreenshotFailed { request_id: old_request_id, reason: "late abandoned failure".into() });
                    }
                    let alternating = log.lock().unwrap().alternate_screenshots;
                    let alternate_png = alternating.then(|| {
                        caret_on = !caret_on;
                        test_png_caret(caret_on)
                    });
                    let active_png = match &alternate_png {
                        Some(png) => png,
                        None if saved_banner_visible => &banner_png_bytes,
                        None => &png_bytes,
                    };
                    let transfer_id = 0x8000_0001 + request_id;
                    if number == 1 && scenario == PictureScenario::HoldFirstTransfer {
                        held_picture_transfer = Some(transfer_id);
                    }
                    chosen_pngs.insert(transfer_id, active_png.clone());
                    peer.send(ControlMessage::OfferFiles {
                        value: FileOffer {
                            transfer_id,
                            items: vec![FileItem {
                                relative_path: "shot.png".into(),
                                kind: FileItemKind::File {},
                                size: active_png.len() as u64,
                                modified_at: None,
                                is_executable: false,
                            }],
                            total_bytes: active_png.len() as u64,
                            purpose: FilePurpose::Screenshot { request_id },
                        },
                    });
                }
                WireMessage::Control(ControlMessage::FileOfferAnswer {
                    transfer_id,
                    is_accepted,
                    ..
                }) => {
                    if is_accepted {
                        if held_picture_transfer == Some(transfer_id) {
                            continue;
                        }
                        let data = chosen_pngs.remove(&transfer_id).unwrap_or_else(|| {
                            if saved_banner_visible { banner_png_bytes.clone() } else { png_bytes.clone() }
                        });
                        let scenario = log.lock().unwrap().picture_scenario;
                        peer.send_wire(WireMessage::File(FilePacket {
                            transfer_id,
                            item_index: 0,
                            offset: if scenario == PictureScenario::CorruptFirstTransfer && transfer_id == 0x8000_0002 { 1 } else { 0 },
                            data,
                        }));
                        if let Some(request_id) = held_picture_request.take() {
                            let png = test_png_4x4_with_red_corner();
                            let old_transfer_id = 0x8000_0001 + request_id;
                            chosen_pngs.insert(old_transfer_id, png.clone());
                            peer.send(ControlMessage::OfferFiles { value: FileOffer {
                                transfer_id: old_transfer_id,
                                items: vec![FileItem { relative_path: "old.png".into(), kind: FileItemKind::File {}, size: png.len() as u64, modified_at: None, is_executable: false }],
                                total_bytes: png.len() as u64,
                                purpose: FilePurpose::Screenshot { request_id },
                            }});
                        }
                        if let Some(old_transfer_id) = held_picture_transfer.take()
                            && let Some(data) = chosen_pngs.remove(&old_transfer_id)
                        {
                            // The timed-out transfer was cancelled; its late bytes must not affect the current picture.
                            peer.send_wire(WireMessage::File(FilePacket { transfer_id: old_transfer_id, item_index: 0, offset: 0, data }));
                        }
                    }
                }
                WireMessage::Control(ControlMessage::CancelFileTransfer { transfer_id }) => {
                    log.lock().unwrap().cancelled_picture_transfers.push(transfer_id);
                }
                WireMessage::Control(ControlMessage::Input { event, .. }) => {
                    log.lock().unwrap().received_inputs.push(event);
                }
                WireMessage::Control(ControlMessage::FocusWindow { stream_id }) => {
                    log.lock().unwrap().focus_requests.push(stream_id);
                }
                WireMessage::Control(ControlMessage::RequestMenuBar { stream_id }) => {
                    log.lock().unwrap().menu_bar_requests.push(stream_id);
                    peer.send(ControlMessage::MenuBar {
                        stream_id,
                        menus: vec![RemoteMenuItem {
                            index: 0,
                            title: "File".into(),
                            is_enabled: true,
                            is_separator: false,
                            is_checked: false,
                            key_equivalent: String::new(),
                            key_modifiers: 0,
                            children: None,
                        }],
                    });
                }
                WireMessage::Control(ControlMessage::RefreshMenu { stream_id, path }) => {
                    log.lock().unwrap().refreshed_menus.push((stream_id, path.clone()));
                    peer.send(ControlMessage::MenuUpdated {
                        stream_id,
                        path,
                        items: vec![
                            RemoteMenuItem {
                                index: 0,
                                title: "New".into(),
                                is_enabled: true,
                                is_separator: false,
                                is_checked: false,
                                key_equivalent: "n".into(),
                                key_modifiers: 0,
                                children: None,
                            },
                            RemoteMenuItem {
                                index: 1,
                                title: "Save…".into(),
                                is_enabled: true,
                                is_separator: false,
                                is_checked: false,
                                key_equivalent: "s".into(),
                                key_modifiers: 0,
                                children: None,
                            },
                        ],
                    });
                }
                WireMessage::Control(ControlMessage::PressMenuItem { path, .. }) => {
                    log.lock().unwrap().pressed_menus.push(path);
                }
                WireMessage::Control(ControlMessage::Clipboard { value }) => {
                    log.lock().unwrap().sent_clipboards.push(value);
                }
                WireMessage::Control(ControlMessage::OpenNotification { id, .. }) => {
                    log.lock().unwrap().opened_notifications.push(id);
                    // The server answers with the window it chose (window 101 is the TextEdit window of the fake).
                    peer.send(ControlMessage::NotificationOpened { id, window_id: Some(101) });
                }
                WireMessage::Control(ControlMessage::OfferFiles { value }) => {
                    let name = value
                        .items
                        .first()
                        .map(|i| i.relative_path.clone())
                        .unwrap_or_default();
                    incoming_files.insert(value.transfer_id, name);
                    peer.send(ControlMessage::FileOfferAnswer {
                        transfer_id: value.transfer_id,
                        is_accepted: true,
                        reason: None,
                    });
                }
                WireMessage::File(pkt) => {
                    if let Some(name) = incoming_files.remove(&pkt.transfer_id) {
                        let hold = {
                            let mut l = log.lock().unwrap();
                            l.received_files.push(name);
                            l.hold_transfer_end
                        };
                        if hold {
                            held_transfers.push(pkt.transfer_id);
                        } else {
                            peer.send(ControlMessage::FileTransferEnded {
                                transfer_id: pkt.transfer_id,
                                outcome: FileTransferOutcome::Dropped {},
                            });
                        }
                    }
                }
                WireMessage::Control(ControlMessage::CloseRemoteWindow { window_id }) => {
                    log.lock().unwrap().closed_windows.push(window_id);
                    if close_removes_window {
                        windows.retain(|w| w.window_id != window_id);
                    }
                }
                WireMessage::Control(ControlMessage::QuitApp { bundle_id }) => {
                    log.lock().unwrap().quit_apps.push(bundle_id);
                }
                WireMessage::Control(ControlMessage::ResizeWindow { stream_id, size }) => {
                    log.lock().unwrap().resize_requests.push((stream_id, size.width, size.height));
                }
                WireMessage::Control(ControlMessage::UnlockScreen { password }) => {
                    log.lock().unwrap().unlock_passwords.push(password);
                    peer.send(ControlMessage::SessionState {
                        value: dm_protocol::RemoteSessionState {
                            is_screen_locked: false,
                            is_on_console: true,
                            is_secure_input_active: None,
                            is_secure_desktop_active: None,
                            system_dialog: None,
                            is_elevated_input_allowed: None,
                        },
                    });
                }
                WireMessage::Control(ControlMessage::RequestLogs { request_id, query }) => {
                    let fail = {
                        let mut l = log.lock().unwrap();
                        l.log_queries.push(query.clone());
                        l.fail_logs
                    };
                    peer.send(if fail {
                        ControlMessage::LogsFailed { request_id, reason: "The server log could not be opened".into() }
                    } else {
                        ControlMessage::Logs {
                            request_id,
                            lines: vec![
                                "2026-11-14 10:00:00.000 window opened".into(),
                                "2026-11-14 10:00:01.000 pairing check with code secret-999999 failed".into(),
                            ],
                            truncated: true,
                        }
                    });
                }
                WireMessage::Control(ControlMessage::RequestElements {
                    request_id,
                    query,
                    ..
                }) => {
                    {
                        let mut l = log.lock().unwrap();
                        l.element_queries.push(query.cache);
                        l.element_scopes.push(query.scope);
                    }
                    let nodes = build_tree(&filename_value, saved_banner_visible);
                    let response_nodes = if query.scope == Some(ElementScope::Window) && query.at.is_some() {
                        // The whole window holding the point, not the element under it.
                        nodes
                    } else if let Some(at) = query.at {
                        let px = at.x * 400.0;
                        let py = at.y * 300.0;
                        nodes
                            .into_iter()
                            .filter(|n| {
                                n.id != 1
                                    && px >= n.frame.origin.x
                                    && px <= n.frame.origin.x + n.frame.size.width
                                    && py >= n.frame.origin.y
                                    && py <= n.frame.origin.y + n.frame.size.height
                            })
                            .take(1)
                            .collect()
                    } else {
                        nodes
                    };
                    let snap_gen = if query.cache == Some(false) {
                        0
                    } else {
                        cached_generation += 1;
                        cached_generation
                    };
                    peer.send(ControlMessage::ElementTree {
                        request_id,
                        snapshot: ElementSnapshot {
                            generation: snap_gen,
                            nodes: response_nodes,
                            truncated: false,
                        },
                    });
                }
                WireMessage::Control(ControlMessage::PerformElementAction {
                    request_id,
                    generation,
                    element_id,
                    action,
                    ..
                }) => {
                    log.lock()
                        .unwrap()
                        .performed_element_actions
                        .push((element_id, action.clone()));
                    if generation != cached_generation {
                        peer.send(ControlMessage::ElementActionResult {
                            request_id,
                            error: Some("stale snapshot generation".into()),
                        });
                    } else {
                        match action {
                            ElementAction::Press {} if element_id == 2 => {
                                saved_banner_visible = true;
                            }
                            ElementAction::SetValue { value } if element_id == 3 => {
                                filename_value = value;
                            }
                            _ => {}
                        }
                        peer.send(ControlMessage::ElementActionResult {
                            request_id,
                            error: None,
                        });
                    }
                }
                WireMessage::Control(ControlMessage::Ping { client_time }) => {
                    peer.send(ControlMessage::Pong {
                        client_time,
                        server_time: client_time,
                    });
                }
                _ => {}
            }
        }
    });

    (port, join)
}

fn call_json(handler: &mut ToolsHandler, name: &str, args: Value) -> (Value, Option<String>, bool) {
    let outcome = handler.call_tool(name, args);
    let mut text = String::new();
    let mut img = None;
    for item in outcome.content {
        match item {
            ToolContent::Text { text: t } => text = t,
            ToolContent::Image { data, .. } => img = Some(data),
        }
    }
    let val = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (val, img, outcome.is_error)
}

#[test]
fn end_to_end_allowed_workflow() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server) = spawn_fake_server(Arc::clone(&log), true);

    let cfg = Config {
        servers: vec![ServerConfig {
            name: "mac".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "secret-999999".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![".*".into()],
            },
            read_only: false,
            allow_destructive: true,
            allow_displays: false,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };

    let manager = RemoteManager::from_config(&cfg).unwrap();
    let mut handler = ToolsHandler::new(manager, 1568);

    // 1. servers hides secret
    let (servers_val, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(!err);
    assert!(!servers_val.to_string().contains("secret-999999"));

    // 2. windows filters out Safari (202) and display pseudo-window
    let (win_val, _, err) = call_json(&mut handler, "windows", json!({}));
    assert!(!err);
    let wins = win_val["windows"].as_array().unwrap();
    assert_eq!(wins.len(), 1);
    assert_eq!(wins[0]["windowID"], 101);
    // Safari (202) is marked in front too in this fake, but it is not allowed: only the allowed one is ever named.
    assert_eq!(win_val["frontWindowID"], 101);
    assert_eq!(wins[0]["isFrontmost"], true);

    // serverBuild from helloAck is shown by `servers` once connected
    let (servers_val, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(!err);
    assert_eq!(servers_val["servers"][0]["serverBuild"]["appVersion"], "9.9.9 (7)");
    assert_eq!(servers_val["servers"][0]["serverBuild"]["executableSize"], 1234);

    // 3. apps filters out Safari
    let (apps_val, _, err) = call_json(&mut handler, "apps", json!({}));
    assert!(!err);
    let apps = apps_val["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["bundleID"], "com.apple.TextEdit");

    // 4. Blocked windows & displays fail screenshot
    let (_, _, err) = call_json(&mut handler, "screenshot", json!({ "window_id": 202 }));
    assert!(err);
    let (_, _, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": WindowInfo::display_window_id(0) }),
    );
    assert!(err);

    // 5. Allowed screenshot succeeds with image attachment
    let (shot_val, shot_img, err) = call_json(&mut handler, "screenshot", json!({ "window_id": 101 }));
    assert!(!err, "screenshot error: {shot_val}");
    assert_eq!(shot_val["imageWidth"], 4);
    assert_eq!(shot_val["imageHeight"], 4);
    assert!(shot_img.is_some());

    // 6. click using pixel coords from screenshot -> normalized (0.5, 0.5)
    let (_, _, err) = call_json(
        &mut handler,
        "click",
        json!({ "window_id": 101, "x": 2.0, "y": 2.0 }),
    );
    assert!(!err);

    // 7. type & key
    let (_, _, err) = call_json(
        &mut handler,
        "type",
        json!({ "window_id": 101, "text": "hello" }),
    );
    assert!(!err);
    let (_, _, err) = call_json(
        &mut handler,
        "key",
        json!({ "window_id": 101, "chord": "cmd+c" }),
    );
    assert!(!err);

    // Wait briefly so driver delivers inputs to peer socket
    thread::sleep(Duration::from_millis(100));
    {
        let recorded = log.lock().unwrap();
        assert!(recorded.received_inputs.iter().any(|ev| matches!(
            ev,
            InputEvent::MouseDown { position: NormalizedPoint { x, y }, .. }
            if (*x - 0.5).abs() < 1e-6 && (*y - 0.5).abs() < 1e-6
        )));
        assert!(
            recorded
                .received_inputs
                .iter()
                .any(|ev| matches!(ev, InputEvent::Text { value } if value == "hello"))
        );
        assert!(
            recorded
                .received_inputs
                .iter()
                .any(|ev| matches!(ev, InputEvent::Key { key_code: 0x08, is_down: true, .. }))
        );
    }

    // 8. menu (auto-refreshes submenu) + press_menu
    let (menu_val, _, err) = call_json(
        &mut handler,
        "menu",
        json!({ "window_id": 101, "path": ["File"] }),
    );
    assert!(!err, "menu error: {menu_val}");
    let items = menu_val["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);

    let (_, _, err) = call_json(
        &mut handler,
        "press_menu",
        json!({ "window_id": 101, "path": ["File", "Save"] }),
    );
    assert!(!err);

    // 9. clipboard get / set
    let (clip_val, _, err) = call_json(&mut handler, "clipboard", json!({ "action": "get" }));
    assert!(!err);
    assert_eq!(clip_val["text"], "hello from remote");
    let (_, _, err) = call_json(
        &mut handler,
        "clipboard",
        json!({ "action": "set", "text": "updated clip" }),
    );
    assert!(!err);

    // 10. notifications filters Safari out, allows TextEdit
    let (notif_val, _, err) = call_json(&mut handler, "notifications", json!({}));
    assert!(!err);
    let notifs = notif_val["notifications"].as_array().unwrap();
    assert_eq!(notifs.len(), 1);
    assert_eq!(notifs[0]["id"], 1);
    let (open_val, _, err) = call_json(&mut handler, "open_notification", json!({ "id": 1 }));
    assert!(!err);
    // `result` is the server's answer (`notificationOpened`): which window it chose.
    assert_eq!(open_val["result"]["answered"], true);
    assert_eq!(open_val["result"]["windowID"], 101);
    assert_eq!(open_val["opened"]["id"], 1);

    // 11. send_files
    let tmp = std::env::temp_dir().join(format!("dm-mcp-send-{}.txt", Uuid::new_v4()));
    std::fs::write(&tmp, b"payload").unwrap();
    let (send_val, _, err) = call_json(
        &mut handler,
        "send_files",
        json!({ "window_id": 101, "paths": [tmp.to_string_lossy()] }),
    );
    let _ = std::fs::remove_file(&tmp);
    assert!(!err, "send_files error: {send_val}");
    assert_eq!(send_val["transfer"]["outcome"], "Dropped");

    // 12. stats
    let (stats_val, _, err) = call_json(&mut handler, "stats", json!({ "window_id": 101 }));
    assert!(!err);
    assert_eq!(stats_val["streams"][0]["windowID"], 101);
    assert!(stats_val["streams"][0]["packetsTotal"].as_u64().unwrap() >= 1);
    assert!(stats_val["streams"][0].get("recentPackets").is_none(), "packet list is opt-in");
    let (pk_val, _, err) = call_json(&mut handler, "stats", json!({ "window_id": 101, "recent_packets": true }));
    assert!(!err);
    let packets = pk_val["streams"][0]["recentPackets"].as_array().expect("recentPackets");
    assert!(!packets.is_empty());
    assert!(packets[0]["bytes"].as_u64().unwrap() > 0 && packets[0]["ageMs"].is_u64());

    // 12b. request_key_frame sends RequestKeyFrame and reports the key frame that answers it
    let (kf_val, _, err) = call_json(&mut handler, "request_key_frame", json!({ "window_id": 101, "timeout_ms": 2000 }));
    assert!(!err, "request_key_frame error: {kf_val}");
    assert_eq!(kf_val["keyFrameArrived"], true);
    assert!(kf_val["latencyMs"].as_u64().unwrap() < 2000);

    // 13. close_window + wait window_gone + quit_app + release
    let (_, _, err) = call_json(&mut handler, "close_window", json!({ "window_id": 101 }));
    assert!(!err);
    let (wait_val, _, err) = call_json(
        &mut handler,
        "wait",
        json!({ "window_id": 101, "window_gone": true, "timeout_ms": 2000 }),
    );
    assert!(!err);
    assert_eq!(wait_val["wait"]["satisfied"], true);

    let (_, _, err) = call_json(&mut handler, "quit_app", json!({ "app": "TextEdit" }));
    assert!(!err);

    // resize_window on a window that still has its stream is sent as ResizeWindow; a bad size and a display are refused
    let (resize_val, _, err) = call_json(&mut handler, "resize_window", json!({ "window_id": 101, "width": 640, "height": 480 }));
    assert!(!err, "resize_window error: {resize_val}");
    let (_, _, bad) = call_json(&mut handler, "resize_window", json!({ "window_id": 101, "width": 0, "height": 480 }));
    assert!(bad, "a zero width must be refused");
    let (_, _, display_err) = call_json(
        &mut handler,
        "resize_window",
        json!({ "window_id": WindowInfo::display_window_id(0), "width": 640, "height": 480 }),
    );
    assert!(display_err, "a display stream cannot be resized");

    let (unlock_val, _, err) = call_json(&mut handler, "unlock", json!({ "password": "hunter2-secret", "timeout_ms": 2000 }));
    assert!(!err, "unlock error: {unlock_val}");
    assert_eq!(unlock_val["unlocked"], true);
    assert!(!unlock_val.to_string().contains("hunter2-secret"));

    let (rel_val, _, err) = call_json(&mut handler, "release", json!({}));
    assert!(!err);
    assert_eq!(rel_val["released"], json!(["mac"]));

    thread::sleep(Duration::from_millis(80));
    let recorded = log.lock().unwrap();
    assert_eq!(recorded.pressed_menus.len(), 1);
    assert_eq!(recorded.opened_notifications, vec![1]);
    assert_eq!(recorded.closed_windows, vec![101]);
    assert_eq!(recorded.quit_apps, vec!["com.apple.TextEdit"]);
    assert_eq!(recorded.unlock_passwords, vec!["hunter2-secret"]);
    assert_eq!(recorded.resize_requests.len(), 1);
    assert_eq!((recorded.resize_requests[0].1, recorded.resize_requests[0].2), (640.0, 480.0));
    assert_eq!(recorded.sent_clipboards.len(), 1);
    assert_eq!(recorded.received_files.len(), 1);
    let _ = HashSet::<u32>::new();
}

#[test]
fn policy_blocks_readonly_and_display_input_and_non_destructive() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server) = spawn_fake_server(Arc::clone(&log), false);

    let cfg = Config {
        servers: vec![ServerConfig {
            name: "ro".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "111222".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![],
            },
            read_only: true,
            allow_destructive: false,
            allow_displays: true,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };

    let manager = RemoteManager::from_config(&cfg).unwrap();
    let mut handler = ToolsHandler::new(manager, 1568);

    // Both TextEdit and Display 1 are visible + screenshotable when allowDisplays: true
    let (wins_val, _, err) = call_json(&mut handler, "windows", json!({}));
    assert!(!err);
    assert_eq!(wins_val["windows"].as_array().unwrap().len(), 2);

    let (_, shot, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": WindowInfo::display_window_id(0) }),
    );
    assert!(!err);
    assert!(shot.is_some());

    // readOnly allows snapshot, but blocks element_action and ref/selector clicks
    let (ro_snap, _, ro_snap_err) = call_json(&mut handler, "snapshot", json!({ "window_id": 101 }));
    assert!(!ro_snap_err, "readOnly should allow snapshot: {ro_snap}");

    // readOnly blocks mutations
    for (tool, args) in [
        ("click", json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 })),
        ("click", json!({ "window_id": 101, "ref": "e2" })),
        ("click", json!({ "window_id": 101, "selector": { "role": "button", "name": "Save" } })),
        ("element_action", json!({ "window_id": 101, "ref": "e2", "action": "press" })),
        ("type", json!({ "window_id": 101, "text": "x" })),
        ("key", json!({ "window_id": 101, "chord": "a" })),
        ("clipboard", json!({ "action": "set", "text": "x" })),
        ("launch_app", json!({ "app": "TextEdit" })),
        ("close_window", json!({ "window_id": 101 })),
        ("quit_app", json!({ "app": "TextEdit" })),
        ("unlock", json!({ "password": "x" })),
        ("resize_window", json!({ "window_id": 101, "width": 800, "height": 600 })),
    ] {
        let (_, _, blocked) = call_json(&mut handler, tool, args);
        assert!(blocked, "expected readOnly to block {tool}");
    }

    let (_, _, err) = call_json(&mut handler, "release", json!({}));
    assert!(!err);
}

#[test]
fn phase2_snapshot_element_action_hit_element_wait_and_include_deskmelt() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server) = spawn_fake_server(Arc::clone(&log), false);

    let cfg = Config {
        servers: vec![ServerConfig {
            name: "mac".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "111222".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![".*".into()],
            },
            read_only: false,
            allow_destructive: true,
            allow_displays: true,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };

    let manager = RemoteManager::from_config(&cfg).unwrap();
    let mut handler = ToolsHandler::new(manager, 1568);

    // 1. instructions mention snapshot / element_action / hitElement
    let instructions = handler.instructions().unwrap();
    assert!(instructions.contains("snapshot"));
    assert!(instructions.contains("element_action"));
    assert!(instructions.contains("hitElement"));

    // 2. snapshot text & json formats (password field hides value)
    let (snap_txt, _, err) = call_json(
        &mut handler,
        "snapshot",
        json!({ "window_id": 101 }),
    );
    assert!(!err, "snapshot failed: {snap_txt}");
    assert_eq!(snap_txt["generation"], 1);
    assert_eq!(snap_txt["nodeCount"], 4);
    let tree_text = snap_txt["tree"].as_str().unwrap();
    assert!(tree_text.contains("- button \"Save\" [ref=e2] (id=\"save-btn\")"));
    assert!(tree_text.contains("- textField \"Secret\" [ref=e4] (id=\"secret-field\")"));

    let (snap_json, _, err) = call_json(
        &mut handler,
        "snapshot",
        json!({ "window_id": 101, "format": "json" }),
    );
    assert!(!err);
    let nodes = snap_json["nodes"].as_array().unwrap();
    let secret = nodes.iter().find(|n| n["name"] == "Secret").unwrap();
    assert!(secret.get("value").is_none());

    // 3. click by ref clicks the center of Save button (320/400 = 0.8, 255/300 = 0.85)
    let (ref_click, _, err) = call_json(
        &mut handler,
        "click",
        json!({ "window_id": 101, "ref": "e2" }),
    );
    assert!(!err, "click by ref failed: {ref_click}");
    assert!((ref_click["position"]["x"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    assert!((ref_click["position"]["y"].as_f64().unwrap() - 0.85).abs() < 1e-6);
    assert!(ref_click.get("hitElement").is_none());

    // 4. Coordinate-based click returns hitElement with AX name, selector, and follow-up hint
    let (coord_click, _, err) = call_json(
        &mut handler,
        "click",
        json!({ "window_id": 101, "nx": 0.8, "ny": 0.85 }),
    );
    assert!(!err, "coord click failed: {coord_click}");
    assert_eq!(coord_click["hitElement"]["name"], "Save");
    assert_eq!(coord_click["hitElement"]["role"], "button");
    assert_eq!(coord_click["hitElement"]["selector"]["name"], "Save");
    assert_eq!(coord_click["hitElement"]["selector"]["identifier"], "save-btn");
    assert!(
        coord_click["hitElement"]["hint"]
            .as_str()
            .unwrap()
            .contains("element_action")
    );

    // 5. Follow up using selector returned by hitElement via element_action(press)
    let selector = coord_click["hitElement"]["selector"].clone();
    let (act_val, _, err) = call_json(
        &mut handler,
        "element_action",
        json!({
            "window_id": 101,
            "selector": selector,
            "action": "press",
        }),
    );
    assert!(!err, "element_action failed: {act_val}");
    assert_eq!(act_val["role"], "button");
    assert_eq!(act_val["name"], "Save");

    // 6. wait(element) sees Saved Banner triggered by Save press without disturbing ref snapshot
    let (wait_el, _, err) = call_json(
        &mut handler,
        "wait",
        json!({
            "window_id": 101,
            "element": { "role": "staticText", "name": "Saved Banner" },
            "timeout_ms": 2000,
        }),
    );
    assert!(!err, "wait element failed: {wait_el}");
    assert_eq!(wait_el["wait"]["satisfied"], true);
    assert_eq!(wait_el["wait"]["element"]["name"], "Saved Banner");

    // 7. setValue updates value observed by subsequent snapshot
    let (_, _, err) = call_json(
        &mut handler,
        "element_action",
        json!({
            "window_id": 101,
            "selector": { "role": "textField", "name": "Filename" },
            "action": "setValue",
            "value": "Notes.txt",
        }),
    );
    assert!(!err);
    let (snap_after, _, err) = call_json(
        &mut handler,
        "snapshot",
        json!({ "window_id": 101, "format": "json" }),
    );
    assert!(!err);
    assert!(snap_after["tree"].as_str().unwrap().contains("\"Notes.txt\""));

    // 8. screenshot(include_deskmelt: true) works for display stream and fails on regular window
    let (_, _, err_non_display) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": 101, "include_deskmelt": true }),
    );
    assert!(err_non_display);

    let (display_meta, display_png, err_display) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": WindowInfo::display_window_id(0), "include_deskmelt": true }),
    );
    assert!(!err_display);
    assert!(display_png.is_some());
    assert_eq!(display_meta["deskmeltWindowsHidden"], false, "{display_meta}");
    // Reusing the same stream without asking keeps showing them; asking not to hides them again.
    let (reused, _, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": WindowInfo::display_window_id(0) }),
    );
    assert!(!err);
    assert_eq!(reused["deskmeltWindowsHidden"], false, "{reused}");
    let (hidden, _, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": WindowInfo::display_window_id(0), "include_deskmelt": false }),
    );
    assert!(!err);
    assert_eq!(hidden["deskmeltWindowsHidden"], true, "{hidden}");
    // An ordinary window has no such field.
    let (plain, _, err) = call_json(&mut handler, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    assert!(plain.get("deskmeltWindowsHidden").is_none(), "{plain}");

    let (_, _, err) = call_json(&mut handler, "release", json!({}));
    assert!(!err);

    let recorded = log.lock().unwrap();
    assert!(
        recorded
            .performed_element_actions
            .iter()
            .any(|(id, a)| *id == 2 && matches!(a, ElementAction::Press {}))
    );
    assert!(
        recorded
            .performed_element_actions
            .iter()
            .any(|(id, a)| *id == 3 && matches!(a, ElementAction::SetValue { value } if value == "Notes.txt"))
    );
    assert!(
        recorded
            .opened_includes_own_apps
            .contains(&(WindowInfo::display_window_id(0), Some(true)))
    );
    // pre-click probe & wait used cache=false
    assert!(recorded.element_queries.contains(&Some(false)));
}

#[test]
fn phase3_compare_and_record_annex_b() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server_thread) = spawn_fake_server(Arc::clone(&log), false);

    let cfg = Config {
        max_image_dimension: 1568,
        servers: vec![ServerConfig {
            name: "s1".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "123456".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![".*".into()],
            },
            read_only: false,
            allow_destructive: false,
            allow_displays: true,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
    };

    let manager = RemoteManager::from_config(&cfg).unwrap();
    let mut handler = ToolsHandler::new(manager, cfg.max_image_dimension);

    // 1. Capture baseline screenshot -> gets shotId s1
    let (s1_meta, _, err) = call_json(&mut handler, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    assert_eq!(s1_meta["shotId"], "s1");

    // 2. Press Save via element_action(screenshot: true) -> sets saved_banner_visible and updates pixel (0,0) red -> shotId s2
    let (s2_meta, _, err) = call_json(
        &mut handler,
        "element_action",
        json!({
            "window_id": 101,
            "selector": { "role": "button", "name": "Save" },
            "action": "press",
            "screenshot": true,
        }),
    );
    assert!(!err);
    assert_eq!(s2_meta["shotId"], "s2");

    // 3. Compare s1 vs s2 (and alias previous vs latest)
    let (diff_full, _, err) = call_json(
        &mut handler,
        "compare",
        json!({ "shot_a": "s1", "shot_b": "s2" }),
    );
    assert!(!err, "compare failed: {diff_full}");
    assert_eq!(diff_full["diff"]["changed"], true);
    assert_eq!(diff_full["diff"]["changedPixels"], 1);
    assert_eq!(diff_full["diff"]["totalPixels"], 16);
    assert_eq!(
        diff_full["diff"]["diffRegion"],
        json!({ "x": 0, "y": 0, "width": 1, "height": 1 })
    );

    let (diff_sub, _, err) = call_json(
        &mut handler,
        "compare",
        json!({
            "shot_a": "previous",
            "shot_b": "latest",
            "region": { "x": 1, "y": 1, "width": 2, "height": 2 },
        }),
    );
    assert!(!err);
    assert_eq!(diff_sub["diff"]["changed"], false);
    assert_eq!(diff_sub["diff"]["changedPixels"], 0);

    // 4. Record Annex B stream to custom output path and verify bytes + ffmpeg commands + RequestKeyFrame
    let out_path =
        std::env::temp_dir().join(format!("deskmelt-mcp-rec-test-{}.h264", Uuid::new_v4()));
    let (rec_meta, _, err) = call_json(
        &mut handler,
        "record",
        json!({
            "window_id": 101,
            "seconds": 0.25,
            "output_path": out_path.to_string_lossy(),
        }),
    );
    assert!(!err, "record failed: {rec_meta}");
    let rec = &rec_meta["recording"];
    assert_eq!(rec["codec"], "H.264");
    assert_eq!(rec["ffmpegFormat"], "h264");
    assert!(rec["keyFrames"].as_u64().unwrap() >= 1);
    assert!(rec["framesWritten"].as_u64().unwrap() >= 2);
    assert!(
        rec["ffmpegCommands"]["extractFrames"]
            .as_str()
            .unwrap()
            .contains("ffmpeg -y -f h264")
    );
    let recorded_bytes = std::fs::read(&out_path).unwrap();
    let _ = std::fs::remove_file(&out_path);
    assert!(recorded_bytes.starts_with(&[0, 0, 0, 1, 0x09, 0xF0]));
    assert!(recorded_bytes.windows(6).any(|w| w == [0, 0, 0, 1, 0x65, 0x88]));

    let (_, _, err) = call_json(&mut handler, "release", json!({}));
    assert!(!err);
    assert!(!log.lock().unwrap().key_frame_requests.is_empty());
}

fn make_regression_handler(port: u16, read_only: bool) -> ToolsHandler {
    let cfg = Config {
        servers: vec![ServerConfig {
            name: "mac".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "123456".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![".*".into()],
            },
            read_only,
            allow_destructive: true,
            allow_displays: false,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };
    ToolsHandler::new(RemoteManager::from_config(&cfg).unwrap(), 1568)
}

#[test]
fn menu_is_non_activating_and_refreshes_live_menu_bar_and_submenu_state() {
    #[derive(Clone)]
    struct MenuScenario {
        undo_enabled: bool,
        show_tools_menu: bool,
    }

    let scenario = Arc::new(Mutex::new(MenuScenario {
        undo_enabled: false,
        show_tools_menu: false,
    }));
    let focus_requests = Arc::new(Mutex::new(Vec::<u32>::new()));
    let menu_bar_requests = Arc::new(Mutex::new(Vec::<u32>::new()));
    let refreshed_paths = Arc::new(Mutex::new(Vec::<Vec<MenuPathElement>>::new()));
    let pressed_paths = Arc::new(Mutex::new(Vec::<Vec<MenuPathElement>>::new()));

    let scenario_srv = scenario.clone();
    let focus_srv = focus_requests.clone();
    let menu_bar_srv = menu_bar_requests.clone();
    let refresh_srv = refreshed_paths.clone();
    let press_srv = pressed_paths.clone();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let join = thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut peer = Peer { stream };
        let win = WindowInfo {
            window_id: 101,
            process_id: 1001,
            bundle_id: Some("com.apple.TextEdit".into()),
            app_name: "TextEdit".into(),
            title: "Doc.txt".into(),
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size { width: 400.0, height: 300.0 },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None, is_frontmost: None, is_input_blocked: None,
        };
        let build_menus = |state: &MenuScenario| -> Vec<RemoteMenuItem> {
            let edit_children = vec![RemoteMenuItem {
                index: 0,
                title: "Undo".into(),
                is_enabled: state.undo_enabled,
                is_separator: false,
                is_checked: state.undo_enabled,
                key_equivalent: "z".into(),
                key_modifiers: 0,
                children: None,
            }];
            let mut bar = vec![RemoteMenuItem {
                index: 0,
                title: "Edit".into(),
                is_enabled: true,
                is_separator: false,
                is_checked: false,
                key_equivalent: String::new(),
                key_modifiers: 0,
                children: Some(edit_children),
            }];
            if state.show_tools_menu {
                bar.push(RemoteMenuItem {
                    index: 1,
                    title: "Tools".into(),
                    is_enabled: true,
                    is_separator: false,
                    is_checked: false,
                    key_equivalent: String::new(),
                    key_modifiers: 0,
                    children: Some(vec![]),
                });
            }
            bar
        };

        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let Some(wire) = peer.read() else { break };
            match wire {
                WireMessage::Control(ControlMessage::Hello { .. }) => {
                    peer.send(ControlMessage::HelloAck {
                        value: HelloAck {
                            protocol_version: PROTOCOL_VERSION,
                            server_id: Uuid::from_u128(11),
                            server_name: "fake-mac".into(),
                            default_encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            supported_codecs: vec![VideoCodec::H264],
                            server_platform: Some(ServerPlatform::MacOs),
                            capabilities: Some(vec![ServerCapability::RemoteMenus]),
                            server_instance_id: Some(Uuid::from_u128(22)),
                            server_build: None,
                            pairing_code: None,
                            supports_controls_only: None,
                        },
                    });
                    peer.send(ControlMessage::WindowList { value: vec![win.clone()] });
                }
                WireMessage::Control(ControlMessage::ListWindows {}) => {
                    peer.send(ControlMessage::WindowList { value: vec![win.clone()] });
                }
                WireMessage::Control(ControlMessage::OpenStream { .. }) => {
                    peer.send(ControlMessage::StreamStarted {
                        value: StreamStarted {
                            stream_id: 10,
                            window: win.clone(),
                            encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            parent_stream_id: None,
                            video_canvas_size: None,
                        },
                    });
                }
                WireMessage::Control(ControlMessage::FocusWindow { stream_id }) => {
                    focus_srv.lock().unwrap().push(stream_id);
                    let menus = build_menus(&scenario_srv.lock().unwrap());
                    peer.send(ControlMessage::MenuBar { stream_id, menus });
                }
                WireMessage::Control(ControlMessage::RequestMenuBar { stream_id }) => {
                    menu_bar_srv.lock().unwrap().push(stream_id);
                    let menus = build_menus(&scenario_srv.lock().unwrap());
                    peer.send(ControlMessage::MenuBar { stream_id, menus });
                }
                WireMessage::Control(ControlMessage::RefreshMenu { stream_id, path }) => {
                    refresh_srv.lock().unwrap().push(path.clone());
                    let state = scenario_srv.lock().unwrap().clone();
                    let items = build_menus(&state)
                        .into_iter()
                        .find(|m| m.title == path[0].title)
                        .and_then(|m| m.children)
                        .unwrap_or_default();
                    peer.send(ControlMessage::MenuUpdated { stream_id, path, items });
                }
                WireMessage::Control(ControlMessage::PressMenuItem { path, .. }) => {
                    press_srv.lock().unwrap().push(path);
                }
                _ => {}
            }
        }
    });

    // Read-only session must never emit FocusWindow when reading menus.
    let mut ro = make_regression_handler(port, true);
    let (top1, _, err) = call_json(&mut ro, "menu", json!({ "window_id": 101 }));
    assert!(!err, "readOnly top menu failed: {top1}");
    assert_eq!(top1["items"].as_array().unwrap().len(), 1);
    assert_eq!(top1["items"][0]["title"], "Edit");

    let (edit1, _, err) = call_json(&mut ro, "menu", json!({ "window_id": 101, "path": ["Edit"] }));
    assert!(!err, "readOnly Edit menu failed: {edit1}");
    assert_eq!(edit1["items"][0]["title"], "Undo");
    assert_eq!(edit1["items"][0]["isEnabled"], false);

    // Flip server state: Undo becomes enabled & checked, and top-level "Tools" menu appears.
    {
        let mut s = scenario.lock().unwrap();
        s.undo_enabled = true;
        s.show_tools_menu = true;
    }

    // Subsequent menu calls must refresh even when cached children were Some([...]).
    let (top2, _, err) = call_json(&mut ro, "menu", json!({ "window_id": 101 }));
    assert!(!err);
    let titles: Vec<&str> = top2["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["title"].as_str())
        .collect();
    assert_eq!(titles, vec!["Edit", "Tools"]);

    let (edit2, _, err) = call_json(&mut ro, "menu", json!({ "window_id": 101, "path": ["Edit"] }));
    assert!(!err);
    assert_eq!(edit2["items"][0]["isEnabled"], true);
    assert_eq!(edit2["items"][0]["isChecked"], true);
    assert!(focus_requests.lock().unwrap().is_empty(), "readOnly menu sent FocusWindow");
    assert!(menu_bar_requests.lock().unwrap().len() >= 4);
    let _ = call_json(&mut ro, "release", json!({}));

    drop(ro);
    let _ = join.join();
}

#[test]
fn press_menu_refreshes_disabled_state_and_avoids_focus_window() {
    let undo_enabled = Arc::new(Mutex::new(false));
    let focus_requests = Arc::new(Mutex::new(Vec::<u32>::new()));
    let pressed_paths = Arc::new(Mutex::new(Vec::<Vec<MenuPathElement>>::new()));

    let undo_srv = undo_enabled.clone();
    let focus_srv = focus_requests.clone();
    let press_srv = pressed_paths.clone();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let join = thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut peer = Peer { stream };
        let win = WindowInfo {
            window_id: 101,
            process_id: 1001,
            bundle_id: Some("com.apple.TextEdit".into()),
            app_name: "TextEdit".into(),
            title: "Doc.txt".into(),
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size { width: 400.0, height: 300.0 },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None, is_frontmost: None, is_input_blocked: None,
        };
        let make_bar = |enabled: bool| {
            vec![RemoteMenuItem {
                index: 0,
                title: "Edit".into(),
                is_enabled: true,
                is_separator: false,
                is_checked: false,
                key_equivalent: String::new(),
                key_modifiers: 0,
                children: Some(vec![RemoteMenuItem {
                    index: 0,
                    title: "Undo".into(),
                    is_enabled: enabled,
                    is_separator: false,
                    is_checked: false,
                    key_equivalent: "z".into(),
                    key_modifiers: 0,
                    children: None,
                }]),
            }]
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let Some(wire) = peer.read() else { break };
            match wire {
                WireMessage::Control(ControlMessage::Hello { .. }) => {
                    peer.send(ControlMessage::HelloAck {
                        value: HelloAck {
                            protocol_version: PROTOCOL_VERSION,
                            server_id: Uuid::from_u128(11),
                            server_name: "fake-mac".into(),
                            default_encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            supported_codecs: vec![VideoCodec::H264],
                            server_platform: Some(ServerPlatform::MacOs),
                            capabilities: Some(vec![ServerCapability::RemoteMenus]),
                            server_instance_id: Some(Uuid::from_u128(22)),
                            server_build: None,
                            pairing_code: None,
                            supports_controls_only: None,
                        },
                    });
                    peer.send(ControlMessage::WindowList { value: vec![win.clone()] });
                }
                WireMessage::Control(ControlMessage::OpenStream { .. }) => {
                    peer.send(ControlMessage::StreamStarted {
                        value: StreamStarted {
                            stream_id: 10,
                            window: win.clone(),
                            encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            parent_stream_id: None,
                            video_canvas_size: None,
                        },
                    });
                }
                WireMessage::Control(ControlMessage::FocusWindow { stream_id }) => {
                    focus_srv.lock().unwrap().push(stream_id);
                }
                WireMessage::Control(ControlMessage::RequestMenuBar { stream_id }) => {
                    let enabled = *undo_srv.lock().unwrap();
                    peer.send(ControlMessage::MenuBar { stream_id, menus: make_bar(enabled) });
                }
                WireMessage::Control(ControlMessage::RefreshMenu { stream_id, path }) => {
                    let enabled = *undo_srv.lock().unwrap();
                    let items = make_bar(enabled).into_iter().next().unwrap().children.unwrap();
                    peer.send(ControlMessage::MenuUpdated { stream_id, path, items });
                }
                WireMessage::Control(ControlMessage::PressMenuItem { path, .. }) => {
                    press_srv.lock().unwrap().push(path);
                }
                _ => {}
            }
        }
    });

    let mut rw = make_regression_handler(port, false);
    // Warm menu cache while Undo is disabled.
    let (err_val, _, err) = call_json(&mut rw, "press_menu", json!({ "window_id": 101, "path": ["Edit", "Undo"] }));
    assert!(err, "expected disabled error, got {err_val}");

    // Flip Undo to enabled: press_menu must see it immediately via live refresh.
    *undo_enabled.lock().unwrap() = true;
    let (ok_val, _, err) = call_json(&mut rw, "press_menu", json!({ "window_id": 101, "path": ["Edit", "Undo"] }));
    assert!(!err, "press_menu failed after Undo became enabled: {ok_val}");
    assert_eq!(pressed_paths.lock().unwrap().len(), 1);

    // Flip Undo back to disabled: press_menu must reject again via live refresh.
    *undo_enabled.lock().unwrap() = false;
    let (err_val, _, err) = call_json(&mut rw, "press_menu", json!({ "window_id": 101, "path": ["Edit", "Undo"] }));
    assert!(err, "expected disabled error after re-disabling, got {err_val}");
    assert!(focus_requests.lock().unwrap().is_empty());

    let _ = call_json(&mut rw, "release", json!({}));
    drop(rw);
    let _ = join.join();
}

#[test]
fn windows_handles_empty_initial_and_repeated_identical_lists_fast() {
    let sample_win = WindowInfo {
        window_id: 101,
        process_id: 1001,
        bundle_id: Some("com.apple.TextEdit".into()),
        app_name: "TextEdit".into(),
        title: "Doc.txt".into(),
        frame: Rect {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size { width: 400.0, height: 300.0 },
        },
        close_button_origin: None,
        close_button_bounds: None,
        button_background: None,
        display_id: None,
        is_minimized: None, is_frontmost: None, is_input_blocked: None,
    };

    let spawn_list_server = |initial_windows: Vec<WindowInfo>| -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let join = thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut peer = Peer { stream };
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                let Some(wire) = peer.read() else { break };
                match wire {
                    WireMessage::Control(ControlMessage::Hello { .. }) => {
                        peer.send(ControlMessage::HelloAck {
                            value: HelloAck {
                                protocol_version: PROTOCOL_VERSION,
                                server_id: Uuid::from_u128(11),
                                server_name: "fake-mac".into(),
                                default_encoding: EncodingProfile {
                                    codec: VideoCodec::H264,
                                    low_latency: true,
                                    scale: Scale::Native,
                                    max_frame_rate: 60,
                                },
                                supported_codecs: vec![VideoCodec::H264],
                                server_platform: Some(ServerPlatform::MacOs),
                                capabilities: None,
                                server_instance_id: Some(Uuid::from_u128(22)),
                                server_build: None,
                                pairing_code: None,
                                supports_controls_only: None,
                            },
                        });
                        peer.send(ControlMessage::AppList { value: vec![] });
                    }
                    WireMessage::Control(ControlMessage::ListWindows {}) => {
                        peer.send(ControlMessage::WindowList { value: initial_windows.clone() });
                    }
                    _ => {}
                }
            }
        });
        (port, join)
    };

    // 1. Empty initial WindowList, repeated empty WindowList, and empty AppList all return fast.
    let (port_empty, join_empty) = spawn_list_server(vec![]);
    let mut h_empty = make_regression_handler(port_empty, true);

    let t0 = Instant::now();
    let (w1, _, err) = call_json(&mut h_empty, "windows", json!({}));
    assert!(!err, "empty WindowList failed: {w1}");
    assert_eq!(w1["windows"].as_array().unwrap().len(), 0);
    assert!(t0.elapsed() < Duration::from_secs(1), "empty windows took {:?}", t0.elapsed());

    let t0b = Instant::now();
    let (w1b, _, err) = call_json(&mut h_empty, "windows", json!({}));
    assert!(!err, "repeat empty WindowList failed: {w1b}");
    assert_eq!(w1b["windows"].as_array().unwrap().len(), 0);
    assert!(t0b.elapsed() < Duration::from_secs(1), "repeat empty windows took {:?}", t0b.elapsed());

    let t_apps = Instant::now();
    let (a1, _, err) = call_json(&mut h_empty, "apps", json!({}));
    assert!(!err, "empty AppList failed: {a1}");
    assert_eq!(a1["apps"].as_array().unwrap().len(), 0);
    assert!(t_apps.elapsed() < Duration::from_secs(1), "empty apps took {:?}", t_apps.elapsed());

    let _ = call_json(&mut h_empty, "release", json!({}));
    drop(h_empty);
    let _ = join_empty.join();

    // 2. Repeated identical non-empty WindowList calls must return immediately (< 1s each).
    let (port_nonempty, join_nonempty) = spawn_list_server(vec![sample_win]);
    let mut h = make_regression_handler(port_nonempty, true);

    let t1 = Instant::now();
    let (w2, _, err) = call_json(&mut h, "windows", json!({}));
    assert!(!err);
    assert_eq!(w2["windows"].as_array().unwrap().len(), 1);
    assert!(t1.elapsed() < Duration::from_secs(1));

    let t2 = Instant::now();
    let (w3, _, err) = call_json(&mut h, "windows", json!({}));
    assert!(!err);
    assert_eq!(w3["windows"].as_array().unwrap().len(), 1);
    assert!(t2.elapsed() < Duration::from_secs(1), "identical windows call hung: {:?}", t2.elapsed());

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join_nonempty.join();
}

#[test]
fn wait_element_gone_does_not_succeed_on_truncated_snapshot() {
    #[derive(Clone, Copy)]
    enum TruncateMode {
        AlwaysTruncated,
        RevealAndRemoveAfterWiden,
    }

    let mode = Arc::new(Mutex::new(TruncateMode::AlwaysTruncated));
    let requested_max_nodes = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));

    let mode_srv = mode.clone();
    let max_nodes_srv = requested_max_nodes.clone();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let join = thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut peer = Peer { stream };
        let win = WindowInfo {
            window_id: 101,
            process_id: 1001,
            bundle_id: Some("com.apple.TextEdit".into()),
            app_name: "TextEdit".into(),
            title: "Doc.txt".into(),
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size { width: 400.0, height: 300.0 },
            },
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None, is_frontmost: None, is_input_blocked: None,
        };
        let root_node = UIElement {
            id: 1,
            parent: None,
            role: "window".into(),
            platform_role: "AXWindow".into(),
            name: Some("Doc.txt".into()),
            value: None,
            identifier: None,
            description: None,
            frame: Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size { width: 400.0, height: 300.0 },
            },
            is_enabled: true,
            is_focused: Some(true),
            is_selected: None,
            is_checked: None,
            is_expanded: None,
            actions: vec![],
        };
        let spinner_node = UIElement {
            id: 2,
            parent: Some(1),
            role: "progressIndicator".into(),
            platform_role: "AXProgressIndicator".into(),
            name: Some("Loading".into()),
            value: None,
            identifier: Some("loading-spinner".into()),
            description: None,
            frame: Rect {
                origin: Point { x: 20.0, y: 20.0 },
                size: Size { width: 32.0, height: 32.0 },
            },
            is_enabled: true,
            is_focused: Some(false),
            is_selected: None,
            is_checked: None,
            is_expanded: None,
            actions: vec![],
        };

        let mut widened_seen = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let Some(wire) = peer.read() else { break };
            match wire {
                WireMessage::Control(ControlMessage::Hello { .. }) => {
                    peer.send(ControlMessage::HelloAck {
                        value: HelloAck {
                            protocol_version: PROTOCOL_VERSION,
                            server_id: Uuid::from_u128(11),
                            server_name: "fake-mac".into(),
                            default_encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            supported_codecs: vec![VideoCodec::H264],
                            server_platform: Some(ServerPlatform::MacOs),
                            capabilities: Some(vec![ServerCapability::UiElements]),
                            server_instance_id: Some(Uuid::from_u128(22)),
                            server_build: None,
                            pairing_code: None,
                            supports_controls_only: None,
                        },
                    });
                    peer.send(ControlMessage::WindowList { value: vec![win.clone()] });
                }
                WireMessage::Control(ControlMessage::OpenStream { .. }) => {
                    peer.send(ControlMessage::StreamStarted {
                        value: StreamStarted {
                            stream_id: 10,
                            window: win.clone(),
                            encoding: EncodingProfile {
                                codec: VideoCodec::H264,
                                low_latency: true,
                                scale: Scale::Native,
                                max_frame_rate: 60,
                            },
                            parent_stream_id: None,
                            video_canvas_size: None,
                        },
                    });
                }
                WireMessage::Control(ControlMessage::RequestElements { request_id, query, .. }) => {
                    max_nodes_srv.lock().unwrap().push(query.max_nodes);
                    let cur_mode = *mode_srv.lock().unwrap();
                    let snapshot = match cur_mode {
                        TruncateMode::AlwaysTruncated => ElementSnapshot {
                            generation: 0,
                            nodes: vec![root_node.clone()],
                            truncated: true,
                        },
                        TruncateMode::RevealAndRemoveAfterWiden => {
                            if query.max_nodes == Some(2000) {
                                if !widened_seen {
                                    widened_seen = true;
                                    // First widened poll sees spinner still present.
                                    ElementSnapshot {
                                        generation: 0,
                                        nodes: vec![root_node.clone(), spinner_node.clone()],
                                        truncated: false,
                                    }
                                } else {
                                    // Next widened poll sees complete tree without spinner.
                                    ElementSnapshot {
                                        generation: 0,
                                        nodes: vec![root_node.clone()],
                                        truncated: false,
                                    }
                                }
                            } else {
                                ElementSnapshot {
                                    generation: 0,
                                    nodes: vec![root_node.clone()],
                                    truncated: true,
                                }
                            }
                        }
                    };
                    peer.send(ControlMessage::ElementTree { request_id, snapshot });
                }
                _ => {}
            }
        }
    });

    let mut h = make_regression_handler(port, true);

    // 1. Truncated snapshots where target is missing must NOT satisfy gone=true; wait times out with truncated=true.
    let (w_timeout, _, err) = call_json(
        &mut h,
        "wait",
        json!({
            "window_id": 101,
            "element": { "identifier": "loading-spinner", "gone": true },
            "timeout_ms": 450,
        }),
    );
    assert!(!err, "wait errored: {w_timeout}");
    assert_eq!(w_timeout["wait"]["satisfied"], false);
    assert_eq!(w_timeout["wait"]["truncated"], true);
    assert!(w_timeout["wait"]["reason"].as_str().unwrap_or("").contains("truncated"));
    assert!(requested_max_nodes.lock().unwrap().contains(&Some(2000)));

    // 2. Once widened snapshot is non-truncated and spinner disappears, wait succeeds cleanly.
    requested_max_nodes.lock().unwrap().clear();
    *mode.lock().unwrap() = TruncateMode::RevealAndRemoveAfterWiden;
    let (w_ok, _, err) = call_json(
        &mut h,
        "wait",
        json!({
            "window_id": 101,
            "element": { "identifier": "loading-spinner", "gone": true },
            "timeout_ms": 2000,
        }),
    );
    assert!(!err, "wait errored: {w_ok}");
    assert_eq!(w_ok["wait"]["satisfied"], true);
    assert!(w_ok["wait"].get("truncated").is_none());

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn reloads_config_in_same_session_when_file_changes() {
    struct TempFileGuard(std::path::PathBuf);
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let log_a = Arc::new(Mutex::new(ServerLog::default()));
    let log_b = Arc::new(Mutex::new(ServerLog::default()));
    let log_c = Arc::new(Mutex::new(ServerLog::default()));
    let (port_a, _srv_a) = spawn_fake_server(Arc::clone(&log_a), true);
    let (port_b, _srv_b) = spawn_fake_server(Arc::clone(&log_b), true);
    let (port_c, _srv_c) = spawn_fake_server(Arc::clone(&log_c), true);

    let cfg_path = std::env::temp_dir().join(format!("deskmelt-mcp-reload-{}.json", Uuid::new_v4()));
    let _cleanup = TempFileGuard(cfg_path.clone());

    let write_cfg = |json_val: Value| {
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&json_val).unwrap()).unwrap();
    };

    // 1. Initial config: alpha read-only, only TextEdit, no displays.
    write_cfg(json!({
        "maxImageDimension": 1568,
        "servers": [{
            "name": "alpha",
            "host": "127.0.0.1",
            "port": port_a,
            "code": { "value": "secret-a" },
            "allow": { "apps": ["com.apple.TextEdit"], "titles": [".*"] },
            "readOnly": true,
            "allowDestructive": false,
            "allowDisplays": false
        }]
    }));

    let (mut handler, _warnings) = ToolsHandler::from_config_path(cfg_path.clone()).unwrap();

    let (srv_val, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(!err);
    assert_eq!(srv_val["servers"].as_array().unwrap().len(), 1);
    assert_eq!(srv_val["servers"][0]["readOnly"], true);

    // Connect alpha and verify initial allowlist & readOnly enforcement.
    let (win_val, _, err) = call_json(&mut handler, "windows", json!({ "server": "alpha" }));
    assert!(!err);
    assert_eq!(win_val["windows"].as_array().unwrap().len(), 1);
    assert_eq!(win_val["windows"][0]["windowID"], 101);

    let (type_err_val, _, err) = call_json(
        &mut handler,
        "type",
        json!({ "server": "alpha", "window_id": 101, "text": "blocked" }),
    );
    assert!(err, "readOnly=true should reject typing: {type_err_val}");

    // 2. Update config in-place: expand alpha policy, update maxImageDimension, and add beta.
    write_cfg(json!({
        "maxImageDimension": 2,
        "servers": [
            {
                "name": "alpha",
                "host": "127.0.0.1",
                "port": port_a,
                "code": { "value": "secret-a" },
                "allow": { "apps": ["com.apple.TextEdit", "com.apple.Safari"], "titles": [".*"] },
                "readOnly": false,
                "allowDestructive": false,
                "allowDisplays": true
            },
            {
                "name": "beta",
                "host": "127.0.0.1",
                "port": port_b,
                "code": { "value": "secret-b" },
                "allow": { "apps": ["com.apple.Safari"], "titles": [".*"] },
                "readOnly": true
            }
        ]
    }));

    // Existing server alpha stays connected while picking up new policy; beta appears immediately.
    let (srv_val2, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(!err, "servers failed after config update: {srv_val2}");
    let srvs = srv_val2["servers"].as_array().unwrap();
    assert_eq!(srvs.len(), 2);
    assert_eq!(srvs[0]["name"], "alpha");
    assert_eq!(srvs[0]["state"], "connected");
    assert_eq!(srvs[0]["readOnly"], false);
    assert_eq!(srvs[0]["allowDisplays"], true);
    assert_eq!(srvs[1]["name"], "beta");
    assert_eq!(srvs[1]["state"], "disconnected");

    // Expanded allowlist + display access take effect immediately on alpha.
    let (win_val2, _, err) = call_json(&mut handler, "windows", json!({ "server": "alpha" }));
    assert!(!err);
    assert_eq!(win_val2["windows"].as_array().unwrap().len(), 3);

    // Updated maxImageDimension takes effect on screenshot.
    let (shot_val, shot_png, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "server": "alpha", "window_id": 101 }),
    );
    assert!(!err, "screenshot failed: {shot_val}");
    assert!(shot_png.is_some());
    assert_eq!(shot_val["imageWidth"], 2);
    assert_eq!(shot_val["imageHeight"], 2);

    // Mutating tools now work on alpha, and beta is reachable.
    let (_, _, err) = call_json(
        &mut handler,
        "type",
        json!({ "server": "alpha", "window_id": 101, "text": "ok" }),
    );
    assert!(!err);
    assert!(!log_a.lock().unwrap().received_inputs.is_empty());

    let (beta_wins, _, err) = call_json(&mut handler, "windows", json!({ "server": "beta" }));
    assert!(!err, "beta windows failed: {beta_wins}");
    assert_eq!(beta_wins["windows"].as_array().unwrap().len(), 1);
    assert_eq!(beta_wins["windows"][0]["windowID"], 202);

    // 3. Temporarily invalid JSON surfaces an error without crashing, and fixing recovers cleanly.
    std::fs::write(&cfg_path, "{ not valid json").unwrap();
    let (bad_val, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(err, "broken config should return error: {bad_val}");

    // 4. Changing port on beta resets its connection so it reconnects with new endpoint; removing alpha releases it.
    write_cfg(json!({
        "maxImageDimension": 1568,
        "servers": [{
            "name": "beta",
            "host": "127.0.0.1",
            "port": port_c,
            "code": { "value": "secret-c" },
            "allow": { "apps": ["com.apple.TextEdit"], "titles": [".*"] },
            "readOnly": true
        }]
    }));

    let (srv_val3, _, err) = call_json(&mut handler, "servers", json!({}));
    assert!(!err, "servers failed after recovery: {srv_val3}");
    let srvs3 = srv_val3["servers"].as_array().unwrap();
    assert_eq!(srvs3.len(), 1);
    assert_eq!(srvs3[0]["name"], "beta");
    assert_eq!(srvs3[0]["port"], port_c);
    assert_eq!(srvs3[0]["state"], "disconnected");

    let (alpha_err, _, err) = call_json(&mut handler, "windows", json!({ "server": "alpha" }));
    assert!(err, "removed server alpha should error: {alpha_err}");

    let (beta_wins2, _, err) = call_json(&mut handler, "windows", json!({ "server": "beta" }));
    assert!(!err, "beta reconnected to port_c failed: {beta_wins2}");
    assert_eq!(beta_wins2["windows"][0]["windowID"], 101);

    let _ = call_json(&mut handler, "release", json!({}));
}

#[test]
fn failed_operation_error_does_not_leak_into_next_operation() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err, "baseline screenshot must succeed");

    log.lock().unwrap().fail_next_screenshot = true;
    let (failed, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(err, "injected failure must surface: {failed}");
    assert!(failed.to_string().contains("synthetic screenshot failure"), "{failed}");

    // The connection still holds the failed screenshot's error; unrelated operations must not report it.
    let tmp = std::env::temp_dir().join(format!("dm-mcp-leak-{}.txt", Uuid::new_v4()));
    std::fs::write(&tmp, b"payload").unwrap();
    let (sent, _, err) = call_json(
        &mut h,
        "send_files",
        json!({ "window_id": 101, "paths": [tmp.to_string_lossy()] }),
    );
    let _ = std::fs::remove_file(&tmp);
    assert!(!err, "send_files inherited a stale error: {sent}");
    assert_eq!(sent["transfer"]["outcome"], "Dropped");

    log.lock().unwrap().fail_next_screenshot = true;
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(err);
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err, "screenshot inherited a stale error");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn send_files_without_wait_returns_transfer_id_and_wait_tracks_completion() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    log.lock().unwrap().hold_transfer_end = true;
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let tmp = std::env::temp_dir().join(format!("dm-mcp-nowait-{}.txt", Uuid::new_v4()));
    std::fs::write(&tmp, b"payload").unwrap();
    let started = Instant::now();
    let (sent, _, err) = call_json(
        &mut h,
        "send_files",
        json!({ "window_id": 101, "paths": [tmp.to_string_lossy()], "wait": false }),
    );
    // The sender reads the file while the transfer runs: keep it until the transfer has finished.
    assert!(!err, "send_files error: {sent}");
    assert!(started.elapsed() < Duration::from_secs(5), "wait:false must not block on completion");
    assert_eq!(sent["transfer"]["finished"], false, "{sent}");
    let transfer_id = sent["transfer"]["transferId"].as_u64().expect("transferId") as u32;

    // The server holds the end of the transfer, so waiting times out without an error.
    let (w, _, err) = call_json(
        &mut h,
        "wait",
        json!({ "transfer_id": transfer_id, "timeout_ms": 600 }),
    );
    assert!(!err, "{w}");
    assert_eq!(w["wait"]["satisfied"], false, "{w}");
    assert_eq!(w["wait"]["transfer"]["finished"], false);

    // Release it; any message makes the fake server notice.
    log.lock().unwrap().release_held_transfers = true;
    let (_, _, err) = call_json(&mut h, "clipboard", json!({ "action": "set", "text": "nudge" }));
    assert!(!err);
    let (w, _, err) = call_json(
        &mut h,
        "wait",
        json!({ "transfer_id": transfer_id, "timeout_ms": 5000 }),
    );
    assert!(!err, "{w}");
    assert_eq!(w["wait"]["satisfied"], true, "{w}");
    assert_eq!(w["wait"]["transfer"]["outcome"], "Dropped");
    assert_eq!(w["wait"]["transfer"]["finished"], true);

    let _ = std::fs::remove_file(&tmp);
    let (e, _, err) = call_json(&mut h, "wait", json!({ "transfer_id": 4242, "timeout_ms": 100 }));
    assert!(err, "unknown transfer must be an error: {e}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn snapshot_with_point_roots_the_tree_at_that_point() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let (full, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101 }));
    assert!(!err, "{full}");
    assert!(full["at"].is_null(), "no point means the whole window: {full}");
    let full_count = full["nodeCount"].as_u64().unwrap();
    assert!(full_count > 1);

    let (part, _, err) = call_json(
        &mut h,
        "snapshot",
        json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 }),
    );
    assert!(!err, "{part}");
    assert_eq!(part["at"]["x"], 0.5);
    assert_eq!(part["at"]["y"], 0.5);
    assert!(part["nodeCount"].as_u64().unwrap() < full_count, "{part}");

    // Pixel coordinates need a screenshot mapping, like click/move.
    let (_, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "x": 10.0, "y": 10.0 }));
    assert!(err, "pixel point without a screenshot must fail");
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    let (px, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "x": 2.0, "y": 2.0 }));
    assert!(!err, "{px}");

    // A half-specified point is rejected instead of silently falling back to the whole window.
    let (_, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "nx": 0.5 }));
    assert!(err);

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn input_screenshot_waits_for_screenshot_delay_ms() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);

    let started = Instant::now();
    let (_, img, err) = call_json(
        &mut h,
        "move",
        json!({ "window_id": 101, "nx": 0.5, "ny": 0.5, "screenshot": true, "screenshot_delay_ms": 400 }),
    );
    assert!(!err);
    assert!(img.is_some(), "the picture is still attached");
    assert!(started.elapsed() >= Duration::from_millis(400), "{:?}", started.elapsed());

    // The delay is bounded so that a single call cannot stall the server for long.
    let (bad, _, err) = call_json(
        &mut h,
        "move",
        json!({ "window_id": 101, "nx": 0.5, "ny": 0.5, "screenshot": true, "screenshot_delay_ms": -1 }),
    );
    assert!(err, "negative delay must be rejected: {bad}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn wait_stable_ms_detects_an_unchanging_picture_and_reports_timeouts() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    // The fake server's picture never changes, so it becomes stable after `stable_ms`.
    let (ok, _, err) = call_json(
        &mut h,
        "wait",
        json!({ "window_id": 101, "stable_ms": 300, "timeout_ms": 5000 }),
    );
    assert!(!err, "{ok}");
    assert_eq!(ok["wait"]["satisfied"], true, "{ok}");
    assert!(ok["wait"]["frames"].as_u64().unwrap() >= 2, "{ok}");
    assert!(ok["wait"]["stableForMs"].as_u64().unwrap() >= 300, "{ok}");
    assert_eq!(ok["wait"]["lastChangedRatio"], 0.0);

    // A region inside the window works too; the stable time can exceed the timeout.
    let (late, _, err) = call_json(
        &mut h,
        "wait",
        json!({
            "window_id": 101, "stable_ms": 4000, "timeout_ms": 600,
            "stable_region": { "x": 0.0, "y": 0.0, "width": 0.5, "height": 0.5 },
        }),
    );
    assert!(!err, "{late}");
    assert_eq!(late["wait"]["satisfied"], false, "{late}");

    // Invalid arguments are errors, not a silent fallback to another wait.
    for bad in [
        json!({ "window_id": 101, "stable_ms": 0 }),
        json!({ "stable_ms": 100 }),
        json!({ "window_id": 101, "stable_ms": 100, "stable_ratio": 2.0 }),
        json!({ "window_id": 101, "stable_ms": 100, "stable_region": { "x": 0.8, "y": 0.0, "width": 0.5, "height": 1.0 } }),
    ] {
        let (v, _, err) = call_json(&mut h, "wait", bad.clone());
        assert!(err, "{bad} should fail: {v}");
    }

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn wait_stable_ms_reports_the_shape_of_what_keeps_changing() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    log.lock().unwrap().alternate_screenshots = true;
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    // A caret-like bar blinks on every picture: the default tolerance never settles and the answer explains why.
    let (v, _, err) = call_json(
        &mut h,
        "wait",
        json!({ "window_id": 101, "stable_ms": 600, "timeout_ms": 1800 }),
    );
    assert!(!err, "{v}");
    let w = &v["wait"];
    assert_eq!(w["satisfied"], false, "{v}");
    assert!(w["comparisons"].as_u64().unwrap() >= 2, "{v}");
    assert_eq!(w["changedComparisons"], w["comparisons"], "{v}");
    assert_eq!(w["imageSize"], json!([40, 80]), "{v}");
    assert_eq!(w["unionDiffRegion"], json!({ "x": 20, "y": 30, "width": 2, "height": 16 }), "{v}");
    assert_eq!(w["unionDiffShape"], "tall_narrow", "{v}");
    let ratio = w["maxChangedRatio"].as_f64().unwrap();
    assert!((ratio - 32.0 / 3200.0).abs() < 1e-9, "{v}");
    let hint = w["hint"].as_str().expect("a timed-out wait that saw changes carries a hint");
    assert!(hint.contains("tall and narrow") && hint.contains("stable_ratio >="), "{hint}");

    // Following the hint (a ratio above the bar's 1%) settles it, and a satisfied wait carries no hint.
    let (v, _, err) = call_json(
        &mut h,
        "wait",
        json!({ "window_id": 101, "stable_ms": 600, "stable_ratio": 0.02, "timeout_ms": 5000 }),
    );
    assert!(!err, "{v}");
    assert_eq!(v["wait"]["satisfied"], true, "{v}");
    assert!(v["wait"].get("hint").is_none(), "{v}");
    assert_eq!(v["wait"]["unionDiffShape"], "tall_narrow", "tolerated differences are still reported: {v}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn pixel_actions_echo_the_picture_size_their_coordinates_were_read_against() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    // The fake server's pictures are 4x4: a full-size shot, then a 2-pixel-wide downscale, change the basis.
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);

    let (click, _, err) = call_json(&mut h, "click", json!({ "window_id": 101, "x": 2.0, "y": 2.0 }));
    assert!(!err, "{click}");
    assert_eq!(click["pixelBasis"], json!({ "imageWidth": 4, "imageHeight": 4 }), "{click}");

    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101, "max_dimension": 2 }));
    assert!(!err);
    let (mv, _, err) = call_json(&mut h, "move", json!({ "window_id": 101, "x": 1.0, "y": 1.0 }));
    assert!(!err, "{mv}");
    assert_eq!(mv["pixelBasis"], json!({ "imageWidth": 2, "imageHeight": 2 }), "{mv}");
    // (1, 1) on a 2x2 picture is the middle of the window (0.5); on the earlier 4x4 picture it would have been 0.25.
    assert_eq!(mv["position"], json!({ "x": 0.5, "y": 0.5 }), "{mv}");

    let (scroll, _, err) = call_json(&mut h, "scroll", json!({ "window_id": 101, "x": 1.0, "y": 1.0, "dy": -1 }));
    assert!(!err, "{scroll}");
    assert_eq!(scroll["pixelBasis"], json!({ "imageWidth": 2, "imageHeight": 2 }), "{scroll}");

    let (snap, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "x": 1.0, "y": 1.0, "max_nodes": 5 }));
    assert!(!err, "{snap}");
    assert_eq!(snap["pixelBasis"], json!({ "imageWidth": 2, "imageHeight": 2 }), "{snap}");

    // Normalized coordinates do not depend on a picture, so there is no basis to report.
    let (norm, _, err) = call_json(&mut h, "click", json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 }));
    assert!(!err, "{norm}");
    assert!(norm.get("pixelBasis").is_none(), "{norm}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn input_to_a_window_the_server_cannot_reach_carries_a_warning() {
    for blocked in [false, true] {
        let log = Arc::new(Mutex::new(ServerLog::default()));
        log.lock().unwrap().input_blocked = blocked;
        let (port, join) = spawn_fake_server(log.clone(), true);
        let mut h = make_regression_handler(port, false);

        let (listed, _, err) = call_json(&mut h, "windows", json!({}));
        assert!(!err, "{listed}");
        let textedit = listed["windows"].as_array().unwrap().iter().find(|w| w["windowID"] == 101).cloned().unwrap();
        assert_eq!(textedit.get("isInputBlocked").cloned(), blocked.then_some(json!(true)), "{textedit}");

        let (click, _, err) = call_json(&mut h, "click", json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 }));
        assert!(!err, "{click}");
        let (key, _, err) = call_json(&mut h, "key", json!({ "window_id": 101, "chord": "b" }));
        assert!(!err, "{key}");
        for (name, result) in [("click", &click), ("key", &key)] {
            if blocked {
                let warning = result["warning"].as_str().unwrap_or_else(|| panic!("{name}: no warning in {result}"));
                assert!(warning.contains("administrator") && !warning.contains("Secure Event Input"), "{name}: {warning}");
            } else {
                assert!(result.get("warning").is_none(), "{name}: {result}");
            }
        }

        let _ = call_json(&mut h, "release", json!({}));
        drop(h);
        let _ = join.join();
    }
}

#[test]
fn input_results_carry_a_warning_only_while_secure_input_is_active() {
    for secure in [false, true] {
        let log = Arc::new(Mutex::new(ServerLog::default()));
        log.lock().unwrap().secure_input = secure;
        let (port, join) = spawn_fake_server(log.clone(), true);
        let mut h = make_regression_handler(port, false);

        // The session state arrives right after the hello ack; wait until `servers` shows it (or, for the control
        // run, until the connection is up).
        let _ = call_json(&mut h, "windows", json!({}));
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let (servers, _, _) = call_json(&mut h, "servers", json!({}));
            let seen = servers["servers"][0]["sessionState"]["isSecureInputActive"] == true;
            if seen == secure && (secure || Instant::now() + Duration::from_millis(500) > deadline) {
                break;
            }
            assert!(Instant::now() < deadline, "session state never arrived: {servers}");
            thread::sleep(Duration::from_millis(50));
        }

        let (click, _, err) = call_json(&mut h, "click", json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 }));
        assert!(!err, "{click}");
        let (typed, _, err) = call_json(&mut h, "type", json!({ "window_id": 101, "text": "x" }));
        assert!(!err, "{typed}");
        let (key, _, err) = call_json(&mut h, "key", json!({ "window_id": 101, "chord": "b" }));
        assert!(!err, "{key}");
        for (name, result) in [("click", &click), ("type", &typed), ("key", &key)] {
            if secure {
                let warning = result["warning"].as_str().unwrap_or_else(|| panic!("{name}: no warning in {result}"));
                assert!(warning.contains("Secure Event Input"), "{name}: {warning}");
            } else {
                assert!(result.get("warning").is_none(), "{name}: {result}");
            }
        }

        let _ = call_json(&mut h, "release", json!({}));
        drop(h);
        let _ = join.join();
    }
}

#[test]
fn input_results_carry_a_warning_while_a_secure_desktop_is_up() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    log.lock().unwrap().secure_desktop = true;
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let _ = call_json(&mut h, "windows", json!({}));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (servers, _, _) = call_json(&mut h, "servers", json!({}));
        if servers["servers"][0]["sessionState"]["isSecureDesktopActive"] == true {
            break;
        }
        assert!(Instant::now() < deadline, "session state never arrived: {servers}");
        thread::sleep(Duration::from_millis(50));
    }

    let (click, _, err) = call_json(&mut h, "click", json!({ "window_id": 101, "nx": 0.5, "ny": 0.5 }));
    assert!(!err, "{click}");
    let (key, _, err) = call_json(&mut h, "key", json!({ "window_id": 101, "chord": "b" }));
    assert!(!err, "{key}");
    for (name, result) in [("click", &click), ("key", &key)] {
        let warning = result["warning"].as_str().unwrap_or_else(|| panic!("{name}: no warning in {result}"));
        assert!(warning.contains("User Account Control") && !warning.contains("Secure Event Input"), "{name}: {warning}");
    }

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn input_results_carry_a_warning_while_a_system_dialog_is_open() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    log.lock().unwrap().system_dialog = true;
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let _ = call_json(&mut h, "windows", json!({}));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (servers, _, _) = call_json(&mut h, "servers", json!({}));
        if servers["servers"][0]["sessionState"]["systemDialog"]["bundleID"] == "com.apple.SecurityAgent" {
            break;
        }
        assert!(Instant::now() < deadline, "session state never arrived: {servers}");
        thread::sleep(Duration::from_millis(50));
    }

    let (key, _, err) = call_json(&mut h, "key", json!({ "window_id": 101, "chord": "b" }));
    assert!(!err, "{key}");
    let warning = key["warning"].as_str().unwrap_or_else(|| panic!("no warning in {key}"));
    assert!(warning.contains("SecurityAgent") && warning.contains("entire screen"), "{warning}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn snapshot_scope_window_reads_the_window_under_a_point_on_a_display_stream() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let cfg = Config {
        servers: vec![ServerConfig {
            name: "mac".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value { value: "123456".into() },
            allow: AllowConfig { apps: vec!["com.apple.TextEdit".into()], titles: vec![".*".into()] },
            read_only: false,
            allow_destructive: true,
            allow_displays: true,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };
    let mut h = ToolsHandler::new(RemoteManager::from_config(&cfg).unwrap(), 1568);
    let display = WindowInfo::display_window_id(0);

    // Without a scope a point gives the element under it (one node); with `window` the whole window's tree.
    let (leaf, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": display, "nx": 0.5, "ny": 0.5 }));
    assert!(!err, "{leaf}");
    assert!(leaf["scope"].is_null(), "{leaf}");
    let (whole, _, err) = call_json(
        &mut h,
        "snapshot",
        json!({ "window_id": display, "nx": 0.5, "ny": 0.5, "scope": "window" }),
    );
    assert!(!err, "{whole}");
    assert_eq!(whole["scope"], "window", "{whole}");
    assert!(
        whole["nodeCount"].as_u64().unwrap() > leaf["nodeCount"].as_u64().unwrap(),
        "scope window must return more than the single element under the point: {leaf} vs {whole}"
    );
    // `element` is the default spelled out.
    let (explicit, _, err) = call_json(
        &mut h,
        "snapshot",
        json!({ "window_id": display, "nx": 0.5, "ny": 0.5, "scope": "element" }),
    );
    assert!(!err, "{explicit}");
    assert_eq!(explicit["nodeCount"], leaf["nodeCount"], "{explicit}");

    // What reached the server: no scope, window, then no scope again (`element` is the default and is not sent).
    let scopes = log.lock().unwrap().element_scopes.clone();
    assert_eq!(scopes, vec![None, Some(ElementScope::Window), None], "{scopes:?}");

    // Misuse is refused here instead of silently ignored: no point, an ordinary window, an unknown scope.
    for (args, expect) in [
        (json!({ "window_id": display, "scope": "window" }), "needs a point"),
        (json!({ "window_id": 101, "nx": 0.5, "ny": 0.5, "scope": "window" }), "only for display streams"),
        (json!({ "window_id": display, "nx": 0.5, "ny": 0.5, "scope": "tree" }), "unsupported snapshot scope"),
    ] {
        let (v, _, err) = call_json(&mut h, "snapshot", args.clone());
        assert!(err, "{args} should fail: {v}");
        assert!(v.to_string().contains(expect), "{args}: expected '{expect}' in {v}");
    }
    assert_eq!(log.lock().unwrap().element_scopes.len(), 3, "refused calls never reach the server");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

/// The caret bar of `test_png_caret` is white where it is on.
fn caret_is_on(png_base64: &str) -> bool {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(png_base64).unwrap();
    let image = deskmelt_mcp::image::decode_png(&bytes).unwrap();
    let at = (30 * image.width as usize + 20) * 4;
    image.rgba[at] == 255
}

#[test]
fn screenshot_without_a_reply_does_not_poison_the_next_request() {
    check_picture_recovery(PictureScenario::OmitFirst);
}

#[test]
fn screenshot_out_of_order_replies_are_matched_by_request_id() {
    check_picture_recovery(PictureScenario::CurrentBeforeOld);
}

#[test]
fn screenshot_late_failure_does_not_abort_the_next_request() {
    check_picture_recovery(PictureScenario::LateFailure);
}

#[test]
fn screenshot_timeout_cancels_only_its_own_transfer() {
    check_picture_recovery(PictureScenario::HoldFirstTransfer);
}

fn check_picture_recovery(scenario: PictureScenario) {
    let log = Arc::new(Mutex::new(ServerLog { picture_scenario: scenario, ..Default::default() }));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let h = make_regression_handler(port, false);
    let remote = h.manager().resolve(None).unwrap();
    let mut config = remote.config();
    config.allow.apps.push("com.apple.Safari".into());
    let policy = deskmelt_mcp::policy::ServerPolicy::from_config(&config).unwrap();
    remote.update_settings(config, policy);
    let first = remote.request_screenshot_within(101, None, Duration::from_millis(150));
    assert!(first.unwrap_err().contains("timed out waiting for screenshot"));
    // Request B is for another window. Its own blue PNG must arrive even when A is missing, late or fails.
    let (png, _, window, _) = remote.request_screenshot_within(202, None, Duration::from_secs(2)).unwrap();
    assert_eq!(window.window_id, 202);
    assert_eq!(png, test_png_4x4(), "the new window got an old picture");
    let (third, ..) = remote.request_screenshot_within(101, None, Duration::from_secs(2)).unwrap();
    assert_eq!(third, test_png_4x4());
    remote.release();
    drop(remote);
    drop(h);
    let _ = join.join();
    if scenario == PictureScenario::HoldFirstTransfer {
        assert_eq!(log.lock().unwrap().cancelled_picture_transfers, vec![0x8000_0002]);
    }
}

#[test]
fn screenshot_transfer_failure_reaches_its_own_waiter_and_next_capture_recovers() {
    let log = Arc::new(Mutex::new(ServerLog { picture_scenario: PictureScenario::CorruptFirstTransfer, ..Default::default() }));
    let (port, join) = spawn_fake_server(log, true);
    let h = make_regression_handler(port, false);
    let remote = h.manager().resolve(None).unwrap();
    let error = remote.request_screenshot_within(101, None, Duration::from_secs(2)).unwrap_err();
    assert!(!error.contains("timed out"), "a transfer failure must release its own waiter: {error}");
    let (png, ..) = remote.request_screenshot_within(101, None, Duration::from_secs(2)).unwrap();
    assert_eq!(png, test_png_4x4());
    remote.release();
    drop(remote);
    drop(h);
    let _ = join.join();
}

#[test]
fn stable_wait_gives_up_at_its_deadline_and_a_late_picture_is_not_taken_for_the_next_one() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    {
        let mut l = log.lock().unwrap();
        l.alternate_screenshots = true;
        // The wait takes pictures 1 and 2; the second one is answered 700 ms late.
        l.delay_screenshot = Some((2, 700));
    }
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    // A settling time (500 ms) longer than the timeout (300 ms) cannot succeed, and the late picture must not make it.
    let started = Instant::now();
    let (v, _, err) = call_json(&mut h, "wait", json!({ "window_id": 101, "stable_ms": 500, "timeout_ms": 300 }));
    let took = started.elapsed();
    assert!(!err, "{v}");
    assert_eq!(v["wait"]["satisfied"], false, "{v}");
    assert!(took < Duration::from_millis(600), "the wait ran {took:?} for a 300 ms timeout: {v}");
    assert_eq!(v["wait"]["frames"], 1, "the second picture was given up, not waited for: {v}");

    // The late reply of the abandoned request arrives first; it must be dropped, not returned as the next picture.
    // Pictures alternate: #1 on, #2 off (abandoned), #3 on.
    let (third_meta, third, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err, "{third_meta}");
    assert!(caret_is_on(&third.expect("a picture")), "the third request got the abandoned second picture");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn stable_wait_with_zero_or_too_short_a_timeout_returns_unsatisfied_promptly() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let (v, _, err) = call_json(&mut h, "wait", json!({ "window_id": 101, "stable_ms": 100, "timeout_ms": 0 }));
    assert!(!err, "{v}");
    assert_eq!(v["wait"]["satisfied"], false, "{v}");
    assert_eq!(v["wait"]["frames"], 0, "no picture is taken when there is no time: {v}");

    // An instantly answering server and a settling time longer than the timeout: unsatisfied at about the timeout.
    let started = Instant::now();
    let (v, _, err) = call_json(&mut h, "wait", json!({ "window_id": 101, "stable_ms": 800, "timeout_ms": 300 }));
    assert!(!err, "{v}");
    assert_eq!(v["wait"]["satisfied"], false, "{v}");
    assert!(started.elapsed() < Duration::from_millis(700), "{:?}", started.elapsed());
    assert!(v["wait"]["frames"].as_u64().unwrap() >= 1, "{v}");

    // The normal case still succeeds.
    let (v, _, err) = call_json(&mut h, "wait", json!({ "window_id": 101, "stable_ms": 300, "timeout_ms": 5000 }));
    assert!(!err, "{v}");
    assert_eq!(v["wait"]["satisfied"], true, "{v}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn revoking_a_parents_permission_on_reload_revokes_its_child_dialogs_too() {
    struct TempFileGuard(std::path::PathBuf);
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let log = Arc::new(Mutex::new(ServerLog::default()));
    log.lock().unwrap().emit_children = true;
    let (port, join) = spawn_fake_server(log.clone(), true);
    let cfg_path = std::env::temp_dir().join(format!("deskmelt-mcp-revoke-{}.json", Uuid::new_v4()));
    let _cleanup = TempFileGuard(cfg_path.clone());
    let write_cfg = |apps: Value| {
        let cfg = json!({
            "maxImageDimension": 1568,
            "servers": [{
                "name": "mac", "host": "127.0.0.1", "port": port,
                "code": { "value": "123456" },
                "allow": { "apps": apps, "titles": [".*"] },
                "readOnly": false, "allowDestructive": true, "allowDisplays": false
            }]
        });
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    };
    let ids = |v: &Value| -> Vec<u64> {
        let mut ids: Vec<u64> = v["windows"].as_array().unwrap().iter().map(|w| w["windowID"].as_u64().unwrap()).collect();
        ids.sort();
        ids
    };

    write_cfg(json!(["com.apple.TextEdit", "com.apple.Safari"]));
    let (mut h, _) = ToolsHandler::from_config_path(cfg_path.clone()).unwrap();

    // Open the parent: its child dialog and the child's child (not in the allowlist) come with it, and are usable.
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    let (list, _, err) = call_json(&mut h, "windows", json!({}));
    assert!(!err);
    assert_eq!(ids(&list), vec![101, 202, 303, 404], "{list}");
    for child in [303, 404] {
        let (v, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": child }));
        assert!(!err, "child {child} should be readable through its parent: {v}");
    }

    // Take TextEdit out of the allowlist. Safari stays.
    write_cfg(json!(["com.apple.Safari"]));
    let (list, _, err) = call_json(&mut h, "windows", json!({}));
    assert!(!err);
    assert_eq!(ids(&list), vec![202], "the parent and both children are gone from the list: {list}");
    for window in [101, 303, 404] {
        let (v, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": window }));
        assert!(err, "window {window} must be refused after its parent lost its permission: {v}");
        let (v, _, err) = call_json(&mut h, "type", json!({ "window_id": window, "text": "after revoke" }));
        assert!(err, "typing into {window} must be refused: {v}");
        let (v, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": window }));
        assert!(err, "reading the elements of {window} must be refused: {v}");
    }
    assert!(
        !log.lock().unwrap().received_inputs.iter().any(|e| matches!(e, InputEvent::Text { value } if value == "after revoke")),
        "no text reached the server"
    );
    // The window of the app that stays allowed keeps working.
    let (v, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 202 }));
    assert!(!err, "{v}");

    // Allowing it again brings the parent back, and its children when it is opened again.
    write_cfg(json!(["com.apple.TextEdit", "com.apple.Safari"]));
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    let (list, _, err) = call_json(&mut h, "windows", json!({}));
    assert!(!err);
    assert_eq!(ids(&list), vec![101, 202, 303, 404], "{list}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

#[test]
fn snapshot_filter_and_clearer_argument_errors() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, join) = spawn_fake_server(log.clone(), true);
    let mut h = make_regression_handler(port, false);

    let (full, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101 }));
    assert!(!err, "{full}");
    let total = full["nodeCount"].as_u64().unwrap();
    assert!(total > 3);
    assert!(full.get("matches").is_none(), "no filter, no filter fields: {full}");

    // A filter keeps the matches and their ancestors; `nodeCount` stays the whole snapshot.
    let (v, _, err) = call_json(
        &mut h,
        "snapshot",
        json!({ "window_id": 101, "filter": { "role": "textField" } }),
    );
    assert!(!err, "{v}");
    assert_eq!(v["nodeCount"].as_u64().unwrap(), total, "{v}");
    let shown = v["shownNodes"].as_u64().unwrap();
    assert!(v["matches"].as_u64().unwrap() >= 1 && shown < total, "{v}");
    assert!(v["tree"].as_str().unwrap().contains("textField"), "{v}");
    assert_eq!(v["filter"]["role"], "textField", "{v}");

    // The kept nodes' refs are the real ones: a filtered ref still works with element_action.
    let tree = v["tree"].as_str().unwrap();
    let ref_id = tree.lines().find(|l| l.contains("textField")).and_then(|l| l.split("[ref=").nth(1)).and_then(|r| r.split(']').next()).unwrap();
    let (a, _, err) = call_json(&mut h, "element_action", json!({ "window_id": 101, "action": "focus", "ref": ref_id }));
    assert!(!err, "{a}");

    // Nothing matches: zero matches, and a bad regex is an error that names the field.
    let (none, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "filter": { "nameRegex": "no-such-element-xyz" } }));
    assert!(!err, "{none}");
    assert_eq!(none["matches"], 0, "{none}");
    let (bad, _, err) = call_json(&mut h, "snapshot", json!({ "window_id": 101, "filter": { "nameRegex": "(" } }));
    assert!(err && bad.to_string().contains("nameRegex"), "{bad}");

    // `menu` path items: a title string or {index, title}; anything else says so instead of a serde variant error.
    let (menu_ok, _, err) = call_json(&mut h, "menu", json!({ "window_id": 101, "path": ["File"] }));
    assert!(!err, "{menu_ok}");
    let (bad_menu, _, err) = call_json(&mut h, "menu", json!({ "window_id": 101, "path": [{ "title": "File" }] }));
    assert!(err, "{bad_menu}");
    let text = bad_menu.to_string();
    assert!(text.contains("index") && text.contains("title") && !text.contains("untagged enum"), "{text}");
    let (bad_menu2, _, err) = call_json(&mut h, "menu", json!({ "window_id": 101, "path": [3] }));
    assert!(err && bad_menu2.to_string().contains("title string"), "{bad_menu2}");

    // A `region` outside the last screenshot explains what the reference is.
    let (_, _, err) = call_json(&mut h, "screenshot", json!({ "window_id": 101 }));
    assert!(!err);
    let (reg, _, err) = call_json(
        &mut h,
        "screenshot",
        json!({ "window_id": 101, "region": { "x": 0.0, "y": 100.0, "width": 50.0, "height": 50.0 } }),
    );
    assert!(err, "{reg}");
    let text = reg.to_string();
    assert!(text.contains("reference image") && text.contains("full screenshot"), "{text}");

    let _ = call_json(&mut h, "release", json!({}));
    drop(h);
    let _ = join.join();
}

fn logs_handler(port: u16, allow_server_logs: bool) -> ToolsHandler {
    let cfg = Config {
        servers: vec![ServerConfig {
            name: "mac".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value { value: "secret-999999".into() },
            allow: AllowConfig { apps: vec!["com.apple.TextEdit".into()], titles: vec![".*".into()] },
            read_only: true,
            allow_destructive: false,
            allow_displays: false,
            allow_display_input: false,
            allow_server_logs,
            max_video_size: None,
        }],
        max_image_dimension: 1568,
    };
    ToolsHandler::new(RemoteManager::from_config(&cfg).unwrap(), 1568)
}

#[test]
fn server_logs_need_the_policy_flag_and_redact_the_pairing_code() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server) = spawn_fake_server(Arc::clone(&log), true);

    // Off by default: refused before anything is sent.
    let mut denied = logs_handler(port, false);
    let (value, _, err) = call_json(&mut denied, "server_logs", json!({}));
    assert!(err);
    assert!(value.as_str().unwrap().contains("allowServerLogs"), "{value}");
    assert!(log.lock().unwrap().log_queries.is_empty());
    let (servers, _, _) = call_json(&mut denied, "servers", json!({}));
    assert_eq!(servers["servers"][0]["allowServerLogs"], false);

    // On: lines come back with the secret redacted, the query reaches the server as given, readOnly does not matter.
    let mut handler = logs_handler(port, true);
    let (value, _, err) = call_json(
        &mut handler,
        "server_logs",
        json!({ "since_seconds": 30.5, "max_lines": 10, "contains": "window" }),
    );
    assert!(!err, "{value}");
    assert_eq!(value["lineCount"], 2);
    assert_eq!(value["truncated"], true);
    let text = value.to_string();
    assert!(!text.contains("secret-999999"), "{text}");
    assert!(text.contains("window opened"));
    let query = log.lock().unwrap().log_queries.last().cloned().unwrap();
    assert_eq!(query.max_lines, Some(10));
    assert_eq!(query.since_seconds, Some(30.5));
    assert_eq!(query.contains.as_deref(), Some("window"));

    // A bad time window is refused without a request.
    let before = log.lock().unwrap().log_queries.len();
    let (_, _, err) = call_json(&mut handler, "server_logs", json!({ "since_seconds": -1 }));
    assert!(err);
    assert_eq!(log.lock().unwrap().log_queries.len(), before);

    // The server's own failure comes back as the tool's error.
    log.lock().unwrap().fail_logs = true;
    let (value, _, err) = call_json(&mut handler, "server_logs", json!({}));
    assert!(err);
    assert!(value.as_str().unwrap().contains("could not be opened"), "{value}");
}

#[test]
fn screenshot_return_image_false_stores_the_shot_without_returning_it() {
    let log = Arc::new(Mutex::new(ServerLog::default()));
    let (port, _server_thread) = spawn_fake_server(Arc::clone(&log), false);

    let cfg = Config {
        max_image_dimension: 1568,
        servers: vec![ServerConfig {
            name: "s1".into(),
            host: "127.0.0.1".into(),
            port,
            code: CodeSource::Value {
                value: "123456".into(),
            },
            allow: AllowConfig {
                apps: vec!["com.apple.TextEdit".into()],
                titles: vec![".*".into()],
            },
            read_only: false,
            allow_destructive: false,
            allow_displays: true,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }],
    };
    let manager = RemoteManager::from_config(&cfg).unwrap();
    let mut handler = ToolsHandler::new(manager, cfg.max_image_dimension);

    // return_image: false -> metadata only, but the picture is stored under its shotId.
    let (m1, img1, err) = call_json(
        &mut handler,
        "screenshot",
        json!({ "window_id": 101, "return_image": false }),
    );
    assert!(!err, "{m1}");
    assert!(img1.is_none(), "no image content expected");
    assert_eq!(m1["shotId"], "s1");
    assert_eq!(m1["imageReturned"], false);
    assert!(m1["imageWidth"].as_u64().unwrap() > 0);

    // The default still returns the image and adds no `imageReturned` field.
    let (m2, img2, err) = call_json(&mut handler, "screenshot", json!({ "window_id": 101 }));
    assert!(!err, "{m2}");
    assert!(img2.is_some());
    assert_eq!(m2["shotId"], "s2");
    assert!(m2.get("imageReturned").is_none());

    // The stored, never-returned picture is usable by compare.
    let (cmp, _, err) = call_json(
        &mut handler,
        "compare",
        json!({ "shot_a": "s1", "shot_b": "s2" }),
    );
    assert!(!err, "{cmp}");
    assert_eq!(cmp["diff"]["changedPixels"], 0);
}
