//! Opt-in native fixture for real capture/client acceptance. The catalog is restricted to the synthetic sample process.

use std::io::{self, BufRead, Write};
use std::net::{Shutdown, TcpListener};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::json;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::encoding::CodecChoice;
use crate::win::{encoder, window};

static FRAME_ID: AtomicU32 = AtomicU32::new(0);
static PAINTS: OnceLock<Mutex<Vec<serde_json::Value>>> = OnceLock::new();

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_PAINT {
        let frame_id = FRAME_ID.fetch_add(1, Ordering::Relaxed);
        let painted_at = crate::win::clock::now_ns();
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut area = RECT::default();
            let _ = GetClientRect(hwnd, &mut area);
            let tick = windows::Win32::System::SystemInformation::GetTickCount64();
            let brush = CreateSolidBrush(COLORREF(0x00402010));
            FillRect(dc, &area, brush);
            let _ = DeleteObject(brush.into());
            let x = (tick / 10 % (area.right.max(160) - 128) as u64) as i32;
            let brush = CreateSolidBrush(COLORREF(0x0020B0E0));
            FillRect(dc, &RECT { left: x, top: 70, right: x + 128, bottom: 180 }, brush);
            let _ = DeleteObject(brush.into());
            SetTextColor(dc, COLORREF(0x00FFFFFF));
            SetBkMode(dc, TRANSPARENT);
            let text: Vec<u16> = format!("DeskMelt synthetic capture {tick}").encode_utf16().collect();
            let _ = TextOutW(dc, 18, 24, &text);
            for bit in 0..16 {
                let brush = CreateSolidBrush(COLORREF(if frame_id & (1 << bit) != 0 { 0x00FFFFFF } else { 0 }));
                FillRect(
                    dc,
                    &RECT {
                        left: bit * area.right / 16,
                        right: (bit + 1) * area.right / 16,
                        top: area.bottom * 2 / 3,
                        bottom: area.bottom - 20,
                    },
                    brush,
                );
                let _ = DeleteObject(brush.into());
            }
            let _ = EndPaint(hwnd, &paint);
        }
        PAINTS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .push(json!({"id":frame_id,"hwnd":window::value(hwnd),"paint_started_ns":painted_at}));
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

struct Samples(Vec<HWND>);
impl Drop for Samples {
    fn drop(&mut self) {
        for hwnd in self.0.iter().rev() {
            unsafe {
                let _ = DestroyWindow(*hwnd);
            }
        }
    }
}

fn create_samples() -> Samples {
    let module = unsafe { GetModuleHandleW(None).unwrap() };
    let class = w!("DeskMeltSyntheticCodecAcceptance");
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
    }
    let mut samples = Samples(Vec::new());
    for (index, title) in
        ["DeskMelt HEVC QA parent", "DeskMelt HEVC QA second", "DeskMelt HEVC QA child"].into_iter().enumerate()
    {
        let title = HSTRING::from(title);
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &title,
                WS_OVERLAPPEDWINDOW,
                80 + index as i32 * 250,
                80 + index as i32 * 70,
                640,
                420,
                if index == 2 { Some(samples.0[0]) } else { None },
                None,
                Some(module.into()),
                None,
            )
            .unwrap()
        };
        if index < 2 {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        samples.0.push(hwnd);
    }
    samples
}

/// Separate process: the production tracker intentionally ignores its own process's WinEvents.
#[test]
#[ignore = "child of the explicit live codec fixture only"]
fn native_codec_sample_windows() {
    let folder = std::path::PathBuf::from(std::env::var_os("DM_CODEC_QA_DIR").expect("explicit fixture directory"));
    let _ = window::become_dpi_aware();
    let samples = create_samples();
    std::fs::write(
        folder.join("samples-ready.json"),
        serde_json::to_vec(&json!({"pid":std::process::id(),
        "samples":samples.0.iter().map(|h|window::value(*h)).collect::<Vec<_>>()}))
        .unwrap(),
    )
    .unwrap();
    let started = Instant::now();
    while !folder.join("samples-stop").exists() && started.elapsed() < Duration::from_secs(900) {
        if !folder.join("samples-paused").exists() {
            for hwnd in &samples.0 {
                unsafe {
                    let _ = InvalidateRect(Some(*hwnd), None, false);
                }
            }
        }
        let mut message = MSG::default();
        for _ in 0..64 {
            if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    drop(samples);
    std::fs::write(
        folder.join("paint-events.json"),
        serde_json::to_vec(PAINTS.get().unwrap().lock().unwrap().as_slice()).unwrap(),
    )
    .unwrap();
}

struct SampleProcess {
    child: std::process::Child,
    folder: std::path::PathBuf,
}
impl SampleProcess {
    fn finish(&mut self) {
        let _ = std::fs::write(self.folder.join("samples-stop"), b"stop");
        for _ in 0..60 {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // This Child handle belongs to this fixture; no process-name based termination.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for SampleProcess {
    fn drop(&mut self) {
        self.finish();
    }
}

#[test]
#[ignore = "interactive Session 1 fixture; explicit DM_CODEC_QA_DIR required, up to 15 minutes"]
fn native_live_codec_fixture() {
    let folder = std::path::PathBuf::from(std::env::var_os("DM_CODEC_QA_DIR").expect("explicit fixture directory"));
    let port: u16 = std::env::var("DM_CODEC_QA_PORT").unwrap_or_else(|_| "47941".into()).parse().unwrap();
    let _ = window::become_dpi_aware();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).unwrap();
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    let _apartment = Apartment;
    use std::os::windows::process::CommandExt;
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "server::codec_fixture::native_codec_sample_windows",
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .creation_flags(0x08000000)
        .stdout(std::fs::File::create(folder.join("samples-stdout.txt")).unwrap())
        .stderr(std::fs::File::create(folder.join("samples-stderr.txt")).unwrap())
        .spawn()
        .unwrap();
    let mut sample_process = SampleProcess { child, folder: folder.clone() };
    let waiting = Instant::now();
    while !folder.join("samples-ready.json").exists() {
        assert!(waiting.elapsed() < Duration::from_secs(10), "sample process ready timeout");
        assert!(sample_process.child.try_wait().unwrap().is_none(), "sample process exited early");
        std::thread::sleep(Duration::from_millis(50));
    }
    let sample_info: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("samples-ready.json")).unwrap()).unwrap();
    let samples: Vec<HWND> =
        sample_info["samples"].as_array().unwrap().iter().map(|v| window::hwnd(v.as_u64().unwrap() as usize)).collect();
    let mut server = super::integration_tests::test_server();
    let pairing = uuid::Uuid::new_v4().simple().to_string()[..8].to_uppercase();
    let token = uuid::Uuid::new_v4().to_string();
    {
        let mutable = Arc::get_mut(&mut server).unwrap();
        mutable.listening_port = port;
        *mutable.pairing_code.get_mut().unwrap() = pairing.clone();
        mutable.encoding_capabilities = encoder::capabilities();
        assert!(mutable.encoding_capabilities.h264_unavailable.is_none());
        assert!(mutable.encoding_capabilities.hevc_unavailable.is_none());
        let settings = mutable.settings.get_mut().unwrap();
        settings.server_name = "DeskMelt synthetic codec QA".into();
        settings.allows_file_transfer = false;
        settings.forwards_notifications = false;
        mutable.registry.get_mut().unwrap().test_process_id = Some(sample_process.child.id());
    }
    // Own the listener and accepted sockets, so cleanup can stop sessions and join stream workers.
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let controls = TcpListener::bind(("127.0.0.1", port + 1)).unwrap();
    controls.set_nonblocking(true).unwrap();
    let mut sessions = Vec::new();
    let mut sockets = Vec::new();
    let started = Instant::now();
    let mut command = String::new();
    let mut last_disconnect = String::new();
    std::fs::write(folder.join("ready.json"), serde_json::to_vec_pretty(&json!({
        "port":port,"pid":std::process::id(),"sample_pid":sample_process.child.id(),"samples":samples.iter().map(|h|window::value(*h)).collect::<Vec<_>>(),
        "supported":server.encoding_capabilities.supported_codecs(),"pairing":pairing,"control_token":token,"control_port":port+1,
        "catalog":"synthetic process only; displays disabled until covered by the synthetic sample"
    })).unwrap()).unwrap();
    loop {
        if let Ok((mut socket, _)) = controls.accept() {
            socket.set_nonblocking(false).unwrap();
            let _ = socket.set_read_timeout(Some(Duration::from_millis(150)));
            let mut line = String::new();
            if io::BufReader::new(&socket).read_line(&mut line).is_ok()
                && let Ok(value) = serde_json::from_str::<serde_json::Value>(&line)
                && value["token"].as_str() == Some(&token)
            {
                std::fs::write(folder.join("command.json"), value.to_string()).unwrap();
                let reply = json!({"accepted":true,"server_time":crate::win::clock::now_ns()}).to_string() + "\n";
                let _ = socket.write_all(reply.as_bytes());
            }
        }
        match listener.accept() {
            Ok((socket, peer)) => {
                if !dm_core::address::is_allowed(peer.ip()) {
                    continue;
                }
                socket.set_nonblocking(false).unwrap();
                sockets.push(socket.try_clone().unwrap());
                let server = server.clone();
                sessions.push(std::thread::spawn(move || super::session::run(server, socket, peer)));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => panic!("accept: {error}"),
        }
        let next = std::fs::read_to_string(folder.join("command.json")).unwrap_or_default();
        if next != command {
            command = next;
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&command) {
                if value["stop"] == true {
                    break;
                }
                if let Some(codec) = value["codec"].as_str() {
                    server.settings.write().unwrap().codec = match codec {
                        "hevc" => CodecChoice::Hevc,
                        "h264" => CodecChoice::H264,
                        _ => CodecChoice::Automatic,
                    };
                }
                if let Some(pause) = value["pause"].as_bool() {
                    if pause {
                        std::fs::write(folder.join("samples-paused"), b"paused").unwrap();
                    } else {
                        let _ = std::fs::remove_file(folder.join("samples-paused"));
                    }
                }
                if value["show_child"] == true {
                    unsafe {
                        let _ = ShowWindow(samples[2], SW_SHOWNOACTIVATE);
                    }
                }
                if value["hide_child"] == true {
                    unsafe {
                        let _ = ShowWindow(samples[2], SW_HIDE);
                    }
                }
                if let Some(cover) = value["cover_display"].as_bool()
                    && let Some(display) = crate::win::display::list().first()
                {
                    unsafe {
                        SetWindowLongPtrW(
                            samples[0],
                            GWL_STYLE,
                            if cover { WS_POPUP.0 | WS_VISIBLE.0 } else { WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0 }
                                as isize,
                        );
                        let r = display.frame;
                        SetWindowPos(
                            samples[0],
                            Some(if cover { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                            if cover { r.left } else { 80 },
                            if cover { r.top } else { 80 },
                            if cover { r.right - r.left } else { 640 },
                            if cover { r.bottom - r.top } else { 420 },
                            SWP_FRAMECHANGED | SWP_NOACTIVATE,
                        )
                        .unwrap();
                    }
                    server.registry.lock().unwrap().test_display_monitor = cover.then_some(display.monitor);
                }
                if let Some(nonce) = value["disconnect"].as_str()
                    && last_disconnect != nonce
                {
                    for socket in &sockets {
                        let _ = socket.shutdown(Shutdown::Both);
                    }
                    last_disconnect = nonce.to_string();
                }
                if let Some(pid) = value["client_action_pid"].as_u64() {
                    let expected = folder.join("client.exe").to_string_lossy().to_ascii_lowercase();
                    assert_eq!(window::process_path(pid as u32).unwrap().to_ascii_lowercase(), expected);
                    let owned: Vec<_> = window::top_level_windows()
                        .into_iter()
                        .filter(|hwnd| window::WindowSummary::of(*hwnd).process_id == pid as u32)
                        .collect();
                    match value["client_action"].as_str().unwrap() {
                        "show_servers" => {
                            let viewer = owned
                                .iter()
                                .find(|hwnd| window::WindowSummary::of(**hwnd).class == "DeskMeltViewer")
                                .unwrap();
                            // The product's static Show Servers command, through its ordinary menu dispatch.
                            unsafe {
                                PostMessageW(Some(*viewer), WM_COMMAND, WPARAM(0x8006), LPARAM(0)).unwrap();
                            }
                        }
                        "search" => {
                            let main = owned
                                .iter()
                                .find(|hwnd| window::WindowSummary::of(**hwnd).class == "DeskMeltMain")
                                .unwrap();
                            let edit = unsafe { FindWindowExW(Some(*main), None, w!("EDIT"), None).unwrap() };
                            let text = HSTRING::from(value["client_search"].as_str().unwrap());
                            unsafe {
                                SendMessageW(edit, WM_SETTEXT, None, Some(LPARAM(text.as_ptr() as isize)));
                            }
                        }
                        "open_filtered" => {
                            let main = owned
                                .iter()
                                .find(|hwnd| window::WindowSummary::of(**hwnd).class == "DeskMeltMain")
                                .unwrap();
                            let edit = unsafe { FindWindowExW(Some(*main), None, w!("EDIT"), None).unwrap() };
                            let mut text = [0_u16; 100];
                            let count = unsafe {
                                SendMessageW(
                                    edit,
                                    WM_GETTEXT,
                                    Some(WPARAM(text.len())),
                                    Some(LPARAM(text.as_mut_ptr() as isize)),
                                )
                            }
                            .0;
                            assert!(matches!(
                                String::from_utf16_lossy(&text[..count as usize]).as_str(),
                                "DeskMelt HEVC QA second" | "ディスプレイ1"
                            ));
                            let _ = unsafe { UpdateWindow(*main) };
                            // Search removes unrelated apps. The first card starts at (254,240) DIPs.
                            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(*main) };
                            let point = LPARAM(((260 * dpi / 96) << 16 | (280 * dpi / 96)) as isize);
                            unsafe {
                                PostMessageW(Some(*main), WM_LBUTTONDOWN, WPARAM(1), point).unwrap();
                                PostMessageW(Some(*main), WM_LBUTTONUP, WPARAM(0), point).unwrap();
                            }
                        }
                        "quit" => {
                            let hwnd = owned.first().unwrap();
                            let thread = unsafe { GetWindowThreadProcessId(*hwnd, None) };
                            unsafe {
                                PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
                            }
                        }
                        other => panic!("unknown QA client action: {other}"),
                    }
                }
                if let Some(pid) = value["capture_client_pid"].as_u64() {
                    let expected = folder.join("client.exe").to_string_lossy().to_ascii_lowercase();
                    assert_eq!(
                        window::process_path(pid as u32).unwrap().to_ascii_lowercase(),
                        expected,
                        "only the staged QA client may be captured"
                    );
                    let thumbnailer = crate::win::thumbnail::Thumbnailer::new().unwrap();
                    let mut captured = Vec::new();
                    for hwnd in window::top_level_windows() {
                        let info = window::WindowSummary::of(hwnd);
                        let viewer =
                            info.class == "DeskMeltViewer" && info.title.contains("DeskMelt synthetic codec QA");
                        let main = info.class == "DeskMeltMain" && value["capture_main"].as_bool() == Some(true);
                        if info.process_id != pid as u32 || !(viewer || main) {
                            continue;
                        }
                        let png = thumbnailer.png(crate::win::catalog::Source::Window(info.hwnd)).unwrap();
                        let name = format!("windows-client-{}-{}.png", pid, crate::win::clock::now_ns());
                        std::fs::write(folder.join(&name), png).unwrap();
                        captured.push(json!({"file":name,"hwnd":info.hwnd,"title":info.title}));
                    }
                    assert!(!captured.is_empty(), "no owned synthetic QA viewer to inspect");
                    std::fs::write(folder.join("client-captures.json"), serde_json::to_vec(&captured).unwrap())
                        .unwrap();
                }
                std::fs::write(folder.join("command-ack.json"), &command).unwrap();
            }
        }
        let mut message = MSG::default();
        // Bound dispatch so continuous paint/input traffic cannot starve control or the watchdog.
        for _ in 0..64 {
            if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if started.elapsed() > Duration::from_secs(900) {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    drop(listener);
    for socket in sockets {
        let _ = socket.shutdown(Shutdown::Both);
    }
    for session in sessions {
        session.join().unwrap();
    }
    assert!(!server.has_listeners());
    sample_process.finish();
    assert!(sample_process.child.wait().unwrap().success(), "sample process failed");
    std::fs::write(folder.join("summary.json"), b"{\"clean_shutdown\":true}").unwrap();
}
