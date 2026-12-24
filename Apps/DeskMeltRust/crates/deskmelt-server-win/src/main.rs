//! DeskMelt Server for Windows: shares windows of this PC with the Mac and iPad clients over Tailscale.
//!
//! `deskmelt-server.exe [--instance NAME] [--port N]`. Settings: `%APPDATA%\DeskMelt\<instance>\settings.json`;
//! log: `%LOCALAPPDATA%\DeskMelt\<instance>\server.log`.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("DeskMelt Server runs on Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;
    use std::sync::Arc;

    use deskmelt_server::config::{self, InstanceArguments, Settings};
    use deskmelt_server::log;
    use deskmelt_server::server::{self, Server};
    use deskmelt_server::win::{log as server_log, tray, window};

    let arguments = InstanceArguments::parse(&std::env::args().skip(1).collect::<Vec<_>>());
    let folder = |variable: &str| {
        std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("DeskMelt")
    };
    server_log::open(&folder("LOCALAPPDATA").join(arguments.folder_name()).join("server.log"));
    log!("DeskMelt Server {} starting (instance {})", env!("CARGO_PKG_VERSION"), arguments.folder_name());
    let Some(_instance_lock) = deskmelt_server::win::instance_lock::claim(arguments.folder_name()) else {
        log!("instance {} is already running; quitting", arguments.folder_name());
        std::process::exit(0);
    };
    if let Err(error) = window::become_dpi_aware() {
        log!("cannot become per-monitor DPI aware: {error}");
    }
    let settings_path = config::settings_path(&folder("APPDATA"), &arguments);
    let settings = match Settings::load_or_create(&settings_path) {
        Ok(settings) => settings,
        Err(error) => {
            log!("cannot save the settings at {}: {error}", settings_path.display());
            Settings::default()
        }
    };
    // First-run setup guide (matching Mac `ServerController.opensSetupAtLaunch`): opens automatically until
    // "Done" is clicked, except for named test instances (`--instance`) and `-DMNoWelcome`.
    let opens_setup = config::opens_setup_at_launch(&settings, &arguments);
    let encoding_capabilities = deskmelt_server::win::encoder::capabilities();
    let server = Arc::new(Server::new(arguments, settings_path, settings, encoding_capabilities));
    let wanted = Arc::downgrade(&server);
    let changed = Arc::downgrade(&server);
    deskmelt_server::win::clipboard::start(
        move || wanted.upgrade().is_some_and(|server| server.has_listeners()),
        move |content| {
            if let Some(server) = changed.upgrade() {
                server.broadcast(dm_protocol::ControlMessage::Clipboard { value: content });
            }
        },
    );
    let wanted = Arc::downgrade(&server);
    let changed = Arc::downgrade(&server);
    deskmelt_server::win::cursor::start(
        move || wanted.upgrade().is_some_and(|server| server.has_listeners()),
        move |cursor| {
            if let Some(server) = changed.upgrade() {
                server.broadcast(dm_protocol::ControlMessage::Cursor { value: cursor });
            }
        },
    );
    let wanted = Arc::downgrade(&server);
    let changed = Arc::downgrade(&server);
    deskmelt_server::win::notifications::start(
        move || wanted.upgrade().is_some_and(|server| server.wants_notifications()),
        move |notification| {
            if let Some(server) = changed.upgrade() {
                server.broadcast_notification(dm_protocol::ControlMessage::RemoteNotification { value: notification });
            }
        },
    );
    // Like the Mac server: the tray panel and the settings say why, and a port changed there is used after a restart.
    if let Err(error) = server::listen(server.clone()) {
        log!("cannot listen on port {}: {error}", server.port());
        server.set_listen_error(error.to_string());
    }
    let power = match deskmelt_server::win::power::start(Arc::downgrade(&server)) {
        Ok(power) => Some(power),
        Err(error) => { log!("cannot start power prevention: {error}"); None }
    };
    if let Err(error) = tray::run(server, opens_setup) {
        log!("tray failed: {error}");
    }
    drop(power);
    log!("stopped");
}
