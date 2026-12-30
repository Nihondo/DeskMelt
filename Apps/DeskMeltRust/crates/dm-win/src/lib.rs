//! Win32 helpers the Windows apps share (the server and the client, G-75 2026-11-30): the clipboard, the Tailscale CLI, the log
//! file, Credential Manager, the Direct3D device, DPI awareness, the light or dark look of their windows, and the
//! settings windows' Direct2D drawing and dark popup menus (G-83 J, 2026-12-07); and what the server shares with its elevated
//! input helper: injected input and their pipe (W-136, 2026-12-30).

#![cfg(windows)]

pub mod clipboard;
pub mod credential;
pub mod d2d;
pub mod d3d;
pub mod desktop;
pub mod disk;
pub mod dpi;
pub mod elevated_input;
pub mod elevated_permission;
pub mod input;
pub mod locale;
pub mod log;
pub mod menu_theme;
pub mod pipe;
pub mod system_info;
pub mod tailscale;
pub mod theme;
pub mod updater;
