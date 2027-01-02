//! The bridge between the Android app (Kotlin, Jetpack Compose) and `dm-client-core`, exposed through UniFFI
//! (proc-macro mode, no UDL). Kotlin bindings are generated from the built library by `scripts/build-android.sh`.
//!
//! Plan and decisions: `docs/plan/android-client-plan.md` (A-01).

mod audio;
mod close_button;
#[cfg(target_os = "android")]
mod native_bridge;
mod key_remap_api;
mod key_remap_store;
mod keyboard_diagram;
mod keyboards;
mod key_recorder;
pub mod key_replay;
mod keys;
mod menus;
mod pad;
mod palette_edit;
mod cursors;
mod dialogs;
mod file_transfer;
mod palette_store;
mod pointer_feedback;
mod remote_inbox;
mod screen_keyboard;
mod server_kind;
mod server_view;
mod session;
mod settings;
mod settings_thumbnail;
mod stage_geometry;
mod stage_input;
mod stage_input_state;
mod stage_menu;
mod stage_share;
mod stage_viewport;
mod store;
mod touch;
mod video;
mod virtual_pad;
mod widgets;
mod window_sizes;

pub use keys::{FloatingLayout, ModifierCap, PaletteCap, floating_palette_center, floating_palette_position, palette_app_key};
pub use pad::AndroidPad;
pub use screen_keyboard::{ScreenKey, ScreenKeyRole, ScreenKeyboardKind, ScreenKeyboardLayout, ScreenKeyboardState, ScreenKeyboardStyle, ScreenWheelDrag, StageSplit};
pub use palette_edit::{GamepadControlInfo, GamepadProfileInfo, PaletteAssignmentInfo, PaletteKeyInfo, PaletteKeyKind, PaletteKeyOption, PaletteKeyOptions, PaletteKeySpec, PalettePresetInfo};
pub use cursors::CursorSprite;
pub use dialogs::{DialogInfo, dialog_rect};
pub use file_transfer::{TransferItem, TransferState, TransferSummary};
pub use remote_inbox::{ClipboardPayload, PictureResult, RemoteNotificationItem};
pub use session::*;
pub use stage_viewport::{MapInfo, Pair, StageViewport, ViewFrame};
pub use stage_geometry::{StageRect, stage_content_rect};
pub use stage_input::{StageButton, StageInput, mac_key_code_for_android};
pub use store::{PairingCodeVault, PairingLinkInfo, SavedServerEntry, ServerLibrary, parse_pairing_link};
pub use audio::AudioSummary;
pub use touch::{ClickCounter, GlideStep, ScrollGlide, VirtualCursor, remote_points_per_view_point, start_scroll_glide};
pub use video::DecoderSummary;
pub use keyboard_diagram::{DiagramKey, DiagramLayout, DiagramRect, keyboard_diagram_keys, keyboard_diagram_row_count, keyboard_diagram_units_wide};
pub use settings_thumbnail::{ThumbnailShape, gamepad_locator_control_at, gamepad_locator_shapes, settings_thumbnail_height, settings_thumbnail_role_rgb, settings_thumbnail_shapes, settings_thumbnail_width};
pub use virtual_pad::{
    VirtualPadElement, VirtualPadKind, VirtualPadPress, VirtualPadTouches, virtual_pad_elements, virtual_pad_gap, virtual_pad_height,
    virtual_pad_stick_scale, virtual_pad_width,
};

uniffi::setup_scaffolding!();

/// Sends the Rust `log` lines to logcat (tag `DeskMelt`); a no-op off Android and when called again.
#[uniffi::export]
pub fn init_logging() {
    #[cfg(target_os = "android")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            android_logger::init_once(
                android_logger::Config::default().with_tag("DeskMelt").with_max_level(log::LevelFilter::Info),
            );
        });
    }
}

/// The name, without the extension, of a saved window picture: `DeskMelt <window> 2026-11-05 17.30.12`, as the desktop
/// clients name it. `when` is year, month, day, hour, minute, second; a shorter list is read as zeros.
#[uniffi::export]
pub fn picture_file_stem(name: String, when: Vec<u16>) -> String {
    let mut parts = [0u16; 6];
    for (slot, value) in parts.iter_mut().zip(when) {
        *slot = value;
    }
    dm_client_core::picture_name::picture_file_stem(&name, parts)
}

/// The wire protocol version this build speaks (`dm_protocol::PROTOCOL_VERSION`): the server refuses another one.
#[uniffi::export]
pub fn protocol_version() -> u16 {
    dm_protocol::PROTOCOL_VERSION
}

/// A one-line description of the Rust side, shown by the app so that a build can be told apart (Phase 0).
#[uniffi::export]
pub fn core_version() -> String {
    format!("dm-android {} (protocol {})", env!("CARGO_PKG_VERSION"), dm_protocol::PROTOCOL_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_protocol_version_of_dm_protocol() {
        assert_eq!(protocol_version(), dm_protocol::PROTOCOL_VERSION);
    }

    #[test]
    fn core_version_names_the_protocol() {
        let text = core_version();
        assert!(text.starts_with("dm-android "), "{text}");
        assert!(text.contains(&format!("protocol {}", dm_protocol::PROTOCOL_VERSION)), "{text}");
    }
}
