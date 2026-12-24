//! Capturing what one process tree plays, or everything but one process tree (WASAPI process loopback, Windows 10
//! 2004 and later). `AudioCaptureSession` / `SystemAudioTap` on the Mac.
//!
//! The audio client comes from `ActivateAudioInterfaceAsync`; it delivers 48 kHz stereo float (Windows converts) with
//! the QPC time of each buffer, which is the server's clock.

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{E_FAIL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{Error, IUnknown, Interface, Ref, Result, implement};

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::win::clock;

/// Samples captured from one source.
pub struct Chunk {
    pub source: u32,
    /// QPC time of the first frame, nanoseconds.
    pub capture_time: u64,
    /// Interleaved stereo.
    pub samples: Vec<f32>,
}

pub enum Capture {
    Samples(Chunk),
    Failed { source: u32, error: String },
}

/// Which sound to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// This process and its children: one app.
    Process(u32),
    /// Everything except this process and its children: the whole computer without the server.
    AllBut(u32),
}

/// A capture thread; dropping it stops the capture.
pub struct Loopback {
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Loopback {
    pub fn start(source: u32, target: Target, sink: Sender<Capture>) -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let keep_running = running.clone();
        let thread = thread::Builder::new()
            .name(format!("audio {target:?}"))
            .spawn(move || {
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                if let Err(error) = capture(source, target, &sink, &keep_running) {
                    let _ = sink.send(Capture::Failed { source, error: error.to_string() });
                }
            })
            .ok();
        Self { running, thread }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion(Arc<(Mutex<bool>, Condvar)>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let (done, signal) = &*self.0;
        *done.lock().unwrap() = true;
        signal.notify_one();
        Ok(())
    }
}

fn activate(target: Target) -> Result<IAudioClient> {
    let (process, mode) = match target {
        Target::Process(process) => (process, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE),
        Target::AllBut(process) => (process, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE),
    };
    let mut parameters = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: mode,
            },
        },
    };
    let property = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: &mut parameters as *mut AUDIOCLIENT_ACTIVATION_PARAMS as *mut u8,
                    },
                },
            }),
        },
    });
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let handler: IActivateAudioInterfaceCompletionHandler = Completion(done.clone()).into();
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*property as *const PROPVARIANT),
            &handler,
        )?
    };
    let (finished, signal) = &*done;
    let mut finished = finished.lock().unwrap();
    while !*finished {
        finished = signal.wait(finished).unwrap();
    }
    drop(finished);
    let mut result = windows::core::HRESULT::default();
    let mut client: Option<IUnknown> = None;
    unsafe { operation.GetActivateResult(&mut result, &mut client)? };
    result.ok()?;
    client.ok_or_else(|| Error::from(E_FAIL))?.cast()
}

fn capture(source: u32, target: Target, sink: &Sender<Capture>, running: &AtomicBool) -> Result<()> {
    let client = activate(target)?;
    let format = WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: CHANNELS as u16,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * CHANNELS as u32 * 4,
        nBlockAlign: CHANNELS as u16 * 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            200_000, // 20 ms, in 100 ns units
            0,
            &format,
            None,
        )?
    };
    let event: HANDLE = unsafe { CreateEventW(None, false, false, None)? };
    unsafe { client.SetEventHandle(event)? };
    let reader: IAudioCaptureClient = unsafe { client.GetService()? };
    unsafe { client.Start()? };
    while running.load(Ordering::Relaxed) {
        if unsafe { WaitForSingleObject(event, 100) } != WAIT_OBJECT_0 {
            continue;
        }
        while unsafe { reader.GetNextPacketSize()? } > 0 {
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            let mut time = 0u64;
            unsafe { reader.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))? };
            let count = frames as usize * CHANNELS;
            let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                vec![0.0; count]
            } else {
                unsafe { std::slice::from_raw_parts(data as *const f32, count) }.to_vec()
            };
            unsafe { reader.ReleaseBuffer(frames)? };
            // QPC in 100 ns units; without it, now.
            let capture_time = if time > 0 { time * 100 } else { clock::now_ns() };
            if sink.send(Capture::Samples(Chunk { source, capture_time, samples })).is_err() {
                return Ok(());
            }
        }
    }
    unsafe { client.Stop()? };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(event) };
    Ok(())
}
