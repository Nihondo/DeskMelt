//! Hardware H.264/HEVC encoding with Media Foundation (`VideoEncoder` on the Mac): NV12 textures in, length-prefixed
//! NAL units out, low latency, no B-frames, key frames only on request.
//!
//! Hardware MFTs are asynchronous. Their events (`METransformNeedInput`, `METransformHaveOutput`) arrive through an
//! `IMFAsyncCallback` and go into the same queue as the frames to encode, so the encoder's own thread acts on each one as
//! it comes: one `ProcessInput` per input credit, one `ProcessOutput` per output event (calling it without an event
//! failed with E_UNEXPECTED after a format change in S13).

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crate::encoding::{LiveBitRateCheck, PendingFrames};
use dm_core::annexb::{self, LengthPrefixedFrame};
use dm_core::{sps_color, sps_crop};
use dm_protocol::VideoCodec;
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, S_FALSE};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Multithread, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncMPVGOPSize, CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVEncVideoOutputColorNominalRange,
    CODECAPI_AVEncVideoOutputColorPrimaries, CODECAPI_AVEncVideoOutputColorTransferFunction,
    CODECAPI_AVEncVideoOutputColorTransferMatrix, CODECAPI_AVEncVideoTemporalLayerCount, CODECAPI_AVLowLatencyMode,
    ICodecAPI, IMF2DBuffer, IMFActivate, IMFAsyncCallback, IMFAsyncCallback_Impl, IMFAsyncResult, IMFDXGIDeviceManager,
    IMFMediaEventGenerator, IMFMediaType, IMFTransform, MEError, METransformHaveOutput, METransformNeedInput,
    MF_E_NOTACCEPTING, MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
    MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer, MFCreateMediaType,
    MFCreateSample, MFMediaType_Video, MFNominalRange_16_235, MFSTARTUP_FULL, MFStartup, MFT_CATEGORY_VIDEO_ENCODER,
    MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER,
    MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709, MFVideoTransferMatrix_BT709,
    eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_High, eAVEncVideoColorNominalRange_16_235,
    eAVEncVideoColorPrimaries_BT709, eAVEncVideoColorTransferFunction_22_709, eAVEncVideoColorTransferMatrix_BT709,
};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Variant::VariantClear;
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_BOOL, VT_UI4};
use windows::core::{Error, GUID, HRESULT, Interface, Ref, Result, implement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Configuration {
    pub codec: VideoCodec,
    /// The picture the client gets.
    pub width: u32,
    pub height: u32,
    /// The multiple the coded picture is padded to (`Capabilities::size_step`): the input textures are `coded_size`,
    /// with the picture at their top left, and the SPS crops the rest off (W-115).
    pub size_step: u32,
    pub frame_rate: u32,
    pub bit_rate: u32,
}

impl Configuration {
    /// The size of the input textures and of the encoder's media types.
    pub fn coded_size(&self) -> (u32, u32) {
        crate::encoding::padded_size((self.width, self.height), self.size_step)
    }
}

/// An encoded frame with what the stream needs to send and measure it.
pub struct Encoded {
    pub frame: LengthPrefixedFrame,
    pub capture_time: u64,
    /// From handing the frame to the encoder to getting it back.
    pub encode_milliseconds: f64,
    /// What the caller passed with the frame (the stream's texture slot).
    pub tag: usize,
}

/// Every submitted slot is either returned with its matched frame or explicitly discarded.
pub enum Output {
    Frame(Encoded),
    Discarded {
        tag: usize,
    },
    /// The requested value differs from the readback. Recreate outside this callback/worker.
    ReconfigureBitRate(u32),
}

/// Codecs whose encoder on this PC stops working when its bit rate is changed while it runs (Intel's HEVC MFT on HD
/// Graphics 520 answers the next input with `MF_E_NOTACCEPTING` and `MEError`): from then on a bit rate change recreates
/// the encoder instead. Found once per process.
static RECREATE_FOR_BIT_RATE_HEVC: AtomicBool = AtomicBool::new(false);
static RECREATE_FOR_BIT_RATE_H264: AtomicBool = AtomicBool::new(false);

/// Whether a bit rate change recreates this codec's encoder in this process (found at the first failed live change).
pub fn recreates_on_bit_rate_change(codec: VideoCodec) -> bool {
    recreates_for_bit_rate(codec).load(Ordering::Relaxed)
}

fn recreates_for_bit_rate(codec: VideoCodec) -> &'static AtomicBool {
    match codec {
        VideoCodec::Hevc => &RECREATE_FOR_BIT_RATE_HEVC,
        VideoCodec::H264 => &RECREATE_FOR_BIT_RATE_H264,
    }
}

/// The texture is used by the encoder thread only; Direct3D is in multithread-protected mode.
struct Input {
    queued: Instant,
    texture: ID3D11Texture2D,
    capture_time: u64,
    key_frame: bool,
    tag: usize,
}

unsafe impl Send for Input {}

enum Command {
    Encode(Input),
    BitRate(u32),
    Event(u32),
    Stop,
}

/// The encoder for one stream at one size. Dropping it stops its thread.
pub struct Encoder {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
    pub configuration: Configuration,
    pub name: String,
}

impl Encoder {
    /// Starts the configured hardware codec taking NV12 at this size. `output` gets every encoded frame (or the
    /// error that stopped the encoder) on the encoder's thread.
    pub fn new(
        device: &ID3D11Device,
        configuration: Configuration,
        output: impl FnMut(Result<Output>) + Send + 'static,
    ) -> Result<Self> {
        let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
        let (commands, receiver) = mpsc::channel();
        let (ready_sender, ready) = mpsc::channel();
        let device = SendDevice(device.clone());
        let thread_commands = commands.clone();
        let thread = thread::Builder::new()
            .name("encoder".into())
            .spawn(move || {
                let device = device;
                let foundation = Foundation::new();
                match foundation.and_then(|foundation| {
                    Session::start(&device.0, configuration, thread_commands).map(|session| (foundation, session))
                }) {
                    Ok((_foundation, session)) => {
                        let _ = ready_sender.send(Ok(session.name.clone()));
                        session.run(receiver, output);
                    }
                    Err(error) => {
                        let _ = ready_sender.send(Err(error));
                    }
                }
            })
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let name =
            match ready.recv().map_err(|_| Error::new(E_FAIL, "the encoder thread ended")).and_then(|result| result) {
                Ok(name) => name,
                Err(error) => {
                    let _ = thread.join();
                    return Err(error);
                }
            };
        Ok(Self { commands, thread: Some(thread), configuration, name })
    }

    /// Frames come back in order (no B-frames), each with its `tag`.
    pub fn encode(&self, texture: ID3D11Texture2D, capture_time: u64, key_frame: bool, tag: usize) {
        let _ = self.commands.send(Command::Encode(Input {
            queued: Instant::now(),
            texture,
            capture_time,
            key_frame,
            tag,
        }));
    }

    pub fn set_bit_rate(&self, bit_rate: u32) {
        let _ = self.commands.send(Command::BitRate(bit_rate));
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct SendDevice(ID3D11Device);
unsafe impl Send for SendDevice {}

/// All MFT/COM objects die before this worker's paired shutdown, including initialization errors.
struct Foundation;
impl Foundation {
    fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}
impl Drop for Foundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

struct Activation(IMFActivate);
impl Drop for Activation {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.ShutdownObject();
        }
    }
}

struct Transform {
    transform: IMFTransform,
    _activation: Activation,
}
impl std::ops::Deref for Transform {
    type Target = IMFTransform;
    fn deref(&self) -> &IMFTransform {
        &self.transform
    }
}

/// Passes the MFT's events to the encoder thread.
#[implement(IMFAsyncCallback)]
struct EventForwarder {
    generator: IMFMediaEventGenerator,
    commands: Sender<Command>,
}

impl IMFAsyncCallback_Impl for EventForwarder_Impl {
    fn GetParameters(&self, _flags: *mut u32, _queue: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(&self, result: Ref<IMFAsyncResult>) -> Result<()> {
        let event = unsafe { self.generator.EndGetEvent(result.ok()?)? };
        let kind = unsafe { event.GetType()? };
        let _ = self.commands.send(Command::Event(kind));
        Ok(())
    }
}

struct Pending {
    capture_time: u64,
    started: Instant,
    tag: usize,
}

struct Session {
    codec: ICodecAPI,
    generator: IMFMediaEventGenerator,
    callback: IMFAsyncCallback,
    // Release the other MFT interfaces before ShutdownObject, keeping the device manager alive through shutdown.
    transform: Transform,
    /// Kept alive while the MFT uses it.
    _manager: IMFDXGIDeviceManager,
    configuration: Configuration,
    name: String,
    parameter_sets: Vec<Vec<u8>>,
}

/// `ICodecAPI::SetValue` with its HRESULT as the MFT gave it. windows-rs turns every non-negative one into `Ok`, which
/// hides `S_FALSE` (read-only). Always read the value before deciding whether a requested change took effect.
fn set_value_checked(codec: &ICodecAPI, api: &GUID, value: &VARIANT) -> Result<HRESULT> {
    let result = unsafe { (Interface::vtable(codec).SetValue)(Interface::as_raw(codec), api, value) };
    result.ok().map(|()| result)
}

/// The VARIANTs the codec API takes (windows-rs has no conversions for them).
fn variant(vt: windows::Win32::System::Variant::VARENUM, value: VARIANT_0_0_0) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: value,
            }),
        },
    }
}

fn variant_u32(value: u32) -> VARIANT {
    variant(VT_UI4, VARIANT_0_0_0 { ulVal: value })
}

fn variant_bool(value: bool) -> VARIANT {
    variant(VT_BOOL, VARIANT_0_0_0 { boolVal: if value { VARIANT_TRUE } else { VARIANT_FALSE } })
}

impl Session {
    fn start(device: &ID3D11Device, configuration: Configuration, commands: Sender<Command>) -> Result<Self> {
        let (transform, name) = hardware_encoder(configuration.codec)?;
        if configuration.width == 0
            || configuration.height == 0
            || !configuration.width.is_multiple_of(2)
            || !configuration.height.is_multiple_of(2)
        {
            return Err(Error::new(E_FAIL, "encoder needs nonempty, even NV12 dimensions"));
        }
        let attributes = unsafe { transform.GetAttributes()? };
        unsafe { attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)? };

        let mut token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
        let manager = manager.ok_or_else(|| Error::from(E_FAIL))?;
        unsafe {
            manager.ResetDevice(device, token)?;
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
        }

        let codec: ICodecAPI = transform.cast()?;
        // Request BT.709 limited range. Some drivers omit VUI despite accepting Media Type attributes.
        let settings: [(&GUID, VARIANT, &str); 10] = [
            // Keep the measured R0 order: set one temporal layer before the output type. Repeated dynamic bitrate
            // changes were verified on Intel with this order; S_FALSE alone never establishes whether they applied.
            (&CODECAPI_AVEncVideoTemporalLayerCount, variant_u32(1), "one temporal layer"),
            (
                &CODECAPI_AVEncVideoOutputColorPrimaries,
                variant_u32(eAVEncVideoColorPrimaries_BT709.0 as u32),
                "BT.709 primaries",
            ),
            (
                &CODECAPI_AVEncVideoOutputColorTransferFunction,
                variant_u32(eAVEncVideoColorTransferFunction_22_709.0 as u32),
                "BT.709 transfer",
            ),
            (
                &CODECAPI_AVEncVideoOutputColorTransferMatrix,
                variant_u32(eAVEncVideoColorTransferMatrix_BT709.0 as u32),
                "BT.709 matrix",
            ),
            (
                &CODECAPI_AVEncVideoOutputColorNominalRange,
                variant_u32(eAVEncVideoColorNominalRange_16_235.0 as u32),
                "limited range",
            ),
            (&CODECAPI_AVLowLatencyMode, variant_bool(true), "low latency"),
            (&CODECAPI_AVEncCommonRateControlMode, variant_u32(eAVEncCommonRateControlMode_CBR.0 as u32), "CBR"),
            (&CODECAPI_AVEncCommonMeanBitRate, variant_u32(configuration.bit_rate), "bit rate"),
            (&CODECAPI_AVEncMPVDefaultBPictureCount, variant_u32(0), "no B-frames"),
            (&CODECAPI_AVEncMPVGOPSize, variant_u32(configuration.frame_rate.max(1) * 3600), "key frames on request"),
        ];
        // Encoders are made again for every new size; report read-only settings once per codec, errors every time.
        static REPORTED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
        let flag = match configuration.codec {
            VideoCodec::H264 => 1,
            VideoCodec::Hevc => 2,
        };
        let report = REPORTED.fetch_or(flag, std::sync::atomic::Ordering::Relaxed) & flag == 0;
        for (api, value, name) in settings {
            match set_value_checked(&codec, api, &value) {
                Err(error) => crate::log!("encoder {:?}: cannot set {name}: {error}", configuration.codec),
                Ok(code) if report && code == S_FALSE => {
                    crate::log!("encoder {:?}: {name} is read-only (S_FALSE)", configuration.codec)
                }
                _ => {}
            }
        }

        let (subtype, profile) = match configuration.codec {
            VideoCodec::H264 => (MFVideoFormat_H264, eAVEncH264VProfile_High.0),
            VideoCodec::Hevc => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8.0),
        };
        let output = media_type(&subtype, configuration)?;
        unsafe {
            output.SetUINT32(&MF_MT_AVG_BITRATE, configuration.bit_rate)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, profile as u32)?;
            transform.SetOutputType(0, &output, 0)?;
        }
        let input = media_type(&MFVideoFormat_NV12, configuration)?;
        unsafe { transform.SetInputType(0, &input, 0)? };
        if let Some(actual) = current_u32(&codec, &CODECAPI_AVEncCommonMeanBitRate)
            && actual != configuration.bit_rate
        {
            // Drivers may round or clamp arbitrary bps targets. The initialized media type is usable regardless.
            crate::log!(
                "encoder {:?}: bitrate requested {}, current {actual}; keeping initialized encoder",
                configuration.codec,
                configuration.bit_rate
            );
        }

        let generator: IMFMediaEventGenerator = transform.cast()?;
        let callback: IMFAsyncCallback = EventForwarder { generator: generator.clone(), commands }.into();
        unsafe {
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            generator.BeginGetEvent(&callback, None)?;
        }
        Ok(Self {
            transform,
            codec,
            generator,
            callback,
            _manager: manager,
            configuration,
            name,
            parameter_sets: Vec::new(),
        })
    }

    fn run(mut self, commands: Receiver<Command>, mut output: impl FnMut(Result<Output>)) {
        let mut credits = 0u32;
        let mut waiting: VecDeque<Input> = VecDeque::new();
        let mut pending = PendingFrames::default();
        // A bit rate was set on the running encoder and no frame fed since came out: an error now means it could not take it.
        let mut bit_rate_check = LiveBitRateCheck::default();
        // The encoder failed after a bit rate change: frames are dropped until the stream recreates it.
        let mut broken = false;
        loop {
            if pending
                .front()
                .is_some_and(|frame: &Pending| frame.started.elapsed() >= std::time::Duration::from_secs(3))
                || waiting.front().is_some_and(|frame| frame.queued.elapsed() >= std::time::Duration::from_secs(3))
            {
                output(Err(Error::new(E_FAIL, "encoder did not return a submitted frame within 3 seconds")));
                break;
            }
            let command = match commands.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let result = match command {
                Command::Encode(_) if broken => continue,
                Command::Encode(input) => {
                    waiting.push_back(input);
                    Ok(())
                }
                Command::BitRate(bit_rate) => {
                    // Do not repeat a target already attempted (including a rounded initialization).
                    if bit_rate == self.configuration.bit_rate && !broken {
                        continue;
                    }
                    if broken || recreates_for_bit_rate(self.configuration.codec).load(Ordering::Relaxed) {
                        // Every new target asks again: a recreation the stream dropped for an older target is not lost.
                        self.configuration.bit_rate = bit_rate;
                        output(Ok(Output::ReconfigureBitRate(bit_rate)));
                        continue;
                    }
                    let result =
                        set_value_checked(&self.codec, &CODECAPI_AVEncCommonMeanBitRate, &variant_u32(bit_rate));
                    let current = current_u32(&self.codec, &CODECAPI_AVEncCommonMeanBitRate);
                    // Track attempts too: restoring the previous target must still call SetValue after a mismatch.
                    self.configuration.bit_rate = bit_rate;
                    if current != Some(bit_rate) {
                        crate::log!(
                            "encoder: bit rate {bit_rate}, readback {current:?}, SetValue {result:?}; requesting recreation"
                        );
                        // This codec's bit rate changes recreate the encoder from now on, so that a refine does not raise
                        // it (W-120; review 2b84075..88e8c73, agy R8).
                        recreates_for_bit_rate(self.configuration.codec).store(true, Ordering::Relaxed);
                        output(Ok(Output::ReconfigureBitRate(bit_rate)));
                    } else {
                        // The encoder says it took the rate: whether it really goes on is seen in its next frames.
                        bit_rate_check.changed();
                    }
                    Ok(())
                }
                Command::Event(_) if broken => continue,
                Command::Event(kind) if kind == MEError.0 as u32 && bit_rate_check.is_untested() => {
                    self.give_up_live_bit_rate(&mut waiting, &mut pending, &mut output);
                    broken = true;
                    continue;
                }
                Command::Event(kind) if kind == MEError.0 as u32 => {
                    output(Err(Error::new(E_FAIL, "the encoder reported an error")));
                    break;
                }
                Command::Event(kind) => {
                    let handled = if kind == METransformNeedInput.0 as u32 {
                        credits += 1;
                        Ok(())
                    } else if kind == METransformHaveOutput.0 as u32 {
                        self.take_output(&mut pending, &mut output).map(|returned| {
                            if let Some(sample_time) = returned {
                                bit_rate_check.returned(sample_time);
                            }
                        })
                    } else {
                        Ok(())
                    };
                    // One event at a time: ask for the next once this one is handled.
                    handled.and_then(|()| unsafe { self.generator.BeginGetEvent(&self.callback, None) })
                }
                Command::Stop => break,
            };
            let fed = result.and_then(|()| {
                while credits > 0
                    && let Some(input) = waiting.pop_front()
                {
                    credits -= 1;
                    let sample_time = pending.push(
                        (input.capture_time / 100) as i64,
                        Pending { capture_time: input.capture_time, started: Instant::now(), tag: input.tag },
                    );
                    self.feed(input, sample_time)?;
                    bit_rate_check.fed(sample_time);
                }
                Ok(())
            });
            match fed {
                Ok(()) => {}
                Err(error) if error.code() == MF_E_NOTACCEPTING && bit_rate_check.is_untested() => {
                    self.give_up_live_bit_rate(&mut waiting, &mut pending, &mut output);
                    broken = true;
                }
                Err(error) => {
                    output(Err(error));
                    break;
                }
            }
        }
        let _ = unsafe { self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0) };
    }

    /// The encoder stopped after a bit rate change while it ran: ask the stream to recreate it at that rate, and recreate
    /// it for every later change of this codec instead of setting the rate.
    fn give_up_live_bit_rate(
        &self,
        waiting: &mut VecDeque<Input>,
        pending: &mut PendingFrames<Pending>,
        output: &mut impl FnMut(Result<Output>),
    ) {
        let codec = self.configuration.codec;
        if !recreates_for_bit_rate(codec).swap(true, Ordering::Relaxed) {
            crate::log!("encoder {codec:?}: stopped after a bit rate change; bit rate changes recreate the encoder from now on");
        }
        waiting.clear();
        *pending = PendingFrames::default();
        output(Ok(Output::ReconfigureBitRate(self.configuration.bit_rate)));
    }

    fn feed(&self, input: Input, sample_time: i64) -> Result<()> {
        unsafe {
            if input.key_frame {
                self.codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &variant_u32(1))?;
            }
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &input.texture, 0, false)?;
            let length = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
            buffer.SetCurrentLength(length)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            // 100 ns units, as Media Foundation counts.
            sample.SetSampleTime(sample_time)?;
            sample.SetSampleDuration(10_000_000 / i64::from(self.configuration.frame_rate.max(1)))?;
            self.transform.ProcessInput(0, &sample, 0)
        }
    }

    /// Takes the encoder's next output; the sample time of the frame it returned, if it returned one.
    fn take_output(
        &mut self,
        pending: &mut PendingFrames<Pending>,
        output: &mut impl FnMut(Result<Output>),
    ) -> Result<Option<i64>> {
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, ..Default::default() }];
        let mut status = 0u32;
        let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
        let sample = unsafe { ManuallyDrop::take(&mut buffers[0].pSample) };
        drop(unsafe { ManuallyDrop::take(&mut buffers[0].pEvents) });
        if let Err(error) = result {
            if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                // The encoder chose new output details: take them and wait for the next output event.
                let new_type = unsafe { self.transform.GetOutputAvailableType(0, 0)? };
                unsafe { self.transform.SetOutputType(0, &new_type, 0)? };
                self.parameter_sets.clear();
                return Ok(None);
            }
            return Err(error);
        }
        let Some(sample) = sample else { return Ok(None) };
        let sample_time = unsafe { sample.GetSampleTime()? };
        let (started, dropped) = pending
            .take(sample_time)
            .map_err(|reason| Error::new(E_FAIL, format!("encoder output PTS {sample_time}: {reason:?}")))?;
        for frame in dropped {
            output(Ok(Output::Discarded { tag: frame.tag }));
        }
        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let mut data = std::ptr::null_mut();
        let mut length = 0u32;
        unsafe { buffer.Lock(&mut data, None, Some(&mut length))? };
        let stream = unsafe { std::slice::from_raw_parts(data, length as usize) }.to_vec();
        unsafe { buffer.Unlock()? };

        let mut frame = annexb::to_length_prefixed(self.configuration.codec, &stream);
        if frame.is_key_frame {
            if frame.parameter_sets.is_empty() {
                if self.parameter_sets.is_empty() {
                    self.parameter_sets = self.described(self.cropped(self.sequence_header()));
                }
            } else {
                self.parameter_sets = self.described(self.cropped(std::mem::take(&mut frame.parameter_sets)));
            }
            frame.parameter_sets = self.parameter_sets.clone();
        }
        output(Ok(Output::Frame(Encoded {
            frame,
            capture_time: started.capture_time,
            encode_milliseconds: started.started.elapsed().as_secs_f64() * 1000.0,
            tag: started.tag,
        })));
        Ok(Some(sample_time))
    }

    /// `parameter_sets` with the SPS cropped to the picture when the encoder codes a padded one (W-115). If the SPS
    /// cannot be changed, the client gets the padded picture: a few pixels of background at the right and bottom.
    fn cropped(&self, parameter_sets: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        let configuration = &self.configuration;
        let picture = (configuration.width, configuration.height);
        if parameter_sets.is_empty() || configuration.coded_size() == picture {
            return parameter_sets;
        }
        sps_crop::crop_parameter_sets(configuration.codec, &parameter_sets, picture).unwrap_or_else(|| {
            crate::log!(
                "encoder {:?}: cannot crop the SPS to {}x{}; sending the padded {}x{} picture",
                configuration.codec,
                picture.0,
                picture.1,
                configuration.coded_size().0,
                configuration.coded_size().1
            );
            parameter_sets
        })
    }

    /// `parameter_sets` with the SPS saying BT.709 at limited range, which the video processor writes
    /// (`convert.rs`) but the encoders do not say (W-20; Intel's MFTs refuse the codec API for it). If the SPS cannot be
    /// read, it is sent as it is: decoders then guess, BT.601 for small pictures.
    fn described(&self, parameter_sets: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        if parameter_sets.is_empty() {
            return parameter_sets;
        }
        let codec = self.configuration.codec;
        sps_color::declare_bt709_parameter_sets(codec, &parameter_sets).unwrap_or_else(|| {
            crate::log!("encoder {codec:?}: cannot write BT.709 into the SPS; sending it as the encoder wrote it");
            parameter_sets
        })
    }

    /// Parameter sets from the output type, for key frames that come without them.
    fn sequence_header(&self) -> Vec<Vec<u8>> {
        let Ok(output) = (unsafe { self.transform.GetOutputCurrentType(0) }) else { return Vec::new() };
        let mut data = std::ptr::null_mut();
        let mut length = 0u32;
        if unsafe { output.GetAllocatedBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut data, &mut length) }.is_err() {
            return Vec::new();
        }
        let header = unsafe { std::slice::from_raw_parts(data, length as usize) }.to_vec();
        unsafe { CoTaskMemFree(Some(data as *const _)) };
        annexb::to_length_prefixed(self.configuration.codec, &header).parameter_sets
    }
}

fn media_type(subtype: &GUID, configuration: Configuration) -> Result<IMFMediaType> {
    let media_type = unsafe { MFCreateMediaType()? };
    let pair = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    let (width, height) = configuration.coded_size();
    unsafe {
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media_type.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
        media_type.SetUINT64(&MF_MT_FRAME_RATE, pair(configuration.frame_rate.max(1), 1))?;
        media_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        media_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        // BT.709 limited range, as the video processor writes it and the client expects.
        media_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        media_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        media_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        media_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    }
    Ok(media_type)
}

/// The first hardware encoder for the codec taking NV12, and its name.
fn hardware_encoder(codec: VideoCodec) -> Result<(Transform, String)> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let subtype = match codec {
        VideoCodec::H264 => MFVideoFormat_H264,
        VideoCodec::Hevc => MFVideoFormat_HEVC,
    };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut activates,
            &mut count,
        )?;
    }
    let list = if count == 0 { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(activates, count as usize) } };
    let mut found = None;
    for activate in list.iter_mut() {
        let Some(activate) = activate.take() else { continue };
        if found.is_none() {
            let activation = Activation(activate);
            let name = friendly_name(&activation.0);
            if let Ok(transform) = unsafe { activation.0.ActivateObject::<IMFTransform>() } {
                found = Some((Transform { transform, _activation: activation }, name));
            }
        }
    }
    unsafe { CoTaskMemFree(Some(activates as *const _)) };
    found.ok_or_else(|| Error::new(E_FAIL, format!("no hardware {codec:?} encoder")))
}

fn current_u32(codec: &ICodecAPI, api: &GUID) -> Option<u32> {
    let mut value = unsafe { codec.GetValue(api) }.ok()?;
    let result = unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_UI4).then(|| inner.Anonymous.ulVal)
    };
    unsafe {
        let _ = VariantClear(&mut value);
    }
    result
}

/// Probe actual hardware encoding on a dedicated MTA. No decoder or HEVC extension is consulted.
pub fn capabilities() -> crate::encoding::Capabilities {
    let result = thread::Builder::new().name("encoder capabilities".into()).spawn(|| -> Result<_> {
        let _foundation = Foundation::new()?;
        let device = crate::win::d3d::create_device()?;
        let gpu_name = dm_win::d3d::adapter_name(&device);
        let (h264_encoder, h264_unavailable) = match probe(&device, VideoCodec::H264) {
            Ok(name) => (Some(name), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let (hevc_encoder, hevc_unavailable) = match probe(&device, VideoCodec::Hevc) {
            Ok(name) => (Some(name), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let working = [(VideoCodec::H264, h264_encoder.is_some()), (VideoCodec::Hevc, hevc_encoder.is_some())];
        let needs_size_multiple_of_four = working.into_iter().filter(|(_, works)| *works).any(|(codec, _)| {
            let result = probe_unaligned(&device, codec);
            if let Err(error) = &result {
                crate::log!("encoder {codec:?}: no picture for a size that is not a multiple of 4 ({error}): sizes are rounded to 4");
            }
            result.is_err()
        });
        if needs_size_multiple_of_four {
            for (codec, _) in working.into_iter().filter(|(_, works)| *works) {
                match probe_padded(&device, codec) {
                    Ok(_) => crate::log!("encoder {codec:?}: a 1002x582 picture padded to 1004x584 comes out cropped"),
                    Err(error) => crate::log!("encoder {codec:?}: padding to multiples of 4 failed: {error}"),
                }
            }
        }
        Ok(crate::encoding::Capabilities {
            gpu_name,
            h264_encoder,
            hevc_encoder,
            h264_unavailable,
            hevc_unavailable,
            needs_size_multiple_of_four,
        })
    });
    let result = result.map_err(|error| error.to_string()).and_then(|worker| {
        worker.join().map_err(|_| "encoder capability worker panicked".to_string())?.map_err(|error| error.to_string())
    });
    let capabilities = result.unwrap_or_else(|error| crate::encoding::Capabilities {
        gpu_name: None,
        h264_encoder: None,
        hevc_encoder: None,
        h264_unavailable: Some(error.clone()),
        hevc_unavailable: Some(error),
        needs_size_multiple_of_four: false,
    });
    crate::log!("hardware encoder capabilities: {capabilities:?}");
    capabilities
}

fn probe(device: &ID3D11Device, codec: VideoCodec) -> Result<String> {
    probe_frames(device, codec, (1280, 720), 2, 3, false, std::time::Duration::from_secs(3))
}

/// One still frame whose width and height are not multiples of 4, as a window's picture often is. The HD Graphics 520's
/// Quick Sync H.264 MFT (driver 30.0.100.9865) keeps such a frame without returning it, while it returns a 1004x580 one
/// at once (x270, 2026-12-11).
fn probe_unaligned(device: &ID3D11Device, codec: VideoCodec) -> Result<String> {
    probe_frames(device, codec, (1002, 582), 2, 1, false, std::time::Duration::from_millis(1500))
}

/// The same picture as `probe_unaligned`, padded to multiples of 4: the key frame's SPS must say 1002x582 (W-115).
fn probe_padded(device: &ID3D11Device, codec: VideoCodec) -> Result<String> {
    probe_frames(device, codec, (1002, 582), 4, 1, false, std::time::Duration::from_secs(3))
}

/// Encodes `frames` frames of `width` x `height` (padded to `size_step`); with `size_step` above 2 the key frame's SPS
/// must give the picture's size.
fn probe_frames(
    device: &ID3D11Device,
    codec: VideoCodec,
    (width, height): (u32, u32),
    size_step: u32,
    frames: usize,
    controls: bool,
    timeout: std::time::Duration,
) -> Result<String> {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
    let configuration = Configuration { codec, width, height, size_step, frame_rate: 60, bit_rate: 4_000_000 };
    let (coded_width, coded_height) = configuration.coded_size();
    let luma = coded_width as usize * coded_height as usize;
    let mut bytes = vec![128_u8; luma * 3 / 2];
    bytes[..luma].fill(126);
    let description = D3D11_TEXTURE2D_DESC {
        Width: coded_width,
        Height: coded_height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let initial = D3D11_SUBRESOURCE_DATA { pSysMem: bytes.as_ptr().cast(), SysMemPitch: coded_width, SysMemSlicePitch: 0 };
    let mut texture = None;
    unsafe {
        device.CreateTexture2D(&description, Some(&initial), Some(&mut texture))?;
    }
    let texture = texture.ok_or_else(|| Error::from(E_FAIL))?;
    let (sender, receiver) = mpsc::channel();
    let encoder = Encoder::new(device, configuration, move |result| {
        let _ = sender.send(result);
    })?;
    for tag in 0..frames {
        if controls && (1..=4).contains(&tag) {
            encoder.set_bit_rate([2_000_000, 4_000_000, 8_000_000, 4_000_000][tag - 1]);
        }
        let capture_time = 1_000_000_000 + tag as u64 * 16_666_700;
        let force_key = tag == 0 || controls && tag == 5;
        encoder.encode(texture.clone(), capture_time, force_key, tag);
        let event = receiver
            .recv_timeout(timeout)
            .map_err(|error| Error::new(E_FAIL, format!("{codec:?} probe output: {error}")))??;
        match event {
            Output::Frame(frame)
                if frame.tag == tag
                    && frame.capture_time == capture_time
                    && !frame.frame.data.is_empty()
                    && (!force_key
                        || frame.frame.is_key_frame
                            && frame.frame.parameter_sets.len() == if codec == VideoCodec::Hevc { 3 } else { 2 }
                            && (size_step == 2
                                || frame.frame.parameter_sets.iter().any(|set| {
                                    sps_crop::picture_size(codec, set) == Some((width, height))
                                }))) => {}
            _ => {
                return Err(Error::new(E_FAIL, format!("{codec:?} probe returned invalid metadata or parameter sets")));
            }
        }
    }
    Ok(encoder.name.clone())
}

fn friendly_name(activate: &IMFActivate) -> String {
    use windows::Win32::Media::MediaFoundation::MFT_FRIENDLY_NAME_Attribute;
    let mut text = windows::core::PWSTR::null();
    let mut length = 0u32;
    if unsafe { activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut length) }.is_err() {
        return "hardware video encoder".into();
    }
    let name = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires H264 and HEVC hardware MFTs; run explicitly on the research device"]
    fn native_hevc_encoding_recovers_after_initialization_failure() {
        let _foundation = Foundation::new().unwrap();
        let device = crate::win::d3d::create_device().unwrap();
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            let configuration =
                Configuration { codec, width: 0, height: 0, size_step: 2, frame_rate: 60, bit_rate: 4_000_000 };
            // The real MFT is activated before dimension validation, then shutdown on the error path.
            assert!(Encoder::new(&device, configuration, |_| {}).is_err());
            probe(&device, codec).unwrap();
            probe(&device, codec).unwrap();
        }
    }

    #[test]
    #[ignore = "requires H264 and HEVC hardware MFTs; run explicitly on the research device"]
    fn native_hevc_encoding_forces_later_keyframe_and_changes_bitrate_repeatedly() {
        let _foundation = Foundation::new().unwrap();
        let device = crate::win::d3d::create_device().unwrap();
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            probe_frames(&device, codec, (1280, 720), 2, 8, true, std::time::Duration::from_secs(3)).unwrap();
        }
    }
}
