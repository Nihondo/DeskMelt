//! Windows APIs used by the server.

/// Injected input, shared with the elevated input helper (W-136).
pub use dm_win::input;

pub mod app;
pub mod apps;
pub mod caret;
pub mod catalog;
pub mod clipboard;
pub mod clock;
pub mod convert;
pub mod credential;
pub mod cursor;
pub mod d3d;
pub mod display;
pub mod drag_catcher;
pub mod drop_source;
pub mod elements;
pub mod elevated_control;
pub mod encoder;
pub mod instance_lock;
pub mod known_folder;
pub mod log;
pub mod loopback;
pub mod menu;
pub mod notifications;
pub mod pairing_qr;
pub mod pairing_short_code;
pub mod power;
pub(crate) mod runtime;
pub mod session_state;
pub mod settings_d2d;
pub mod settings_window;
pub mod setup_window;
pub mod startup;
pub mod tailscale;
pub mod thumbnail;
pub mod tracker;
pub mod tray;
pub mod tray_panel;
pub mod update_approval;
pub mod vigem;
pub mod window;
