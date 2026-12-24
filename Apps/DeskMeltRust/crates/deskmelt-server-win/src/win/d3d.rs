//! Direct3D 11 for capture: one hardware device shared with Windows.Graphics.Capture (and later the video processor
//! and the encoder).

use windows::Graphics::DirectX::Direct3D11::{IDirect3DDevice, IDirect3DSurface};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::core::{Error, Interface, Result};

/// A hardware device that can share BGRA surfaces with capture and run the video processor (`dm_win::d3d`, without the
/// multithread protection the client needs).
pub fn create_device() -> Result<ID3D11Device> {
    dm_win::d3d::create_device_with(false)
}

/// The same device as Windows.Graphics.Capture wants it.
pub fn winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice> {
    let dxgi: IDXGIDevice = device.cast()?;
    unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()
}

/// The texture behind a captured frame's surface.
pub fn texture(surface: &IDirect3DSurface) -> Result<ID3D11Texture2D> {
    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
    unsafe { access.GetInterface() }
}

/// The width and height of a texture.
pub fn texture_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}

/// A BGRA image in memory: rows top to bottom, four bytes per pixel, no padding.
pub struct BgraImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Copies the top-left `width` x `height` of a BGRA texture to memory (slow: for thumbnails and frame inspection).
pub fn read_bgra(device: &ID3D11Device, texture: &ID3D11Texture2D, width: u32, height: u32) -> Result<BgraImage> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    desc.MiscFlags = 0;
    let (width, height) = (width.min(desc.Width), height.min(desc.Height));
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging))? };
    let staging = staging.ok_or_else(|| Error::from(E_FAIL))?;
    let context = unsafe { device.GetImmediateContext()? };
    unsafe { context.CopyResource(&staging, texture) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
    let row_bytes = width as usize * 4;
    let mut pixels = Vec::with_capacity(row_bytes * height as usize);
    for row in 0..height as usize {
        let start = unsafe { (mapped.pData as *const u8).add(row * mapped.RowPitch as usize) };
        pixels.extend_from_slice(unsafe { std::slice::from_raw_parts(start, row_bytes) });
    }
    unsafe { context.Unmap(&staging, 0) };
    Ok(BgraImage { width, height, pixels })
}
