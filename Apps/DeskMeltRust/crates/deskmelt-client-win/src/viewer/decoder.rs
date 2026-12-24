//! Decoding and showing the video of one stream, on a thread of its own: Media Foundation's decoder (DXVA through the
//! shared Direct3D device, low latency; spike S21), then the D3D11 video processor turns each NV12 picture into BGRA
//! straight into the back buffer of the window's video swap chain, letterboxed to the window, and `Present`.
//!
//! The thread is the only one that touches that swap chain after the window made it, so that resizing it cannot meet a
//! frame: the window tells the thread (`Message::Resize`), which resizes the buffers between two frames and draws the
//! last picture again. Each packet is acknowledged to the server once it has been given to the decoder; a packet that
//! cannot be decoded (or a gap in the numbering) asks for a key frame, at most twice a second.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_client_core::clock;
use dm_client_core::stats_meter::StatsMeter;
use dm_client_core::driver::Handle;
use dm_client_core::overlay::StreamStats;
use dm_client_core::video_geometry::{PixelRect, VideoGeometry};
use dm_core::annexb::to_annex_b;
use dm_protocol::{ControlMessage, VideoCodec, VideoPacket};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_RATIONAL,
};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG, IDXGISwapChain1};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVLowLatencyMode, ICodecAPI, IMFActivate, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaType, IMFSample,
    IMFTransform, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC,
    MF_TRANSFORM_FLAGS_Attribute, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video,
    MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_HEVC,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_UI4};
use windows::core::{Error, Interface, Result};

/// The Direct3D device and the Media Foundation device manager every decoder shares (both are free-threaded: the device
/// is in multithread-protected mode).
pub struct Gpu {
    pub device: ID3D11Device,
    pub manager: IMFDXGIDeviceManager,
}

unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

pub use dm_client_core::clock::ClockShare;

/// Whether a codec decodes in hardware (DXVA/D3D11), software, or has no Media Foundation decoder MFT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeSupport {
    Hardware,
    Software,
    Unavailable,
}

/// Startup decoder & GPU capabilities for connection negotiation and Settings › About › System Information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeCapabilities {
    pub gpu_name: Option<String>,
    pub hevc: DecodeSupport,
    pub h264: DecodeSupport,
}

impl DecodeCapabilities {
    pub fn supports_hevc(&self) -> bool {
        self.hevc != DecodeSupport::Unavailable
    }
}

/// Run the same configuration path as playback once before opening UI/connections. No sample is decoded here.
pub fn probe_capabilities(gpu: Arc<Gpu>) -> DecodeCapabilities {
    let gpu_name = dm_win::d3d::adapter_name(&gpu.device);
    let hw_hevc = dm_win::d3d::supports_hevc_hw_decode(&gpu.device);
    let hw_h264 = dm_win::d3d::supports_h264_hw_decode(&gpu.device);
    let probe = query_codecs(move || {
        let hevc_mft = Mft::new(VideoCodec::Hevc, &gpu, (1280, 720)).map(|_| ());
        let h264_mft = Mft::new(VideoCodec::H264, &gpu, (1280, 720)).map(|_| ());
        Ok((hevc_mft, h264_mft))
    });
    let (hevc, h264) = match probe {
        Ok((hevc_res, h264_res)) => {
            let hevc = match hevc_res {
                Ok(()) => {
                    let kind = if hw_hevc { DecodeSupport::Hardware } else { DecodeSupport::Software };
                    dm_win::log!("HEVC decoder configuration available ({kind:?}, 1280x720 probe)");
                    kind
                }
                Err(error) => {
                    dm_win::log!("HEVC decoder configuration unavailable; request H.264 when needed: {error}");
                    DecodeSupport::Unavailable
                }
            };
            let h264 = match h264_res {
                Ok(()) => {
                    let kind = if hw_h264 { DecodeSupport::Hardware } else { DecodeSupport::Software };
                    dm_win::log!("H.264 decoder configuration available ({kind:?}, 1280x720 probe)");
                    kind
                }
                Err(error) => {
                    dm_win::log!("H.264 decoder configuration unavailable: {error}");
                    DecodeSupport::Unavailable
                }
            };
            (hevc, h264)
        }
        Err(error) => {
            dm_win::log!("decoder capability probe failed: {error}");
            (DecodeSupport::Unavailable, DecodeSupport::Unavailable)
        }
    };
    DecodeCapabilities { gpu_name, hevc, h264 }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() }; }
}

fn query_codecs<T: Send + 'static>(probe: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let thread = thread::Builder::new().name("decoder-capability".into()).spawn(move || {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        let _apartment = Apartment;
        probe()
    }).map_err(|error| Error::new(E_FAIL, error.to_string()))?;
    thread.join().map_err(|_| Error::new(E_FAIL, "decoder capability worker failed"))?
}

pub enum Message {
    Packet(VideoPacket),
    /// The window's client area in physical pixels.
    Resize(u32, u32),
    /// Remote content/canvas changes without necessarily changing the local swap chain size.
    Geometry(VideoGeometry),
    /// The window's stream is another one now (after a reconnect): start over from its next key frame.
    Rebind(u32, VideoGeometry),
    Stop,
}

struct SendChain(IDXGISwapChain1);
unsafe impl Send for SendChain {}

pub struct Running {
    pub sender: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    /// Ends the thread (it finishes the picture it is on).
    pub fn stop(&mut self) {
        let _ = self.sender.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn spawn(
    stream_id: u32,
    gpu: Arc<Gpu>,
    clock: Arc<ClockShare>,
    handle: Handle,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    geometry: VideoGeometry,
) -> std::io::Result<Running> {
    let (sender, receiver) = mpsc::channel();
    // Enqueue before the route can accept video, even if the worker has not started yet.
    let _ = sender.send(Message::Geometry(geometry));
    let chain = SendChain(chain);
    let thread = thread::Builder::new().name(format!("decoder {stream_id}")).spawn(move || {
        let chain = chain;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        Worker::new(stream_id, gpu, clock, handle, chain.0, size).run(receiver);
    })?;
    Ok(Running { sender, thread: Some(thread) })
}

struct Frame {
    sample: IMFSample,
    width: u32,
    height: u32,
}

struct Worker {
    stream_id: u32,
    gpu: Arc<Gpu>,
    clock: Arc<ClockShare>,
    handle: Handle,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    geometry: VideoGeometry,
    mft: Option<Mft>,
    codec: Option<VideoCodec>,
    blitter: Option<Blitter>,
    last: Option<Frame>,
    seen_key: bool,
    expected_sequence: Option<u32>,
    last_key_frame_request: Option<Instant>,
    stats: StatsMeter,
    logged_first_picture: bool,
}


const KEY_FRAME_REQUEST_INTERVAL: Duration = Duration::from_millis(500);

impl Worker {
    fn new(stream_id: u32, gpu: Arc<Gpu>, clock: Arc<ClockShare>, handle: Handle, chain: IDXGISwapChain1, size: (u32, u32)) -> Self {
        Self {
            stream_id,
            gpu,
            clock,
            handle,
            chain,
            size,
            geometry: VideoGeometry::new(dm_protocol::Size::new(f64::from(size.0.max(1)), f64::from(size.1.max(1))), None),
            mft: None,
            codec: None,
            blitter: None,
            last: None,
            seen_key: false,
            expected_sequence: None,
            last_key_frame_request: None,
            stats: StatsMeter::default(),
            logged_first_picture: false,
        }
    }

    fn run(mut self, receiver: Receiver<Message>) {
        for message in receiver {
            match message {
                Message::Packet(packet) => self.packet(packet),
                Message::Resize(width, height) => self.resize(width, height),
                Message::Geometry(geometry) => self.set_geometry(geometry),
                Message::Rebind(stream_id, geometry) => {
                    self.stream_id = stream_id;
                    self.expected_sequence = None;
                    self.reset();
                    self.last = None;
                    self.blitter = None;
                    self.geometry = geometry;
                }
                Message::Stop => break,
            }
        }
        // Released in a defined order before the thread ends (the swap chain's buffers are not held by anything).
        self.last = None;
        self.blitter = None;
        self.mft = None;
    }

    fn acknowledge(&self, packet: &VideoPacket) {
        self.handle.send_control(ControlMessage::FrameAck { stream_id: packet.stream_id, frame_sequence: packet.frame_sequence });
    }

    fn request_key_frame(&mut self, why: &str) {
        let due = self.last_key_frame_request.is_none_or(|at| at.elapsed() >= KEY_FRAME_REQUEST_INTERVAL);
        if due {
            self.last_key_frame_request = Some(Instant::now());
            dm_win::log!("stream {} asks for a key frame: {why}", self.stream_id);
            self.handle.send_control(ControlMessage::RequestKeyFrame { stream_id: self.stream_id });
        }
    }

    fn packet(&mut self, packet: VideoPacket) {
        let arrived = clock::now();
        if let Some(expected) = self.expected_sequence
            && packet.frame_sequence != expected
            && !packet.is_key_frame
        {
            // A frame is missing; later delta frames would reference it.
            dm_win::log!("stream {} sequence gap: expected {expected}, got {}", self.stream_id, packet.frame_sequence);
            self.reset();
            self.request_key_frame("a gap in the frames");
        }
        self.expected_sequence = Some(packet.frame_sequence.wrapping_add(1));
        self.acknowledge(&packet);
        if !self.seen_key && !packet.is_key_frame {
            self.request_key_frame("the stream starts with a delta frame");
            return;
        }
        if self.codec != Some(packet.codec) {
            self.mft = None;
            self.blitter = None;
        }
        if self.mft.is_none() {
            match Mft::new(packet.codec, &self.gpu, self.size) {
                Ok(mft) => {
                    dm_win::log!("stream {}: decoder {}", self.stream_id, mft.name);
                    self.mft = Some(mft);
                    self.codec = Some(packet.codec);
                }
                Err(error) => {
                    dm_win::log!("stream {}: no decoder for {:?}: {error}", self.stream_id, packet.codec);
                    return;
                }
            }
        }
        let Some(stream) = to_annex_b(&packet.parameter_sets, packet.nal_unit_header_length, &packet.data) else {
            self.request_key_frame("a frame that cannot be read");
            return;
        };
        if packet.is_key_frame {
            self.seen_key = true;
        }
        if let Err(error) = self.decode(&stream, packet.capture_time) {
            dm_win::log!("stream {} cannot decode: {error}", self.stream_id);
            self.reset();
            self.request_key_frame("a decoding error");
            return;
        }
        self.stats.set_clock_offset(self.clock.get());
        if let Some((stream_id, stats)) = self.stats.record(self.stream_id, packet.data.len(), packet.capture_time, arrived, Instant::now()) {
            self.publish_stats(stream_id, stats);
        }
    }

    /// Starts over from the next key frame.
    fn reset(&mut self) {
        self.seen_key = false;
        if let Some(mft) = &self.mft {
            let _ = unsafe { mft.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
        }
    }

    fn publish_stats(&self, stream_id: u32, stats: StreamStats) {
        if stats.frames_per_second > 0.0 {
            dm_win::log!("stream {stream_id}: {:.1} fps, {:.2} Mbps, latency {:?} ms", stats.frames_per_second, stats.megabits_per_second, stats.latency_milliseconds.map(|l| l.round()));
        }
        self.handle.call(move |connection| connection.video_stats(stream_id, stats));
    }

    fn decode(&mut self, stream: &[u8], capture_time: u64) -> Result<()> {
        let mft = self.mft.as_mut().ok_or_else(|| Error::from(E_FAIL))?;
        let time = (capture_time / 100) as i64;
        match mft.feed(stream, time) {
            Err(error) if error.code() == MF_E_NOTACCEPTING => {
                // Full: take what is ready, then try again.
                self.drain()?;
                self.mft.as_mut().ok_or_else(|| Error::from(E_FAIL))?.feed(stream, time)?;
            }
            other => other?,
        }
        self.drain()
    }

    /// Shows every picture the decoder has ready.
    fn drain(&mut self) -> Result<()> {
        loop {
            let mft = self.mft.as_mut().ok_or_else(|| Error::from(E_FAIL))?;
            let Some(sample) = mft.output()? else { return Ok(()) };
            let (width, height) = mft.frame_size;
            self.stats.set_pixel_size(i64::from(width), i64::from(height));
            let frame = Frame { sample, width, height };
            self.present(&frame)?;
            if !self.logged_first_picture {
                self.logged_first_picture = true;
                dm_win::log!("stream {}: first picture {width}x{height}, window {}x{}", self.stream_id, self.size.0, self.size.1);
            }
            self.last = Some(frame);
        }
    }

    fn present(&mut self, frame: &Frame) -> Result<()> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(());
        }
        let buffer = unsafe { frame.sample.GetBufferByIndex(0)? };
        let dxgi: IMFDXGIBuffer = buffer.cast()?;
        let mut resource: Option<ID3D11Texture2D> = None;
        unsafe { dxgi.GetResource(&ID3D11Texture2D::IID, &mut resource as *mut _ as *mut *mut c_void)? };
        let slice = unsafe { dxgi.GetSubresourceIndex()? };
        let texture = resource.ok_or_else(|| Error::from(E_FAIL))?;
        let source = (frame.width.max(1), frame.height.max(1));
        let wanted = (source, self.size);
        if self.blitter.as_ref().is_none_or(|blitter| blitter.sizes != wanted) {
            self.blitter = Some(Blitter::new(&self.gpu.device, source, self.size, self.geometry)?);
        }
        let back_buffer: ID3D11Texture2D = unsafe { self.chain.GetBuffer(0)? };
        self.blitter.as_ref().expect("made above").blit(&texture, slice, &back_buffer)?;
        drop(back_buffer);
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)).ok() }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == self.size {
            return;
        }
        self.blitter = None;
        let result = unsafe { self.chain.ResizeBuffers(0, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0)) };
        match result {
            Ok(()) => {
                self.size = (width, height);
                if let Some(frame) = self.last.take() {
                    if let Err(error) = self.present(&frame) {
                        dm_win::log!("stream {} cannot draw again after a resize: {error}", self.stream_id);
                    }
                    self.last = Some(frame);
                }
            }
            Err(error) => dm_win::log!("stream {} cannot resize its buffers to {width}x{height}: {error}", self.stream_id),
        }
    }

    fn set_geometry(&mut self, geometry: VideoGeometry) {
        if self.geometry == geometry { return; }
        self.geometry = geometry;
        self.blitter = None;
        // A stationary IME picture may never deliver another frame after a metadata-only change.
        if let Some(frame) = self.last.take() {
            if let Err(error) = self.present(&frame) {
                dm_win::log!("stream {} cannot draw again after a geometry change: {error}", self.stream_id);
            }
            self.last = Some(frame);
        }
    }
}

/// NV12 → BGRA, scaled and letterboxed into the window's back buffer.
struct Blitter {
    /// (source size, output size) it was made for.
    sizes: ((u32, u32), (u32, u32)),
    context: ID3D11VideoContext,
    device: ID3D11VideoDevice,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Blitter {
    fn new(device: &ID3D11Device, source: (u32, u32), output: (u32, u32), geometry: VideoGeometry) -> Result<Self> {
        let video_device: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext = unsafe { device.GetImmediateContext()? }.cast()?;
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: source.0,
            InputHeight: source.1,
            OutputFrameRate: rate,
            OutputWidth: output.0,
            OutputHeight: output.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content)? };
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0)? };
        let full = RECT { left: 0, top: 0, right: output.0 as i32, bottom: output.1 as i32 };
        let (source_rect, dest) = geometry.blit_rects(source, output);
        let (source_rect, dest) = (native_rect(source_rect), native_rect(dest));
        let black = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 } },
        };
        unsafe {
            context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&source_rect));
            context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dest));
            context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&full));
            context.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            if let Ok(context1) = context.cast::<ID3D11VideoContext1>() {
                context1.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
                context1.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }
        }
        Ok(Self { sizes: (source, output), context, device: video_device, enumerator, processor })
    }

    fn blit(&self, texture: &ID3D11Texture2D, slice: u32, target: &ID3D11Texture2D) -> Result<()> {
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice },
            },
        };
        let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
        };
        let mut input: Option<ID3D11VideoProcessorInputView> = None;
        let mut output: Option<ID3D11VideoProcessorOutputView> = None;
        unsafe {
            self.device.CreateVideoProcessorInputView(texture, &self.enumerator, &input_desc, Some(&mut input))?;
            self.device.CreateVideoProcessorOutputView(target, &self.enumerator, &output_desc, Some(&mut output))?;
        }
        let output = output.ok_or_else(|| Error::from(E_FAIL))?;
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(input),
            ..Default::default()
        };
        let mut streams = [stream];
        let result = unsafe { self.context.VideoProcessorBlt(&self.processor, &output, 0, &streams) };
        unsafe { ManuallyDrop::drop(&mut streams[0].pInputSurface) };
        result
    }
}

fn native_rect(rect: PixelRect) -> RECT {
    RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}

/// A software-free decoder: Microsoft's, or a vendor's synchronous one, with the Direct3D manager.
struct Mft {
    transform: IMFTransform,
    _activation: DecoderActivation,
    name: String,
    provides_samples: bool,
    output_size: u32,
    /// The picture's size, from the output type.
    frame_size: (u32, u32),
}

/// ActivateObject retains an internal reference until ShutdownObject, including during a failed configuration probe.
struct DecoderActivation(IMFActivate);

impl Drop for DecoderActivation {
    fn drop(&mut self) { let _ = unsafe { self.0.ShutdownObject() }; }
}

fn variant_u32(value: u32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UI4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { ulVal: value },
            }),
        },
    }
}

fn friendly_name(activate: &IMFActivate) -> String {
    let mut text = windows::core::PWSTR::null();
    let mut length = 0u32;
    if unsafe { activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut length) }.is_err() {
        return "(no name)".into();
    }
    let name = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    name
}

fn pair(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

impl Mft {
    /// `hint`: a size to start with (the window's); the stream's own sizes replace it at the first key frame, but a HEVC
    /// decoder refuses an input type without one.
    fn new(codec: VideoCodec, gpu: &Gpu, hint: (u32, u32)) -> Result<Self> {
        let subtype = match codec {
            VideoCodec::H264 => MFVideoFormat_H264,
            VideoCodec::Hevc => MFVideoFormat_HEVC,
        };
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
        let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input),
                None,
                &mut activates,
                &mut count,
            )?;
        }
        let mut found: Option<(IMFTransform, String, DecoderActivation)> = None;
        if !activates.is_null() {
            let list = unsafe { std::slice::from_raw_parts_mut(activates, count as usize) };
            for activate in list.iter_mut() {
                let Some(activate) = activate.take() else { continue };
                if found.is_some() {
                    continue;
                }
                // Asynchronous (vendor) decoders would need an event loop: Microsoft's decoder uses the GPU as well.
                let flags = unsafe { activate.GetUINT32(&MF_TRANSFORM_FLAGS_Attribute) }.unwrap_or(0);
                if flags & 2 != 0 {
                    continue;
                }
                let name = friendly_name(&activate);
                if let Ok(transform) = unsafe { activate.ActivateObject::<IMFTransform>() } {
                    found = Some((transform, name, DecoderActivation(activate)));
                }
            }
            unsafe { CoTaskMemFree(Some(activates as *const _)) };
        }
        let (transform, name, activation) = found.ok_or_else(|| Error::new(E_FAIL, "no synchronous decoder"))?;
        if let Ok(attributes) = unsafe { transform.GetAttributes() } {
            debug_assert_eq!(unsafe { attributes.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0), 0);
            let _ = unsafe { attributes.SetUINT32(&MF_LOW_LATENCY, 1) };
        }
        if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
            // A decoder takes the low latency mode as a `VT_UI4` (an encoder takes a `VT_BOOL`; spike S21).
            let _ = unsafe { codec_api.SetValue(&CODECAPI_AVLowLatencyMode, &variant_u32(1)) };
        }
        unsafe { transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)? };
        let media_type: IMFMediaType = unsafe { MFCreateMediaType()? };
        unsafe {
            media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
            media_type.SetUINT64(&MF_MT_FRAME_SIZE, pair(hint.0.max(64), hint.1.max(64)))?;
            media_type.SetUINT64(&MF_MT_FRAME_RATE, pair(60, 1))?;
            media_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            transform.SetInputType(0, &media_type, 0)?;
        }
        let mut mft = Self { transform, _activation: activation, name, provides_samples: true, output_size: 0, frame_size: (0, 0) };
        // The output type is available before the first frame for some decoders, and after the first stream change
        // for others.
        let _ = mft.choose_output_type();
        unsafe {
            mft.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        mft.refresh_stream_info()?;
        Ok(mft)
    }

    fn choose_output_type(&mut self) -> Result<()> {
        let mut index = 0;
        loop {
            let media_type: IMFMediaType = unsafe { self.transform.GetOutputAvailableType(0, index)? };
            if unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }? == MFVideoFormat_NV12 {
                unsafe { self.transform.SetOutputType(0, &media_type, 0)? };
                self.update_frame_size();
                return Ok(());
            }
            index += 1;
        }
    }

    /// The picture's size from the output type now in force: the frame size, or when the picture is smaller than the coded
    /// frame (sizes are multiples of 16 or more, and what is beyond the picture is green) the display aperture.
    fn update_frame_size(&mut self) {
        let Ok(current) = (unsafe { self.transform.GetOutputCurrentType(0) }) else { return };
        if let Ok(size) = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) } {
            self.frame_size = ((size >> 32) as u32, size as u32);
        }
        let mut area = [0u8; 16];
        if unsafe { current.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None) }.is_ok() {
            // `MFVideoArea`: offsets as 16.16 fixed point pairs, then the size as two 32-bit integers.
            let width = i32::from_le_bytes([area[8], area[9], area[10], area[11]]);
            let height = i32::from_le_bytes([area[12], area[13], area[14], area[15]]);
            if width > 0 && height > 0 {
                self.frame_size = (width as u32, height as u32);
            }
        }
    }

    fn refresh_stream_info(&mut self) -> Result<()> {
        let info = unsafe { self.transform.GetOutputStreamInfo(0)? };
        self.provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        self.output_size = info.cbSize;
        Ok(())
    }

    fn feed(&mut self, stream: &[u8], time_100ns: i64) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(stream.len() as u32)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::copy_nonoverlapping(stream.as_ptr(), data, stream.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(stream.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time_100ns)?;
            sample.SetSampleDuration(10_000_000 / 60)?;
            self.transform.ProcessInput(0, &sample, 0)
        }
    }

    /// One picture if there is one; None when the decoder wants more input (or only changed its output type).
    fn output(&mut self) -> Result<Option<IMFSample>> {
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, ..Default::default() }];
        if !self.provides_samples {
            unsafe {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(self.output_size)?)?;
                buffers[0].pSample = ManuallyDrop::new(Some(sample));
            }
        }
        let mut status = 0u32;
        let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
        let sample = unsafe { ManuallyDrop::take(&mut buffers[0].pSample) };
        drop(unsafe { ManuallyDrop::take(&mut buffers[0].pEvents) });
        match result {
            Ok(()) => {
                // The size can change with any picture (a new sequence header); the type says what it is now.
                if sample.is_some() {
                    self.update_frame_size();
                }
                Ok(sample)
            }
            Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
            Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                self.choose_output_type()?;
                self.refresh_stream_info()?;
                // The next call gives the picture the change was for.
                self.output()
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use dm_client_core::video_geometry::VideoGeometry;
    use dm_protocol::Size;

    fn fit(source: (u32, u32), output: (u32, u32)) -> windows::Win32::Foundation::RECT {
        super::native_rect(VideoGeometry::new(Size::new(f64::from(source.0), f64::from(source.1)), None).content_rect(output))
    }

    #[test]
    fn native_capability_probe_runs_in_mta_and_returns_configuration_failures() {
        use windows::Win32::System::Com::{APTTYPE, APTTYPE_MTA, APTTYPEQUALIFIER, CoGetApartmentType};
        super::query_codecs(|| {
            let mut apartment = APTTYPE::default();
            let mut qualifier = APTTYPEQUALIFIER::default();
            unsafe { CoGetApartmentType(&mut apartment, &mut qualifier)?; }
            assert_eq!(apartment, APTTYPE_MTA);
            Ok(())
        }).unwrap();
        let error = super::query_codecs(|| Err::<(), _>(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))).unwrap_err();
        assert_eq!(error.code(), windows::Win32::Foundation::E_FAIL);
        // Each query owns a fresh apartment and leaves no configuration state in the next query.
        super::query_codecs(|| Ok(())).unwrap();
    }

    /// One fixture of `cases.json`: its file, codec, picture size and frames (`VideoPacket` payloads).
    type FixtureCase = (String, dm_protocol::VideoCodec, (u32, u32), Vec<Vec<u8>>);

    /// The pictures one fixture gave: how many came out and the size of each (the display aperture's when there is one).
    struct Decoded {
        pictures: Vec<(u32, u32)>,
        decoder: String,
    }

    /// Feeds a stream's frames to this client's decoder as `Worker::packet` / `decode` / `drain` do, then drains it.
    fn decode_fixture(gpu: &super::Gpu, codec: dm_protocol::VideoCodec, size: (u32, u32), payloads: &[Vec<u8>]) -> windows::core::Result<Decoded> {
        use windows::Win32::Media::MediaFoundation::MFT_MESSAGE_COMMAND_DRAIN;
        let mut mft = super::Mft::new(codec, gpu, size)?;
        let mut pictures = Vec::new();
        let drain = |mft: &mut super::Mft, pictures: &mut Vec<(u32, u32)>| -> windows::core::Result<()> {
            while mft.output()?.is_some() {
                pictures.push(mft.frame_size);
            }
            Ok(())
        };
        for (index, payload) in payloads.iter().enumerate() {
            let dm_protocol::WireMessage::Video(packet) = dm_protocol::decode(dm_protocol::Kind::Video, payload).expect("a video frame") else {
                panic!("frame {index} is not video");
            };
            let stream = super::to_annex_b(&packet.parameter_sets, packet.nal_unit_header_length, &packet.data).expect("an Annex B frame");
            let time = (packet.capture_time / 100) as i64;
            match mft.feed(&stream, time) {
                Err(error) if error.code() == super::MF_E_NOTACCEPTING => {
                    drain(&mut mft, &mut pictures)?;
                    mft.feed(&stream, time)?;
                }
                other => other?,
            }
            drain(&mut mft, &mut pictures)?;
        }
        unsafe { mft.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)? };
        drain(&mut mft, &mut pictures)?;
        Ok(Decoded { pictures, decoder: mft.name.clone() })
    }

    /// TEST-EXPANSION 4d (W-122): what Windows servers' encoders really send (`Packages/DeskMeltKit/Tests/Fixtures/video-windows`,
    /// the first frames of streams as they came over the wire, recorded by `scripts/live/record_video_fixture.py`) goes
    /// through this client's Media Foundation decoder: every frame comes out, each at the case's picture size (the display
    /// aperture: W-115's padded H.264 and HEVC's coding blocks are cropped away), the Iris Xe's second HEVC key frame with
    /// another tier and level (W-120) included. The Swift `WindowsEncoderFixtureTests` do the same with VideoToolbox.
    #[test]
    fn native_decoder_shows_each_windows_encoder_fixture_at_its_size() {
        use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFCreateDXGIDeviceManager, MFSTARTUP_FULL, MFStartup};
        let directory = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../Packages/DeskMeltKit/Tests/Fixtures/video-windows");
        let cases: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(directory.join("cases.json")).unwrap()).unwrap();
        let cases: Vec<FixtureCase> = cases["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| {
                let file = case["file"].as_str().unwrap().to_owned();
                let codec = if case["codec"] == "hevc" { dm_protocol::VideoCodec::Hevc } else { dm_protocol::VideoCodec::H264 };
                let size = (case["width"].as_u64().unwrap() as u32, case["height"].as_u64().unwrap() as u32);
                let data = std::fs::read(directory.join(&file)).unwrap();
                let mut payloads = Vec::new();
                let mut rest = &data[..];
                while !rest.is_empty() {
                    let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
                    payloads.push(rest[4..4 + length].to_vec());
                    rest = &rest[4 + length..];
                }
                assert_eq!(payloads.len() as u64, case["frames"].as_u64().unwrap(), "{file}");
                (file, codec, size, payloads)
            })
            .collect();
        assert!(cases.iter().any(|case| case.1 == dm_protocol::VideoCodec::Hevc) && cases.iter().any(|case| case.1 == dm_protocol::VideoCodec::H264));
        let results = super::query_codecs(move || {
            unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
            let device = dm_win::d3d::create_device()?;
            let mut token = 0u32;
            let mut manager = None;
            unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
            let manager = manager.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            unsafe { manager.ResetDevice(&device, token)? };
            let gpu = super::Gpu { device, manager };
            Ok(cases
                .into_iter()
                .map(|(file, codec, size, payloads)| {
                    let decoded = decode_fixture(&gpu, codec, size, &payloads).map_err(|error| error.to_string());
                    (file, size, payloads.len(), decoded)
                })
                .collect::<Vec<_>>())
        })
        .unwrap();
        let mut problems = Vec::new();
        for (file, size, frames, decoded) in &results {
            match decoded {
                Err(error) => problems.push(format!("{file}: {error}")),
                Ok(decoded) => {
                    eprintln!("{file}: {} of {frames} pictures by {}: {:?}", decoded.pictures.len(), decoded.decoder, decoded.pictures);
                    if decoded.pictures.len() != *frames {
                        problems.push(format!("{file}: {} pictures for {frames} frames", decoded.pictures.len()));
                    }
                    if let Some(other) = decoded.pictures.iter().find(|picture| *picture != size) {
                        problems.push(format!("{file}: a picture of {other:?}, the case is {size:?}"));
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn a_picture_is_fitted_and_centred() {
        let rect = fit((1920, 1080), (1920, 1080));
        assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (0, 0, 1920, 1080));
        // A wider window: bars left and right.
        let rect = fit((1000, 1000), (1600, 1000));
        assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (300, 0, 1300, 1000));
        // A taller window: bars above and below.
        let rect = fit((1600, 900), (800, 800));
        assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (0, 175, 800, 625));
    }

    #[test]
    fn native_video_processor_uses_content_crop_and_top_left_destination_at_each_dpi() {
        let device = dm_win::d3d::create_device().unwrap();
        for output in [(300, 300), (450, 450), (600, 600)] {
            let geometry = VideoGeometry::new(Size::new(300.0, 100.0), Some(Size::new(512.0, 256.0)));
            let blitter = super::Blitter::new(&device, (1024, 512), output, geometry).unwrap();
            let (mut source_enabled, mut dest_enabled) = (windows::core::BOOL::default(), windows::core::BOOL::default());
            let (mut source, mut dest) = (windows::Win32::Foundation::RECT::default(), windows::Win32::Foundation::RECT::default());
            unsafe {
                blitter.context.VideoProcessorGetStreamSourceRect(&blitter.processor, 0, &mut source_enabled, &mut source);
                blitter.context.VideoProcessorGetStreamDestRect(&blitter.processor, 0, &mut dest_enabled, &mut dest);
            }
            assert!(source_enabled.as_bool() && dest_enabled.as_bool());
            assert_eq!((source.left, source.top, source.right, source.bottom), (0, 0, 600, 200));
            assert_eq!((dest.left, dest.top, dest.right, dest.bottom), (0, 0, output.0 as i32, output.1 as i32 / 3));
        }
    }
}
