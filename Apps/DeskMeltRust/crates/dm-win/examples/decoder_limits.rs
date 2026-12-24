//! `decoder_limits`: which picture sizes this machine's Direct3D 11 video decoders (DXVA, what the Windows client's Media
//! Foundation decoder uses) accept for HEVC and H.264. It lists the decoder profiles, then asks the driver for a decoder
//! configuration at a few sizes (`GetVideoDecoderConfigCount`: no configuration means the size is not supported).
//!
//! Whether the Windows client should report such a limit in its hello (`Hello.maxVideoWidth` / `maxVideoHeight`, G-59) is
//! decided from this output. Read-only: it creates a device and asks questions, nothing is decoded or changed.

#[cfg(windows)]
fn main() {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_DECODER_PROFILE_H264_VLD_NOFGT, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10,
        D3D11_VIDEO_DECODER_DESC, ID3D11VideoDevice,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};
    use windows::core::{GUID, Interface};

    const SIZES: [(u32, u32); 9] = [
        (1280, 720),
        (1920, 1080),
        (1920, 1088),
        (2560, 1440),
        (3840, 2160),
        (4096, 2176),
        (5120, 2880),
        (7680, 4320),
        (8192, 4320),
    ];

    let device = match dm_win::d3d::create_device() {
        Ok(device) => device,
        Err(error) => return println!("no hardware Direct3D 11 device: {error}"),
    };
    let adapter = unsafe {
        device
            .cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>()
            .and_then(|dxgi| dxgi.GetAdapter())
            .and_then(|adapter| adapter.GetDesc())
            .map(|desc| String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string())
            .unwrap_or_else(|error| format!("(adapter unknown: {error})"))
    };
    println!("adapter: {adapter}");
    let Ok(video) = device.cast::<ID3D11VideoDevice>() else { return println!("the device has no video decoder interface") };

    let count = unsafe { video.GetVideoDecoderProfileCount() };
    println!("{count} decoder profiles");
    let profiles: Vec<GUID> = (0..count).filter_map(|index| unsafe { video.GetVideoDecoderProfile(index).ok() }).collect();

    let named = [
        ("HEVC Main", D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12),
        ("HEVC Main10", D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010),
        ("H.264", D3D11_DECODER_PROFILE_H264_VLD_NOFGT, DXGI_FORMAT_NV12),
    ];
    for (name, profile, format) in named {
        if !profiles.contains(&profile) {
            println!("{name}: no decoder profile");
            continue;
        }
        let format_ok = unsafe { video.CheckVideoDecoderFormat(&profile, format) }.map(|ok| ok.as_bool()).unwrap_or(false);
        let mut line = format!("{name}: format {}", if format_ok { "ok" } else { "refused" });
        let mut largest = None;
        for (width, height) in SIZES {
            let desc = D3D11_VIDEO_DECODER_DESC { Guid: profile, SampleWidth: width, SampleHeight: height, OutputFormat: format };
            let configs = unsafe { video.GetVideoDecoderConfigCount(&desc) }.unwrap_or(0);
            line.push_str(&format!(" | {width}x{height}: {}", if configs > 0 { "yes" } else { "no" }));
            if configs > 0 {
                largest = Some((width, height));
            }
        }
        println!("{line}");
        println!("{name}: largest of those sizes accepted: {largest:?}");
    }
}

#[cfg(not(windows))]
fn main() {
    println!("decoder_limits runs on Windows only");
}
