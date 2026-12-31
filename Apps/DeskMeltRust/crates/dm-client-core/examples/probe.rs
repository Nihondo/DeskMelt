//! `probe <host> --code <pairing code> [--port 47800] [--open <window id>] [--seconds 5] [--max-video <W>x<H>] [--resize <W>x<H>[,<W>x<H>…]]`: connects to a DeskMelt server
//! (Mac or Windows) with the client's own connection code, prints what the server says of itself, its windows and apps,
//! and with `--open` opens one window and counts the video that arrives (frame rate, bit rate, key frames, codec). It
//! shows nothing and decodes nothing: it is the check that the protocol side of the Windows client works against a real
//! server (G-35, Step 15-2). The pairing code can also come from the environment (`DESKMELT_PAIRING_CODE`), so that it
//! stays out of the shell history.
//!
//! `--max-video 640x360` says in the hello that the decoder takes no larger picture (G-59): the server fits the stream into
//! it, which its log shows as `prepared … WxH` (W-84).
//!
//! `--resize 800x300,300x500` resizes the opened window to those sizes (points), 1.5 s apart, once the stream has started: the
//! check that the server keeps fitting the video into the limit while the window changes (W-84). It resizes a window, so
//! open one the test made itself.
//!
//! `--dump <file>` also writes the video as an Annex B stream with an access unit delimiter before each frame (what
//! `spike_decode` on Windows reads), made with `dm_core::annexb::to_annex_b` from the packets as they arrived: the check
//! that a real server's frames come out as something the Windows decoders take. It starts at the first key frame.
//!
//! `--frames` prints a line per frame (arrival time, size, capture to arrival). `--stats` prints a line a second while the video runs: what arrived in that second (frames, key frames, bytes, the
//! largest frame) and the server's last statistics for the stream (`serverStats`: bit rate, base round trip, queueing
//! delay, frames sent): the check of the flow control's input (W-23).
//!
//! The server must be one the user owns and has the code of. The probe is a viewer without a window: opening a window
//! starts a stream on the server, which stops when the probe ends.

use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use dm_client_core::connection::{ClientIdentity, HostConnection, Output, State};
use dm_client_core::driver::{Driver, DriverConfig, DriverEvent};
use dm_client_core::overlay::Language;
use dm_client_core::settings::ClientSettings;
use dm_core::annexb::to_annex_b;
use dm_protocol::{DEFAULT_SERVER_PORT, VideoCodec};

struct Arguments {
    host: String,
    port: u16,
    code: String,
    open: Option<u32>,
    seconds: u64,
    dump: Option<String>,
    max_video: Option<(i64, i64)>,
    resizes: Vec<(f64, f64)>,
    stats: bool,
    frames: bool,
}

fn parse() -> Result<Arguments, String> {
    let mut arguments = std::env::args().skip(1);
    let mut host = None;
    let (mut port, mut code, mut open, mut seconds, mut dump, mut max_video, mut resizes) =
        (DEFAULT_SERVER_PORT, std::env::var("DESKMELT_PAIRING_CODE").unwrap_or_default(), None, 5, None, None, Vec::new());
    let mut stats = false;
    let mut frames = false;
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| arguments.next().ok_or(format!("{name} needs a value"));
        match argument.as_str() {
            "--port" => port = value("--port")?.parse().map_err(|_| "bad port")?,
            "--code" => code = value("--code")?,
            "--open" => open = Some(value("--open")?.parse().map_err(|_| "bad window id")?),
            "--seconds" => seconds = value("--seconds")?.parse().map_err(|_| "bad seconds")?,
            "--dump" => dump = Some(value("--dump")?),
            "--stats" => stats = true,
            "--frames" => frames = true,
            "--resize" => {
                for size in value("--resize")?.split(',') {
                    let (width, height) = size.split_once('x').ok_or("--resize is <W>x<H>[,<W>x<H>…]")?;
                    resizes.push((width.parse().map_err(|_| "bad --resize width")?, height.parse().map_err(|_| "bad --resize height")?));
                }
            }
            "--max-video" => {
                let text = value("--max-video")?;
                let (width, height) = text.split_once('x').ok_or("--max-video is <W>x<H>")?;
                max_video = Some((width.parse().map_err(|_| "bad --max-video width")?, height.parse().map_err(|_| "bad --max-video height")?));
            }
            other if !other.starts_with("--") && host.is_none() => host = Some(other.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let host = host.ok_or("usage: probe <host> --code <pairing code> [--port N] [--open WINDOW_ID] [--seconds N]")?;
    if code.is_empty() {
        return Err("a pairing code is needed: --code, or DESKMELT_PAIRING_CODE".into());
    }
    Ok(Arguments { host, port, code, open, seconds, dump, max_video, resizes, stats, frames })
}

fn wait_until(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if done() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("timed out waiting for {what}"))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("probe: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let arguments = parse()?;
    let identity = ClientIdentity {
        app_version: "probe".into(),
        device_name: std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "probe".into()),
        keyboard_type: None,
        accepts_video_canvas: false,
        max_video_size: arguments
            .max_video
            .and_then(|(width, height)| dm_core::video_limit::VideoSizeLimit::new(Some(width), Some(height))),
        draws_remote_pointer: false,
        main_display_scale: 1.0,
        language: Language::English,
        plays_audio: false,
        supports_hevc: true,
        incoming_root: None,
        free_bytes: None,
        opens_windows_from_input: false,
    };
    let connection = HostConnection::new(&arguments.host, arguments.port, &arguments.code, identity, ClientSettings::default());
    let (sender, events) = mpsc::channel();
    let driver = Driver::start(connection, DriverConfig { acknowledges_video: true, ..Default::default() }, move |event| {
        let _ = sender.send(event);
    })
    .map_err(|error| error.to_string())?;
    let handle = driver.handle();

    println!("connecting to {}:{} …", arguments.host, arguments.port);
    let started = Instant::now();
    wait_until("the server's answer", Duration::from_secs(15), || {
        !matches!(handle.query(|c| c.state().clone()), Some(State::Connecting))
    })?;
    match handle.query(|c| c.state().clone()).ok_or("the driver stopped")? {
        State::Connected => {}
        State::Failed(reason) => return Err(format!("could not connect: {reason}")),
        other => {
            let error = handle.query(|c| c.last_error().map(str::to_string)).flatten();
            return Err(format!("not connected ({other:?}){}", error.map(|e| format!(": {e}")).unwrap_or_default()));
        }
    }
    println!("connected in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);

    // The window list and the app list follow the answer; the clock offset after the first pong.
    wait_until("the window list", Duration::from_secs(10), || handle.query(|c| !c.windows().is_empty()).unwrap_or(false))
        .or_else(|_| {
            println!("(the server lists no windows)");
            Ok::<(), String>(())
        })?;
    std::thread::sleep(Duration::from_millis(1200));
    let report = handle
        .query(|c| {
            (
                c.display_name().to_string(),
                c.server_platform(),
                c.default_encoding().copied(),
                c.windows().to_vec(),
                c.apps().to_vec(),
                c.clock_offset(),
            )
        })
        .ok_or("the driver stopped")?;
    let (name, platform, encoding, windows, apps, offset) = report;
    println!("server: {name} ({platform:?}), default encoding {encoding:?}");
    println!("clock offset: {}", offset.map_or("unknown".into(), |offset| format!("{:.3} ms", offset as f64 / 1e6)));
    println!("{} windows:", windows.len());
    for window in &windows {
        println!(
            "  {:>10}  {}{}  [{}]  {}",
            window.window_id,
            window.app_name,
            if window.is_minimized == Some(true) { " (minimized)" } else { "" },
            window.bundle_id.as_deref().unwrap_or("-"),
            window.title
        );
    }
    println!("{} apps", apps.len());

    if let Some(window_id) = arguments.open {
        println!("opening window {window_id} …");
        handle.call(move |c| c.open_window_id(window_id, false));
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = None;
        let mut window_key = None;
        while stream.is_none() && Instant::now() < deadline {
            if let Ok(DriverEvent::Output(Output::OpenWindow(open))) = events.recv_timeout(Duration::from_millis(100)) {
                println!(
                    "stream {} started: {:?} {}x{} pt, canvas {:?}",
                    open.started.stream_id,
                    open.started.encoding.codec,
                    open.started.window.frame.size.width,
                    open.started.window.frame.size.height,
                    open.started.video_canvas_size
                );
                stream = Some(open.started.stream_id);
                window_key = Some(open.key);
            }
        }
        let stream = stream.ok_or("the server did not start the stream (see the server's log; a window must be shareable)")?;
        if let Some(key) = window_key {
            for (width, height) in arguments.resizes.clone() {
                std::thread::sleep(Duration::from_millis(1500));
                println!("resizing the window to {width}x{height} pt …");
                handle.call(move |c| {
                    c.window_event(key, dm_client_core::connection::WindowEvent::Resized(dm_protocol::Size { width, height }))
                });
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
        let (mut frames, mut bytes, mut key_frames, mut first_key) = (0u64, 0u64, 0u64, None);
        let mut codec = None;
        let mut annex_b: Vec<u8> = Vec::new();
        let mut conversion_failures = 0u32;
        let began = Instant::now();
        let end = began + Duration::from_secs(arguments.seconds);
        let mut second = SecondCounts::default();
        let mut next_line = began + Duration::from_secs(1);
        while Instant::now() < end {
            if arguments.stats && Instant::now() >= next_line {
                next_line += Duration::from_secs(1);
                let server = handle.query(move |c| c.server_stats(stream).cloned()).flatten();
                print_second(began.elapsed().as_secs_f64(), &std::mem::take(&mut second), server.as_ref());
            }
            if let Ok(DriverEvent::Video(packet)) = events.recv_timeout(Duration::from_millis(100))
                && packet.stream_id == stream
            {
                frames += 1;
                bytes += packet.data.len() as u64;
                second.frames += 1;
                second.bytes += packet.data.len();
                second.largest = second.largest.max(packet.data.len());
                second.key_frames += u32::from(packet.is_key_frame);
                if arguments.frames {
                    // Capture (server clock) to arrival (this clock), through the clock offset of the pings.
                    let offset = handle.query(|c| c.clock_offset()).flatten();
                    let latency = offset.map(|offset| {
                        (dm_client_core::clock::now() as i64 - (packet.capture_time as i64 - offset)) as f64 / 1e6
                    });
                    println!(
                        "frame {:>6} at {:>8.3} s  {:>7} bytes{}  capture to arrival {}",
                        packet.frame_sequence,
                        began.elapsed().as_secs_f64(),
                        packet.data.len(),
                        if packet.is_key_frame { " key" } else { "" },
                        latency.map_or("-".into(), |value| format!("{value:.1} ms"))
                    );
                }
                codec = Some(packet.codec);
                if arguments.dump.is_some() && (packet.is_key_frame || !annex_b.is_empty()) {
                    // An access unit delimiter (H.264: type 9, HEVC: type 35) starts each frame for the reader's sake.
                    let delimiter: &[u8] = match packet.codec {
                        VideoCodec::H264 => &[0, 0, 0, 1, 0x09, 0xF0],
                        VideoCodec::Hevc => &[0, 0, 0, 1, 0x46, 0x01, 0x50],
                    };
                    match to_annex_b(&packet.parameter_sets, packet.nal_unit_header_length, &packet.data) {
                        Some(frame) => {
                            annex_b.extend_from_slice(delimiter);
                            annex_b.extend_from_slice(&frame);
                        }
                        None => conversion_failures += 1,
                    }
                }
                if packet.is_key_frame {
                    key_frames += 1;
                    first_key.get_or_insert_with(|| {
                        (began.elapsed(), packet.parameter_sets.iter().map(Vec::len).collect::<Vec<_>>())
                    });
                }
            }
        }
        let seconds = began.elapsed().as_secs_f64();
        println!(
            "video: {frames} frames in {seconds:.1} s = {:.1} fps, {:.2} Mbps, {key_frames} key frames, codec {}",
            frames as f64 / seconds,
            bytes as f64 * 8.0 / seconds / 1e6,
            match codec {
                Some(VideoCodec::Hevc) => "HEVC",
                Some(VideoCodec::H264) => "H.264",
                None => "none",
            }
        );
        if let Some((after, sizes)) = first_key {
            println!("first key frame after {:.0} ms, parameter sets of {sizes:?} bytes", after.as_secs_f64() * 1000.0);
        }
        if let Some(path) = &arguments.dump {
            std::fs::write(path, &annex_b).map_err(|error| format!("cannot write {path}: {error}"))?;
            println!("wrote {} bytes of Annex B to {path} ({conversion_failures} frames could not be converted)", annex_b.len());
        }
        if frames == 0 {
            return Err("no video arrived".into());
        }
    }
    driver.stop();
    Ok(())
}

/// What arrived during one second of `--stats`.
#[derive(Default)]
struct SecondCounts {
    frames: u32,
    key_frames: u32,
    bytes: usize,
    largest: usize,
}

fn print_second(at: f64, counts: &SecondCounts, server: Option<&dm_protocol::ServerStreamStats>) {
    let server = server.map_or("server: none yet".to_string(), |stats| {
        format!(
            "server: sent {:>3} skipped {:>3}  bit rate {:>5.1} Mbps  base rtt {}  queue delay {}",
            stats.sent_frames,
            stats.skipped_frames,
            stats.bit_rate as f64 / 1e6,
            stats.base_round_trip_milliseconds.map_or("-".into(), |value| format!("{value:.1} ms")),
            stats.queue_delay_milliseconds.map_or("-".into(), |value| format!("{value:.1} ms")),
        )
    });
    println!(
        "{at:>6.1} s  got {:>3} frames ({} key) {:>8} bytes, largest {:>7}  |  {server}",
        counts.frames, counts.key_frames, counts.bytes, counts.largest
    );
}
