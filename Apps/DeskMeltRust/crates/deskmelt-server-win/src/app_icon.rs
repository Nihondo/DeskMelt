//! The application icon (`resources/deskmelt.ico`, made by `scripts/make-windows-icon.sh`): picking the frame that fits
//! the size the shell asks for. The notification area wants `SM_CXSMICON` at the monitor's DPI (16 to 48 px), and a frame
//! shrunk by the system looks worse than one drawn for that size (`dm_core::app_icon`).

/// The icon file, embedded; also the exe's icon on MinGW builds (`build.rs`).
pub const ICO: &[u8] = include_bytes!("../resources/deskmelt.ico");

pub use dm_core::app_icon::frame_for;

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_SIGNATURE: [u8; 4] = [0x89, b'P', b'N', b'G'];

    #[test]
    fn the_embedded_icon_has_every_tray_size_as_png() {
        for size in [16, 20, 24, 32, 40, 48] {
            let frame = frame_for(ICO, size).expect("frame");
            assert_eq!(frame[..4], PNG_SIGNATURE, "{size}");
            let width = u32::from_be_bytes(frame[16..20].try_into().unwrap());
            assert_eq!(width, size);
        }
    }
}
