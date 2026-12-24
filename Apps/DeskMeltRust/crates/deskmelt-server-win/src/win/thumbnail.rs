//! One frame of a window as a JPEG for the client's window list (`requestThumbnail`).

use std::sync::mpsc;
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Error, Result, factory};

use super::catalog::Source;
use super::d3d;
use super::window;
use crate::image;

/// A device for thumbnails, made once per worker thread (its thread must have initialized WinRT).
pub struct Thumbnailer {
    device: ID3D11Device,
    winrt: IDirect3DDevice,
}

impl Thumbnailer {
    pub fn new() -> Result<Self> {
        let device = d3d::create_device()?;
        let winrt = d3d::winrt_device(&device)?;
        Ok(Self { device, winrt })
    }

    /// A lossless PNG of the window or display at its own size (`requestScreenshot`). Fails for windows that send no
    /// frame within a second (minimized ones).
    pub fn png(&self, source: Source) -> Result<Vec<u8>> {
        let bgra = self.capture(source)?;
        image::png_from_bgra(bgra.width, bgra.height, &bgra.pixels).map_err(|error| Error::new(E_FAIL, error.to_string()))
    }

    /// A JPEG at most `max_pixel_size` on its longer side. Fails for windows that send no frame within a second
    /// (minimized ones).
    pub fn jpeg(&self, source: Source, max_pixel_size: u32) -> Result<Vec<u8>> {
        let bgra = self.capture(source)?;
        let (width, height) = image::fitted_size(bgra.width, bgra.height, max_pixel_size);
        let pixels = image::downscale_bgra(bgra.width, bgra.height, &bgra.pixels, width, height);
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 70)
            .encode(&pixels, width as u16, height as u16, jpeg_encoder::ColorType::Bgra)
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        Ok(jpeg)
    }

    /// One frame of `source` as BGRA, at the size of the source.
    fn capture(&self, source: Source) -> Result<d3d::BgraImage> {
        let item = capture_item(source)?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &self.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIncludeSecondaryWindows(true);
        let (sender, receiver) = mpsc::channel();
        pool.FrameArrived(&TypedEventHandler::new(move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
            let frame = pool.ok()?.TryGetNextFrame()?;
            let _ = sender.send(frame);
            Ok(())
        }))?;
        session.StartCapture()?;
        let frame = receiver.recv_timeout(Duration::from_secs(1));
        let _ = session.Close();
        let _ = pool.Close();
        let frame = frame.map_err(|_| Error::new(E_FAIL, "no frame within a second"))?;
        let content = frame.ContentSize()?;
        let texture = d3d::texture(&frame.Surface()?)?;
        d3d::read_bgra(&self.device, &texture, content.Width as u32, content.Height as u32)
    }
}

/// The capture item of a window or a display.
pub fn capture_item(source: Source) -> Result<GraphicsCaptureItem> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    match source {
        Source::Window(hwnd) => unsafe { interop.CreateForWindow(window::hwnd(hwnd)) },
        Source::Display(monitor) => unsafe { interop.CreateForMonitor(HMONITOR(monitor as *mut _)) },
    }
}
