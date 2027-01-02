//! The parts of the DeskMelt client that do not depend on the operating system (the Windows client, G-35): the
//! connection to a server, settings, saved servers, the statistics overlay, key translation and audio playout policy.
//! They build and test on the Mac as well as on Windows; the Windows client (`deskmelt-client-win`) adds the windows,
//! the decoder, the audio device and the rest of Win32.
//!
//! Most of it is a port of `Packages/DeskMeltKit` (`DMClient`, `DMInput`, `DMAudio`, `DMTransport`); the doc comment of
//! each module names its Swift original, and the unit tests are the Swift tests where there are some.

pub mod app_icon_cache;
pub mod app_list;
pub mod app_launch;
pub mod client_menu;
pub mod client_history;
pub mod clock;
pub mod composition;
pub mod connection;
pub mod control_follow;
pub mod decode_recovery;
pub mod dialog_frame;
pub mod dragout;
pub mod driver;
pub mod fold_layout;
pub mod gamepad_channel;
pub mod gamepad_merge;
pub mod gamepad_pump;
pub mod gamepad_keys;
pub mod gamepad_locator;
pub mod hardware_keys;
pub mod jitter;
pub mod keyboard_diagram;
pub mod keyboard_identification;
pub mod key_palette;
pub mod key_palette_picker_selection;
pub mod key_recording;
pub mod key_recording_trigger;
mod key_palette_json;
pub mod key_remap;
pub mod key_remap_store;
pub mod keys;
pub mod local_ime_keys;
pub mod localized;
pub mod long_press_ring_preview;
pub mod mac_close_button;
pub mod child_stage;
pub mod main_view;
pub mod mcp_setup;
pub mod main_navigation;
pub mod peer_discovery;
pub mod picture_name;
pub mod menu;
pub mod menu_shape;
pub mod minimize;
pub mod on_screen_keyboard_input;
pub mod on_screen_keyboard_layout;
pub mod onboarding;
pub mod playback;
pub mod pointer_feedback_state;
pub mod reconnect;
pub mod refresh_throttle;
pub mod overlay;
pub mod saved_servers;
pub mod session_status;
/// The table moved to dm-core so that the Windows server can draw the same pictures (G-83 E1, 2026-12-07).
pub use dm_core::settings_thumbnail;
pub mod server_color;
pub mod sidebar_layout;
pub mod settings;
pub mod settings_form;
pub use dm_core::settings_scroll;
pub mod size_ledger;
pub mod stage_activity;
pub mod stage_input_state;
pub mod stage_menu_layout;
pub mod stats_idle;
pub mod stats_meter;
pub mod touch;
pub mod transfer_list;
pub mod transfers;
pub mod viewport;

pub mod window_list;
pub mod window_status;

pub mod window_activity;
pub mod window_close_action;
pub mod wheel;
pub mod wheel_drag;
pub mod widget_overlay_layout;
pub mod widget_refresh;
pub mod widget_selection;
pub mod window_controls;
pub mod video_geometry;
pub mod virtual_gamepad;
pub mod virtual_gamepad_touches;
