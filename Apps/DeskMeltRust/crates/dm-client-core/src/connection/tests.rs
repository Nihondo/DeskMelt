use dm_protocol::{
    EncodingProfile, NormalizedPoint, Rect, Scale, ServerStreamStats, StreamPriority, VideoCodec,
};

use super::*;
use crate::keys::{KeyEvent, KeyRouter, KeyPolicy, MacModifierMapping};
use crate::settings::StatisticsStyle;

fn identity() -> ClientIdentity {
    ClientIdentity {
        app_version: "0.9.0".into(),
        device_name: "GPD".into(),
        keyboard_type: Some(42),
        accepts_video_canvas: true,
        max_video_size: None,
        draws_remote_pointer: false,
        main_display_scale: 1.5,
        language: Language::English,
        plays_audio: true,
        supports_hevc: true,
        incoming_root: Some(std::env::temp_dir().join(format!("deskmelt-client-test-{}", std::process::id()))),
        free_bytes: None,
        opens_windows_from_input: true,
    }
}

fn connection() -> HostConnection {
    HostConnection::with_clock("localhost", 1, "X", identity(), ClientSettings::default(), Box::new(|| 5_000))
}

fn encoding() -> EncodingProfile {
    EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 }
}

fn window_info(window_id: u32, bundle_id: Option<&str>) -> WindowInfo {
    WindowInfo {
        window_id,
        process_id: 1,
        bundle_id: bundle_id.map(str::to_string),
        app_name: "App".into(),
        title: "Title".into(),
        frame: Rect::new(0.0, 0.0, 800.0, 600.0),
        close_button_origin: None, close_button_bounds: None,
        button_background: None,
        display_id: None,
        is_minimized: None, is_frontmost: None, is_input_blocked: None,
    }
}

fn started(stream_id: u32, window_id: u32) -> StreamStarted {
    StreamStarted {
        stream_id,
        window: window_info(window_id, None),
        encoding: encoding(),
        parent_stream_id: None,
        video_canvas_size: None,
    }
}

fn dialog(stream_id: u32, window_id: u32, parent: u32) -> StreamStarted {
    StreamStarted { parent_stream_id: Some(parent), ..started(stream_id, window_id) }
}

fn ack(instance: Uuid) -> ControlMessage {
    ack_for(instance, ServerPlatform::MacOs, None)
}

fn ack_for(instance: Uuid, platform: ServerPlatform, capabilities: Option<Vec<ServerCapability>>) -> ControlMessage {
    ControlMessage::HelloAck {
        value: HelloAck {
            protocol_version: PROTOCOL_VERSION,
            server_id: Uuid::from_u128(9),
            server_name: "PC".into(),
            default_encoding: encoding(),
            supported_codecs: vec![VideoCodec::H264],
            server_platform: Some(platform),
            capabilities,
            server_instance_id: Some(instance),
            server_build: None,
            pairing_code: None,
            supports_controls_only: None,
        },
    }
}

/// A connection that has been answered, with its outputs taken.
fn connected() -> HostConnection {
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c
}

fn ack_with_profile(instance: Uuid, profile: EncodingProfile) -> ControlMessage {
    let ControlMessage::HelloAck { mut value } = ack(instance) else { unreachable!() };
    value.default_encoding = profile;
    value.supported_codecs = vec![VideoCodec::H264, VideoCodec::Hevc];
    ControlMessage::HelloAck { value }
}

fn stream_requests(outputs: &[Output]) -> Vec<OpenStream> {
    outputs.iter().filter_map(|output| match output {
        Output::Send(ControlMessage::OpenStream { value }) => Some(value.clone()),
        _ => None,
    }).collect()
}

#[test]
fn decoder_capability_overrides_only_hevc_and_keeps_the_servers_profile() {
    for supports_hevc in [false, true] {
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            let mut c = HostConnection::new("server", 47800, "code", ClientIdentity { supports_hevc, ..identity() },
                ClientSettings { priority: StreamPriority::Sharpness, ..Default::default() });
            let profile = EncodingProfile { codec, low_latency: false, scale: Scale::OneX, max_frame_rate: 24 };
            c.message(ack_with_profile(Uuid::from_u128(1), profile));
            c.take_outputs();
            c.open_window_id(10, false);
            let requests = stream_requests(&c.take_outputs());
            assert_eq!(requests, [OpenStream { window_id: 10,
                encoding: (!supports_hevc && codec == VideoCodec::Hevc).then_some(EncodingProfile { codec: VideoCodec::H264, ..profile }),
                client_scale: 1.5, priority: StreamPriority::Sharpness, includes_own_apps: None }]);
            assert_eq!(c.default_encoding(), Some(&profile), "the server's reported profile remains truthful");
        }
    }
}

#[test]
fn fallback_is_used_for_launched_apps_and_displays_without_duplicating_opens() {
    let mut c = HostConnection::new("server", 47800, "code", ClientIdentity { supports_hevc: false, ..identity() }, ClientSettings::default());
    let profile = EncodingProfile { codec: VideoCodec::Hevc, ..encoding() };
    c.message(ack_with_profile(Uuid::from_u128(1), profile));
    c.take_outputs();
    c.launch("app.note");
    c.take_outputs();
    c.message(ControlMessage::AppLaunched { bundle_id: "app.note".into(), window_id: Some(7) });
    let outputs = c.take_outputs();
    assert_eq!(stream_requests(&outputs)[0].encoding, Some(encoding()));
    c.open_window_id(7, false);
    assert!(stream_requests(&c.take_outputs()).is_empty(), "pending opens stay coalesced");
    c.message(ControlMessage::StreamStarted { value: started(1, 7) });
    let key = opened(&c.take_outputs())[0].key;
    c.open_window_id(7, false);
    let outputs = c.take_outputs();
    assert!(stream_requests(&outputs).is_empty());
    assert!(commands(&outputs, key).contains(&&WindowCommand::Present));
    let mut display = window_info(20, None);
    display.display_id = Some(1);
    c.open(&display);
    let requests = stream_requests(&c.take_outputs());
    assert_eq!(requests.len(), 1);
    assert_eq!((requests[0].window_id, requests[0].encoding), (20, Some(encoding())));
}

#[test]
fn reconnect_uses_the_new_hello_profile_and_preserves_the_viewer_scale_focus_and_history() {
    let mut c = HostConnection::new("server", 47800, "code", ClientIdentity { supports_hevc: false, ..identity() }, ClientSettings::default());
    let instance = Uuid::from_u128(1);
    c.message(ack_with_profile(instance, encoding()));
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::DisplayScaleChanged(2.0));
    c.window_event(key, WindowEvent::Focused);
    c.take_outputs();
    for (index, profile) in [
        EncodingProfile { codec: VideoCodec::Hevc, low_latency: false, scale: Scale::OneX, max_frame_rate: 24 },
        EncodingProfile { codec: VideoCodec::H264, max_frame_rate: 50, ..encoding() },
        EncodingProfile { codec: VideoCodec::Hevc, max_frame_rate: 30, ..encoding() },
    ].into_iter().enumerate() {
        c.closed(Some("lost".into())); c.take_outputs();
        c.message(ack_with_profile(instance, profile));
        let outputs = c.take_outputs();
        let requests = stream_requests(&outputs);
        assert_eq!(requests.len(), 1);
        assert_eq!((requests[0].window_id, requests[0].client_scale), (10, 2.0));
        assert_eq!(requests[0].encoding, (profile.codec == VideoCodec::Hevc).then_some(EncodingProfile { codec: VideoCodec::H264, ..profile }));
        assert!(!outputs.iter().any(|output| matches!(output, Output::WindowPresented { .. })));
        assert!(!commands(&outputs, key).contains(&&WindowCommand::Close));
        let mut rebound = started(index as u32 + 2, 10);
        rebound.encoding = requests[0].encoding.unwrap_or(profile);
        c.message(ControlMessage::StreamStarted { value: rebound.clone() });
        let outputs = c.take_outputs();
        assert!(opened(&outputs).is_empty());
        assert!(commands(&outputs, key).contains(&&WindowCommand::Rebind(rebound.clone())));
        assert!(messages(&outputs).contains(&&ControlMessage::FocusWindow { stream_id: rebound.stream_id }));
        assert!(!outputs.iter().any(|output| matches!(output, Output::WindowPresented { .. })));
    }
}

#[test]
fn a_restarted_server_closes_old_viewers_and_new_opens_use_its_new_profile() {
    let mut c = HostConnection::new("server", 47800, "code", ClientIdentity { supports_hevc: false, ..identity() }, ClientSettings::default());
    c.message(ack_with_profile(Uuid::from_u128(1), encoding()));
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(None); c.take_outputs();
    let profile = EncodingProfile { codec: VideoCodec::Hevc, max_frame_rate: 25, ..encoding() };
    c.message(ack_with_profile(Uuid::from_u128(2), profile));
    let outputs = c.take_outputs();
    assert!(stream_requests(&outputs).is_empty());
    assert!(commands(&outputs, key).contains(&&WindowCommand::Close));
    c.open_window_id(10, false);
    assert_eq!(stream_requests(&c.take_outputs())[0].encoding, Some(EncodingProfile { codec: VideoCodec::H264, ..profile }));
}

fn messages(outputs: &[Output]) -> Vec<&ControlMessage> {
    outputs.iter().filter_map(|output| if let Output::Send(message) = output { Some(message) } else { None }).collect()
}

fn opened(outputs: &[Output]) -> Vec<&OpenWindow> {
    outputs.iter().filter_map(|output| if let Output::OpenWindow(open) = output { Some(&**open) } else { None }).collect()
}

fn commands(outputs: &[Output], key: WindowKey) -> Vec<&WindowCommand> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Window { key: k, command } if *k == key => Some(command),
            _ => None,
        })
        .collect()
}

fn timer(outputs: &[Output], which: Timer) -> Option<Duration> {
    outputs.iter().rev().find_map(|output| match output {
        Output::SetTimer { timer, after } if *timer == which => Some(*after),
        _ => None,
    })
}

fn has_open_stream(outputs: &[Output], window_id: u32) -> bool {
    messages(outputs).iter().any(|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == window_id))
}

fn key_down(code: u16) -> InputEvent {
    InputEvent::Key { key_code: code, is_down: true, is_repeat: false, modifiers: 0 }
}

fn key_up(code: u16) -> InputEvent {
    InputEvent::Key { key_code: code, is_down: false, is_repeat: false, modifiers: 0 }
}

fn sent_inputs(outputs: &[Output]) -> Vec<(u32, InputEvent)> {
    messages(outputs)
        .into_iter()
        .filter_map(|message| match message {
            ControlMessage::Input { stream_id, event } => Some((*stream_id, event.clone())),
            _ => None,
        })
        .collect()
}

fn server_stats(stream_id: u32) -> ControlMessage {
    ControlMessage::ServerStats {
        value: ServerStreamStats {
            stream_id,
            interval: 1.0,
            captured_frames: 60,
            skipped_frames: 0,
            sent_frames: 60,
            average_encode_milliseconds: 4.0,
            max_encode_milliseconds: 6.0,
            changed_area: 0.1,
            pixel_width: 100,
            pixel_height: 100,
            scale: 1.0,
            bit_rate: 4_000_000,
            base_round_trip_milliseconds: None,
            queue_delay_milliseconds: None,
            unchanged_frames: 0,
            last_dirty_union: None,
            last_dirty_count: 0,
            source_rect: None,
        },
    }
}

// MARK: Starting

#[test]
fn starting_opens_the_connection_and_the_hello_follows_it() {
    let mut c = connection();
    c.start();
    assert_eq!(c.take_outputs(), [Output::Connect]);
    assert_eq!(c.state(), &State::Connecting);
    c.transport_ready();
    let outputs = c.take_outputs();
    let [ControlMessage::Hello { value }] = messages(&outputs)[..] else { panic!("one hello, got {outputs:?}") };
    assert_eq!(value.protocol_version, PROTOCOL_VERSION);
    assert_eq!(value.pairing_code, "X");
    assert_eq!(value.device_name, "GPD");
    assert_eq!(value.keyboard_type, Some(42));
    assert_eq!(value.right_command_is_windows_key, Some(true));
    // The phones' setting is off by default and leaves the field out of the hello.
    let mut phone = HostConnection::new(
        "server", 47800, "code", identity(), ClientSettings { right_command_is_windows_key: false, ..ClientSettings::default() },
    );
    phone.start();
    phone.take_outputs();
    phone.transport_ready();
    let sent = phone.take_outputs();
    let Some(ControlMessage::Hello { value }) = messages(&sent).into_iter().find(|m| matches!(m, ControlMessage::Hello { .. })) else {
        panic!("no hello in {sent:?}")
    };
    assert_eq!(value.right_command_is_windows_key, None);
    assert_eq!(value.accepts_video_canvas, Some(true));
}

#[test]
fn the_hello_carries_the_decoders_size_limit_only_when_there_is_one() {
    let hello_of = |identity: ClientIdentity| {
        let mut c = HostConnection::new("server", 47800, "code", identity, ClientSettings::default());
        c.start();
        c.take_outputs();
        c.transport_ready();
        let sent = c.take_outputs();
        let Some(ControlMessage::Hello { value }) = messages(&sent).into_iter().find(|m| matches!(m, ControlMessage::Hello { .. })) else {
            panic!("no hello in {sent:?}")
        };
        (value.max_video_width, value.max_video_height)
    };
    assert_eq!(hello_of(identity()), (None, None));
    let limited = ClientIdentity {
        max_video_size: dm_core::video_limit::VideoSizeLimit::new(Some(1920), Some(1088)),
        draws_remote_pointer: false,
        ..identity()
    };
    assert_eq!(hello_of(limited), (Some(1920), Some(1088)));
}

/// G-94: a client let in with the six digits a server shows saves and reconnects with the pairing code from the
/// answer; the six digits pass only once.
#[test]
fn the_pairing_code_from_the_answer_replaces_the_six_digits() {
    let mut c = HostConnection::with_clock("localhost", 1, "123456", identity(), ClientSettings::default(), Box::new(|| 5_000));
    c.transport_ready();
    let outputs = c.take_outputs();
    let [ControlMessage::Hello { value }] = messages(&outputs)[..] else { panic!("one hello, got {outputs:?}") };
    assert_eq!(value.pairing_code, "123456");
    let ControlMessage::HelloAck { mut value } = ack(Uuid::from_u128(1)) else { unreachable!() };
    value.pairing_code = Some("7KQ2-M9XD-4R1F-ZB0C".into());
    c.message(ControlMessage::HelloAck { value });
    let outputs = c.take_outputs();
    let recorded = outputs.iter().find_map(|output| match output {
        Output::RecordServer(server) => Some(server.pairing_code.clone()),
        _ => None,
    });
    assert_eq!(recorded.as_deref(), Some("7KQ2-M9XD-4R1F-ZB0C"));
    c.transport_ready();
    let outputs = c.take_outputs();
    let Some(ControlMessage::Hello { value }) = messages(&outputs).into_iter().find(|m| matches!(m, ControlMessage::Hello { .. })) else {
        panic!("a hello, got {outputs:?}")
    };
    assert_eq!(value.pairing_code, "7KQ2-M9XD-4R1F-ZB0C", "the reconnect sends the pairing code");
}

#[test]
fn the_answer_connects_asks_for_the_lists_and_starts_pinging() {
    let mut c = connection();
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![ServerCapability::Audio])));
    assert_eq!(c.state(), &State::Connected);
    assert_eq!(c.server_platform(), ServerPlatform::Windows);
    assert_eq!(c.display_name(), "PC");
    assert!(c.supports(ServerCapability::Audio));
    assert!(!c.supports(ServerCapability::ScreenUnlock));
    let outputs = c.take_outputs();
    assert!(outputs.contains(&Output::RecordServer(RecordedServer {
        host: "localhost".into(),
        port: 1,
        pairing_code: "X".into(),
        name: "PC".into(),
        server_id: Uuid::from_u128(9),
        server_platform: ServerPlatform::Windows,
    })));
    let sent = messages(&outputs);
    assert!(sent.contains(&&ControlMessage::ListWindows {}));
    assert!(sent.contains(&&ControlMessage::ListApps {}));
    assert!(sent.contains(&&ControlMessage::SetAudio { mode: AudioMode::ViewedApps }));
    assert!(sent.contains(&&ControlMessage::Ping { client_time: 5_000 }));
    assert_eq!(timer(&outputs, Timer::Ping), Some(PING_INTERVAL));
}

#[test]
fn a_server_that_says_nothing_of_itself_is_a_mac_that_can_do_everything() {
    let mut c = connection();
    assert_eq!(c.server_platform(), ServerPlatform::MacOs);
    assert!(c.supports(ServerCapability::ScreenUnlock));
    c.message(ack(Uuid::from_u128(1)));
    assert_eq!(c.server_platform(), ServerPlatform::MacOs);
    assert!(c.supports(ServerCapability::Notifications));
}

#[test]
fn without_sound_the_server_is_asked_for_none() {
    let mut c = HostConnection::with_clock(
        "h",
        1,
        "X",
        ClientIdentity { plays_audio: false, ..identity() },
        ClientSettings::default(),
        Box::new(|| 0),
    );
    c.message(ack(Uuid::from_u128(1)));
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::SetAudio { mode: AudioMode::Off }));
}

#[test]
fn the_servers_sound_reaches_the_platform() {
    let mut c = connected();
    let format = dm_protocol::AudioFormat { codec: dm_protocol::AudioCodecKind::Opus, sample_rate: 48_000, channel_count: 2, frames_per_packet: 480 };
    c.message(ControlMessage::AudioStarted { value: format });
    assert_eq!(c.take_outputs(), vec![Output::AudioStarted(format)]);
    c.message(ControlMessage::AudioEnded { reason: "no device".into() });
    assert!(c.take_outputs().contains(&Output::AudioEnded));
    assert_eq!(c.last_error(), Some("no device"));
}

#[test]
fn a_window_picture_is_received_only_when_it_was_asked_for() {
    use dm_protocol::{FileItem, FileItemKind, FileOffer, FilePurpose};
    let offer = |request_id| FileOffer {
        transfer_id: 0x8000_0001,
        items: vec![FileItem { relative_path: "w.png".into(), kind: FileItemKind::File {}, size: 3, modified_at: None, is_executable: false }],
        total_bytes: 3,
        purpose: FilePurpose::Screenshot { request_id },
    };
    let mut c = connected();
    // Nothing was asked for: refused.
    c.message(ControlMessage::OfferFiles { value: offer(7) });
    assert!(messages(&c.take_outputs()).iter().any(|m| matches!(m, ControlMessage::FileOfferAnswer { is_accepted: false, .. })));
    // Asked for (the first request is 1, but a window is needed for the stream: the registry is checked directly).
    c.pictures.insert(5, PictureAction::Copy);
    c.message(ControlMessage::OfferFiles { value: offer(5) });
    let outputs = c.take_outputs();
    assert!(messages(&outputs).iter().any(|m| matches!(m, ControlMessage::FileOfferAnswer { transfer_id: 0x8000_0001, is_accepted: true, .. })));
    c.file_packet(dm_protocol::FilePacket { transfer_id: 0x8000_0001, item_index: 0, offset: 0, data: vec![1, 2, 3] });
    let outputs = c.take_outputs();
    assert!(outputs.contains(&Output::PictureReceived { request_id: 5, action: PictureAction::Copy, png: Some(vec![1, 2, 3]) }));
    assert!(messages(&outputs).iter().any(|m| matches!(m, ControlMessage::FileTransferEnded { transfer_id: 0x8000_0001, .. })));
    // A second offer for the same request is refused.
    c.message(ControlMessage::OfferFiles { value: offer(5) });
    assert!(messages(&c.take_outputs()).iter().any(|m| matches!(m, ControlMessage::FileOfferAnswer { is_accepted: false, .. })));
    // A failure clears the request and shows why.
    c.pictures.insert(6, PictureAction::Save { name: "Notes".into() });
    c.message(ControlMessage::ScreenshotFailed { request_id: 6, reason: "no capture".into() });
    assert_eq!(c.last_error(), Some("no capture"));
}

#[test]
fn picture_request_ids_route_failures_and_cancelled_requests_reject_late_replies() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(10, 101) });
    let key = c.window_of_stream(10).unwrap();
    c.take_outputs();
    let first = c.request_picture_with_id(key, PictureAction::Copy).unwrap();
    c.take_outputs();
    c.cancel_picture(first);
    // Nothing was offered yet: there is no transfer to stop.
    assert!(messages(&c.take_outputs()).is_empty());
    c.message(ControlMessage::ScreenshotFailed { request_id: first, reason: "late failure".into() });
    assert!(c.last_error().is_none());
    assert!(!c.take_outputs().iter().any(|o| matches!(o, Output::ScreenshotFailed { .. })));
    c.message(ControlMessage::OfferFiles { value: dm_protocol::FileOffer {
        transfer_id: 0x8000_0001, items: vec![], total_bytes: 0,
        purpose: dm_protocol::FilePurpose::Screenshot { request_id: first },
    }});
    assert!(messages(&c.take_outputs()).iter().any(|m| matches!(m, ControlMessage::FileOfferAnswer { is_accepted: false, .. })));
    let second = c.request_picture_with_id(key, PictureAction::Copy).unwrap();
    assert_ne!(first, second);
    c.message(ControlMessage::ScreenshotFailed { request_id: second, reason: "current failure".into() });
    assert!(c.take_outputs().contains(&Output::ScreenshotFailed { request_id: second, reason: "current failure".into() }));
    assert_eq!(c.last_error(), Some("current failure"));
}

#[test]
fn cancelling_a_picture_that_is_coming_stops_its_transfer() {
    use dm_protocol::{FileItem, FileItemKind, FileOffer, FilePurpose};
    let mut c = connected();
    c.pictures.insert(5, PictureAction::Copy);
    let items = vec![FileItem { relative_path: "w.png".into(), kind: FileItemKind::File {}, size: 3, modified_at: None, is_executable: false }];
    c.message(ControlMessage::OfferFiles {
        value: FileOffer { transfer_id: 0x8000_0001, items, total_bytes: 3, purpose: FilePurpose::Screenshot { request_id: 5 } },
    });
    c.take_outputs();
    c.cancel_picture(5);
    let outputs = c.take_outputs();
    assert!(messages(&outputs).contains(&&ControlMessage::CancelFileTransfer { transfer_id: 0x8000_0001 }));
    // The caller cancelled it itself: no failure comes back for it, and the calls after it see no error.
    assert!(!outputs.iter().any(|o| matches!(o, Output::PictureFailed { request_id: 5, .. })));
    assert_eq!(c.last_error(), None);
}

#[test]
fn stream_metadata_preserves_foreground_until_a_new_window_list_replaces_it() {
    let mut c = connected();
    let mut first = window_info(10, None);
    first.is_frontmost = Some(true);
    let mut second = window_info(11, None);
    c.message(ControlMessage::WindowList { value: vec![first.clone(), second.clone()] });
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert_eq!(c.windows()[0].is_frontmost, Some(true));
    let mut updated = window_info(10, None);
    updated.title = "Edited".into();
    updated.frame = Rect::new(20.0, 30.0, 900.0, 700.0);
    c.message(ControlMessage::WindowChanged { value: dm_protocol::WindowChanged {
        stream_id: 1, window: updated.clone(), is_minimized: false, video_canvas_size: None,
    }});
    assert_eq!(c.windows()[0].is_frontmost, Some(true));
    assert_eq!(c.windows()[0].title, "Edited");
    assert_eq!(c.windows()[0].frame, updated.frame);
    first.is_frontmost = None;
    second.is_frontmost = Some(true);
    c.message(ControlMessage::WindowList { value: vec![first, second.clone()] });
    c.message(ControlMessage::WindowChanged { value: dm_protocol::WindowChanged {
        stream_id: 1, window: updated, is_minimized: false, video_canvas_size: None,
    }});
    assert_eq!(c.windows()[0].is_frontmost, None);
    assert_eq!(c.windows()[1].is_frontmost, Some(true));
    second.is_frontmost = None;
    c.message(ControlMessage::WindowList { value: vec![second] });
    assert!(c.windows().iter().all(|w| w.is_frontmost.is_none()));
    c.message(ControlMessage::WindowList { value: vec![] });
    assert!(c.windows().is_empty());
}

#[test]
fn notifications_are_asked_for_shown_and_clicks_open_the_window() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::SetNotificationForwarding { is_enabled: true }));
    let notification = RemoteNotification { id: 9, app_id: Some("com.example.mail".into()), app_name: "Mail".into(), title: "Hi".into(), body: "There".into() };
    c.message(ControlMessage::RemoteNotification { value: notification.clone() });
    let outputs = c.take_outputs();
    // A client that does not wait for icons (the MCP helper) gets it at once; the icon of an unknown app is asked for once.
    assert!(outputs.iter().any(|o| matches!(o, Output::Notification { notification: n, icon: None, .. } if n.id == 9)));
    assert!(messages(&outputs).contains(&&ControlMessage::RequestAppIcon { bundle_id: "com.example.mail".into() }));
    // A click while connected goes to the server; the answer without a window says so.
    c.open_notification(9, Some("com.example.mail".into()));
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::OpenNotification { id: 9, app_id: Some("com.example.mail".into()) }));
    c.message(ControlMessage::NotificationOpened { id: 9, window_id: None });
    assert_eq!(c.last_error(), Some("Mail has no window to show."));
    // The outcome is also an output (the MCP helper reports it); an answer with a window carries its ID.
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::NotificationOpened { id: 9, window_id: None })));
    c.message(ControlMessage::NotificationOpened { id: 11, window_id: Some(77) });
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::NotificationOpened { id: 11, window_id: Some(77) })));
    // Turning the setting off tells the server.
    c.apply_settings(ClientSettings { shows_remote_notifications: false, ..ClientSettings::default() });
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::SetNotificationForwarding { is_enabled: false }));
    // A click while the connection is down waits for it.
    c.closed(Some("x".into()));
    c.take_outputs();
    c.open_notification(10, None);
    assert!(c.take_outputs().is_empty());
    c.message(ack(Uuid::from_u128(1)));
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::OpenNotification { id: 10, app_id: None }));
}

/// G-100: a window of its own the user's operation brought up on the server is opened, and told to the platform.
#[test]
fn a_window_the_users_operation_brought_up_is_opened() {
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.message(ControlMessage::WindowOpenedByInput { window: window_info(31, Some("com.apple.finder")) });
    let outputs = c.take_outputs();
    assert!(messages(&outputs).iter().any(|m| matches!(m, ControlMessage::OpenStream { value } if value.window_id == 31)));
    assert!(messages(&outputs).iter().any(|m| matches!(m, ControlMessage::ListWindows {})));
    assert!(outputs.iter().any(|o| matches!(o, Output::WindowOpenedByInput { window_id: 31 })));
    // Again while it is being opened: no second request.
    c.message(ControlMessage::WindowOpenedByInput { window: window_info(31, Some("com.apple.finder")) });
    assert!(!messages(&c.take_outputs()).iter().any(|m| matches!(m, ControlMessage::OpenStream { .. })));
}

/// G-100: the MCP helper opens what it asks for, not what the server brings up.
#[test]
fn a_client_that_does_not_open_windows_from_input_ignores_them() {
    let mut c = HostConnection::with_clock("localhost", 1, "X", ClientIdentity { opens_windows_from_input: false, ..identity() },
                                           ClientSettings::default(), Box::new(|| 5_000));
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.message(ControlMessage::WindowOpenedByInput { window: window_info(31, None) });
    assert!(c.take_outputs().is_empty());
}

#[test]
fn a_notification_waits_for_the_icon_of_its_app_and_shows_it_when_it_comes() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.wait_for_notification_icons();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    let mail = |id| RemoteNotification { id, app_id: Some("com.example.mail".into()), app_name: "Mail".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value: mail(1) });
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::NotificationIcon, .. })));
    // A second one of the app waits for the same answer, with the same timer.
    c.message(ControlMessage::RemoteNotification { value: mail(2) });
    let outputs = c.take_outputs();
    assert!(!outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::NotificationIcon, .. } | Output::Notification { .. })));
    // The icon comes: both are shown with it, in order, and the timer is not needed any more.
    c.message(ControlMessage::AppIcon { bundle_id: "com.example.mail".into(), png: Some(vec![1, 2, 3]) });
    let outputs = c.take_outputs();
    let shown: Vec<u32> = outputs.iter().filter_map(|o| match o {
        Output::Notification { notification, icon: Some(icon), .. } if icon == &vec![1, 2, 3] => Some(notification.id),
        _ => None,
    }).collect();
    assert_eq!(shown, vec![1, 2]);
    assert!(outputs.iter().any(|o| matches!(o, Output::CancelTimer(Timer::NotificationIcon))));
    // The icon is known now: the next one is shown at once.
    c.message(ControlMessage::RemoteNotification { value: mail(3) });
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::Notification { notification, icon: Some(_), .. } if notification.id == 3)));
    // An app whose answer was "no icon" does not make notifications wait either.
    let other = RemoteNotification { id: 4, app_id: Some("com.example.none".into()), app_name: "None".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value: other.clone() });
    c.take_outputs();
    c.message(ControlMessage::AppIcon { bundle_id: "com.example.none".into(), png: None });
    c.take_outputs();
    c.message(ControlMessage::RemoteNotification { value: RemoteNotification { id: 5, ..other } });
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::Notification { notification, icon: None, .. } if notification.id == 5)));
}

#[test]
fn a_notification_whose_icon_does_not_come_is_shown_without_it_when_the_wait_is_over() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.wait_for_notification_icons();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    let value = RemoteNotification { id: 7, app_id: Some("com.example.slow".into()), app_name: "Slow".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value });
    assert!(!c.take_outputs().iter().any(|o| matches!(o, Output::Notification { .. })));
    c.timer_fired(Timer::NotificationIcon);
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::Notification { notification, icon: None, .. } if notification.id == 7)));
    // Without an app ID there is no icon to wait for.
    let anonymous = RemoteNotification { id: 8, app_id: None, app_name: "Anon".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value: anonymous });
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::Notification { notification, .. } if notification.id == 8)));
}

#[test]
fn an_app_that_never_answers_for_its_icon_does_not_make_every_notification_wait() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.wait_for_notification_icons();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    let slow = |id| RemoteNotification { id, app_id: Some("com.example.slow".into()), app_name: "Slow".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value: slow(1) });
    c.take_outputs();
    c.timer_fired(Timer::NotificationIcon);
    c.take_outputs();
    // The wait is over for this app: the next one is shown at once, without a timer and without asking again.
    c.message(ControlMessage::RemoteNotification { value: slow(2) });
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|o| matches!(o, Output::Notification { notification, .. } if notification.id == 2)));
    assert!(!outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::NotificationIcon, .. })));
    assert!(!messages(&outputs).iter().any(|m| matches!(m, ControlMessage::RequestAppIcon { .. })));
}

#[test]
fn turning_notifications_off_drops_the_ones_that_wait_for_an_icon() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.wait_for_notification_icons();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    let value = RemoteNotification { id: 9, app_id: Some("com.example.late".into()), app_name: "Late".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value });
    c.take_outputs();
    c.apply_settings(ClientSettings { shows_remote_notifications: false, ..ClientSettings::default() });
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|o| matches!(o, Output::CancelTimer(Timer::NotificationIcon))));
    // A timer that was already due does nothing, and the icon arriving later shows nothing.
    c.timer_fired(Timer::NotificationIcon);
    c.message(ControlMessage::AppIcon { bundle_id: "com.example.late".into(), png: Some(vec![1]) });
    assert!(!c.take_outputs().iter().any(|o| matches!(o, Output::Notification { .. })));
}

#[test]
fn notifications_that_waited_for_an_icon_are_shown_when_the_connection_ends() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.wait_for_notification_icons();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    let value = RemoteNotification { id: 6, app_id: Some("com.example.chat".into()), app_name: "Chat".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value });
    c.take_outputs();
    c.closed(Some("x".into()));
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|o| matches!(o, Output::Notification { notification, icon: None, .. } if notification.id == 6)));
    assert!(outputs.iter().any(|o| matches!(o, Output::CancelTimer(Timer::NotificationIcon))));
}

#[test]
fn deskmelts_own_notifications_are_not_shown_again() {
    use dm_protocol::RemoteNotification;
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    // A server on the same PC forwarding the toast this client showed would make a loop.
    let own = RemoteNotification { id: 1, app_id: Some("DeskMelt.Client".into()), app_name: "DeskMelt".into(), title: "Hi".into(), body: String::new() };
    c.message(ControlMessage::RemoteNotification { value: own });
    assert!(!c.take_outputs().iter().any(|o| matches!(o, Output::Notification { .. })));
}

#[test]
fn the_first_connection_that_fails_is_a_failure_and_a_disconnect_is_a_close() {
    let mut c = connection();
    c.closed(Some("connection refused".into()));
    assert_eq!(c.state(), &State::Failed("connection refused".into()));
    let mut c = connection();
    c.closed(None);
    assert_eq!(c.state(), &State::Closed);
    let mut c = connected();
    c.disconnect();
    assert!(c.take_outputs().contains(&Output::Disconnect));
    c.closed(None);
    assert_eq!(c.state(), &State::Closed);
}

#[test]
fn pings_measure_the_clock_offset() {
    let mut c = connected();
    // Sent at 5_000 on the client clock (the test clock stands there); the server's clock reads 20_000 when it answers, and
    // the reply arrives at 5_000 as well: a round trip of 0 and an offset of 15_000.
    c.message(ControlMessage::Pong { client_time: 5_000, server_time: 20_000 });
    assert_eq!(c.clock_offset(), Some(15_000));
    assert_eq!(c.take_outputs(), [Output::ClockOffset(Some(15_000))]);
    c.timer_fired(Timer::Ping);
    let outputs = c.take_outputs();
    assert!(messages(&outputs).contains(&&ControlMessage::Ping { client_time: 5_000 }));
    assert_eq!(timer(&outputs, Timer::Ping), Some(PING_INTERVAL));
}

// MARK: Windows follow streams and the lock state

#[test]
fn a_window_list_updates_the_open_entire_screen_of_a_lock_shown_already() {
    // Review 2026-12-08: the lock came before the first list, so the main display counted as offered; the list that
    // followed did not change the button until the next session state.
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    let key = open.key;
    let locked = RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    c.message(ControlMessage::SessionState { value: locked });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);

    c.message(ControlMessage::WindowList { value: vec![window_info(10, Some("com.example.app"))] });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: false }]);

    let mut display = window_info(WindowInfo::display_window_id(0), None);
    display.display_id = Some(1);
    c.message(ControlMessage::WindowList { value: vec![window_info(10, Some("com.example.app")), display] });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
}

#[test]
fn a_window_list_leaves_a_window_without_a_message_alone() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    let key = open.key;
    c.message(ControlMessage::WindowList { value: vec![window_info(10, Some("com.example.app"))] });
    assert!(!commands(&c.take_outputs(), key).iter().any(|command| matches!(command, WindowCommand::ShowStatus { .. })));
}

#[test]
fn windows_follow_streams_and_the_lock_state() {
    let mut c = connected();
    c.settings.window_border = WindowBorder::Server;
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    let key = open.key;
    assert!(open.shows_statistics);
    assert_eq!(open.statistics_corner, OverlayCorner::BottomLeading);
    assert_eq!(open.border, Some(BorderColor::Server { index: server_color::index("localhost:1") }));
    assert_eq!((open.host_key.as_str(), open.host_name.as_str()), ("localhost:1", "PC"));
    assert_eq!(open.status, None);
    assert!(messages(&outputs).contains(&&ControlMessage::RequestKeyFrame { stream_id: 1 }));
    assert_eq!(c.open_window_ids(), BTreeSet::from([10]));

    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: false, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: false, is_on_console: false, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::SessionInactive), can_open_display: false }]);

    // The diagnostics line only shows when enabled.
    c.message(server_stats(1));
    let outputs = c.take_outputs();
    let [WindowCommand::ShowOverlay(content)] = commands(&outputs, key)[..] else { panic!("one overlay") };
    assert!(content.server.is_some() && content.diagnostics.is_none());
    c.video_stats(
        1,
        StreamStats { frames_per_second: 58.0, megabits_per_second: 3.5, latency_milliseconds: Some(19.0), pixel_width: 100, pixel_height: 100 },
    );
    let outputs = c.take_outputs();
    let [WindowCommand::ShowOverlay(content)] = commands(&outputs, key)[..] else { panic!("one overlay") };
    assert_eq!(content.lines().iter().map(|line| line.label.as_str()).collect::<Vec<_>>(), ["Summary"]);
    assert_eq!(content.lines()[0].text, "58 fps  19 ms");

    // New settings reach the open windows and their overlays.
    c.apply_settings(ClientSettings {
        statistics_style: StatisticsStyle::Detailed,
        statistics_corner: OverlayCorner::TopLeading,
        window_border: WindowBorder::Off,
        shows_diagnostics: true,
        ..ClientSettings::default()
    });
    let outputs = c.take_outputs();
    let applied = commands(&outputs, key);
    assert!(applied.contains(&&WindowCommand::SetStatisticsCorner(OverlayCorner::TopLeading)));
    assert!(applied.contains(&&WindowCommand::SetBorder(None)));
    let overlay = applied.iter().find_map(|command| if let WindowCommand::ShowOverlay(content) = command { Some(content) } else { None }).unwrap();
    assert_eq!(
        overlay.lines().iter().map(|line| line.label.as_str()).collect::<Vec<_>>(),
        ["Client", "Server", "Network", "Diagnostics"]
    );
    // And the server hears the priority of the window the user opened.
    assert!(messages(&outputs).iter().any(|message| matches!(message, ControlMessage::SetStreamPreferences { stream_id: 1, .. })));

    c.message(ControlMessage::BeginWindowDrag { stream_id: 1 });
    c.message(ControlMessage::BeginWindowDrag { stream_id: 2 });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::BeginWindowDrag]);

    c.message(ControlMessage::StreamEnded { stream_id: 1, reason: "closed".into() });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::Close]);
    assert_eq!(timer(&outputs, Timer::WindowListRefresh), Some(WINDOW_LIST_REFRESH_DELAY));
    assert!(c.open_window_ids().is_empty());
    assert_eq!(c.last_error(), Some("closed"));
}

#[test]
fn canvas_metadata_reaches_initial_child_changed_and_rebound_windows() {
    let mut c = connected();
    let canvas = Size::new(1024.0, 768.0);
    let initial = StreamStarted { video_canvas_size: Some(canvas), ..started(1, 10) };
    c.message(ControlMessage::StreamStarted { value: initial.clone() });
    let outputs = c.take_outputs();
    let key = opened(&outputs)[0].key;
    assert_eq!(opened(&outputs)[0].started, initial);

    let child = StreamStarted { video_canvas_size: Some(Size::new(512.0, 256.0)), ..dialog(2, 20, 1) };
    c.message(ControlMessage::StreamStarted { value: child.clone() });
    let outputs = c.take_outputs();
    assert_eq!(opened(&outputs)[0].parent, Some(key));
    assert_eq!(opened(&outputs)[0].started, child);

    let mut changed = dm_protocol::WindowChanged {
        stream_id: 1, window: window_info(10, None), is_minimized: false, video_canvas_size: Some(Size::new(1280.0, 768.0)),
    };
    changed.window.frame = Rect::new(50.0, 75.0, 900.0, 650.0);
    c.message(ControlMessage::WindowChanged { value: changed.clone() });
    assert!(commands(&c.take_outputs(), key).contains(&&WindowCommand::ApplyChange(changed.clone())));
    // Omission reaches the platform unchanged: it means retain canvas, not clear it.
    changed.video_canvas_size = None;
    c.message(ControlMessage::WindowChanged { value: changed.clone() });
    assert!(commands(&c.take_outputs(), key).contains(&&WindowCommand::ApplyChange(changed)));

    c.closed(Some("lost".into()));
    c.take_outputs();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    // A new StreamStarted without canvas must be delivered as such so the viewer can reset the old canvas.
    let rebound = started(3, 10);
    c.message(ControlMessage::StreamStarted { value: rebound.clone() });
    let outputs = c.take_outputs();
    assert!(opened(&outputs).is_empty());
    assert!(commands(&outputs, key).contains(&&WindowCommand::Rebind(rebound)));
}

#[test]
fn a_window_that_is_not_shown_tells_the_server() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Activity(StreamActivity::Background));
    c.window_event(key, WindowEvent::Activity(StreamActivity::Active));
    assert_eq!(
        messages(&c.take_outputs()),
        [
            &ControlMessage::SetStreamActivity { stream_id: 4, activity: StreamActivity::Background },
            &ControlMessage::SetStreamActivity { stream_id: 4, activity: StreamActivity::Active },
        ]
    );
}

#[test]
fn a_keyboard_type_found_after_the_hello_is_sent_once_and_only_when_it_changes() {
    let mut c = connected(); // the hello said 42
    c.take_outputs();
    c.note_keyboard_type(Some(42));
    c.note_keyboard_type(None);
    assert!(messages(&c.take_outputs()).is_empty(), "the same type, and no type, say nothing");
    c.note_keyboard_type(Some(40));
    c.note_keyboard_type(Some(40));
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::SetKeyboardType { keyboard_type: 40 }]);
    c.note_keyboard_type(Some(42));
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::SetKeyboardType { keyboard_type: 42 }]);
}

#[test]
fn a_keyboard_type_no_longer_known_is_left_out_of_a_reconnect_hello() {
    // Android's "Forget Result" (G-98, review of 88e8c73..c31532d R20): nothing is sent, the next hello says no type, and the
    // same type found again is told again.
    let mut c = connected(); // the hello said 42
    c.take_outputs();
    c.note_keyboard_type(None);
    assert!(messages(&c.take_outputs()).is_empty(), "a type cannot be taken back on the wire");
    c.closed(Some("lost".into()));
    c.take_outputs();
    c.transport_ready();
    assert!(messages(&c.take_outputs()).iter().any(|message| matches!(message, ControlMessage::Hello { value } if value.keyboard_type.is_none())));
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.note_keyboard_type(Some(42));
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::SetKeyboardType { keyboard_type: 42 }]);
}

#[test]
fn a_windows_server_is_not_told_the_keyboard_type() {
    let mut c = connection();
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![])));
    c.take_outputs();
    c.note_keyboard_type(Some(40));
    assert!(messages(&c.take_outputs()).is_empty(), "an unknown message would close the connection");
}

#[test]
fn a_keyboard_type_learned_while_not_connected_goes_with_the_next_hello() {
    let mut c = connection(); // still connecting: nothing to send yet
    c.take_outputs();
    c.note_keyboard_type(Some(40));
    assert!(messages(&c.take_outputs()).is_empty());
    c.transport_ready();
    let outputs = c.take_outputs();
    assert!(
        messages(&outputs).iter().any(|message| matches!(message, ControlMessage::Hello { value } if value.keyboard_type == Some(40))),
        "the hello carries the type learned before it"
    );
}

#[test]
fn a_reconnect_hello_carries_the_keyboard_type_learned_in_between() {
    let mut c = connected();
    c.take_outputs();
    c.note_keyboard_type(Some(41));
    c.take_outputs();
    c.closed(Some("lost".into()));
    c.take_outputs();
    c.transport_ready();
    assert!(messages(&c.take_outputs()).iter().any(|message| matches!(message, ControlMessage::Hello { value } if value.keyboard_type == Some(41))));
}

#[test]
fn a_server_without_the_capability_gets_no_activity() {
    let mut c = connection();
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![ServerCapability::ServerLogs])));
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Activity(StreamActivity::Suspended));
    assert!(messages(&c.take_outputs()).is_empty(), "an unknown message would close the connection");
}

#[test]
fn a_window_that_is_not_shown_says_so_to_the_stream_it_gets_after_a_reconnect() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Activity(StreamActivity::Background));
    c.take_outputs();
    c.closed(Some("lost".into()));
    c.take_outputs();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::SetStreamActivity {
        stream_id: 5,
        activity: StreamActivity::Background
    }));
}

#[test]
fn a_reconnect_while_the_user_is_away_brings_the_window_to_the_front_when_they_are_back() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Focused);
    c.set_user_away(true);
    c.take_outputs();
    c.closed(Some("lost".into()));
    c.message(ack(Uuid::from_u128(1)));
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    let is_focus = |message: &&ControlMessage| matches!(message, ControlMessage::FocusWindow { .. });
    assert!(!messages(&c.take_outputs()).iter().any(|message| is_focus(message)));
    c.set_user_away(false);
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::FocusWindow { stream_id: 5 }]);
    c.set_user_away(true);
    c.set_user_away(false);
    assert!(c.take_outputs().is_empty(), "nothing was held back");
    // Shown meanwhile, and left again before the user was back.
    c.set_user_away(true);
    c.window_event(key, WindowEvent::Focused);
    c.window_event(key, WindowEvent::Unfocused);
    c.set_user_away(false);
    assert!(c.take_outputs().is_empty());
}

#[test]
fn a_shown_window_says_nothing_after_a_reconnect() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    opened(&c.take_outputs());
    c.closed(Some("lost".into()));
    c.take_outputs();
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    assert!(!messages(&c.take_outputs()).iter().any(|message| matches!(message, ControlMessage::SetStreamActivity { .. })));
}

#[test]
fn a_window_opened_while_the_screen_is_locked_starts_with_that_status() {
    let mut c = connected();
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert_eq!(opened(&c.take_outputs())[0].status, Some(WindowStatus::Locked));
    // A server that cannot be unlocked from here says so.
    let mut windows = connection();
    windows.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![])));
    windows.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    windows.take_outputs();
    windows.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert_eq!(opened(&windows.take_outputs())[0].status, Some(WindowStatus::LockedAtServer));
}

#[test]
fn dialogs_are_children_without_statistics_and_follow_their_parent() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let parent = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamStarted { value: dialog(2, 11, 1) });
    let outputs = c.take_outputs();
    let child = opened(&outputs)[0];
    assert_eq!(child.parent, Some(parent));
    assert!(!child.shows_statistics, "too small for the overlay");
    let child_key = child.key;
    // Closing the parent closes the dialog too, and tells the server about the parent only.
    c.window_event(parent, WindowEvent::Closed);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, child_key), [&WindowCommand::Close]);
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 1 }]);
    assert!(c.open_window_ids().is_empty());
}

#[test]
fn the_cursor_reaches_every_window_and_windows_opened_later() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let first = opened(&c.take_outputs())[0].key;
    let cursor = CursorImage { png: vec![1, 2], size: dm_protocol::Size::new(16.0, 16.0), hot_spot: dm_protocol::Point::new(1.0, 2.0) };
    c.message(ControlMessage::Cursor { value: cursor.clone() });
    assert_eq!(commands(&c.take_outputs(), first), [&WindowCommand::SetCursor(cursor.clone())]);
    c.message(ControlMessage::StreamStarted { value: started(2, 11) });
    assert_eq!(opened(&c.take_outputs())[0].cursor, Some(cursor));
}

#[test]
fn icons_are_asked_for_once_per_app() {
    let mut c = connected();
    let with_app = |stream_id, window_id| StreamStarted { window: window_info(window_id, Some("app.safari")), ..started(stream_id, window_id) };
    c.message(ControlMessage::StreamStarted { value: with_app(1, 10) });
    c.message(ControlMessage::StreamStarted { value: with_app(2, 11) });
    let outputs = c.take_outputs();
    let asked = messages(&outputs).iter().filter(|message| matches!(message, ControlMessage::RequestAppIcon { .. })).count();
    assert_eq!(asked, 1);
    c.message(ControlMessage::AppIcon { bundle_id: "app.safari".into(), png: Some(vec![1, 2]) });
    assert_eq!(c.app_icon("app.safari"), Some(&[1u8, 2][..]));
    c.message(ControlMessage::AppIcon { bundle_id: "app.none".into(), png: None });
    assert_eq!(c.app_icon("app.none"), None);
}

// MARK: Opening, launching, listing

#[test]
fn a_second_click_while_the_stream_is_coming_does_not_open_another() {
    let mut c = connected();
    c.open_window_id(10, false);
    c.open_window_id(10, false);
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs).iter().filter(|m| matches!(m, ControlMessage::OpenStream { .. })).count(), 1);
    let ControlMessage::OpenStream { value } = messages(&outputs)[0] else { unreachable!() };
    assert_eq!((value.window_id, value.client_scale, value.priority), (10, 1.5, StreamPriority::Smoothness));
    // After the stream started, the window is presented instead of opened again.
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.open_window_id(10, false);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::Present]);
    assert!(messages(&outputs).is_empty());
    // An error clears what was pending.
    c.open_window_id(11, false);
    c.message(ControlMessage::Error { message: "no".into(), window_id: None });
    c.take_outputs();
    c.open_window_id(11, false);
    assert!(has_open_stream(&c.take_outputs(), 11));
    assert_eq!(c.last_error(), None, "the next action clears the error");
}

#[test]
fn nothing_opens_while_disconnected() {
    let mut c = connection();
    c.open_window_id(10, false);
    assert!(c.take_outputs().is_empty());
}

#[test]
fn a_minimized_window_is_restored_instead_of_opened_twice() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.open_window_id(10, true);
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::SetWindowMinimized { stream_id: 1, is_minimized: false }]);
    assert_eq!(commands(&outputs, key), [&WindowCommand::Present]);
    // Not while the session cannot take input.
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None } });
    c.take_outputs();
    c.open_window_id(10, true);
    assert!(c.take_outputs().is_empty());
}

#[test]
fn the_window_list_asks_for_thumbnails_of_the_windows_that_are_not_minimized() {
    let mut c = connected();
    let minimized = WindowInfo { is_minimized: Some(true), ..window_info(2, None) };
    c.message(ControlMessage::WindowList { value: vec![window_info(1, None), minimized] });
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::RequestThumbnail { window_id: 1, max_pixel_size: 320 }]);
    c.message(ControlMessage::Thumbnail { window_id: 1, jpeg: vec![9] });
    c.message(ControlMessage::Thumbnail { window_id: 2, jpeg: vec![8] });
    assert_eq!(c.thumbnail(1), Some(&[9u8][..]));
    assert_eq!(c.thumbnail(2), None, "a minimized window has none");
    // A shorter list drops the thumbnails of windows that are gone.
    c.message(ControlMessage::WindowList { value: vec![window_info(3, None)] });
    assert_eq!(c.thumbnail(1), None);
}

#[test]
fn an_app_launched_opens_its_window_or_says_it_has_none() {
    let mut c = connected();
    c.message(ControlMessage::AppList {
        value: vec![LaunchableApp { bundle_id: "app.note".into(), name: "Notes".into(), is_running: false, is_in_dock: true, modified_at: None }],
    });
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::RequestAppIcon { bundle_id: "app.note".into() }));
    c.launch("app.note");
    c.launch("app.note");
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::LaunchApp { bundle_id: "app.note".into() }]);
    assert!(c.launching_apps().contains("app.note"));
    c.message(ControlMessage::AppLaunched { bundle_id: "app.note".into(), window_id: Some(7) });
    let outputs = c.take_outputs();
    assert!(has_open_stream(&outputs, 7));
    assert!(c.launching_apps().is_empty());
    c.launch("app.note");
    c.message(ControlMessage::AppLaunched { bundle_id: "app.note".into(), window_id: None });
    assert_eq!(c.last_error(), Some("Notes has no window to show."));
}

#[test]
fn close_quit_and_unlock_are_sent_as_asked() {
    let mut c = connected();
    c.close_remote(&window_info(5, None));
    c.close_remote(&WindowInfo { display_id: Some(1), ..window_info(6, None) });
    c.quit("app.x");
    c.unlock("secret".into());
    assert_eq!(
        messages(&c.take_outputs()),
        [
            &ControlMessage::CloseRemoteWindow { window_id: 5 },
            &ControlMessage::QuitApp { bundle_id: "app.x".into() },
            &ControlMessage::UnlockScreen { password: "secret".into() },
        ]
    );
}

#[test]
fn stopping_to_view_closes_the_local_window_and_the_stream_but_not_the_remote_window() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.stop_viewing(10);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::Close]);
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 1 }]);
    // The window then reports that it closed: nothing more happens.
    c.window_event(key, WindowEvent::Closed);
    assert!(c.take_outputs().is_empty());
}

/// The review ba6c972..1a6a7df (codex R4): Android shows the stage, with its ×, before the stream is up.
#[test]
fn a_window_stopped_while_its_stream_is_on_its_way_is_closed_when_it_comes() {
    let mut c = connected();
    c.open_window_id(10, false);
    c.take_outputs();
    c.stop_viewing(10);
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let outputs = c.take_outputs();
    assert!(opened(&outputs).is_empty());
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 1 }]);

    // Opened again before it came: that stream is the user's, and is asked for once.
    c.open_window_id(10, false);
    c.stop_viewing(10);
    c.open_window_id(10, false);
    assert_eq!(streams_asked_for(&c.take_outputs()), [10]);
    c.message(ControlMessage::StreamStarted { value: started(2, 10) });
    assert_eq!(opened(&c.take_outputs()).len(), 1);

    // A window nobody asked for is not remembered.
    c.stop_viewing(20);
    c.message(ControlMessage::StreamStarted { value: started(3, 20) });
    assert_eq!(opened(&c.take_outputs()).len(), 1);
}

#[test]
fn a_dialog_can_be_stopped_or_closed_on_the_remote_machine_by_itself() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let parent = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamStarted { value: dialog(2, 11, 1) });
    let child = opened(&c.take_outputs())[0].key;
    // A top-level window's ways leave a dialog alone, and a dialog's leave a top-level window alone.
    c.stop_viewing(11);
    c.close_remote_dialog(10);
    c.stop_viewing_dialog(10);
    assert!(c.take_outputs().is_empty());
    // Its close button on the remote machine: the stream stays until the server ends it.
    c.close_remote_dialog(11);
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseRemoteWindow { window_id: 11 }]);
    // Stopping to view it ends its stream only; the parent stays.
    c.stop_viewing_dialog(11);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, child), [&WindowCommand::Close]);
    assert!(commands(&outputs, parent).is_empty());
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 2 }]);
    assert_eq!(c.open_window_ids(), BTreeSet::from([10]));
    c.close_remote_dialog(11);
    assert!(c.take_outputs().is_empty(), "no longer viewed");
}

#[test]
fn stop_viewing_on_a_card_ends_a_child_window_by_itself() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let parent = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamStarted { value: dialog(2, 11, 1) });
    let child = opened(&c.take_outputs())[0].key;
    assert_eq!(c.open_window_ids(), BTreeSet::from([10, 11]), "both cards say that they are open");
    c.stop_viewing_listed(11);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, child), [&WindowCommand::Close]);
    assert!(commands(&outputs, parent).is_empty());
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 2 }]);
    assert_eq!(c.open_window_ids(), BTreeSet::from([10]));
    // The top-level window's card, and one of a window that is not viewed.
    c.stop_viewing_listed(20);
    assert!(c.take_outputs().is_empty());
    c.stop_viewing_listed(10);
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 1 }]);
    // One whose stream is still on its way is given up, as by `stop_viewing`.
    c.open_window_id(30, false);
    c.stop_viewing_listed(30);
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(3, 30) });
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 3 }]);
}

// MARK: What a window sends

#[test]
fn a_window_speaks_for_its_stream() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Focused);
    c.window_event(key, WindowEvent::Resized(dm_protocol::Size::new(640.0, 480.0)));
    c.window_event(key, WindowEvent::Minimized(true));
    c.window_event(key, WindowEvent::CaretTracking(true));
    c.window_event(key, WindowEvent::CloseRemote);
    c.window_event(key, WindowEvent::DisplayScaleChanged(2.0));
    c.window_event(key, WindowEvent::Input(key_down(0)));
    assert_eq!(
        messages(&c.take_outputs()),
        [
            &ControlMessage::FocusWindow { stream_id: 4 },
            &ControlMessage::ResizeWindow { stream_id: 4, size: dm_protocol::Size::new(640.0, 480.0) },
            &ControlMessage::SetWindowMinimized { stream_id: 4, is_minimized: true },
            &ControlMessage::SetCaretTracking { stream_id: 4, is_enabled: true },
            &ControlMessage::CloseWindow { stream_id: 4 },
            &ControlMessage::SetStreamPreferences { stream_id: 4, client_scale: 2.0, priority: StreamPriority::Smoothness },
            &ControlMessage::Input { stream_id: 4, event: key_down(0) },
        ]
    );
    // A closed window ends the stream.
    c.window_event(key, WindowEvent::Closed);
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 4 }]);
    // And a window the machine does not know says nothing.
    c.window_event(99, WindowEvent::Focused);
    assert!(c.take_outputs().is_empty());
}

#[test]
fn a_key_release_on_stream_end_still_reaches_the_server() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Input(key_down(0)));
    c.take_outputs();
    c.message(ControlMessage::StreamEnded { stream_id: 1, reason: "gone".into() });
    c.take_outputs();
    // The window lets go of what it holds after the stream ended: a release goes, anything else does not.
    c.window_event(key, WindowEvent::Input(key_up(0)));
    c.window_event(key, WindowEvent::Input(InputEvent::FlagsChanged { key_code: 0x37, modifiers: 0 }));
    c.window_event(key, WindowEvent::Input(key_down(1)));
    assert_eq!(
        sent_inputs(&c.take_outputs()),
        [(1, key_up(0)), (1, InputEvent::FlagsChanged { key_code: 0x37, modifiers: 0 })]
    );
}

#[test]
fn a_released_key_does_not_reach_a_stream_another_window_took_over() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let first = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamEnded { stream_id: 1, reason: String::new() });
    // The server numbers the next stream 1 again.
    c.message(ControlMessage::StreamStarted { value: started(1, 11) });
    c.take_outputs();
    c.window_event(first, WindowEvent::Input(key_up(0)));
    assert!(sent_inputs(&c.take_outputs()).is_empty());
}

#[test]
fn pointer_input_reaches_the_server_as_it_is() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let moved = InputEvent::MouseMove { position: NormalizedPoint { x: 0.5, y: 0.25 }, modifiers: 0 };
    c.window_event(key, WindowEvent::Input(moved.clone()));
    assert_eq!(sent_inputs(&c.take_outputs()), [(1, moved)]);
}

// MARK: Reconnecting

#[test]
fn a_connection_that_drops_after_it_worked_is_reconnected_with_growing_delays() {
    let mut c = connected();
    c.closed(Some("network lost".into()));
    let outputs = c.take_outputs();
    assert_eq!(c.state(), &State::Reconnecting { attempt: 1 });
    assert_eq!(timer(&outputs, Timer::Reconnect), Some(Duration::from_secs(1)));
    assert!(outputs.contains(&Output::CancelTimer(Timer::Ping)));
    let mut delays = Vec::new();
    for _ in 0..6 {
        c.timer_fired(Timer::Reconnect);
        let outputs = c.take_outputs();
        assert!(outputs.contains(&Output::Connect));
        assert_eq!(timer(&outputs, Timer::ReconnectAttempt), Some(RECONNECT_ATTEMPT_TIMEOUT));
        c.closed(Some("still down".into()));
        let outputs = c.take_outputs();
        // Review R15 (2026-11-30): the failed attempt's timeout goes with it, or it would cut the next attempt short.
        assert!(outputs.contains(&Output::CancelTimer(Timer::ReconnectAttempt)));
        delays.push(timer(&outputs, Timer::Reconnect).unwrap().as_secs());
    }
    assert_eq!(delays, [2, 4, 8, 15, 15, 15]);
    assert_eq!(c.state(), &State::Reconnecting { attempt: 7 });
}

#[test]
fn an_attempt_that_is_not_answered_is_cancelled() {
    let mut c = connected();
    c.closed(None);
    c.take_outputs();
    c.timer_fired(Timer::Reconnect);
    c.take_outputs();
    c.timer_fired(Timer::ReconnectAttempt);
    assert_eq!(c.take_outputs(), [Output::Disconnect]);
    // Answered in time: nothing to cancel any more.
    c.timer_fired(Timer::Reconnect);
    c.message(ack(Uuid::from_u128(1)));
    assert!(c.take_outputs().contains(&Output::CancelTimer(Timer::ReconnectAttempt)));
    c.timer_fired(Timer::ReconnectAttempt);
    assert!(c.take_outputs().is_empty());
}

#[test]
fn after_thirty_attempts_it_gives_up_and_closes_the_windows() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(None);
    for _ in 0..MAX_RECONNECT_ATTEMPTS - 1 {
        c.timer_fired(Timer::Reconnect);
        c.closed(None);
    }
    assert_eq!(c.state(), &State::Reconnecting { attempt: MAX_RECONNECT_ATTEMPTS });
    assert!(commands(&c.take_outputs(), key).iter().all(|command| matches!(command, WindowCommand::ShowStatus { status: Some(WindowStatus::Reconnecting), can_open_display: false })));
    c.timer_fired(Timer::Reconnect);
    c.closed(None);
    assert_eq!(c.state(), &State::Failed("Could not reconnect.".into()));
    assert!(commands(&c.take_outputs(), key).contains(&&WindowCommand::Close));
    assert!(c.open_window_ids().is_empty());
}

#[test]
fn reconnecting_now_does_not_wait() {
    let mut c = connected();
    c.closed(None);
    c.take_outputs();
    c.reconnect_now();
    assert_eq!(timer(&c.take_outputs(), Timer::Reconnect), Some(Duration::ZERO));
    // Not while connected.
    let mut ok = connected();
    ok.reconnect_now();
    assert!(ok.take_outputs().is_empty());
}

#[test]
fn windows_stay_open_while_reconnecting_and_dialogs_close() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let window = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamStarted { value: dialog(2, 11, 1) });
    let dialog_key = opened(&c.take_outputs())[0].key;
    c.closed(Some("lost".into()));
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, window), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Reconnecting), can_open_display: false }]);
    assert_eq!(commands(&outputs, dialog_key), [&WindowCommand::Close]);
    assert_eq!(c.open_window_ids(), BTreeSet::from([10]));
}

#[test]
fn after_the_same_server_answers_the_window_gets_a_new_stream() {
    let mut c = connection();
    let instance = Uuid::from_u128(1);
    c.message(ack_for(instance, ServerPlatform::Windows, Some(vec![])));
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::Focused);
    c.take_outputs();

    c.closed(Some("lost".into()));
    c.take_outputs();
    c.message(ack_for(instance, ServerPlatform::Windows, Some(vec![])));
    let outputs = c.take_outputs();
    assert!(has_open_stream(&outputs, 10), "the window is asked for again");
    assert_eq!(timer(&outputs, Timer::Reattach), Some(REATTACH_TIMEOUT));
    assert!(!commands(&outputs, key).contains(&&WindowCommand::Close));

    c.message(ControlMessage::StreamStarted { value: started(2, 10) });
    let outputs = c.take_outputs();
    assert!(opened(&outputs).is_empty(), "the same window, not a second one");
    assert!(commands(&outputs, key).contains(&&WindowCommand::Rebind(started(2, 10))));
    assert!(commands(&outputs, key).contains(&&WindowCommand::ShowStatus { status: None, can_open_display: false }));
    assert!(messages(&outputs).contains(&&ControlMessage::RequestKeyFrame { stream_id: 2 }));
    assert!(messages(&outputs).contains(&&ControlMessage::FocusWindow { stream_id: 2 }), "it was the key window");
    assert_eq!(c.stream_of(key), Some(2));
    assert_eq!(c.window_of_stream(2), Some(key));
}

#[test]
fn a_restarted_server_may_have_other_windows_under_the_same_ids() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(None);
    c.take_outputs();
    c.message(ack(Uuid::from_u128(2)));
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::Close]);
    assert!(!has_open_stream(&outputs, 10));
    assert!(c.open_window_ids().is_empty());
}

#[test]
fn a_disconnect_closes_windows_that_still_wait_for_their_stream() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(Some("network lost".into()));
    c.message(ack(Uuid::from_u128(1)));
    c.disconnect();
    c.take_outputs();
    c.closed(None);
    assert!(commands(&c.take_outputs(), key).contains(&&WindowCommand::Close), "a window waiting for its stream is closed too");
}

#[test]
fn a_second_loss_before_the_stream_asks_for_the_window_once_more() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    c.take_outputs();
    c.closed(Some("first loss".into()));
    c.message(ack(Uuid::from_u128(1)));
    assert!(has_open_stream(&c.take_outputs(), 10));
    c.closed(Some("lost before streamStarted".into()));
    c.message(ack(Uuid::from_u128(1)));
    let outputs = c.take_outputs();
    assert!(has_open_stream(&outputs, 10), "the window still waiting is requested again");
    assert_eq!(timer(&outputs, Timer::Reattach), Some(REATTACH_TIMEOUT), "the timer is set again, replacing the first");
}

#[test]
fn windows_that_do_not_come_back_are_closed_when_the_timer_runs_out() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(None);
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.timer_fired(Timer::Reattach);
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::Close]);
    assert!(c.open_window_ids().is_empty());
}

#[test]
fn the_old_stream_is_not_addressed_before_the_new_connection_is_answered() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.closed(Some("lost".into()));
    c.take_outputs();
    for event in [WindowEvent::Focused, WindowEvent::Resized(dm_protocol::Size::new(1.0, 1.0)), WindowEvent::Input(key_down(0))] {
        c.window_event(key, event);
    }
    assert!(messages(&c.take_outputs()).is_empty(), "down");
    // Answered, but the stream is not back yet: still nothing goes to the old number.
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    c.window_event(key, WindowEvent::Input(key_down(0)));
    c.window_event(key, WindowEvent::Input(key_up(0)));
    assert!(sent_inputs(&c.take_outputs()).is_empty());
}

#[test]
fn a_waiting_window_cannot_send_to_another_windows_reused_stream_number() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let waiting = opened(&c.take_outputs())[0].key;
    c.message(ControlMessage::StreamStarted { value: started(2, 11) });
    let other = opened(&c.take_outputs())[0].key;
    c.closed(None);
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    // The server answers window 11 first and gives it stream number 1, which the waiting window 10 used to have.
    c.message(ControlMessage::StreamStarted { value: started(1, 11) });
    c.take_outputs();
    assert_eq!(c.stream_of(other), Some(1));
    c.window_event(waiting, WindowEvent::Input(key_down(0)));
    c.window_event(waiting, WindowEvent::Input(key_up(0)));
    c.window_event(waiting, WindowEvent::Focused);
    assert!(messages(&c.take_outputs()).is_empty(), "the waiting window has no stream yet");
    // And closing it does not end the other window's stream.
    c.window_event(waiting, WindowEvent::Closed);
    assert!(c.take_outputs().is_empty());
    assert_eq!(c.stream_of(other), Some(1));
    // When its own stream arrives it is closed again at once.
    c.message(ControlMessage::StreamStarted { value: started(3, 10) });
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::CloseStream { stream_id: 3 }]);
    assert!(opened(&outputs).is_empty());
}

// MARK: Keys end to end

#[test]
fn typed_keys_reach_the_server_as_the_mac_key_codes() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let window = opened(&c.take_outputs())[0].key;
    let mut router = KeyRouter::new(
        ServerPlatform::MacOs,
        MacModifierMapping::CtrlIsCommand,
        false,
        KeyPolicy::new(ServerPlatform::MacOs, KeyPolicy::default_sent_shortcuts()),
    );
    for (vk, scan, extended, is_down) in [(0xA2, 0x1D, false, true), (0x43, 0x2E, false, true), (0x43, 0x2E, false, false), (0xA2, 0x1D, false, false)] {
        for event in router.route(KeyEvent { vk, scan_code: scan, extended, is_down }).events {
            c.window_event(window, WindowEvent::Input(event));
        }
    }
    let inputs = sent_inputs(&c.take_outputs());
    let codes: Vec<u16> = inputs
        .iter()
        .map(|(_, event)| match event {
            InputEvent::FlagsChanged { key_code, .. } | InputEvent::Key { key_code, .. } => *key_code,
            other => panic!("{other:?}"),
        })
        .collect();
    // ⌘ down, C down, C up, ⌘ up.
    assert_eq!(codes, [0x37, 0x08, 0x08, 0x37]);
}

// MARK: Clipboard

fn clipboard_content(text: &str) -> dm_protocol::ClipboardContent {
    dm_protocol::ClipboardContent {
        representations: vec![dm_protocol::ClipboardRepresentation { uti: "public.utf8-plain-text".into(), data: text.as_bytes().to_vec() }],
    }
}

#[test]
fn the_servers_clipboard_goes_to_the_platform_only_while_it_is_shared() {
    let mut c = connected();
    c.message(ControlMessage::Clipboard { value: clipboard_content("from the server") });
    assert_eq!(c.take_outputs(), [Output::Clipboard(clipboard_content("from the server"))]);

    let settings = ClientSettings { shares_clipboard: false, ..ClientSettings::default() };
    c.apply_settings(settings);
    c.take_outputs();
    c.message(ControlMessage::Clipboard { value: clipboard_content("ignored") });
    assert!(c.take_outputs().is_empty());
    c.send_clipboard(clipboard_content("not sent"));
    assert!(c.take_outputs().is_empty());
}

#[test]
fn the_users_clipboard_is_sent_while_it_is_shared() {
    let mut c = connected();
    c.send_clipboard(clipboard_content("from here"));
    assert_eq!(c.take_outputs(), [Output::Send(ControlMessage::Clipboard { value: clipboard_content("from here") })]);
}

// MARK: App icons

#[test]
fn a_window_gets_its_apps_icon_at_once_or_when_it_arrives() {
    let mut c = connected();
    let started_of = |stream_id, window_id, bundle: &str| StreamStarted { window: window_info(window_id, Some(bundle)), ..started(stream_id, window_id) };

    // Unknown at the start: requested, and delivered to the window that is open.
    c.message(ControlMessage::StreamStarted { value: started_of(1, 10, "app.one") });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    assert_eq!(open.app_icon, None);
    let key = open.key;
    assert!(messages(&outputs).contains(&&ControlMessage::RequestAppIcon { bundle_id: "app.one".into() }));
    c.message(ControlMessage::AppIcon { bundle_id: "app.one".into(), png: Some(vec![1, 2, 3]) });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::SetAppIcon(vec![1, 2, 3])]);

    // Known: the next window of the app has it from the start; another app's icon does not reach this window.
    c.message(ControlMessage::StreamStarted { value: started_of(2, 11, "app.one") });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    assert_eq!(open.app_icon, Some(vec![1, 2, 3]));
    c.message(ControlMessage::AppIcon { bundle_id: "app.two".into(), png: Some(vec![9]) });
    let outputs = c.take_outputs();
    assert!(commands(&outputs, key).is_empty());
    assert!(matches!(outputs.as_slice(), [Output::AppIconChanged { bundle_id, .. }] if bundle_id == "app.two"));
}

/// An icon kept from an earlier connection, of an app the server gave no date for.
fn kept(png: Vec<u8>) -> CachedIcon {
    CachedIcon { png, modified_at: None }
}

fn app(bundle_id: &str) -> LaunchableApp {
    LaunchableApp { bundle_id: bundle_id.into(), name: bundle_id.into(), is_running: false, is_in_dock: false, modified_at: None }
}

fn requested_icons(outputs: &[Output]) -> Vec<String> {
    messages(outputs)
        .into_iter()
        .filter_map(|message| if let ControlMessage::RequestAppIcon { bundle_id } = message { Some(bundle_id.clone()) } else { None })
        .collect()
}

#[test]
fn an_icon_the_server_sends_is_reported_for_keeping_unless_it_is_what_was_known() {
    let mut c = connected();
    let host_key = c.host_key();
    c.message(ControlMessage::AppIcon { bundle_id: "app.one".into(), png: Some(vec![1]) });
    assert_eq!(
        c.take_outputs(),
        [Output::AppIconChanged { host_key: host_key.clone(), bundle_id: "app.one".into(), png: Some(vec![1]), modified_at: None }]
    );
    // The same icon again: nothing to show, nothing to write.
    c.message(ControlMessage::AppIcon { bundle_id: "app.one".into(), png: Some(vec![1]) });
    assert!(c.take_outputs().is_empty());
    // A changed one, and one the server no longer has.
    c.message(ControlMessage::AppIcon { bundle_id: "app.one".into(), png: Some(vec![2]) });
    assert_eq!(c.take_outputs(), [Output::AppIconChanged { host_key: host_key.clone(), bundle_id: "app.one".into(), png: Some(vec![2]), modified_at: None }]);
    c.message(ControlMessage::AppIcon { bundle_id: "app.one".into(), png: None });
    assert_eq!(c.take_outputs(), [Output::AppIconChanged { host_key, bundle_id: "app.one".into(), png: None, modified_at: None }]);
    assert_eq!(c.app_icon("app.one"), None);
}

#[test]
fn kept_icons_are_known_before_the_server_answers() {
    let mut c = connected();
    c.seed_app_icons(HashMap::from([("app.kept".to_string(), kept(vec![7]))]));
    assert_eq!(c.app_icon("app.kept"), Some(&[7u8][..]));
    // A window of the app has it from the start.
    let kept = StreamStarted { window: window_info(10, Some("app.kept")), ..started(1, 10) };
    c.message(ControlMessage::StreamStarted { value: kept });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    let key = open.key;
    assert_eq!(open.app_icon, Some(vec![7]));
    // The server's answer, when it is the same, changes nothing; a different one reaches the window and is reported.
    c.message(ControlMessage::AppIcon { bundle_id: "app.kept".into(), png: Some(vec![7]) });
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::AppIcon { bundle_id: "app.kept".into(), png: Some(vec![8]) });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::SetAppIcon(vec![8])]);
    assert!(outputs.iter().any(|o| matches!(o, Output::AppIconChanged { png: Some(png), .. } if png == &vec![8])));
}

#[test]
fn a_kept_icon_never_replaces_what_this_connection_knows() {
    let mut c = connected();
    c.message(ControlMessage::AppIcon { bundle_id: "app.new".into(), png: Some(vec![5]) });
    c.message(ControlMessage::AppIcon { bundle_id: "app.gone".into(), png: None });
    c.seed_app_icons(HashMap::from([("app.new".to_string(), kept(vec![1])), ("app.gone".to_string(), kept(vec![2]))]));
    assert_eq!(c.app_icon("app.new"), Some(&[5u8][..]));
    assert_eq!(c.app_icon("app.gone"), None, "the server has no icon for it any more");
}

fn window_list(ids: &[u32]) -> ControlMessage {
    ControlMessage::WindowList { value: ids.iter().map(|id| window_info(*id, None)).collect() }
}

fn thumbnail(window_id: u32) -> ControlMessage {
    ControlMessage::Thumbnail { window_id, jpeg: vec![1] }
}

fn app_list(ids: &[&str]) -> ControlMessage {
    ControlMessage::AppList { value: ids.iter().map(|id| app(id)).collect() }
}

fn with_kept_icons(ids: &[&str]) -> HostConnection {
    let mut c = connected();
    c.seed_app_icons(ids.iter().map(|id| ((*id).to_string(), kept(vec![1]))).collect());
    c.take_outputs();
    c
}

#[test]
fn apps_without_a_copy_are_asked_for_at_once_and_kept_ones_after_the_windows() {
    let mut c = with_kept_icons(&["b"]);
    c.message(app_list(&["a", "b", "c"]));
    let outputs = c.take_outputs();
    assert_eq!(requested_icons(&outputs), ["a", "c"], "new apps at once; the kept one is only checked again, later");
    assert!(outputs.contains(&Output::SetTimer { timer: Timer::IconChecks, after: ICON_CHECK_FALLBACK_DELAY }), "but not for ever");
    // The windows come (none to show): the kept one is checked now, and the timer is no longer needed.
    c.message(window_list(&[]));
    let outputs = c.take_outputs();
    assert_eq!(requested_icons(&outputs), ["b"]);
    assert!(outputs.contains(&Output::CancelTimer(Timer::IconChecks)));
    // Once each, as before.
    c.message(app_list(&["a", "b", "c"]));
    assert!(requested_icons(&c.take_outputs()).is_empty());
}

#[test]
fn kept_icons_are_checked_after_the_thumbnails_are_here() {
    let mut c = with_kept_icons(&["kept"]);
    c.message(app_list(&["kept"]));
    c.message(window_list(&[1, 2]));
    let outputs = c.take_outputs();
    assert!(requested_icons(&outputs).is_empty(), "the windows come first");
    assert_eq!(messages(&outputs).iter().filter(|m| matches!(m, ControlMessage::RequestThumbnail { .. })).count(), 2);
    c.message(thumbnail(1));
    assert!(requested_icons(&c.take_outputs()).is_empty(), "one thumbnail is still to come");
    c.message(thumbnail(2));
    assert_eq!(requested_icons(&c.take_outputs()), ["kept"]);
}

#[test]
fn the_app_list_may_come_after_the_thumbnails() {
    let mut c = with_kept_icons(&["kept"]);
    c.message(window_list(&[1]));
    c.message(thumbnail(1));
    c.take_outputs();
    c.message(app_list(&["kept"]));
    assert_eq!(requested_icons(&c.take_outputs()), ["kept"]);
}

#[test]
fn a_thumbnail_that_never_comes_does_not_hold_the_checks_back_for_good() {
    let mut c = with_kept_icons(&["kept"]);
    c.message(window_list(&[1]));
    c.message(app_list(&["kept"]));
    assert!(requested_icons(&c.take_outputs()).is_empty());
    c.timer_fired(Timer::IconChecks);
    assert_eq!(requested_icons(&c.take_outputs()), ["kept"]);
}

#[test]
fn kept_icons_are_checked_a_few_at_a_time() {
    let ids: Vec<String> = (0..6).map(|n| format!("kept{n}")).collect();
    let mut c = with_kept_icons(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    c.message(window_list(&[]));
    c.message(app_list(&ids.iter().map(String::as_str).collect::<Vec<_>>()));
    assert_eq!(requested_icons(&c.take_outputs()), ids[..MAXIMUM_ICON_CHECKS_IN_FLIGHT], "four on their way, the rest waits");
    c.message(ControlMessage::AppIcon { bundle_id: "kept0".into(), png: Some(vec![1]) });
    assert_eq!(requested_icons(&c.take_outputs()), ["kept4"]);
    c.message(ControlMessage::AppIcon { bundle_id: "kept1".into(), png: Some(vec![1]) });
    assert_eq!(requested_icons(&c.take_outputs()), ["kept5"]);
}

#[test]
fn checks_start_over_when_the_connection_ends_and_comes_back() {
    let mut c = with_kept_icons(&["kept"]);
    c.message(app_list(&["kept"]));
    c.closed(Some("lost".into()));
    let outputs = c.take_outputs();
    assert!(outputs.contains(&Output::CancelTimer(Timer::IconChecks)));
    c.message(app_list(&["kept"]));
    assert!(requested_icons(&c.take_outputs()).is_empty(), "the windows of the new connection come first as well");
    c.message(window_list(&[]));
    assert_eq!(requested_icons(&c.take_outputs()), ["kept"]);
}

fn dated_app(bundle_id: &str, modified_at: Option<i64>) -> LaunchableApp {
    LaunchableApp { modified_at, ..app(bundle_id) }
}

fn with_dated_icon(bundle_id: &str, png: Vec<u8>, modified_at: Option<i64>) -> HostConnection {
    let mut c = connected();
    c.seed_app_icons(HashMap::from([(bundle_id.to_string(), CachedIcon { png, modified_at })]));
    c.take_outputs();
    c
}

#[test]
fn an_app_listed_with_the_date_of_its_kept_icon_is_not_asked_for() {
    let mut c = with_dated_icon("kept", vec![1], Some(100));
    c.message(ControlMessage::AppList { value: vec![dated_app("kept", Some(100))] });
    let outputs = c.take_outputs();
    assert!(requested_icons(&outputs).is_empty(), "the copy is of this version of the app: nothing to ask");
    assert!(!outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::IconChecks, .. })), "and nothing is waiting either");
    // Not after the windows, nor when the fallback runs out.
    c.message(window_list(&[]));
    c.timer_fired(Timer::IconChecks);
    assert!(requested_icons(&c.take_outputs()).is_empty());
}

#[test]
fn an_app_that_changed_since_its_icon_was_kept_is_asked_for_at_once() {
    let mut c = with_dated_icon("changed", vec![1], Some(100));
    c.seed_app_icons(HashMap::from([("undated".to_string(), kept(vec![1]))]));
    // The windows have not come: the apps whose icon is out of date are asked for at once all the same.
    c.message(ControlMessage::AppList { value: vec![dated_app("changed", Some(200)), dated_app("undated", Some(200))] });
    assert_eq!(requested_icons(&c.take_outputs()), ["changed", "undated"]);
    c.message(ControlMessage::AppIcon { bundle_id: "changed".into(), png: Some(vec![9]) });
    let outputs = c.take_outputs();
    assert!(matches!(
        outputs.as_slice(),
        [Output::AppIconChanged { bundle_id, png: Some(png), modified_at: Some(200), .. }] if bundle_id == "changed" && png == &vec![9]
    ));
    assert_eq!(c.app_icon("changed"), Some(&[9u8][..]));
}

#[test]
fn an_update_that_kept_the_icon_only_moves_the_date() {
    let mut c = with_dated_icon("app", vec![1], Some(100));
    let host_key = c.host_key();
    c.message(ControlMessage::AppList { value: vec![dated_app("app", Some(200))] });
    assert_eq!(requested_icons(&c.take_outputs()), ["app"]);
    c.message(ControlMessage::AppIcon { bundle_id: "app".into(), png: Some(vec![1]) });
    assert_eq!(c.take_outputs(), [Output::AppIconChanged { host_key, bundle_id: "app".into(), png: Some(vec![1]), modified_at: Some(200) }]);
    // Known now: nothing more to write for the same date.
    c.message(ControlMessage::AppIcon { bundle_id: "app".into(), png: Some(vec![1]) });
    assert!(c.take_outputs().is_empty());
}

#[test]
fn an_icon_asked_for_is_reported_with_the_date_of_the_list() {
    let mut c = connected();
    c.message(ControlMessage::AppList { value: vec![dated_app("new", Some(300)), dated_app("undated", None)] });
    c.take_outputs();
    c.message(ControlMessage::AppIcon { bundle_id: "new".into(), png: Some(vec![1]) });
    c.message(ControlMessage::AppIcon { bundle_id: "undated".into(), png: Some(vec![2]) });
    let outputs = c.take_outputs();
    let changed: Vec<(&str, Option<i64>)> = outputs
        .iter()
        .filter_map(|o| if let Output::AppIconChanged { bundle_id, modified_at, .. } = o { Some((bundle_id.as_str(), *modified_at)) } else { None })
        .collect();
    assert_eq!(changed, [("new", Some(300)), ("undated", None)]);
}

// MARK: Window list

#[test]
fn an_empty_window_list_is_not_no_windows_until_the_list_has_come() {
    let mut c = connection();
    assert!(!c.is_loading_windows(), "not connected yet: that is the connecting state");
    c.message(ack(Uuid::from_u128(1)));
    assert!(c.is_loading_windows(), "connected, the server is still making the list");
    c.message(window_list(&[]));
    assert!(c.has_window_list() && !c.is_loading_windows(), "an empty list that has come is no windows");
    // A connection that ended and came back waits for its list again.
    c.closed(Some("lost".into()));
    c.message(ack(Uuid::from_u128(1)));
    assert!(c.is_loading_windows());
    // An error is the answer: nothing more to wait for.
    c.message(ControlMessage::Error { message: "no list".into(), window_id: None });
    assert!(!c.is_loading_windows());
}

fn titled_window(window_id: u32, app: &str, title: &str) -> WindowInfo {
    WindowInfo { app_name: app.into(), title: title.into(), ..window_info(window_id, None) }
}

fn requested_thumbnails(outputs: &[Output]) -> Vec<u32> {
    messages(outputs)
        .into_iter()
        .filter_map(|message| if let ControlMessage::RequestThumbnail { window_id, .. } = message { Some(*window_id) } else { None })
        .collect()
}

#[test]
fn thumbnails_are_asked_for_in_the_order_the_cards_are_shown() {
    use crate::window_list::{WindowListHistory, WindowListSortOrder};
    let mut c = connected();
    // The server lists windows by app name: Mail (2), Notes (3), Zed (1).
    let list = vec![titled_window(2, "Mail", "Zebra"), titled_window(3, "Notes", "Beta"), titled_window(1, "Zed", "Alpha")];
    c.message(ControlMessage::WindowList { value: list.clone() });
    assert_eq!(requested_thumbnails(&c.take_outputs()), [2, 3, 1], "by app name, as the server lists them");
    c.apply_settings(ClientSettings { window_list_sort_order: WindowListSortOrder::Name, ..ClientSettings::default() });
    c.message(ControlMessage::WindowList { value: list.clone() });
    assert_eq!(requested_thumbnails(&c.take_outputs()), [1, 3, 2], "by window name: Alpha, Beta, Zebra");
    // By the last opened: the window the platform's history names first, then the rest as by app name.
    let mut history = WindowListHistory::default();
    let (host_key, instance) = (c.host_key(), c.server_instance_id);
    history.begin(&host_key, instance);
    history.record(&host_key, instance, 3, 1);
    c.set_window_history(history);
    c.apply_settings(ClientSettings { window_list_sort_order: WindowListSortOrder::LastOpened, ..ClientSettings::default() });
    c.message(ControlMessage::WindowList { value: list });
    assert_eq!(requested_thumbnails(&c.take_outputs()), [3, 2, 1], "the last opened first");
}

#[test]
fn a_request_left_open_when_the_connection_ended_is_asked_again() {
    let mut c = connected();
    let apps = vec![app("answered"), app("open")];
    c.message(ControlMessage::AppList { value: apps.clone() });
    assert_eq!(requested_icons(&c.take_outputs()), ["answered", "open"]);
    c.message(ControlMessage::AppIcon { bundle_id: "answered".into(), png: Some(vec![1]) });
    // The connection drops before the server answers for "open".
    c.closed(Some("lost".into()));
    c.take_outputs();
    c.message(ControlMessage::AppList { value: apps });
    assert_eq!(requested_icons(&c.take_outputs()), ["open"]);
}

// MARK: Menus

#[test]
fn menus_reach_the_window_of_their_stream_and_requests_carry_its_stream() {
    use dm_protocol::{MenuPathElement, RemoteMenuItem};
    let item = |index: i64, title: &str| RemoteMenuItem {
        index,
        title: title.into(),
        is_enabled: true,
        is_separator: false,
        is_checked: false,
        key_equivalent: String::new(),
        key_modifiers: 0,
        children: None,
    };
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(7, 10) });
    let outputs = c.take_outputs();
    let [open] = opened(&outputs)[..] else { panic!("one window") };
    let key = open.key;

    c.message(ControlMessage::MenuBar { stream_id: 7, menus: vec![item(0, "File")] });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::SetMenus(vec![item(0, "File")])]);
    let path = vec![MenuPathElement { index: 0, title: "File".into() }];
    c.message(ControlMessage::MenuUpdated { stream_id: 7, path: path.clone(), items: vec![item(0, "Open")] });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::UpdateMenu { path: path.clone(), items: vec![item(0, "Open")] }]);
    // A stream nobody shows: nothing.
    c.message(ControlMessage::MenuBar { stream_id: 99, menus: vec![] });
    assert!(c.take_outputs().is_empty());

    c.request_menu_bar(key);
    c.refresh_menu(key, path.clone());
    c.press_menu_item(key, path.clone());
    assert_eq!(
        c.take_outputs(),
        [
            Output::Send(ControlMessage::RequestMenuBar { stream_id: 7 }),
            Output::Send(ControlMessage::RefreshMenu { stream_id: 7, path: path.clone() }),
            Output::Send(ControlMessage::PressMenuItem { stream_id: 7, path }),
        ]
    );
}

#[test]
fn window_and_app_list_seq_increment_on_empty_and_repeated_lists() {
    let mut c = connected();
    assert_eq!(c.window_list_seq(), 0);
    assert_eq!(c.app_list_seq(), 0);

    c.message(ControlMessage::WindowList { value: vec![] });
    assert_eq!(c.window_list_seq(), 1);
    c.message(ControlMessage::WindowList { value: vec![] });
    assert_eq!(c.window_list_seq(), 2);

    c.message(ControlMessage::AppList { value: vec![] });
    assert_eq!(c.app_list_seq(), 1);
    c.message(ControlMessage::AppList { value: vec![] });
    assert_eq!(c.app_list_seq(), 2);
}

// MARK: Files dropped on a window

fn file_in_temp(name: &str, size: usize) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("deskmelt-connection-{}-{name}", std::process::id()));
    std::fs::write(&path, vec![1u8; size]).expect("a file");
    path
}

#[test]
fn files_dropped_on_a_window_are_offered_sent_and_reported_to_the_window() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let path = file_in_temp("drop.bin", 40 << 10);
    c.send_files(key, dm_protocol::NormalizedPoint { x: 0.25, y: 0.75 }, vec![path.clone()]);
    let outputs = c.take_outputs();
    let offer = messages(&outputs)
        .into_iter()
        .find_map(|message| if let ControlMessage::OfferFiles { value } = message { Some(value.clone()) } else { None })
        .expect("an offer");
    assert_eq!(offer.purpose, dm_protocol::FilePurpose::Drop { stream_id: 4, position: dm_protocol::NormalizedPoint { x: 0.25, y: 0.75 } });
    assert_eq!(offer.total_bytes, 40 << 10);
    assert!(commands(&outputs, key).iter().any(|command| matches!(command, WindowCommand::ShowTransfer(update) if update.phase == crate::transfers::Phase::Waiting)));

    // Accepted: the chunks go out (40 KiB is within the first window).
    c.message(ControlMessage::FileOfferAnswer { transfer_id: offer.transfer_id, is_accepted: true, reason: None });
    let outputs = c.take_outputs();
    let sent: usize = outputs.iter().map(|output| if let Output::SendFile(packet) = output { packet.data.len() } else { 0 }).sum();
    assert_eq!(sent, 40 << 10);

    // Done: the window hears that it was dropped.
    c.message(ControlMessage::FileTransferEnded { transfer_id: offer.transfer_id, outcome: dm_protocol::FileTransferOutcome::Dropped {} });
    let outputs = c.take_outputs();
    assert!(commands(&outputs, key).iter().any(
        |command| matches!(command, WindowCommand::ShowTransfer(update) if update.phase == crate::transfers::Phase::Finished(dm_protocol::FileTransferOutcome::Dropped {}))
    ));
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_drop_is_refused_here_when_file_transfer_is_off() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let mut settings = c.settings.clone();
    settings.transfers_files = false;
    c.apply_settings(settings);
    c.take_outputs();
    c.send_files(key, dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 }, vec![file_in_temp("off.bin", 10)]);
    let outputs = c.take_outputs();
    assert!(messages(&outputs).is_empty());
    assert!(commands(&outputs, key).iter().any(|command| matches!(command, WindowCommand::ShowTransfer(update) if matches!(update.phase, crate::transfers::Phase::Failed(_)))));
}

#[test]
fn losing_the_connection_cancels_the_transfers() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let path = file_in_temp("lost.bin", 10);
    c.send_files(key, dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 }, vec![path.clone()]);
    c.take_outputs();
    c.closed(Some("gone".into()));
    let outputs = c.take_outputs();
    assert!(commands(&outputs, key).iter().any(
        |command| matches!(command, WindowCommand::ShowTransfer(update) if update.phase == crate::transfers::Phase::Finished(dm_protocol::FileTransferOutcome::Cancelled {}))
    ));
    let _ = std::fs::remove_file(path);
}

// MARK: Files pulled out of a window

fn drag_item(name: &str) -> dm_protocol::FileItem {
    dm_protocol::FileItem { relative_path: name.into(), kind: dm_protocol::FileItemKind::File {}, size: 3, modified_at: None, is_executable: false }
}

#[test]
fn a_probe_names_the_stream_and_the_offer_goes_to_its_window() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let position = dm_protocol::NormalizedPoint { x: 1.0, y: 0.5 };
    c.window_event(key, WindowEvent::ProbeDragOut(position));
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::ProbeDragOut { stream_id: 4, drag_id: 1, position }]);
    c.message(ControlMessage::DragOutOffer { drag_id: 1, items: Some(vec![drag_item("a.txt")]) });
    let outputs = c.take_outputs();
    assert!(commands(&outputs, key).iter().any(|command| matches!(command, WindowCommand::DragOutOffered { drag_id: 1, items: Some(items) } if items.len() == 1)));
    // The files are accepted for that drag only.
    let offer = |drag_id| dm_protocol::FileOffer { transfer_id: 0x8000_0001, items: vec![drag_item("a.txt")], total_bytes: 3, purpose: dm_protocol::FilePurpose::DragOut { drag_id } };
    c.message(ControlMessage::OfferFiles { value: offer(1) });
    let outputs = c.take_outputs();
    assert!(messages(&outputs).iter().any(|m| matches!(m, ControlMessage::FileOfferAnswer { transfer_id: 0x8000_0001, is_accepted: true, .. })));
    assert!(commands(&outputs, key).iter().any(|command| matches!(command, WindowCommand::ShowTransfer(update) if update.stream_id == 4 && update.transfer_id == 0x8000_0001)));
    c.file_packet(dm_protocol::FilePacket { transfer_id: 0x8000_0001, item_index: 0, offset: 0, data: vec![1, 2, 3] });
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|output| matches!(output, Output::DragOutReceived { drag_id: 1, result: Ok(paths) } if paths.len() == 1 && paths[0].ends_with("a.txt"))));
    c.message(ControlMessage::OfferFiles { value: offer(9) });
    assert!(messages(&c.take_outputs()).iter().any(|message| matches!(message, ControlMessage::FileOfferAnswer { is_accepted: false, .. })));
    // Unsolicited Drop / Save offers are explicitly refused rather than silently ignored.
    for (id, purpose) in [
        (0x8000_0002, dm_protocol::FilePurpose::Drop { stream_id: 4, position: dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 } }),
        (0x8000_0003, dm_protocol::FilePurpose::Save {}),
    ] {
        c.message(ControlMessage::OfferFiles {
            value: dm_protocol::FileOffer { transfer_id: id, items: vec![drag_item("u.txt")], total_bytes: 3, purpose },
        });
        assert!(messages(&c.take_outputs()).contains(&&ControlMessage::FileOfferAnswer {
            transfer_id: id,
            is_accepted: false,
            reason: Some("Not supported".into()),
        }));
    }
}

#[test]
fn cancelling_an_incoming_transfer_tells_the_server_and_releases_the_drag() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::ProbeDragOut(dm_protocol::NormalizedPoint { x: 0.0, y: 0.0 }));
    c.take_outputs();
    let offer = dm_protocol::FileOffer { transfer_id: 0x8000_0007, items: vec![drag_item("a.txt")], total_bytes: 3, purpose: dm_protocol::FilePurpose::DragOut { drag_id: 1 } };
    c.message(ControlMessage::OfferFiles { value: offer });
    c.take_outputs();
    c.cancel_transfer(0x8000_0007);
    let outputs = c.take_outputs();
    assert!(messages(&outputs).contains(&&ControlMessage::CancelFileTransfer { transfer_id: 0x8000_0007 }));
    assert!(outputs.iter().any(|output| matches!(output, Output::DragOutReceived { drag_id: 1, result: Err(_) })));
    // A transfer nobody has is none to cancel.
    c.cancel_transfer(0x8000_0099);
    assert!(messages(&c.take_outputs()).is_empty());
}

#[test]
fn a_drag_without_files_and_an_ended_drag_are_forgotten() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    let position = dm_protocol::NormalizedPoint { x: 0.0, y: 0.0 };
    c.window_event(key, WindowEvent::ProbeDragOut(position));
    c.message(ControlMessage::DragOutOffer { drag_id: 1, items: None });
    c.take_outputs();
    // Nothing is known of drag 1 any more: ending it says nothing to the server.
    c.window_event(key, WindowEvent::EndDragOut(1));
    assert!(messages(&c.take_outputs()).is_empty());
    c.window_event(key, WindowEvent::ProbeDragOut(position));
    c.take_outputs();
    c.window_event(key, WindowEvent::EndDragOut(2));
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::EndDragOut { drag_id: 2 }]);
}

#[test]
fn the_server_cancelling_a_transfer_releases_whoever_waits_for_its_files() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(4, 10) });
    let key = opened(&c.take_outputs())[0].key;
    c.window_event(key, WindowEvent::ProbeDragOut(dm_protocol::NormalizedPoint { x: 0.0, y: 0.0 }));
    c.take_outputs();
    let offer = dm_protocol::FileOffer { transfer_id: 0x8000_0001, items: vec![drag_item("a.txt")], total_bytes: 3, purpose: dm_protocol::FilePurpose::DragOut { drag_id: 1 } };
    c.message(ControlMessage::OfferFiles { value: offer });
    c.take_outputs();
    c.message(ControlMessage::CancelFileTransfer { transfer_id: 0x8000_0001 });
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|output| matches!(output, Output::DragOutReceived { drag_id: 1, result: Err(_) })));
    // The server knows it cancelled: it is not told.
    assert!(!messages(&outputs).iter().any(|m| matches!(m, ControlMessage::CancelFileTransfer { .. })));
}

#[test]
fn history_records_only_explicit_successful_top_level_presentations() {
    fn presented(outputs: &[Output]) -> Vec<u32> {
        outputs.iter().filter_map(|output| if let Output::WindowPresented { window_id, .. } = output { Some(*window_id) } else { None }).collect()
    }
    let mut c = connected();
    let first = window_info(10, None);
    c.open(&first); c.open(&first);
    assert!(presented(&c.take_outputs()).is_empty());
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let output = c.take_outputs();
    assert_eq!(presented(&output), [10]);
    let key = opened(&output)[0].key;
    let open_index = output.iter().position(|out| matches!(out, Output::OpenWindow(_))).unwrap();
    let record_index = output.iter().position(|out| matches!(out, Output::WindowPresented { .. })).unwrap();
    assert!(open_index < record_index, "platform verifies creation before recording history");
    c.window_event(key, WindowEvent::Focused);
    assert!(presented(&c.take_outputs()).is_empty());
    c.message(ControlMessage::StreamStarted { value: dialog(2, 30, 1) });
    assert!(presented(&c.take_outputs()).is_empty());
    c.open(&first);
    assert_eq!(presented(&c.take_outputs()), [10]);
    c.open(&window_info(20, None));
    c.message(ControlMessage::Error { message: "failed".into(), window_id: None });
    assert!(presented(&c.take_outputs()).is_empty());
    c.closed(Some("lost".into())); c.take_outputs();
    c.message(ack(Uuid::from_u128(1)));
    let output = c.take_outputs();
    assert!(output.iter().any(|out| matches!(out, Output::WindowHistorySession(Some(id)) if *id == Uuid::from_u128(1))));
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    assert!(presented(&c.take_outputs()).is_empty());
    c.open(&first);
    assert_eq!(presented(&c.take_outputs()), [10]);
    c.closed(Some("lost again".into())); c.take_outputs();
    c.message(ack(Uuid::from_u128(1))); c.take_outputs();
    c.open(&first); c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(6, 10) });
    assert_eq!(presented(&c.take_outputs()), [10], "explicit open while reattachment is pending");
}

#[test]
fn saved_launches_wait_for_hello_once_and_reuse_existing_window_presentation() {
    let mut c = connection();
    c.request_launch("app.note");
    c.request_launch("app.note");
    assert!(c.take_outputs().is_empty());
    c.message(ack(Uuid::from_u128(1)));
    let out = c.take_outputs();
    assert_eq!(messages(&out).iter().filter(|m| matches!(m, ControlMessage::LaunchApp { .. })).count(), 1);
    c.request_launch("app.note");
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::AppLaunched { bundle_id: "app.note".into(), window_id: Some(7) });
    assert!(has_open_stream(&c.take_outputs(), 7));
    c.message(ControlMessage::StreamStarted { value: started(1, 7) });
    c.take_outputs();
    c.request_launch("app.note");
    c.take_outputs();
    c.message(ControlMessage::AppLaunched { bundle_id: "app.note".into(), window_id: Some(7) });
    let out = c.take_outputs();
    assert!(!has_open_stream(&out, 7));
    assert!(out.iter().any(|o| matches!(o, Output::Window { command: WindowCommand::Present, .. })));
}

#[test]
fn unsent_and_sent_launches_are_not_replayed_after_failure_or_explicit_disconnect() {
    for (sent, explicit) in [(false, false), (true, false), (false, true)] {
        let mut c = connection();
        c.request_launch("app.note");
        if sent { c.message(ack(Uuid::from_u128(1))); }
        c.take_outputs();
        if explicit { c.disconnect(); } else { c.closed(Some("offline".into())); }
        c.take_outputs();
        c.message(ack(Uuid::from_u128(1)));
        let out = c.take_outputs();
        assert!(!messages(&out).iter().any(|m| matches!(m, ControlMessage::LaunchApp { .. })));
    }
}

#[test]
fn saved_launch_reports_unsupported_capability_without_sending() {
    let mut c = connection();
    c.request_launch("app.note");
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![])));
    let out = c.take_outputs();
    assert!(!messages(&out).iter().any(|m| matches!(m, ControlMessage::LaunchApp { .. })));
    assert_eq!(c.last_error(), Some("This server does not support opening apps."));
}

#[test]
fn log_requests_need_the_server_logs_capability_and_answers_become_outputs() {
    let mut unsupported = connection();
    unsupported.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![ServerCapability::UiElements])));
    unsupported.take_outputs();
    assert!(unsupported.request_logs(dm_protocol::LogQuery::default()).is_none());
    assert!(messages(&unsupported.take_outputs()).is_empty());

    let mut c = connection();
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![ServerCapability::ServerLogs])));
    c.take_outputs();
    let query = dm_protocol::LogQuery { max_lines: Some(5), since_seconds: Some(2.5), contains: Some("error".into()) };
    let first = c.request_logs(query.clone()).expect("request id");
    let second = c.request_logs(dm_protocol::LogQuery::default()).expect("request id");
    assert_ne!(first, second);
    assert!(matches!(
        messages(&c.take_outputs()).as_slice(),
        [ControlMessage::RequestLogs { request_id: a, query: sent }, ControlMessage::RequestLogs { request_id: b, .. }]
            if *a == first && *b == second && *sent == query
    ));

    c.message(ControlMessage::Logs { request_id: first, lines: vec!["a".into(), "b".into()], truncated: true });
    c.message(ControlMessage::LogsFailed { request_id: second, reason: "no log".into() });
    assert!(matches!(
        c.take_outputs().as_slice(),
        [Output::Logs { request_id: a, lines, truncated: true }, Output::LogsFailed { request_id: b, reason }]
            if *a == first && lines.len() == 2 && *b == second && reason == "no log"
    ));
}

#[test]
fn the_server_build_follows_the_latest_hello_ack() {
    let mut c = connection();
    assert!(c.server_build().is_none());
    let ControlMessage::HelloAck { mut value } = ack(Uuid::from_u128(1)) else { unreachable!() };
    value.server_build = Some(dm_protocol::ServerBuild {
        app_version: "1.2.3".into(),
        executable_size: Some(10),
        executable_modified_at: None,
        started_at: Some(5.5),
    });
    c.message(ControlMessage::HelloAck { value });
    assert_eq!(c.server_build().map(|b| b.app_version.as_str()), Some("1.2.3"));
    // A server that stops saying it (an older one after a reconnect) leaves nothing stale behind.
    c.message(ack(Uuid::from_u128(1)));
    assert!(c.server_build().is_none());
}

#[test]
fn elements_requests_and_responses_flow_with_ui_elements_capability() {
    let mut unsupported = connection();
    unsupported.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![])));
    unsupported.open_window_id(7, false);
    unsupported.message(ControlMessage::StreamStarted { value: started(1, 7) });
    unsupported.take_outputs();
    assert!(unsupported.request_elements(1, dm_protocol::ElementQuery {
        max_depth: None, max_nodes: None, at: None, cache: None, scope: None,
    }).is_none());

    let mut c = connection();
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![ServerCapability::UiElements])));
    c.open_window_id(7, false);
    c.message(ControlMessage::StreamStarted { value: started(1, 7) });
    c.take_outputs();
    let req1 = c.request_elements(1, dm_protocol::ElementQuery {
        max_depth: Some(2), max_nodes: Some(10), at: None, cache: Some(true), scope: None,
    }).expect("request id");
    assert!(matches!(messages(&c.take_outputs()).as_slice(), [ControlMessage::RequestElements { stream_id: 1, request_id, .. }] if *request_id == req1));

    c.message(ControlMessage::ElementTree {
        request_id: req1,
        snapshot: dm_protocol::ElementSnapshot { generation: 9, nodes: Vec::new(), truncated: false },
    });
    assert!(matches!(c.take_outputs().as_slice(), [Output::ElementTree { request_id, snapshot }] if *request_id == req1 && snapshot.generation == 9));

    // A window-scope query reaches the wire with its scope.
    let req_scope = c.request_elements(1, dm_protocol::ElementQuery {
        max_depth: None, max_nodes: None, at: Some(dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 }), cache: Some(true),
        scope: Some(dm_protocol::ElementScope::Window),
    }).expect("request id");
    assert!(matches!(
        messages(&c.take_outputs()).as_slice(),
        [ControlMessage::RequestElements { query, request_id, .. }]
            if *request_id == req_scope && query.scope == Some(dm_protocol::ElementScope::Window)
    ));
    c.message(ControlMessage::ElementTree {
        request_id: req_scope,
        snapshot: dm_protocol::ElementSnapshot { generation: 10, nodes: Vec::new(), truncated: false },
    });
    c.take_outputs();

    let req2 = c.perform_element_action(1, 9, 0, dm_protocol::ElementAction::Press {}).expect("action id");
    assert!(matches!(messages(&c.take_outputs()).as_slice(), [ControlMessage::PerformElementAction { stream_id: 1, request_id, generation: 9, element_id: 0, .. }] if *request_id == req2));
    c.message(ControlMessage::ElementActionResult { request_id: req2, error: None });
    assert!(matches!(c.take_outputs().as_slice(), [Output::ElementActionResult { request_id, error: None }] if *request_id == req2));
}

#[test]
fn includes_own_apps_reopens_display_stream_when_toggled() {
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    c.open_window_id_with_options(0, false, None);
    let mut display_started = started(1, 0);
    display_started.window.display_id = Some(1);
    c.message(ControlMessage::StreamStarted { value: display_started });
    c.take_outputs();

    c.open_window_id_with_options(0, false, Some(true));
    let out = c.take_outputs();
    let requests = stream_requests(&out);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].includes_own_apps, Some(true));
}

/// A connection whose clock the test moves (nanoseconds).
fn connection_with_clock(clock: std::sync::Arc<std::sync::atomic::AtomicU64>) -> HostConnection {
    HostConnection::with_clock(
        "localhost",
        1,
        "X",
        identity(),
        ClientSettings::default(),
        Box::new(move || clock.load(std::sync::atomic::Ordering::Relaxed)),
    )
}

const SECOND: u64 = 1_000_000_000;

#[test]
fn a_server_that_says_nothing_for_too_long_is_taken_for_gone() {
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(5 * SECOND));
    let mut c = connection_with_clock(clock.clone());
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    // Nothing is heard for more than the limit: no ping is sent, the connection is closed.
    clock.store(5 * SECOND + SILENCE_LIMIT.as_nanos() as u64 + SECOND, std::sync::atomic::Ordering::Relaxed);
    c.timer_fired(Timer::Ping);
    let outputs = c.take_outputs();
    assert!(outputs.contains(&Output::Disconnect));
    assert!(messages(&outputs).is_empty(), "no ping into a dead connection");
    // The close that follows reconnects, as for any lost connection.
    c.closed(None);
    assert!(matches!(c.state(), State::Reconnecting { .. }));
}

#[test]
fn anything_the_server_says_keeps_the_connection_alive() {
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(5 * SECOND));
    let mut c = connection_with_clock(clock.clone());
    c.message(ack(Uuid::from_u128(1)));
    c.take_outputs();
    // 9 s of silence, then a pong, then another 9 s: never more than the limit since the last word.
    clock.store(14 * SECOND, std::sync::atomic::Ordering::Relaxed);
    c.message(ControlMessage::Pong { client_time: 5 * SECOND, server_time: 6 * SECOND });
    c.take_outputs();
    clock.store(23 * SECOND, std::sync::atomic::Ordering::Relaxed);
    c.timer_fired(Timer::Ping);
    let outputs = c.take_outputs();
    assert!(!outputs.contains(&Output::Disconnect));
    assert!(messages(&outputs).iter().any(|message| matches!(message, ControlMessage::Ping { .. })));
}

#[test]
fn a_stream_the_server_sends_nothing_of_shows_zero_frames_instead_of_its_last_rate() {
    // G-78: the client measures only when packets arrive; the server's statistics say every second what it sent.
    let mut c = connection();
    c.message(ack(Uuid::from_u128(1)));
    c.open_window_id(10, false);
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    c.video_stats(1, StreamStats { frames_per_second: 60.0, megabits_per_second: 5.0, latency_milliseconds: Some(10.0), pixel_width: 1280, pixel_height: 720 });
    let outputs = c.take_outputs();
    let key = opened(&outputs)[0].key;
    let summary = |outputs: &[Output]| {
        commands(outputs, key).iter().rev().find_map(|command| match command {
            WindowCommand::ShowOverlay(content) => content.lines().first().map(|line| line.text.clone()),
            _ => None,
        })
    };

    // Frames sent: the measurement stays.
    c.message(server_stats(1));
    assert_eq!(summary(&c.take_outputs()).as_deref(), Some("60 fps  10 ms"));
    // Nothing sent during the server's last second: no frames, no latency.
    let ControlMessage::ServerStats { mut value } = server_stats(1) else { unreachable!() };
    value.sent_frames = 0;
    c.message(ControlMessage::ServerStats { value: value.clone() });
    let outputs = c.take_outputs();
    assert_eq!(summary(&outputs).as_deref(), Some("0 fps  – ms"));
    // The server's lines and the idle values go in one change (P3-7).
    let shown = commands(&outputs, key).iter().filter(|command| matches!(command, WindowCommand::ShowOverlay(_))).count();
    assert_eq!(shown, 1);
    // Once idle it stays so until the next measurement.
    c.message(ControlMessage::ServerStats { value });
    assert_eq!(summary(&c.take_outputs()).as_deref(), Some("0 fps  – ms"));
    c.video_stats(1, StreamStats { frames_per_second: 30.0, megabits_per_second: 2.0, latency_milliseconds: Some(12.0), pixel_width: 1280, pixel_height: 720 });
    assert_eq!(summary(&c.take_outputs()).as_deref(), Some("30 fps  12 ms"));
}

#[test]
fn audio_stats_appear_in_detailed_overlay_and_clear_when_audio_ends() {
    let mut c = connection();
    c.apply_settings(ClientSettings { statistics_style: crate::settings::StatisticsStyle::Detailed, ..ClientSettings::default() });
    c.message(ack(Uuid::from_u128(1)));
    c.open_window_id(10, false);
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    c.video_stats(1, crate::overlay::StreamStats { frames_per_second: 60.0, megabits_per_second: 5.0, latency_milliseconds: Some(10.0), pixel_width: 1280, pixel_height: 720 });
    c.take_outputs();

    let stats = crate::overlay::AudioStats {
        codec: dm_protocol::AudioCodecKind::Opus,
        kilobits_per_second: 128.0,
        buffer_milliseconds: 20.0,
        output_milliseconds: 10.0,
        server_milliseconds: 5.0,
        network_milliseconds: Some(3.0),
        max_send_gap_milliseconds: 10.0,
        max_arrival_gap_milliseconds: 12.0,
        margin_milliseconds: 20.0,
        dropped_packets: 0,
        underruns: 0,
    };
    c.audio_stats(Some(stats));
    let outputs = c.take_outputs();
    assert!(outputs.iter().any(|out| matches!(
        out,
        Output::Window { command: WindowCommand::ShowOverlay(content), .. } if content.audio.is_some()
    )));

    // Compact mode hides the audio line; AudioEnded clears it.
    c.apply_settings(ClientSettings { statistics_style: crate::settings::StatisticsStyle::Compact, ..ClientSettings::default() });
    let compact = c.take_outputs();
    assert!(compact.iter().any(|out| matches!(
        out,
        Output::Window { command: WindowCommand::ShowOverlay(content), .. } if content.audio.is_none()
    )));
    c.apply_settings(ClientSettings { statistics_style: crate::settings::StatisticsStyle::Detailed, ..ClientSettings::default() });
    c.take_outputs();
    c.message(ControlMessage::AudioEnded { reason: "stopped".into() });
    let ended = c.take_outputs();
    assert!(ended.iter().any(|out| matches!(
        out,
        Output::Window { command: WindowCommand::ShowOverlay(content), .. } if content.audio.is_none()
    )));
}

#[test]
fn audio_off_clears_every_window_and_ignores_late_stats_until_enabled_again() {
    let mut c = connected();
    let detailed = ClientSettings { statistics_style: StatisticsStyle::Detailed, ..ClientSettings::default() };
    c.apply_settings(detailed.clone());
    for (stream_id, window_id) in [(1, 10), (2, 20)] {
        c.open_window_id(window_id, false);
        c.message(ControlMessage::StreamStarted { value: started(stream_id, window_id) });
        c.video_stats(stream_id, crate::overlay::StreamStats {
            frames_per_second: 60.0, megabits_per_second: 5.0, latency_milliseconds: Some(10.0), pixel_width: 1280, pixel_height: 720,
        });
    }
    c.take_outputs();
    let stats = crate::overlay::AudioStats {
        codec: dm_protocol::AudioCodecKind::Opus, kilobits_per_second: 128.0,
        buffer_milliseconds: 20.0, output_milliseconds: 10.0, server_milliseconds: 5.0,
        network_milliseconds: Some(3.0), max_send_gap_milliseconds: 10.0,
        max_arrival_gap_milliseconds: 12.0, margin_milliseconds: 20.0, dropped_packets: 0, underruns: 0,
    };
    let check_overlays = |outputs: &[Output], audio: Option<crate::overlay::Line>| {
        let overlays: Vec<_> = outputs.iter().filter_map(|out| match out {
            Output::Window { key, command: WindowCommand::ShowOverlay(content) } => Some((*key, content.audio.as_ref())),
            _ => None,
        }).collect();
        assert_eq!(overlays.len(), 2);
        assert_ne!(overlays[0].0, overlays[1].0, "each window is refreshed");
        assert!(overlays.iter().all(|(_, line)| *line == audio.as_ref()));
    };
    c.audio_stats(Some(stats));
    check_overlays(&c.take_outputs(), Some(crate::overlay::audio_line(&stats, None, Language::English)));

    // Normal OFF has no AudioEnded from the server. Both saved state and all visible lines must clear immediately.
    c.apply_settings(ClientSettings { audio_mode: AudioMode::Off, ..detailed.clone() });
    let off = c.take_outputs();
    assert!(messages(&off).contains(&&ControlMessage::SetAudio { mode: AudioMode::Off }));
    check_overlays(&off, None);
    assert!(c.audio_line.is_none() && c.last_audio_stats.is_none());

    // A snapshot queued before OFF must not seed a hidden value that reappears on a style or mode change.
    c.audio_stats(Some(crate::overlay::AudioStats { underruns: 99, ..stats }));
    assert!(c.take_outputs().is_empty());
    assert!(c.audio_line.is_none() && c.last_audio_stats.is_none());
    for style in [StatisticsStyle::Compact, StatisticsStyle::Detailed] {
        c.apply_settings(ClientSettings { audio_mode: AudioMode::Off, statistics_style: style, ..detailed.clone() });
        check_overlays(&c.take_outputs(), None);
    }
    c.apply_settings(detailed.clone());
    let enabled = c.take_outputs();
    assert!(messages(&enabled).contains(&&ControlMessage::SetAudio { mode: detailed.audio_mode }));
    check_overlays(&enabled, None);

    let fresh = crate::overlay::AudioStats { kilobits_per_second: 64.0, underruns: 1, ..stats };
    c.audio_stats(Some(fresh));
    let line = crate::overlay::audio_line(&fresh, None, Language::English);
    check_overlays(&c.take_outputs(), Some(line.clone()));
    c.apply_settings(ClientSettings { statistics_style: StatisticsStyle::Compact, ..detailed.clone() });
    check_overlays(&c.take_outputs(), None);
    c.apply_settings(detailed);
    check_overlays(&c.take_outputs(), Some(line));
}


#[test]
fn a_window_the_server_cannot_send_input_to_says_so_until_dismissed() {
    let mut c = connected();
    let blocked = StreamStarted {
        window: WindowInfo { is_input_blocked: Some(true), ..window_info(10, None) },
        ..started(1, 10)
    };
    c.message(ControlMessage::StreamStarted { value: blocked });
    c.message(ControlMessage::StreamStarted { value: started(2, 20) });
    let outputs = c.take_outputs();
    let [open, other] = opened(&outputs)[..] else { panic!("two windows") };
    let (key, other_key) = (open.key, other.key);
    assert_eq!(open.status, Some(WindowStatus::InputBlocked));
    assert_eq!(other.status, None);

    // The lock comes first; when it lifts, the message is back.
    let locked = RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    let unlocked = RemoteSessionState { is_screen_locked: false, ..locked.clone() };
    c.message(ControlMessage::SessionState { value: locked.clone() });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
    c.message(ControlMessage::SessionState { value: unlocked.clone() });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::InputBlocked), can_open_display: false }]);
    assert_eq!(commands(&outputs, other_key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);

    // Dismissed, it stays away; the lock still shows, and the other window has nothing to dismiss.
    c.status_action(key);
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
    c.status_action(other_key);
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::SessionState { value: unlocked.clone() });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
    c.message(ControlMessage::SessionState { value: locked });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
    // The Locked message's button opens the entire screen with the lock screen (M-20); there is no OK to dismiss it.
    c.status_action(key);
    assert!(has_open_stream(&c.take_outputs(), u32::MAX));
}

#[test]
fn closing_on_the_remote_side_a_window_the_server_cannot_send_input_to_closes_it() {
    // The close the server posts reaches an elevated window, unlike injected input (W-45; checked on windows-pc 2026-12-04,
    // which undid review R10), also after its message was dismissed.
    let mut c = connected();
    let blocked = StreamStarted {
        window: WindowInfo { is_input_blocked: Some(true), ..window_info(10, None) },
        ..started(1, 10)
    };
    c.message(ControlMessage::StreamStarted { value: blocked });
    let key = opened(&c.take_outputs())[0].key;
    c.status_action(key);
    c.take_outputs();
    c.window_event(key, WindowEvent::CloseRemote);
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::CloseWindow { stream_id: 1 }]);
    assert!(commands(&outputs, key).is_empty());
}

#[test]
fn a_secure_desktop_on_the_server_shows_over_every_window_until_it_goes() {
    let mut c = connected();
    let blocked = StreamStarted {
        window: WindowInfo { is_input_blocked: Some(true), ..window_info(10, None) },
        ..started(1, 10)
    };
    c.message(ControlMessage::StreamStarted { value: blocked });
    c.message(ControlMessage::StreamStarted { value: started(2, 20) });
    let outputs = c.take_outputs();
    let [open, other] = opened(&outputs)[..] else { panic!("two windows") };
    let (key, other_key) = (open.key, other.key);

    // Every window shows it, ahead of the message that the server cannot send one window input.
    let plain = RemoteSessionState { is_screen_locked: false, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    let secure = RemoteSessionState { is_secure_desktop_active: Some(true), ..plain.clone() };
    c.message(ControlMessage::SessionState { value: secure.clone() });
    let outputs = c.take_outputs();
    let shown = WindowCommand::ShowStatus { status: Some(WindowStatus::SecureDesktopAtServer), can_open_display: false };
    assert_eq!(commands(&outputs, key), [&shown]);
    assert_eq!(commands(&outputs, other_key), [&shown]);

    // It cannot be dismissed; a lock comes first.
    c.status_action(other_key);
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, ..secure } });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);

    // When it goes, the window the server cannot send input to says so again and the other shows nothing.
    c.message(ControlMessage::SessionState { value: plain });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::InputBlocked), can_open_display: false }]);
    assert_eq!(commands(&outputs, other_key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
}

#[test]
fn administrator_windows_and_prompts_ask_for_the_users_consent_which_ends_with_the_connection() {
    let mut c = connected();
    let blocked = |stream_id, window_id| StreamStarted {
        window: WindowInfo { is_input_blocked: Some(true), ..window_info(window_id, None) },
        ..started(stream_id, window_id)
    };
    let plain = RemoteSessionState { is_screen_locked: false, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    let allowed = RemoteSessionState { is_elevated_input_allowed: Some(true), ..plain.clone() };
    let prompt = RemoteSessionState { is_secure_desktop_active: Some(true), ..allowed.clone() };
    let shown = |status, can_open_display| WindowCommand::ShowStatus { status, can_open_display };
    c.message(ControlMessage::StreamStarted { value: blocked(1, 10) });
    c.message(ControlMessage::StreamStarted { value: started(2, 20) });
    let mut display_started = started(3, u32::MAX);
    display_started.window.display_id = Some(1);
    c.message(ControlMessage::StreamStarted { value: display_started });
    let outputs = c.take_outputs();
    let [window, other, display] = opened(&outputs)[..] else { panic!("three windows") };
    let (key, other_key, display_key) = (window.key, other.key, display.key);

    // The PC does not allow it: nothing to agree to, and nothing is sent.
    assert_eq!(c.controls_elevated_windows(), None);
    c.window_event(key, WindowEvent::ElevatedConsent);
    assert!(c.take_outputs().is_empty());

    c.message(ControlMessage::SessionState { value: allowed.clone() });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&shown(Some(WindowStatus::ElevatedWindowConsent), false)]);
    assert_eq!(commands(&outputs, other_key), [&shown(None, false)]);
    assert_eq!(c.controls_elevated_windows(), Some(false));

    // A prompt asks over every window, the entire screen too, and has no Not Now.
    c.message(ControlMessage::SessionState { value: prompt.clone() });
    let outputs = c.take_outputs();
    for key in [key, other_key, display_key] {
        assert_eq!(commands(&outputs, key), [&shown(Some(WindowStatus::ElevatedPromptConsent), false)]);
    }
    c.status_action(other_key);
    assert!(c.take_outputs().is_empty());

    // Allow: told to the server once; the windows offer the entire screen, which shows the prompt.
    c.window_event(other_key, WindowEvent::ElevatedConsent);
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::SetElevatedInput { is_enabled: true }]);
    assert_eq!(commands(&outputs, key), [&shown(Some(WindowStatus::ElevatedPromptOnDisplay), true)]);
    assert_eq!(commands(&outputs, display_key), [&shown(None, false)]);
    c.window_event(other_key, WindowEvent::ElevatedConsent);
    assert!(c.take_outputs().is_empty());
    c.status_action(key);
    assert_eq!(commands(&c.take_outputs(), display_key), [&WindowCommand::Present]);

    // Answered: the administrator window takes input.
    c.message(ControlMessage::SessionState { value: allowed.clone() });
    assert_eq!(commands(&c.take_outputs(), key), [&shown(None, false)]);
    assert_eq!(c.controls_elevated_windows(), Some(true));

    // Taken back in the server's menu, it asks again; Not Now keeps the message away from that window only.
    c.set_elevated_input(false);
    let outputs = c.take_outputs();
    assert_eq!(messages(&outputs), [&ControlMessage::SetElevatedInput { is_enabled: false }]);
    assert_eq!(commands(&outputs, key), [&shown(Some(WindowStatus::ElevatedWindowConsent), false)]);
    c.status_action(key);
    assert_eq!(commands(&c.take_outputs(), key), [&shown(None, false)]);
    c.message(ControlMessage::StreamStarted { value: blocked(4, 40) });
    assert_eq!(opened(&c.take_outputs())[0].status, Some(WindowStatus::ElevatedWindowConsent));

    // Turned off at the PC and on again, and a new connection: agreed to anew each time.
    c.set_elevated_input(true);
    c.message(ControlMessage::SessionState { value: plain });
    assert_eq!(c.controls_elevated_windows(), None);
    c.message(ControlMessage::SessionState { value: allowed.clone() });
    assert_eq!(c.controls_elevated_windows(), Some(false));
    c.set_elevated_input(true);
    c.message(ack(Uuid::from_u128(1)));
    // What the last connection's server allowed does not count for this one until it says so.
    assert_eq!(c.controls_elevated_windows(), None);
    c.take_outputs();
    c.set_elevated_input(true);
    assert!(c.take_outputs().is_empty());
    c.message(ControlMessage::StreamStarted { value: blocked(5, 10) });
    c.take_outputs();
    c.message(ControlMessage::SessionState { value: allowed });
    assert_eq!(c.controls_elevated_windows(), Some(false));
    // Not Now was for that connection too.
    assert_eq!(commands(&c.take_outputs(), key), [&shown(Some(WindowStatus::ElevatedWindowConsent), false)]);
}

#[test]
fn a_system_dialog_shows_over_windows_but_not_entire_screens_and_its_button_opens_the_screen() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let mut display_started = started(2, u32::MAX);
    display_started.window.display_id = Some(1);
    c.message(ControlMessage::StreamStarted { value: display_started });
    let outputs = c.take_outputs();
    let [window, display] = opened(&outputs)[..] else { panic!("two windows") };
    let (key, display_key) = (window.key, display.key);

    let plain = RemoteSessionState { is_screen_locked: false, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    let dialog = dm_protocol::RemoteSystemDialog { bundle_id: "com.apple.SecurityAgent".into(), app_name: "SecurityAgent".into(), display_window_id: u32::MAX };
    let with_dialog = RemoteSessionState { system_dialog: Some(dialog), ..plain.clone() };
    c.message(ControlMessage::SessionState { value: with_dialog.clone() });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::SystemDialog), can_open_display: true }]);
    assert_eq!(commands(&outputs, display_key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);

    // The button brings the open entire screen forward; it does not open a second one.
    c.status_action(key);
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, display_key), [&WindowCommand::Present]);
    assert!(!has_open_stream(&outputs, u32::MAX));
    // The entire screen has no button.
    c.status_action(display_key);
    assert!(c.take_outputs().is_empty());

    // Closed, the entire screen is opened again.
    c.window_closed(display_key);
    let _ = c.take_outputs();
    c.status_action(key);
    assert!(has_open_stream(&c.take_outputs(), u32::MAX));

    // A lock comes first, and the status goes with the dialog.
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: true, ..with_dialog } });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
    c.message(ControlMessage::SessionState { value: plain });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
}

#[test]
fn a_lock_shows_over_windows_with_a_button_that_opens_the_main_display() {
    let mut c = connected();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    let outputs = c.take_outputs();
    let key = opened(&outputs)[0].key;

    // M-20: while the locked session is on the console the Locked message offers the main display.
    let locked = RemoteSessionState { is_screen_locked: true, is_on_console: true, is_secure_input_active: None, is_secure_desktop_active: None, system_dialog: None, is_elevated_input_allowed: None };
    c.message(ControlMessage::SessionState { value: locked.clone() });
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: true }]);
    assert_eq!(c.status_display_window(), Some(u32::MAX));
    c.status_action(key);
    let outputs = c.take_outputs();
    assert!(has_open_stream(&outputs, u32::MAX));

    // The entire screen it opened shows the lock screen with no message over it, and has no button.
    let mut display_started = started(2, u32::MAX);
    display_started.window.display_id = Some(1);
    c.message(ControlMessage::StreamStarted { value: display_started });
    let outputs = c.take_outputs();
    let display = opened(&outputs)[0];
    assert_eq!((display.status, display.can_open_display), (None, false));
    let display_key = display.key;
    c.status_action(display_key);
    assert!(c.take_outputs().is_empty());

    // Pressed again, the open entire screen comes forward.
    c.status_action(key);
    assert_eq!(commands(&c.take_outputs(), display_key), [&WindowCommand::Present]);

    // Another user's session in front: no button, and the lock shows over the entire screen too.
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_on_console: false, ..locked.clone() } });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: false }]);
    assert_eq!(commands(&outputs, display_key), [&WindowCommand::ShowStatus { status: Some(WindowStatus::Locked), can_open_display: false }]);
    assert_eq!(c.status_display_window(), None);

    // Unlocked: the entire screen stays open (closing it is the user's choice).
    c.message(ControlMessage::SessionState { value: RemoteSessionState { is_screen_locked: false, ..locked } });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, key), [&WindowCommand::ShowStatus { status: None, can_open_display: false }]);
    assert!(!commands(&outputs, display_key).contains(&&WindowCommand::Close));
}

fn widget(window_id: u32, key: &str) -> dm_protocol::WidgetInfo {
    dm_protocol::WidgetInfo {
        window_id,
        key: key.into(),
        title: "Calendar".into(),
        app_name: "Calendar".into(),
        bundle_id: "com.apple.iCal".into(),
        size: Size { width: 164.0, height: 164.0 },
    }
}

fn widget_connection(clock: std::sync::Arc<std::sync::atomic::AtomicU64>) -> HostConnection {
    let mut c = HostConnection::with_clock("localhost", 1, "X", identity(), ClientSettings::default(),
        Box::new(move || clock.load(std::sync::atomic::Ordering::SeqCst)));
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![ServerCapability::Widgets])));
    c.take_outputs();
    c
}

fn widget_requests(outputs: &[Output]) -> Vec<ControlMessage> {
    messages(outputs).into_iter()
        .filter(|message| matches!(message, ControlMessage::ListWidgets {} | ControlMessage::RequestWidgetPictures { .. }))
        .cloned()
        .collect()
}

fn picture_request(generation: u32, window_ids: Vec<u32>) -> ControlMessage {
    ControlMessage::RequestWidgetPictures { value: dm_protocol::WidgetPictureRequest { generation, window_ids, scale: 1.5 } }
}

#[test]
fn widgets_are_offered_only_by_a_server_that_names_them() {
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    assert!(widget_connection(clock).supports_widgets());
    // A server that names no capabilities has every older feature, but not the widgets.
    assert!(!connected().supports_widgets());
    let mut windows = connection();
    windows.message(ack_for(Uuid::from_u128(1), ServerPlatform::Windows, Some(vec![])));
    assert!(!windows.supports_widgets());
}

#[test]
fn shown_widgets_are_listed_then_pictured_every_two_seconds_apart_from_the_thumbnails() {
    use std::sync::atomic::Ordering;
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1_000_000_000));
    let mut c = widget_connection(clock.clone());
    c.set_widget_keys(vec!["b".into(), "a".into()]);
    let token = c.show_widgets(crate::widget_refresh::Mode::Overlay);
    let outputs = c.take_outputs();
    assert_eq!(widget_requests(&outputs), [ControlMessage::ListWidgets {}]);
    assert!(outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::WidgetRefresh, .. })));

    c.message(ControlMessage::WidgetList {
        value: dm_protocol::WidgetList { generation: 1, widgets: vec![widget(5, "a"), widget(6, "b"), widget(7, "c")] },
    });
    // The chosen ones, in the chosen order.
    assert_eq!(widget_requests(&c.take_outputs()), [picture_request(1, vec![6, 5])]);
    assert_eq!(c.chosen_widgets().iter().map(|w| w.window_id).collect::<Vec<_>>(), [6, 5]);

    c.message(ControlMessage::WidgetPictures {
        value: dm_protocol::WidgetPictures {
            generation: 1,
            pictures: vec![
                dm_protocol::WidgetPicture { window_id: 6, jpeg: Some(vec![1, 2]) },
                dm_protocol::WidgetPicture { window_id: 5, jpeg: Some(vec![3]) },
            ],
        },
    });
    assert!(widget_requests(&c.take_outputs()).is_empty());
    assert_eq!(c.widget_picture(6), Some((&[1u8, 2][..], 1)));
    assert_eq!(c.widget_picture(5), Some((&[3u8][..], 2)));

    // A window list does not touch the widget pictures.
    c.message(ControlMessage::WindowList { value: vec![window_info(1, None)] });
    assert!(c.widget_picture(6).is_some());

    clock.store(2_000_000_000, Ordering::SeqCst);
    c.timer_fired(Timer::WidgetRefresh);
    let outputs = c.take_outputs();
    assert!(widget_requests(&outputs).is_empty());
    assert!(outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::WidgetRefresh, .. })));
    clock.store(3_100_000_000, Ordering::SeqCst);
    c.timer_fired(Timer::WidgetRefresh);
    assert_eq!(widget_requests(&c.take_outputs()), [picture_request(1, vec![6, 5])]);

    // A missing picture lists again; the picture of the other one is kept.
    c.message(ControlMessage::WidgetPictures {
        value: dm_protocol::WidgetPictures {
            generation: 1,
            pictures: vec![
                dm_protocol::WidgetPicture { window_id: 6, jpeg: None },
                dm_protocol::WidgetPicture { window_id: 5, jpeg: Some(vec![4]) },
            ],
        },
    });
    assert_eq!(widget_requests(&c.take_outputs()), [ControlMessage::ListWidgets {}]);
    assert_eq!(c.widget_picture(5), Some((&[4u8][..], 3)));
    assert_eq!(c.widget_picture(6), Some((&[1u8, 2][..], 1)));

    // A widget that left the list loses its picture.
    c.message(ControlMessage::WidgetList { value: dm_protocol::WidgetList { generation: 2, widgets: vec![widget(5, "a")] } });
    assert_eq!(widget_requests(&c.take_outputs()), [picture_request(2, vec![5])]);
    assert!(c.widget_picture(6).is_none());

    c.hide_widgets(token);
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::CancelTimer(Timer::WidgetRefresh))));
    clock.store(9_000_000_000, Ordering::SeqCst);
    c.timer_fired(Timer::WidgetRefresh);
    assert!(widget_requests(&c.take_outputs()).is_empty());
}

#[test]
fn the_picker_pictures_every_widget_and_a_lost_connection_stops_the_refresh_until_it_is_back() {
    use std::sync::atomic::Ordering;
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut c = widget_connection(clock.clone());
    c.show_widgets(crate::widget_refresh::Mode::Picker);
    c.message(ControlMessage::WidgetList {
        value: dm_protocol::WidgetList { generation: 1, widgets: vec![widget(5, "a"), widget(6, "b")] },
    });
    assert_eq!(widget_requests(&c.take_outputs()), [ControlMessage::ListWidgets {}, picture_request(1, vec![5, 6])]);
    // Choosing in the picker does not narrow what it shows.
    c.set_widget_keys(vec!["b".into()]);
    assert!(widget_requests(&c.take_outputs()).is_empty());

    c.message(ControlMessage::WidgetPictures {
        value: dm_protocol::WidgetPictures {
            generation: 1,
            pictures: vec![dm_protocol::WidgetPicture { window_id: 5, jpeg: Some(vec![1]) }],
        },
    });
    assert!(c.widget_picture(5).is_some());

    c.closed(Some("lost".into()));
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::CancelTimer(Timer::WidgetRefresh))));
    // The next connection numbers its lists from 1 again: nothing of the old one is kept.
    assert!(c.widget_list().is_none());
    assert!(c.widget_picture(5).is_none());
    clock.store(30_000_000_000, Ordering::SeqCst);
    c.timer_fired(Timer::WidgetRefresh);
    assert!(widget_requests(&c.take_outputs()).is_empty());

    // Back with the picker still up: listed again and refreshed.
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![ServerCapability::Widgets])));
    let outputs = c.take_outputs();
    assert_eq!(widget_requests(&outputs), [ControlMessage::ListWidgets {}]);
    assert!(outputs.iter().any(|o| matches!(o, Output::SetTimer { timer: Timer::WidgetRefresh, .. })));
}

#[test]
fn a_view_that_leaves_after_another_came_does_not_stop_the_newer_one() {
    use std::sync::atomic::Ordering;
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut c = widget_connection(clock.clone());
    c.set_widget_keys(vec!["a".into()]);
    let picker = c.show_widgets(crate::widget_refresh::Mode::Picker);
    c.message(ControlMessage::WidgetList { value: dm_protocol::WidgetList { generation: 1, widgets: vec![widget(5, "a")] } });
    c.message(ControlMessage::WidgetPictures {
        value: dm_protocol::WidgetPictures { generation: 1, pictures: vec![dm_protocol::WidgetPicture { window_id: 5, jpeg: Some(vec![1]) }] },
    });
    let overlay = c.show_widgets(crate::widget_refresh::Mode::Overlay);
    assert_ne!(picker, overlay);
    c.take_outputs();
    // The picker's sheet goes after the overlay came.
    c.hide_widgets(picker);
    assert!(!c.take_outputs().iter().any(|o| matches!(o, Output::CancelTimer(Timer::WidgetRefresh))));
    c.message(ControlMessage::WidgetList { value: dm_protocol::WidgetList { generation: 2, widgets: vec![widget(5, "a")] } });
    assert_eq!(widget_requests(&c.take_outputs()), [picture_request(2, vec![5])]);
    c.message(ControlMessage::WidgetPictures {
        value: dm_protocol::WidgetPictures { generation: 2, pictures: vec![dm_protocol::WidgetPicture { window_id: 5, jpeg: Some(vec![2]) }] },
    });
    clock.store(2_500_000_000, Ordering::SeqCst);
    c.timer_fired(Timer::WidgetRefresh);
    assert_eq!(widget_requests(&c.take_outputs()), [picture_request(2, vec![5])]);
    c.hide_widgets(overlay);
    assert!(c.take_outputs().iter().any(|o| matches!(o, Output::CancelTimer(Timer::WidgetRefresh))));
}

#[test]
fn widgets_are_not_asked_for_before_the_connection_is_up() {
    let mut c = HostConnection::with_clock("localhost", 1, "X", identity(), ClientSettings::default(), Box::new(|| 0));
    c.take_outputs();
    c.show_widgets(crate::widget_refresh::Mode::Overlay);
    assert!(widget_requests(&c.take_outputs()).is_empty());
    c.message(ack_for(Uuid::from_u128(1), ServerPlatform::MacOs, Some(vec![ServerCapability::Widgets])));
    assert_eq!(widget_requests(&c.take_outputs()), [ControlMessage::ListWidgets {}]);
}

// MARK: Headless Mode (G-118)

fn ack_with_controls(instance: Uuid) -> ControlMessage {
    let ControlMessage::HelloAck { mut value } = ack(instance) else { unreachable!() };
    value.supports_controls_only = Some(true);
    ControlMessage::HelloAck { value }
}

fn screen(window_id: u32, x: f64, width: f64) -> WindowInfo {
    WindowInfo { display_id: Some(window_id), frame: Rect::new(x, 0.0, width, 500.0), ..window_info(window_id, None) }
}

/// The windows whose stream was asked for.
fn streams_asked_for(outputs: &[Output]) -> Vec<u32> {
    messages(outputs)
        .into_iter()
        .filter_map(|message| if let ControlMessage::OpenStream { value } = message { Some(value.window_id) } else { None })
        .collect()
}

#[test]
fn the_controls_follow_what_another_client_shows() {
    let mut c = connection();
    c.apply_settings(ClientSettings { audio_mode: AudioMode::EntireMac, ..ClientSettings::default() });
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.take_outputs();
    c.start_controls_only(None);
    let outputs = c.take_outputs();
    let sent = messages(&outputs);
    assert!(sent.contains(&&ControlMessage::SetControlsOnly { is_enabled: true }));
    assert!(sent.contains(&&ControlMessage::SetAudio { mode: AudioMode::Off }));
    c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0), screen(2, 1000.0, 500.0), window_info(10, None)] });
    assert!(streams_asked_for(&c.take_outputs()).is_empty(), "the server has not told the target yet");
    c.message(ControlMessage::ControlTarget { window: None });
    assert_eq!(streams_asked_for(&c.take_outputs()), [1]);
    c.message(ControlMessage::StreamStarted { value: StreamStarted { window: screen(1, 0.0, 1000.0), ..started(4, 1) } });
    assert_eq!(c.controlled_window(), Some(1));
    assert_eq!(c.displays_beside(1), [Rect::new(1.0, 0.0, 0.5, 1.0)]);
    assert!(c.displays_beside(10).is_empty());
    c.take_outputs();

    // Another client shows a window: the input goes there, and the screen's stream ends.
    c.message(ControlMessage::ControlTarget { window: Some(window_info(10, None)) });
    assert_eq!(streams_asked_for(&c.take_outputs()), [10]);
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    let outputs = c.take_outputs();
    assert!(messages(&outputs).contains(&&ControlMessage::CloseStream { stream_id: 4 }));
    assert_eq!(c.controlled_window(), Some(10));

    // A native tab took the window's place: it is the same stream, whatever its ID is called now.
    c.message(ControlMessage::WindowChanged { value: WindowChanged { stream_id: 5, window: window_info(12, None), is_minimized: false, video_canvas_size: None } });
    c.message(ControlMessage::ControlTarget { window: Some(window_info(12, None)) });
    assert!(streams_asked_for(&c.take_outputs()).is_empty());

    // The new window is the other client's to open.
    c.message(ControlMessage::WindowOpenedByInput { window: window_info(11, None) });
    let outputs = c.take_outputs();
    assert!(streams_asked_for(&outputs).is_empty());
    assert!(!outputs.iter().any(|output| matches!(output, Output::WindowOpenedByInput { .. })));
    let position = NormalizedPoint { x: 0.5, y: 0.25 };
    c.message(ControlMessage::RemotePointer { stream_id: 5, position: Some(position) });
    let key = c.window_of_stream(5).unwrap();
    assert_eq!(commands(&c.take_outputs(), key), [&WindowCommand::SetRemotePointer(Some(position))]);

    c.end_controls_only();
    let outputs = c.take_outputs();
    let sent = messages(&outputs);
    assert!(sent.contains(&&ControlMessage::CloseStream { stream_id: 5 }));
    assert!(sent.contains(&&ControlMessage::SetControlsOnly { is_enabled: false }));
    assert!(sent.contains(&&ControlMessage::SetAudio { mode: AudioMode::EntireMac }));
    assert!(!c.is_controls_only() && c.controlled_window().is_none());
}

#[test]
fn the_controls_come_back_after_a_reconnect_before_their_streams() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.start_controls_only(None);
    c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0), window_info(10, None)] });
    c.choose_controlled(Choice::Window(10));
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    assert_eq!(c.controlled_choice(), Some(10));
    c.closed(None);
    c.take_outputs();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    let outputs = c.take_outputs();
    let sent = messages(&outputs);
    let mode = sent.iter().position(|message| matches!(message, ControlMessage::SetControlsOnly { is_enabled: true })).unwrap();
    let stream = sent.iter().position(|message| matches!(message, ControlMessage::OpenStream { .. })).unwrap();
    assert!(mode < stream);
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    c.message(ControlMessage::ControlTarget { window: None });
    c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0), window_info(10, None)] });
    assert_eq!(c.controlled_window(), Some(10));
    assert!(streams_asked_for(&c.take_outputs()).is_empty());
    // It closed there: automatic again.
    c.message(ControlMessage::StreamEnded { stream_id: 1, reason: "closed".into() });
    assert_eq!(streams_asked_for(&c.take_outputs()), [1]);
    assert_eq!(c.controlled_choice(), None);
}

/// The review 5e8901e..59d5f2d: an error names the window it is about, and a child is worked through its window.
#[test]
fn the_controls_keep_what_was_asked_for_apart() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.start_controls_only(None);
    c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0), window_info(10, None), window_info(30, None)] });
    c.message(ControlMessage::ControlTarget { window: Some(window_info(30, None)) });
    // Asked for by name while the mode is on: the controls go there, and no window opens beside them.
    c.open_window_id(10, false);
    assert_eq!(c.controlled_choice(), Some(10));
    assert_eq!(streams_asked_for(&c.take_outputs()), [30, 10]);

    // The target of before could not be opened; the chosen window is still on its way.
    c.message(ControlMessage::Error { message: "gone".into(), window_id: Some(30) });
    assert_eq!(c.controlled_choice(), Some(10));
    // An error that names no window is about something else.
    c.message(ControlMessage::Error { message: "other".into(), window_id: None });
    assert_eq!(c.controlled_choice(), Some(10));
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    c.message(ControlMessage::StreamStarted { value: dialog(6, 20, 5) });
    c.choose_controlled(Choice::Automatic);
    c.choose_controlled(Choice::Window(20));
    assert_eq!((c.controlled_choice(), c.controlled_window()), (Some(10), Some(10)));
}

/// Codex R2 of the same review: what is on its way when the mode ends does not come up, unless the user asks for it.
#[test]
fn a_window_on_its_way_when_the_controls_end_does_not_come_up() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    let start = |c: &mut HostConnection| {
        c.start_controls_only(None);
        c.message(ControlMessage::ControlTarget { window: None });
        c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0)] });
        assert_eq!(streams_asked_for(&c.take_outputs()), [1]);
        c.end_controls_only();
        c.take_outputs();
    };
    start(&mut c);
    c.message(ControlMessage::StreamStarted { value: StreamStarted { window: screen(1, 0.0, 1000.0), ..started(7, 1) } });
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 7 }]);
    assert!(c.window_of_stream(7).is_none());

    start(&mut c);
    c.open_window_id(1, false);
    assert!(streams_asked_for(&c.take_outputs()).is_empty());
    c.message(ControlMessage::StreamStarted { value: StreamStarted { window: screen(1, 0.0, 1000.0), ..started(8, 1) } });
    assert!(c.window_of_stream(8).is_some());
}

#[test]
fn the_end_of_the_controls_closes_a_window_that_waits_for_its_stream() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.start_controls_only(None);
    c.message(ControlMessage::ControlTarget { window: Some(window_info(10, None)) });
    c.message(ControlMessage::WindowList { value: vec![window_info(10, None)] });
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    let key = c.window_of_stream(5).unwrap();
    c.closed(None);
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.take_outputs();
    c.end_controls_only();
    assert!(commands(&c.take_outputs(), key).contains(&&WindowCommand::Close));
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::CloseStream { stream_id: 1 }));
}

/// The review 59d5f2d..1230eaa: the controls worked window 10, the connection came back, and its stream has not.
fn controls_waiting_for_window_10() -> (HostConnection, WindowKey) {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    start_controls_on_10(&mut c);
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    let key = c.window_of_stream(5).unwrap();
    c.closed(None);
    c.message(ack_with_controls(Uuid::from_u128(1)));
    assert_eq!(streams_asked_for(&c.take_outputs()).last(), Some(&10));
    (c, key)
}

fn start_controls_on_10(c: &mut HostConnection) {
    c.start_controls_only(None);
    c.message(ControlMessage::ControlTarget { window: Some(window_info(10, None)) });
    c.message(ControlMessage::WindowList { value: vec![window_info(10, None)] });
}

/// The review 1230eaa..ba6c972 (codex R1, antigravity R2; the Swift client had it): the mode starts while the user's own
/// window waits for its stream.
#[test]
fn the_controls_started_while_a_window_waits_know_it() {
    for comes_back in [true, false] {
        let mut c = connection();
        c.message(ack_with_controls(Uuid::from_u128(1)));
        c.open_window_id(10, false);
        c.message(ControlMessage::StreamStarted { value: started(1, 10) });
        let key = c.window_of_stream(1).unwrap();
        c.closed(None);
        c.message(ack_with_controls(Uuid::from_u128(1)));
        c.start_controls_only(None);
        c.take_outputs();
        c.choose_controlled(Choice::Window(10));
        let outputs = c.take_outputs();
        assert_eq!(c.controlled_window(), Some(10));
        assert!(commands(&outputs, key).contains(&&WindowCommand::Present) && streams_asked_for(&outputs).is_empty());
        if comes_back {
            c.message(ControlMessage::StreamStarted { value: started(1, 10) });
        } else {
            c.message(ControlMessage::Error { message: "gone".into(), window_id: Some(10) });
            assert_eq!(c.controlled_window(), None);
        }
        c.choose_controlled(Choice::Window(11));
        c.message(ControlMessage::StreamStarted { value: started(2, 11) });
        assert_eq!(c.controlled_window(), Some(11));
        c.choose_controlled(Choice::Window(10));
        if !comes_back {
            c.message(ControlMessage::StreamStarted { value: started(3, 10) });
        }
        assert_eq!(c.controlled_window(), Some(10));
        // The user's own window stays after the mode; one opened for it goes.
        c.end_controls_only();
        assert_eq!(c.open_window_ids().contains(&10), comes_back);
    }
}

/// Codex R1: a stream that was given up serves the controls that want the window again.
#[test]
fn the_controls_started_again_take_the_stream_that_was_on_its_way() {
    let (mut c, _) = controls_waiting_for_window_10();
    c.end_controls_only();
    c.take_outputs();
    start_controls_on_10(&mut c);
    assert!(streams_asked_for(&c.take_outputs()).is_empty(), "one request is on its way");
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert_eq!(c.controlled_window(), Some(10));
    assert!(c.window_of_stream(1).is_some());
    c.end_controls_only();
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::CloseStream { stream_id: 1 }));

    // Or the mode ends once more before it comes: nobody wants it again.
    let (mut c, _) = controls_waiting_for_window_10();
    c.end_controls_only();
    start_controls_on_10(&mut c);
    c.end_controls_only();
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(1, 10) });
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 1 }]);
}

/// Codex R3: an error that names no window is not about the one on its way, when the server names windows.
#[test]
fn an_error_about_something_else_leaves_what_was_asked_for() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    start_controls_on_10(&mut c);
    assert_eq!(streams_asked_for(&c.take_outputs()), [10]);
    c.message(ControlMessage::Error { message: "other".into(), window_id: None });
    c.end_controls_only();
    c.open_window_id(10, false);
    assert!(streams_asked_for(&c.take_outputs()).is_empty());
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    assert!(c.window_of_stream(5).is_some(), "it is the user's");

    // A server that does not name it: the window can be asked for again.
    let mut c = connected();
    c.open_window_id(10, false);
    c.message(ControlMessage::Error { message: "other".into(), window_id: None });
    c.open_window_id(10, false);
    assert_eq!(streams_asked_for(&c.take_outputs()), [10, 10]);
}

/// Codex R4: the server started the window's dialog before it heard that the window is closed.
#[test]
fn a_dialog_that_comes_after_its_window_was_closed_is_closed() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    start_controls_on_10(&mut c);
    c.end_controls_only();
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    c.message(ControlMessage::StreamStarted { value: dialog(6, 20, 5) });
    c.message(ControlMessage::StreamStarted { value: dialog(7, 21, 6) });
    let outputs = c.take_outputs();
    assert!(opened(&outputs).is_empty());
    assert_eq!(messages(&outputs), [5, 6, 7].map(|stream_id| ControlMessage::CloseStream { stream_id }).iter().collect::<Vec<_>>());

    // The same for a window the user closed.
    c.message(ControlMessage::StreamStarted { value: started(8, 10) });
    let key = c.window_of_stream(8).unwrap();
    c.window_event(key, WindowEvent::Closed);
    c.take_outputs();
    c.message(ControlMessage::StreamStarted { value: dialog(9, 20, 8) });
    assert_eq!(messages(&c.take_outputs()), [&ControlMessage::CloseStream { stream_id: 9 }]);

    // The next connection numbers its streams anew, also after a window closed while there was none.
    c.message(ControlMessage::StreamStarted { value: started(10, 10) });
    c.message(ControlMessage::StreamStarted { value: started(11, 12) });
    let key = c.window_of_stream(11).unwrap();
    c.closed(None);
    c.window_event(key, WindowEvent::Closed);
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.message(ControlMessage::StreamStarted { value: started(11, 10) });
    c.message(ControlMessage::StreamStarted { value: dialog(12, 20, 11) });
    assert!(c.window_of_stream(12).is_some());
}

/// Codex R5: the window's wait is over, and its stream comes after the mode ended.
#[test]
fn a_stream_later_than_the_wait_does_not_come_up_after_the_controls() {
    for ends_first in [true, false] {
        for asks_again in [true, false] {
            let (mut c, _) = controls_waiting_for_window_10();
            if ends_first {
                c.end_controls_only();
                c.timer_fired(Timer::Reattach);
            } else {
                c.timer_fired(Timer::Reattach);
                c.end_controls_only();
            }
            c.take_outputs();
            if asks_again {
                c.open_window_id(10, false);
                assert!(streams_asked_for(&c.take_outputs()).is_empty());
            }
            c.message(ControlMessage::StreamStarted { value: started(1, 10) });
            assert_eq!(c.window_of_stream(1).is_some(), asks_again, "ends first: {ends_first}");
        }
    }
}

/// Antigravity R2: the server says that a window does not come back after the reconnect.
#[test]
fn a_window_the_server_cannot_open_again_closes_at_once() {
    let mut c = connection();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.message(ControlMessage::StreamStarted { value: started(5, 10) });
    c.message(ControlMessage::StreamStarted { value: started(6, 11) });
    let (first, second) = (c.window_of_stream(5).unwrap(), c.window_of_stream(6).unwrap());
    c.closed(None);
    c.message(ack_with_controls(Uuid::from_u128(1)));
    c.take_outputs();
    // Asked for by the user while it waits: the same window, and no second request.
    c.open_window_id(11, false);
    let outputs = c.take_outputs();
    assert!(streams_asked_for(&outputs).is_empty());
    assert_eq!(commands(&outputs, second), [&WindowCommand::Present]);
    c.message(ControlMessage::Error { message: "gone".into(), window_id: Some(10) });
    let outputs = c.take_outputs();
    assert_eq!(commands(&outputs, first), [&WindowCommand::Close]);
    assert!(commands(&outputs, second).is_empty());
    c.open_window_id(10, false);
    assert_eq!(streams_asked_for(&c.take_outputs()), [10]);

    // The other one is closed here while it waits: the next connection does not ask for it either.
    c.window_event(second, WindowEvent::Closed);
    c.closed(None);
    c.take_outputs();
    c.message(ack_with_controls(Uuid::from_u128(1)));
    assert!(streams_asked_for(&c.take_outputs()).is_empty());
}

/// Antigravity R3: the list has the window a native tab brought up, and knows that it is open here.
#[test]
fn a_native_tab_takes_the_place_of_its_window_in_the_list() {
    let mut c = connected();
    c.message(ControlMessage::WindowList { value: vec![WindowInfo { is_frontmost: Some(true), ..window_info(7, None) }, window_info(20, None)] });
    c.message(ControlMessage::Thumbnail { window_id: 7, jpeg: vec![7] });
    c.message(ControlMessage::StreamStarted { value: started(5, 7) });
    let key = c.window_of_stream(5).unwrap();
    c.take_outputs();
    c.message(ControlMessage::WindowChanged { value: WindowChanged { stream_id: 5, window: window_info(12, None), is_minimized: false, video_canvas_size: None } });
    let outputs = c.take_outputs();
    let listed: Vec<(u32, Option<bool>)> = c.windows().iter().map(|window| (window.window_id, window.is_frontmost)).collect();
    assert_eq!(listed, [(12, Some(true)), (20, None)]);
    let asked: Vec<u32> = messages(&outputs).into_iter().filter_map(|message| if let ControlMessage::RequestThumbnail { window_id, .. } = message { Some(*window_id) } else { None }).collect();
    assert_eq!(asked, [12]);
    assert!(c.thumbnail(7).is_none());
    assert_eq!(c.open_window_ids().into_iter().collect::<Vec<_>>(), [12]);
    assert_eq!((c.listed_id(7), c.listed_id(12), c.listed_id(20)), (12, 12, 20));

    // Its card brings the window here to the front, and ends it, by either ID.
    for id in [12, 7] {
        c.open_window_id(id, false);
        let outputs = c.take_outputs();
        assert!(streams_asked_for(&outputs).is_empty());
        assert!(outputs.iter().any(|output| matches!(output, Output::WindowPresented { key: presented, window_id: 12, .. } if *presented == key)));
    }
    c.stop_viewing(12);
    assert!(messages(&c.take_outputs()).contains(&&ControlMessage::CloseStream { stream_id: 5 }));
    assert!(c.open_window_ids().is_empty());
}

/// A server from before the mode closes the connection at a message it does not know.
#[test]
fn the_controls_work_with_a_server_that_does_not_know_the_mode() {
    let mut c = connected();
    c.start_controls_only(None);
    c.message(ControlMessage::WindowList { value: vec![screen(1, 0.0, 1000.0)] });
    let outputs = c.take_outputs();
    assert_eq!(streams_asked_for(&outputs), [1]);
    assert!(!messages(&outputs).iter().any(|message| matches!(message, ControlMessage::SetControlsOnly { .. })));
    c.disconnect();
    c.closed(None);
    assert!(!c.is_controls_only());
}
