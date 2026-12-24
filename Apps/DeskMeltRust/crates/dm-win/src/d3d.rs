//! Direct3D 11: a hardware device that can run the video processor and share BGRA surfaces.

use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_DECODER_PROFILE_H264_VLD_FGT,
    D3D11_DECODER_PROFILE_H264_VLD_NOFGT, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10,
    D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11Multithread, ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{Error, GUID, Interface, Result};

/// The device with BGRA and video support, in multithread-protected mode (the decoders and the windows use it from
/// different threads).
pub fn create_device() -> Result<ID3D11Device> {
    create_device_with(true)
}

/// The device with BGRA and video support; `multithread_protected` as the user needs it (the client's decoders and
/// windows share it across threads; the server's capture and encoder each keep their own on one thread).
pub fn create_device_with(multithread_protected: bool) -> Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    let device = device.ok_or_else(|| Error::from(E_FAIL))?;
    if multithread_protected {
        let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
    }
    Ok(device)
}

/// The DXGI adapter's friendly description (for example `Intel(R) Iris(R) Xe Graphics`), or `None` on failure.
pub fn adapter_name(device: &ID3D11Device) -> Option<String> {
    let dxgi: IDXGIDevice = device.cast().ok()?;
    let adapter = unsafe { dxgi.GetAdapter() }.ok()?;
    let desc = unsafe { adapter.GetDesc() }.ok()?;
    let len = desc.Description.iter().position(|&unit| unit == 0).unwrap_or(desc.Description.len());
    let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Whether the GPU advertises hardware DXVA/D3D11 video decoding for H.264.
pub fn supports_h264_hw_decode(device: &ID3D11Device) -> bool {
    supports_decoder_profile(device, &[D3D11_DECODER_PROFILE_H264_VLD_NOFGT, D3D11_DECODER_PROFILE_H264_VLD_FGT])
}

/// Whether the GPU advertises hardware DXVA/D3D11 video decoding for HEVC.
pub fn supports_hevc_hw_decode(device: &ID3D11Device) -> bool {
    supports_decoder_profile(device, &[D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10])
}

fn supports_decoder_profile(device: &ID3D11Device, wanted: &[GUID]) -> bool {
    let Ok(video) = device.cast::<ID3D11VideoDevice>() else {
        return false;
    };
    let count = unsafe { video.GetVideoDecoderProfileCount() };
    for index in 0..count {
        if let Ok(profile) = unsafe { video.GetVideoDecoderProfile(index) }
            && wanted.contains(&profile)
        {
            return true;
        }
    }
    false
}
