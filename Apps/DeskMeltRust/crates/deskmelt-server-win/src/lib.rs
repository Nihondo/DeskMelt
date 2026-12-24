//! DeskMelt Server for Windows (`docs/windows-wise-token.md`). The parts without Windows APIs (`app_icon`, `audio`, `close_button`, `panel_layout`, `clipboard`, `cursor`, `config`, `image`, `localization`, `menu`, `settings_form`) build
//! and test on the Mac too.

pub mod app_icon;
pub mod audio;
#[cfg(any(windows, test))]
mod close_button;
pub use dm_core::elements;
pub use dm_core::clipboard;
pub mod config;
pub mod encoding;
pub mod cursor;
pub mod image;
pub mod localization;
pub mod menu;
pub mod one_time_code;
pub mod panel_layout;
pub mod power;
pub mod settings_form;
pub mod settings_layout;

#[cfg(windows)]
pub mod server;
#[cfg(windows)]
pub mod win;
