//! The sound of the servers: `dm_client_core::playback::AudioSource` per connection (decoding, jitter policy), mixed by
//! one WASAPI shared-mode render stream on the default output device.
//!
//! Packets arrive on a driver thread (`packet`); the render thread (`run`) wakes for each device period, mixes the
//! sources that are playing and hands the result to the device. The stream asks for 48 kHz stereo float and lets the
//! audio engine convert (`AUTOCONVERTPCM`). When the device goes away (or cannot be opened) the thread tries again
//! every two seconds, so a headset plugged in later is picked up. When the user chooses another default output device,
//! `IMMNotificationClient` says so and the stream moves to it at once (W-79). With no sound to play for a few seconds the
//! thread lets go of the device and ends; the next `started` or packet brings it back. No sound also means that no
//! packet came for a while: a server that turns its sound off (or has no window to listen to) just stops sending, it
//! does not end the sound, so the sources stay registered.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dm_client_core::clock;
use dm_client_core::playback::{AudioSource, CHANNELS, SAMPLE_RATE};
use dm_protocol::{AudioFormat, AudioPacket};
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    DEVICE_STATE, EDataFlow, ERole, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{PCWSTR, implement};

type Sources = Mutex<HashMap<u32, Arc<Mutex<AudioSource>>>>;
type Offsets = Mutex<HashMap<u32, i64>>;

static OUTPUT_LATENCY_NS: AtomicU64 = AtomicU64::new(10_000_000);
/// How long the stream keeps the device while nothing plays.
const IDLE_LIMIT: Duration = Duration::from_secs(5);
/// How long without a packet from any server counts as "nothing plays" while sources are registered. Longer than a pause
/// in the sound that the Windows server sends nothing for (its loopback capture is silent then), so that the device is
/// not opened again for the next sound.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
/// When the last packet (or announcement) of any server came.
static LAST_SOUND: Mutex<Option<Instant>> = Mutex::new(None);

fn note_sound() {
    *LAST_SOUND.lock().expect("last sound") = Some(Instant::now());
}

/// Whether there is a source and it has been fed lately.
fn has_sound() -> bool {
    !sources().lock().expect("sources").is_empty() && LAST_SOUND.lock().expect("last sound").is_some_and(|at| at.elapsed() < SILENCE_LIMIT)
}
/// The render thread is running (or being started).
static IS_RUNNING: AtomicBool = AtomicBool::new(false);
/// The default output device (for the console) changed: the stream opens the new one.
static DEFAULT_CHANGED: AtomicBool = AtomicBool::new(false);

fn sources() -> &'static Sources {
    static SOURCES: OnceLock<Sources> = OnceLock::new();
    SOURCES.get_or_init(Default::default)
}

fn offsets() -> &'static Offsets {
    static OFFSETS: OnceLock<Offsets> = OnceLock::new();
    OFFSETS.get_or_init(Default::default)
}

pub fn set_clock_offset(connection: u32, offset: Option<i64>) {
    if let Ok(mut map) = offsets().lock() {
        match offset {
            Some(value) => { map.insert(connection, value); }
            None => { map.remove(&connection); }
        }
    }
    if let Some(source) = sources().lock().expect("sources").get(&connection).cloned() {
        source.lock().expect("source").set_clock_offset(offset);
    }
}

/// The server announced its sound (again): a fresh source for this connection, and the output starts if it has not.
pub fn started(connection: u32, format: AudioFormat) {
    match AudioSource::new(format) {
        Ok(mut source) => {
            if let Some(offset) = offsets().lock().ok().and_then(|map| map.get(&connection).copied()) {
                source.set_clock_offset(Some(offset));
            }
            dm_win::log!("connection {connection}: sound {:?}, {} Hz, {} ch, {} frames per packet", format.codec, format.sample_rate, format.channel_count, format.frames_per_packet);
            sources().lock().expect("sources").insert(connection, Arc::new(Mutex::new(source)));
            note_sound();
            start_output();
        }
        Err(error) => {
            dm_win::log!("connection {connection}: cannot play the sound: {error}");
            forget(connection);
        }
    }
}

/// The server's sound ended, or the connection dropped.
pub fn forget(connection: u32) {
    sources().lock().expect("sources").remove(&connection);
}

/// One packet of sound, on a driver's thread.
pub fn packet(connection: u32, packet: &AudioPacket) {
    let source = sources().lock().expect("sources").get(&connection).cloned();
    if let Some(source) = source {
        // The output may have let go of the device while the server was quiet or its sound was off.
        note_sound();
        start_output();
        let (ok, stats) = {
            let mut source = source.lock().expect("source");
            source.set_output_latency(OUTPUT_LATENCY_NS.load(Ordering::Relaxed) as f64 / 1e9);
            source.push_at(packet, clock::now())
        };
        if !ok {
            dm_win::log!("connection {connection}: cannot decode sound packet {}", packet.sequence);
        }
        if let Some(stats) = stats
            && let Some(handle) = crate::app::handle_of(connection)
        {
            handle.call(move |connection| connection.audio_stats(Some(stats)));
        }
    }
}

fn start_output() {
    if IS_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("deskmelt-audio".into()).spawn(run) {
        IS_RUNNING.store(false, Ordering::SeqCst);
        dm_win::log!("cannot start the audio thread: {error}");
    }
}

/// Tells the render thread that the default output device is another one now.
#[implement(IMMNotificationClient)]
struct DefaultDeviceWatcher;

impl IMMNotificationClient_Impl for DefaultDeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> windows::core::Result<()> {
        if flow == eRender && role == eConsole {
            DEFAULT_CHANGED.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Why `render` returned without an error.
enum Stop {
    /// The user chose another default output device: open it at once.
    DeviceChanged,
    /// Nothing has played for `IDLE_LIMIT`.
    Idle,
}

/// An event handle that is closed when the stream that waits on it is done (the thread opens a stream again and again).
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Whether this thread is to end because nothing is playing. A sound that starts while the thread decides this must not be
/// lost: its `start_output` found the thread running, so the thread carries on unless another one was started since.
fn ends_when_idle() -> bool {
    if has_sound() {
        return false;
    }
    IS_RUNNING.store(false, Ordering::SeqCst);
    if !has_sound() {
        return true;
    }
    IS_RUNNING.swap(true, Ordering::SeqCst)
}

fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // The enumerator that reports a change of the default device lives as long as the thread.
    let watcher: IMMNotificationClient = DefaultDeviceWatcher.into();
    let enumerator: Option<IMMDeviceEnumerator> = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();
    if let Some(enumerator) = &enumerator
        && let Err(error) = unsafe { enumerator.RegisterEndpointNotificationCallback(&watcher) }
    {
        dm_win::log!("audio output: cannot watch the default device: {error}");
    }
    let mut failures = 0u32;
    loop {
        let result = render();
        let has_failed = result.is_err();
        match result {
            Ok(Stop::DeviceChanged) => {
                dm_win::log!("audio output: the default device changed");
                failures = 0;
                continue;
            }
            Ok(Stop::Idle) => failures = 0,
            Err(error) => {
                // Logged once per run of failures, not every two seconds.
                if failures == 0 {
                    dm_win::log!("audio output: {error}");
                }
                failures += 1;
            }
        }
        if ends_when_idle() {
            dm_win::log!("audio output: nothing to play, the thread ends");
            break;
        }
        if has_failed {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
    if let Some(enumerator) = &enumerator {
        let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(&watcher) };
    }
    unsafe {
        CoUninitialize();
    }
}

/// Plays until the device fails or goes away, the default device changes, or nothing has played for a while.
fn render() -> windows::core::Result<Stop> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        // A change from here on is noticed: the device chosen next may be the old one.
        DEFAULT_CHANGED.store(false, Ordering::SeqCst);
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: CHANNELS as u16,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * CHANNELS as u32 * 4,
            nBlockAlign: CHANNELS as u16 * 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            0,
            0,
            &format,
            None,
        )?;
        let event = Event(CreateEventW(None, false, false, None)?);
        client.SetEventHandle(event.0)?;
        let capacity = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        // Start with silence so that the first period has something to play.
        let first = render.GetBuffer(capacity)?;
        std::ptr::write_bytes(first, 0, capacity as usize * CHANNELS * 4);
        render.ReleaseBuffer(capacity, 0)?;
        client.Start()?;
        if let Ok(latency_100ns) = client.GetStreamLatency()
            && latency_100ns > 0
        {
            OUTPUT_LATENCY_NS.store(latency_100ns as u64 * 100, Ordering::Relaxed);
        }
        dm_win::log!("audio output started: {capacity} frames of buffer");
        let mut mix = vec![0.0f32; capacity as usize * CHANNELS];
        let mut idle_since: Option<Instant> = None;
        loop {
            if DEFAULT_CHANGED.swap(false, Ordering::SeqCst) {
                let _ = client.Stop();
                return Ok(Stop::DeviceChanged);
            }
            if !has_sound() {
                if idle_since.get_or_insert_with(Instant::now).elapsed() >= IDLE_LIMIT {
                    let _ = client.Stop();
                    return Ok(Stop::Idle);
                }
            } else {
                idle_since = None;
            }
            // A period is 10 ms; five missed wake-ups in a row mean the stream is gone.
            if WaitForSingleObject(event.0, 200).0 != 0 {
                let _ = client.GetCurrentPadding()?;
                continue;
            }
            let padding = client.GetCurrentPadding()?;
            let frames = capacity - padding;
            if frames == 0 {
                continue;
            }
            let samples = &mut mix[..frames as usize * CHANNELS];
            samples.fill(0.0);
            let playing: Vec<Arc<Mutex<AudioSource>>> = sources().lock().expect("sources").values().cloned().collect();
            for source in playing {
                source.lock().expect("source").mix_into(samples);
            }
            for sample in samples.iter_mut() {
                *sample = sample.clamp(-1.0, 1.0);
            }
            let buffer = render.GetBuffer(frames)?;
            std::ptr::copy_nonoverlapping(samples.as_ptr(), buffer.cast::<f32>(), samples.len());
            render.ReleaseBuffer(frames, 0)?;
        }
    }
}
