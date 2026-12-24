//! BGRA frames to NV12 for the encoder, scaled on the GPU by the D3D11 video processor: full-range sRGB in, BT.709
//! limited range out, which is what the client's decoder assumes (`RGBColor(videoRangeY:)` on the Mac).

use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT_NV12,
    DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::core::{Error, Interface, Result};

/// Converts frames of one input size to NV12 textures of one output size, into numbered slots that the stream hands
/// out (some are in the encoder, one waits to be sent, one keeps the last frame sent). Which part of the input goes
/// where in the output is given with each frame: the output can be a canvas larger than the content (W-37). The
/// textures are the output padded to the encoder's size step (W-115): what the output leaves out is background, and the
/// encoder's SPS crops it off.
pub struct Converter {
    context: ID3D11VideoContext,
    device: ID3D11VideoDevice,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    pub input_width: u32,
    pub input_height: u32,
    /// The picture the client sees (`padded_size` of it is the textures' size).
    pub output_width: u32,
    pub output_height: u32,
}

pub const SLOTS: usize = 6;

impl Converter {
    pub fn new(
        device: &ID3D11Device,
        input: (u32, u32),
        output: (u32, u32),
        size_step: u32,
        frame_rate: u32,
    ) -> Result<Self> {
        let picture = output;
        let output = crate::encoding::padded_size(picture, size_step);
        let video_device: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext = unsafe { device.GetImmediateContext()? }.cast()?;
        let rate = DXGI_RATIONAL { Numerator: frame_rate.max(1), Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: input.0,
            InputHeight: input.1,
            OutputFrameRate: rate,
            OutputWidth: output.0,
            OutputHeight: output.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content)? };
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0)? };
        let full_output = RECT { left: 0, top: 0, right: output.0 as i32, bottom: output.1 as i32 };
        unsafe {
            context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&full_output));
            if let Ok(context1) = context.cast::<ID3D11VideoContext1>() {
                context1.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
                context1.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: output.0,
            Height: output.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
        };
        let mut outputs = Vec::with_capacity(SLOTS);
        for _ in 0..SLOTS {
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
            let texture = texture.ok_or_else(|| Error::from(E_FAIL))?;
            let mut view = None;
            unsafe { video_device.CreateVideoProcessorOutputView(&texture, &enumerator, &view_desc, Some(&mut view))? };
            outputs.push((texture, view.ok_or_else(|| Error::from(E_FAIL))?));
        }
        Ok(Self {
            context,
            device: video_device,
            enumerator,
            processor,
            outputs,
            input_width: input.0,
            input_height: input.1,
            output_width: picture.0,
            output_height: picture.1,
        })
    }

    pub fn texture(&self, slot: usize) -> ID3D11Texture2D {
        self.outputs[slot].0.clone()
    }

    /// Converts the `source` area of `texture` (a capture frame's, which can be larger than its content) into the
    /// `dest` area of the NV12 texture of `slot`. What `dest` leaves out of the output is filled with `background`
    /// (red, green, blue; black without it).
    pub fn convert(
        &self,
        texture: &ID3D11Texture2D,
        slot: usize,
        source: RECT,
        dest: RECT,
        background: Option<[u8; 3]>,
    ) -> Result<()> {
        let [red, green, blue] = background.unwrap_or([0, 0, 0]).map(|value| f32::from(value) / 255.0);
        let color = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: red, G: green, B: blue, A: 1.0 } },
        };
        unsafe {
            self.context.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&source));
            self.context.VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&dest));
            self.context.VideoProcessorSetOutputBackgroundColor(&self.processor, false, &color);
        }
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
            },
        };
        let mut input: Option<ID3D11VideoProcessorInputView> = None;
        unsafe { self.device.CreateVideoProcessorInputView(texture, &self.enumerator, &input_desc, Some(&mut input))? };
        let (_, view) = &self.outputs[slot];
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: std::mem::ManuallyDrop::new(input),
            ..Default::default()
        };
        let mut streams = [stream];
        let result = unsafe { self.context.VideoProcessorBlt(&self.processor, view, 0, &streams) };
        // The view was handed over in a ManuallyDrop; release it here.
        unsafe { std::mem::ManuallyDrop::drop(&mut streams[0].pInputSurface) };
        result
    }
}
