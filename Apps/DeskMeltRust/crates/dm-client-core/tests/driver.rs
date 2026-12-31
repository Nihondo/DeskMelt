//! The driver against a server that is a thread of this test: real sockets, real timers (the first reconnect waits one
//! second), no secrets and no other machine.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use dm_client_core::clock;
use dm_client_core::connection::{ClientIdentity, HostConnection, Output, State, WindowCommand};
use dm_client_core::driver::{Driver, DriverConfig, DriverEvent, Handle};
use dm_client_core::overlay::Language;
use dm_client_core::settings::ClientSettings;
use dm_protocol::{
    ControlMessage, EncodingProfile, HEADER_SIZE, HelloAck, PROTOCOL_VERSION, Rect, Scale, StreamStarted, VideoCodec,
    VideoPacket, WindowInfo, WireMessage, decode, encode, parse_header,
};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(8);

struct Peer {
    stream: TcpStream,
}

impl Peer {
    fn read(&mut self) -> WireMessage {
        self.stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut header = [0u8; HEADER_SIZE];
        self.stream.read_exact(&mut header).expect("a frame header");
        let (kind, length) = parse_header(&header).unwrap();
        let mut payload = vec![0u8; length];
        self.stream.read_exact(&mut payload).unwrap();
        decode(kind, &payload).unwrap()
    }

    /// Reads control messages until `wanted` picks one; the others (lists, pings) are skipped.
    fn read_until<T>(&mut self, mut wanted: impl FnMut(&ControlMessage) -> Option<T>) -> T {
        // The pings keep arriving, so a read never times out by itself: the wait as a whole has an end.
        let deadline = Instant::now() + WAIT;
        loop {
            assert!(Instant::now() < deadline, "the message the test waits for never came");
            if let WireMessage::Control(message) = self.read()
                && let Some(found) = wanted(&message)
            {
                return found;
            }
        }
    }

    fn send(&mut self, message: ControlMessage) {
        self.stream.write_all(&encode(&WireMessage::Control(message)).unwrap()).unwrap();
    }

    fn send_wire(&mut self, message: WireMessage) {
        self.stream.write_all(&encode(&message).unwrap()).unwrap();
    }

    fn accept_hello(&mut self, instance: Uuid) -> String {
        let code = self.read_until(|message| match message {
            ControlMessage::Hello { value } => {
                assert_eq!(value.protocol_version, PROTOCOL_VERSION);
                Some(value.pairing_code.clone())
            }
            _ => None,
        });
        self.send(ack(instance));
        code
    }
}

fn encoding() -> EncodingProfile {
    EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 }
}

fn ack(instance: Uuid) -> ControlMessage {
    ControlMessage::HelloAck {
        value: HelloAck {
            protocol_version: PROTOCOL_VERSION,
            server_id: Uuid::from_u128(7),
            server_name: "Fake".into(),
            default_encoding: encoding(),
            supported_codecs: vec![VideoCodec::H264],
            server_platform: None,
            capabilities: None,
            server_instance_id: Some(instance),
            server_build: None,
            pairing_code: None,
            supports_controls_only: None,
        },
    }
}

fn window(window_id: u32) -> WindowInfo {
    WindowInfo {
        window_id,
        process_id: 1,
        bundle_id: Some("app.test".into()),
        app_name: "Test".into(),
        title: "A window".into(),
        frame: Rect::new(0.0, 0.0, 640.0, 480.0),
        close_button_origin: None, close_button_bounds: None,
        button_background: None,
        display_id: None,
        is_minimized: None, is_frontmost: None, is_input_blocked: None,
    }
}

fn started(stream_id: u32, window_id: u32) -> ControlMessage {
    ControlMessage::StreamStarted {
        value: StreamStarted { stream_id, window: window(window_id), encoding: encoding(), parent_stream_id: None, video_canvas_size: None },
    }
}

fn identity() -> ClientIdentity {
    ClientIdentity {
        app_version: "test".into(),
        device_name: "Test PC".into(),
        keyboard_type: None,
        accepts_video_canvas: false,
        max_video_size: None,
        draws_remote_pointer: false,
        main_display_scale: 1.0,
        language: Language::English,
        plays_audio: false,
        supports_hevc: true,
        incoming_root: Some(std::env::temp_dir().join(format!("deskmelt-client-test-{}", std::process::id()))),
        free_bytes: None,
        opens_windows_from_input: true,
    }
}

struct Run {
    driver: Driver,
    handle: Handle,
    events: Receiver<DriverEvent>,
}

fn run(port: u16, code: &str, acknowledges_video: bool) -> Run {
    start(HostConnection::new("127.0.0.1", port, code, identity(), ClientSettings::default()), acknowledges_video)
}

fn start(connection: HostConnection, acknowledges_video: bool) -> Run {
    let (sender, events) = mpsc::channel();
    let driver = Driver::start(connection, DriverConfig { acknowledges_video, ..Default::default() }, move |event| {
        let _ = sender.send(event);
    })
    .unwrap();
    let handle = driver.handle();
    Run { driver, handle, events }
}

impl Run {
    /// Events until `wanted` picks one.
    fn wait_for<T>(&self, mut wanted: impl FnMut(&DriverEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).expect("the event the test waits for");
            if let Some(found) = wanted(&event) {
                return found;
            }
        }
    }

    fn state(&self) -> State {
        self.handle.query(|connection| connection.state().clone()).unwrap()
    }

    fn wait_for_state(&self, wanted: impl Fn(&State) -> bool) {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if wanted(&self.state()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the state never became what was waited for; it is {:?}", self.state());
    }
}

fn server() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn video(stream_id: u32, sequence: u32) -> VideoPacket {
    VideoPacket {
        stream_id,
        frame_sequence: sequence,
        capture_time: clock::now(),
        codec: VideoCodec::H264,
        is_key_frame: sequence == 0,
        nal_unit_header_length: 4,
        parameter_sets: if sequence == 0 { vec![vec![0x67, 0x64], vec![0x68, 0xEE]] } else { Vec::new() },
        data: vec![0, 0, 0, 2, 0x65, 0x88],
    }
}

#[test]
fn connects_lists_the_windows_opens_one_and_acknowledges_its_video() {
    let (listener, port) = server();
    let run = run(port, "ABCD-EFGH", true);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };

    assert_eq!(peer.accept_hello(Uuid::from_u128(1)), "ABCD-EFGH");
    run.wait_for_state(|state| *state == State::Connected);
    // The lists are asked for; the server answers.
    peer.read_until(|message| matches!(message, ControlMessage::ListWindows {}).then_some(()));
    peer.send(ControlMessage::WindowList { value: vec![window(10)] });
    let windows = {
        let deadline = Instant::now() + WAIT;
        loop {
            let listed = run.handle.query(|connection| connection.windows().to_vec()).unwrap();
            if !listed.is_empty() || Instant::now() > deadline {
                break listed;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    assert_eq!(windows.iter().map(|window| window.window_id).collect::<Vec<_>>(), [10]);

    // The user opens it; the server starts the stream; the platform is told to make a window.
    let to_open = windows[0].clone();
    run.handle.call(move |connection| connection.open(&to_open));
    peer.read_until(|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 10).then_some(()));
    peer.send(started(5, 10));
    let key = run.wait_for(|event| match event {
        DriverEvent::Output(Output::OpenWindow(open)) => Some(open.key),
        _ => None,
    });
    peer.read_until(|message| matches!(message, ControlMessage::RequestKeyFrame { stream_id: 5 }).then_some(()));

    // Video arrives and is acknowledged one by one.
    for sequence in 0..3 {
        peer.send_wire(WireMessage::Video(video(5, sequence)));
    }
    let mut seen = Vec::new();
    run.wait_for(|event| {
        if let DriverEvent::Video(packet) = event {
            seen.push(packet.frame_sequence);
        }
        (seen.len() == 3).then_some(())
    });
    assert_eq!(seen, [0, 1, 2]);
    let mut acknowledged = Vec::new();
    while acknowledged.len() < 3 {
        peer.read_until(|message| match message {
            ControlMessage::FrameAck { stream_id: 5, frame_sequence } => {
                acknowledged.push(*frame_sequence);
                Some(())
            }
            _ => None,
        });
    }
    assert_eq!(acknowledged, [0, 1, 2]);

    // The window speaks for its stream.
    run.handle.call(move |connection| connection.window_event(key, dm_client_core::connection::WindowEvent::Focused));
    peer.read_until(|message| matches!(message, ControlMessage::FocusWindow { stream_id: 5 }).then_some(()));
    // A ping is answered by the server's pong, and the clock offset follows.
    let client_time = peer.read_until(|message| match message {
        ControlMessage::Ping { client_time } => Some(*client_time),
        _ => None,
    });
    peer.send(ControlMessage::Pong { client_time, server_time: client_time + 1_000_000 });
    run.wait_for(|event| matches!(event, DriverEvent::Output(Output::ClockOffset(Some(_)))).then_some(()));
    run.driver.stop();
}

#[test]
fn comes_back_after_the_server_drops_and_the_window_gets_its_new_stream() {
    let (listener, port) = server();
    let run = run(port, "X", false);
    let instance = Uuid::from_u128(1);

    let (stream, _) = listener.accept().unwrap();
    let mut first = Peer { stream };
    first.accept_hello(instance);
    // Only a connection that has been answered opens windows.
    run.wait_for_state(|state| *state == State::Connected);
    run.handle.call(|connection| connection.open_window_id(10, false));
    first.read_until(|message| matches!(message, ControlMessage::OpenStream { .. }).then_some(()));
    first.send(started(1, 10));
    let key = run.wait_for(|event| match event {
        DriverEvent::Output(Output::OpenWindow(open)) => Some(open.key),
        _ => None,
    });

    // The server goes away.
    drop(first);
    run.wait_for(|event| match event {
        DriverEvent::Output(Output::Window { key: k, command: WindowCommand::ShowStatus { status: Some(_), can_open_display: false } }) if *k == key => Some(()),
        _ => None,
    });
    assert!(matches!(run.state(), State::Reconnecting { .. }));

    // After a second the client is back with the same pairing code, and asks for the same window.
    let (stream, _) = listener.accept().unwrap();
    let mut second = Peer { stream };
    assert_eq!(second.accept_hello(instance), "X");
    second.read_until(|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 10).then_some(()));
    second.send(started(3, 10));
    run.wait_for(|event| match event {
        DriverEvent::Output(Output::Window { key: k, command: WindowCommand::Rebind(started) }) if *k == key => {
            assert_eq!(started.stream_id, 3);
            Some(())
        }
        _ => None,
    });
    run.wait_for_state(|state| *state == State::Connected);
    run.driver.stop();
}

#[test]
fn an_error_from_the_server_is_kept_and_the_close_that_follows_ends_the_connection() {
    let (listener, port) = server();
    let run = run(port, "WRONG", false);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };
    peer.read_until(|message| matches!(message, ControlMessage::Hello { .. }).then_some(()));
    peer.send(ControlMessage::Error { message: "The pairing code does not match.".into(), window_id: None });
    drop(peer);
    run.wait_for_state(|state| *state == State::Closed);
    let error = run.handle.query(|connection| connection.last_error().map(str::to_string)).unwrap();
    assert_eq!(error.as_deref(), Some("The pairing code does not match."));
    run.driver.stop();
}

#[test]
fn a_server_that_is_not_there_is_a_failure_with_its_reason() {
    // A port nothing listens on: bind one and let it go.
    let (listener, port) = server();
    drop(listener);
    let run = run(port, "X", false);
    run.wait_for_state(|state| matches!(state, State::Failed(_)));
    let State::Failed(reason) = run.state() else { unreachable!() };
    assert!(!reason.is_empty());
    run.driver.stop();
}

#[test]
fn a_message_this_version_does_not_know_is_skipped_and_the_connection_goes_on() {
    let (listener, port) = server();
    let run = run(port, "X", false);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };
    peer.accept_hello(Uuid::from_u128(1));
    // A control frame with a case that does not exist, then a real message.
    let unknown = br#"{"somethingFromTheFuture":{}}"#;
    let mut frame = (unknown.len() as u32).to_be_bytes().to_vec();
    frame.push(1);
    frame.extend_from_slice(unknown);
    peer.stream.write_all(&frame).unwrap();
    peer.send(ControlMessage::WindowList { value: vec![window(4)] });
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = run.handle.query(|connection| connection.windows().len()).unwrap();
        if listed == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "the window list never arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(run.state(), State::Connected);
    run.driver.stop();
}

#[test]
fn disconnecting_closes_the_connection_and_the_state_says_so() {
    let (listener, port) = server();
    let run = run(port, "X", false);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };
    peer.accept_hello(Uuid::from_u128(1));
    run.wait_for_state(|state| *state == State::Connected);
    run.handle.call(|connection| connection.disconnect());
    run.wait_for_state(|state| *state == State::Closed);
    // The server's end sees the connection close.
    peer.stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut buffer = [0u8; 1024];
    loop {
        match peer.stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    run.driver.stop();
}

/// The server's end of a connection the client closes: reads until the end, which must come within `WAIT` (the pings
/// keep arriving until then, so a read alone would never time out).
fn wait_for_close(peer: &mut Peer) {
    peer.stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let deadline = Instant::now() + WAIT;
    let mut buffer = [0u8; 4096];
    loop {
        assert!(Instant::now() < deadline, "the client never closed the connection");
        match peer.stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
}

/// A connected client with window 10 open on stream `stream_id`; its window's key.
fn open_window_10(run: &Run, peer: &mut Peer, stream_id: u32) -> dm_client_core::connection::WindowKey {
    run.wait_for_state(|state| *state == State::Connected);
    run.handle.call(|connection| connection.open_window_id(10, false));
    peer.read_until(|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 10).then_some(()));
    peer.send(started(stream_id, 10));
    run.wait_for(|event| match event {
        DriverEvent::Output(Output::OpenWindow(open)) => Some(open.key),
        _ => None,
    })
}

#[test]
fn a_server_that_goes_silent_in_the_middle_of_the_video_is_left_and_the_window_comes_back_on_a_new_connection() {
    // TEST-EXPANSION 2b (i): the client's own SILENCE_LIMIT, with the clock moved on instead of waiting ten seconds.
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    let (listener, port) = server();
    let clock = Arc::new(AtomicU64::new(clock::now()));
    let time = clock.clone();
    let connection = HostConnection::with_clock(
        "127.0.0.1", port, "X", identity(), ClientSettings::default(), Box::new(move || time.load(Ordering::Relaxed)),
    );
    let run = start(connection, true);
    let (stream, _) = listener.accept().unwrap();
    let mut first = Peer { stream };
    first.accept_hello(Uuid::from_u128(1));
    let key = open_window_10(&run, &mut first, 2);
    for sequence in 0..3 {
        first.send_wire(WireMessage::Video(video(2, sequence)));
    }
    run.wait_for(|event| matches!(event, DriverEvent::Video(packet) if packet.frame_sequence == 2).then_some(()));

    // The server says nothing more, though its socket stays open; the next ping finds the silence too long.
    clock.fetch_add(dm_client_core::connection::SILENCE_LIMIT.as_nanos() as u64 + 1_000_000_000, Ordering::Relaxed);
    wait_for_close(&mut first);
    run.wait_for(|event| match event {
        DriverEvent::Output(Output::Window { key: k, command: WindowCommand::ShowStatus { status: Some(_), .. } }) if *k == key => Some(()),
        _ => None,
    });

    // It comes back by itself and asks for the same window.
    let (stream, _) = listener.accept().unwrap();
    let mut second = Peer { stream };
    second.accept_hello(Uuid::from_u128(1));
    second.read_until(|message| matches!(message, ControlMessage::OpenStream { value } if value.window_id == 10).then_some(()));
    second.send(started(6, 10));
    run.wait_for(|event| match event {
        DriverEvent::Output(Output::Window { key: k, command: WindowCommand::Rebind(started) }) if *k == key => {
            assert_eq!(started.stream_id, 6);
            Some(())
        }
        _ => None,
    });
    run.driver.stop();
}

#[test]
fn a_connection_lost_while_a_dragged_out_file_arrives_fails_that_drag_once() {
    // TEST-EXPANSION 2b (ii): whoever waits for the files (the Windows client's UI thread) is let go, once.
    let (listener, port) = server();
    let run = run(port, "X", false);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };
    peer.accept_hello(Uuid::from_u128(1));
    let key = open_window_10(&run, &mut peer, 4);
    let position = dm_protocol::NormalizedPoint { x: 1.0, y: 0.5 };
    run.handle.call(move |connection| connection.window_event(key, dm_client_core::connection::WindowEvent::ProbeDragOut(position)));
    let drag_id = peer.read_until(|message| match message {
        ControlMessage::ProbeDragOut { drag_id, .. } => Some(*drag_id),
        _ => None,
    });
    let item = dm_protocol::FileItem { relative_path: "half.bin".into(), kind: dm_protocol::FileItemKind::File {}, size: 6, modified_at: None, is_executable: false };
    peer.send(ControlMessage::DragOutOffer { drag_id, items: Some(vec![item.clone()]) });
    let offer = dm_protocol::FileOffer { transfer_id: 0x8000_0001, items: vec![item], total_bytes: 6, purpose: dm_protocol::FilePurpose::DragOut { drag_id } };
    peer.send(ControlMessage::OfferFiles { value: offer });
    peer.read_until(|message| matches!(message, ControlMessage::FileOfferAnswer { transfer_id: 0x8000_0001, is_accepted: true, .. }).then_some(()));
    // Half of the file, then the server is gone.
    peer.send_wire(WireMessage::File(dm_protocol::FilePacket { transfer_id: 0x8000_0001, item_index: 0, offset: 0, data: vec![1, 2, 3] }));
    drop(peer);

    let mut results = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while let Ok(event) = run.events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if let DriverEvent::Output(Output::DragOutReceived { drag_id: id, result }) = event {
            results.push((id, result.is_ok()));
        }
    }
    assert_eq!(results, [(drag_id, false)], "one failure for the drag, no success and no second answer");
    run.driver.stop();
}

#[test]
fn disconnecting_while_it_waits_to_reconnect_stops_there() {
    // TEST-EXPANSION 2b (iii): the user's Disconnect wins over the reconnect that was coming.
    let (listener, port) = server();
    let run = run(port, "X", false);
    let (stream, _) = listener.accept().unwrap();
    let mut peer = Peer { stream };
    peer.accept_hello(Uuid::from_u128(1));
    run.wait_for_state(|state| *state == State::Connected);
    drop(peer);
    run.wait_for_state(|state| matches!(state, State::Reconnecting { .. }));
    run.handle.call(|connection| connection.disconnect());
    run.wait_for_state(|state| *state == State::Closed);
    // The first retry would have come after a second: none comes.
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        assert!(listener.accept().is_err(), "the client came back after the user disconnected");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(run.state(), State::Closed);
    run.driver.stop();
}
