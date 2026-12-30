//! DeskMelt Input Service (W-136): lets the DeskMelt Server, which runs with the user's rights, put input into windows of apps
//! that run as administrator. Optional, installed by an administrator, and used only when the server's settings allow it.
//!
//! - `--install-service --server PATH` (elevated): copies this exe to Program Files, registers PATH (the server's exe) as the
//!   only program that may use it, and registers and starts the service. Again after the server's exe changed.
//! - `--uninstall-service` (elevated): stops and removes the service, its files and its registration.
//! - no arguments, started by Windows: the service. It keeps one helper in the session at the PC's screen (`service`).
//! - `--helper SESSION USER-SID`, started by the service: the helper, which takes the server's requests (`helper`).
//!
//! Log: `input-service.log` beside the installed exe. Design: `docs/plan/w136-elevated-input-design-20261230.md`.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod arguments;
#[cfg_attr(not(windows), allow(dead_code))]
mod placement;

#[cfg(windows)]
mod helper;
#[cfg(windows)]
mod identity;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod service;

#[cfg(not(windows))]
fn main() {
    eprintln!("DeskMelt Input Service runs on Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    use arguments::Command;

    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let result = match arguments::parse(&arguments) {
        Some(Command::Service) => {
            install::open_log();
            service::run()
        }
        Some(Command::Helper(placement)) => {
            install::open_log();
            helper::run(&placement)
        }
        Some(Command::Install { server }) => install::install(&server),
        Some(Command::Uninstall) => install::uninstall(),
        None => Err(std::io::Error::other(arguments::USAGE)),
    };
    if let Err(error) = result {
        dm_win::log!("input service: {error}");
        std::process::exit(1);
    }
}
