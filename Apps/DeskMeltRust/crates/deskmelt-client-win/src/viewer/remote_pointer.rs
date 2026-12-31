//! The server's pointer over the video while another client moves it with "Controls Only" (W-137): the picture never has it,
//! and this PC's own pointer is somewhere else. A visual of its own between the video and the overlay, so that a move only
//! changes its transform: neither the picture nor the overlay is drawn again.

use dm_protocol::{CursorImage, NormalizedPoint, Rect};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, IDCompositionDesktopDevice, IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1};
use windows::core::{IUnknown, Interface, Result};
use windows_numerics::Matrix3x2;

/// The server's cursor as the visual has it, in the pixels of its PNG.
struct Shape {
    image: CursorImage,
    pixels: (u32, u32),
    _chain: IDXGISwapChain1,
}

pub struct RemotePointer {
    visual: IDCompositionVisual2,
    /// Where the pointer is on the window's picture; None while it is not drawn.
    position: Option<NormalizedPoint>,
    /// Where this PC's pointer was (screen) when the other one came: until it is somewhere else, Windows only repeats it.
    local: (i32, i32),
    shape: Option<Shape>,
    is_shown: bool,
}

impl RemotePointer {
    pub fn new(dcomp: &IDCompositionDesktopDevice) -> Result<Self> {
        let visual = unsafe { dcomp.CreateVisual()? };
        unsafe { visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)? };
        Ok(Self { visual, position: None, local: (0, 0), shape: None, is_shown: false })
    }

    pub fn visual(&self) -> &IDCompositionVisual2 {
        &self.visual
    }

    pub fn position(&self) -> Option<NormalizedPoint> {
        self.position
    }

    /// `local`: where this PC's own pointer is on the screen.
    pub fn set_position(&mut self, position: Option<NormalizedPoint>, local: (i32, i32)) {
        if self.position.is_none() {
            self.local = local;
        }
        self.position = position;
    }

    /// Windows says that this PC's pointer is where it was all along (a window changed under it).
    pub fn is_repeat(&self, local: (i32, i32)) -> bool {
        self.position.is_some() && self.local == local
    }

    /// Puts the cursor where `rect` (the client area's pixels) says, given its hot spot's place on the window and its size there;
    /// the caller commits the composition. The picture of the cursor is only made for a pointer that is shown.
    pub fn place(&mut self, device: &ID3D11Device, image: Option<&CursorImage>, rect: impl Fn(NormalizedPoint, &CursorImage) -> Rect) -> Result<()> {
        let (Some(position), Some(image)) = (self.position, image) else {
            if std::mem::take(&mut self.is_shown) {
                unsafe { self.visual.SetContent(None::<&IUnknown>)? };
            }
            return Ok(());
        };
        let is_new = self.shape.as_ref().is_none_or(|shape| shape.image != *image);
        if is_new {
            self.shape = Some(make_shape(device, image)?);
        }
        let Some(shape) = &self.shape else { return Ok(()) };
        let rect = rect(position, image);
        let transform = Matrix3x2 {
            M11: (rect.size.width / f64::from(shape.pixels.0)) as f32,
            M12: 0.0,
            M21: 0.0,
            M22: (rect.size.height / f64::from(shape.pixels.1)) as f32,
            M31: rect.origin.x.round() as f32,
            M32: rect.origin.y.round() as f32,
        };
        unsafe {
            self.visual.SetTransform2(&transform)?;
            if is_new || !self.is_shown {
                self.visual.SetContent(&shape._chain)?;
            }
        }
        self.is_shown = true;
        Ok(())
    }
}

fn make_shape(device: &ID3D11Device, image: &CursorImage) -> Result<Shape> {
    let picture = dm_core::png::decode_rgba(&image.png, |width, height| width.max(height) <= 1024)
        .map_err(|error| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("{error:?}")))?;
    let pixels = (picture.width as u32, picture.height as u32);
    let bgra = premultiplied_bgra(&picture.rgba);
    unsafe {
        let adapter: IDXGIAdapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
        let factory: IDXGIFactory2 = adapter.GetParent()?;
        let chain = super::swap_chain(&factory, device, pixels, true)?;
        let buffer: ID3D11Texture2D = chain.GetBuffer(0)?;
        device.GetImmediateContext()?.UpdateSubresource(&buffer, 0, None, bgra.as_ptr().cast(), pixels.0 * 4, 0);
        chain.Present(0, DXGI_PRESENT(0)).ok()?;
        Ok(Shape { image: image.clone(), pixels, _chain: chain })
    }
}

/// Straight RGBA as the composition takes it.
fn premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(rgba.len());
    for &[red, green, blue, alpha] in rgba.as_chunks::<4>().0 {
        let times = |value: u8| ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8;
        output.extend_from_slice(&[times(blue), times(green), times(red), alpha]);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32) -> CursorImage {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[200, 100, 50, 128].repeat((width * height) as usize)).unwrap();
        CursorImage { png: bytes, size: dm_protocol::Size::new(f64::from(width) / 2.0, f64::from(height) / 2.0), hot_spot: dm_protocol::Point { x: 0.0, y: 0.0 } }
    }

    /// The real composition takes the cursor, another one and its going away (it needs the signed-in desktop, as the other `native_` tests; no window is shown).
    #[test]
    fn native_pointer_comes_moves_and_goes_on_a_real_composition() {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice};
        let mut device = None;
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, None).unwrap();
        }
        let device: ID3D11Device = device.unwrap();
        let dcomp: IDCompositionDesktopDevice =
            unsafe { windows::Win32::Graphics::DirectComposition::DCompositionCreateDevice3(&device.cast::<IDXGIDevice>().unwrap()).unwrap() };
        let mut pointer = RemotePointer::new(&dcomp).unwrap();
        let rect = |position: NormalizedPoint, image: &CursorImage| Rect::new(position.x * 100.0, position.y * 100.0, image.size.width, image.size.height);
        let (arrow, beam) = (image(24, 32), image(10, 40));
        pointer.place(&device, Some(&arrow), rect).unwrap();
        assert!(!pointer.is_shown && pointer.shape.is_none(), "nothing is made for a pointer that is not there");
        pointer.set_position(Some(NormalizedPoint { x: 0.5, y: 0.5 }), (7, 8));
        pointer.place(&device, None, rect).unwrap();
        assert!(!pointer.is_shown, "the server has sent no cursor yet");
        for (cursor, pixels) in [(&arrow, (24, 32)), (&beam, (10, 40)), (&beam, (10, 40))] {
            pointer.place(&device, Some(cursor), rect).unwrap();
            assert!(pointer.is_shown);
            assert_eq!(pointer.shape.as_ref().unwrap().pixels, pixels);
        }
        unsafe { dcomp.Commit().unwrap() };
        // Windows repeats where this PC's mouse is; the other client's moves do not change what counts as a repeat.
        pointer.set_position(Some(NormalizedPoint { x: 0.6, y: 0.5 }), (9, 9));
        assert!(pointer.is_repeat((7, 8)) && !pointer.is_repeat((9, 9)));
        pointer.set_position(None, (9, 9));
        assert!(!pointer.is_repeat((9, 9)));
        pointer.place(&device, Some(&beam), rect).unwrap();
        assert!(!pointer.is_shown);
    }

    #[test]
    fn the_cursor_is_premultiplied_and_in_the_order_of_the_swap_chain() {
        assert_eq!(premultiplied_bgra(&[255, 100, 0, 255, 200, 100, 50, 128, 9, 9, 9, 0]), [0, 100, 255, 255, 25, 50, 100, 128, 0, 0, 0, 0]);
    }
}
