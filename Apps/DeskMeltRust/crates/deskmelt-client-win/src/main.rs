//! DeskMelt for Windows (G-35, Phase 15). Not finished: see `docs/plan/windows-client-plan.md`.
// A GUI program: no console window of its own (nobody sees one when it is started from Explorer or a task).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("deskmelt runs on Windows.");
}

#[cfg(windows)]
mod add_server;
#[cfg(windows)]
mod app_icon;
#[cfg(windows)]
mod code_boxes;
#[cfg(windows)]
mod dark_combo;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod gamepad;
#[cfg(windows)]
mod key_remap;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod cli;
#[cfg(windows)]
mod client_menu;
/// The dark popup menus, shared with the server (G-83 J).
#[cfg(windows)]
use dm_win::menu_theme;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod history;
#[cfg(windows)]
mod main_window;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod onboarding;
#[cfg(windows)]
mod picture;
#[cfg(windows)]
mod peer_discovery;
#[cfg(windows)]
mod setting_picture;
#[cfg(windows)]
mod settings_d2d;
#[cfg(windows)]
mod settings_window;
#[cfg(windows)]
mod single_instance;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod text_prompt;
#[cfg(windows)]
mod unlock;
#[cfg(windows)]
mod viewer;
#[cfg(windows)]
mod widget_panel;
#[cfg(windows)]
mod widget_picker;

/// Without a console of its own the program has no standard output or error. When it is started from a terminal, join
/// that terminal so that `--help` and command-line errors still show there. A stream that was redirected (a file, a
/// pipe) already has a handle and is left alone; nothing happens when there is no parent console.
///
/// `AttachConsole` replaces the standard handles with the console's, also the ones a shell redirected (`cmd`'s
/// `2> err.txt` or `| findstr`; seen on windows-pc, 2026-11-21), so the handles are read before it and put back after it.
#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::core::w;
    unsafe {
        let redirected = |stream: STD_HANDLE| -> Option<HANDLE> {
            GetStdHandle(stream).ok().filter(|handle| !handle.is_invalid() && *handle != INVALID_HANDLE_VALUE)
        };
        let streams = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|stream| (stream, redirected(stream)));
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        for (stream, original) in streams {
            if let Some(handle) = original {
                let _ = SetStdHandle(stream, handle);
            } else if let Ok(console) =
                CreateFileW(w!("CONOUT$"), GENERIC_WRITE.0, FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None)
            {
                let _ = SetStdHandle(stream, console);
            }
        }
    }
}

#[cfg(windows)]
fn main() {
    attach_parent_console();
    std::process::exit(app::run());
}
