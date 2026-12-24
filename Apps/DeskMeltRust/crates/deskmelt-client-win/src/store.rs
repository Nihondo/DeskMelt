//! Where the client keeps things: settings and saved servers as JSON under `%APPDATA%\DeskMelt\Client`, the log under
//! `%LOCALAPPDATA%\DeskMelt\Client`, pairing codes in Credential Manager (one item per `host:port`).

use std::path::PathBuf;

use dm_client_core::overlay::Language;
use dm_client_core::saved_servers::PairingCodeStore;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardType;

fn folder(variable: &str) -> PathBuf {
    let base = std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("DeskMelt").join("Client")
}

pub fn roaming() -> PathBuf {
    folder("APPDATA")
}

pub fn local() -> PathBuf {
    folder("LOCALAPPDATA")
}

pub fn settings_path() -> PathBuf {
    roaming().join("settings.json")
}

pub fn servers_path() -> PathBuf {
    roaming().join("servers.json")
}

/// The app icons kept between launches, a cache that may be deleted at any time (`history`, `dm_client_core::client_history`).
pub fn app_icons_path() -> PathBuf {
    local().join("AppIcons")
}

pub fn log_path() -> PathBuf {
    local().join("client.log")
}

/// Until W-108 the staging folders and the notification icons sat one level too deep, in
/// `%LOCALAPPDATA%\DeskMelt\Client\DeskMelt\Client`, and a large drag out left gigabytes there: that folder goes at start.
/// Its parent `…\Client\DeskMelt` is also where pictures are saved when Windows has no Pictures folder (`picture::save`),
/// so it goes only when nothing else is in it.
pub fn remove_misplaced_folder() {
    let parent = local().join("DeskMelt");
    let _ = std::fs::remove_dir_all(parent.join("Client"));
    let _ = std::fs::remove_dir(parent);
}

/// Pairing codes in Credential Manager, as `DeskMeltClient/host:port`.
pub struct CredentialCodes;

fn target(account: &str) -> String {
    dm_win::credential::pairing_code_target(account)
}

impl PairingCodeStore for CredentialCodes {
    fn read(&self, account: &str) -> Option<String> {
        dm_win::credential::read(&target(account))
    }

    fn write(&self, account: &str, code: &str) {
        if let Err(error) = dm_win::credential::write(&target(account), "DeskMelt", code) {
            dm_win::log!("cannot save the pairing code of {account}: {error}");
        }
    }

    fn delete(&self, account: &str) {
        dm_win::credential::delete(&target(account));
    }
}

/// The language of the user interface: the first of the user's UI languages that the client has (Japanese or English),
/// chosen as the server chooses its catalogs (`dm_core::localization::choose`); English when none is.
pub fn language() -> Language {
    Language::choosing(&dm_win::locale::preferred_ui_languages())
}

/// Whether Windows says the keyboard is a Japanese one (`GetKeyboardType`: 7 is Japanese). A PC with its own US keyboard
/// and an external Japanese one answers for the first (4); the keys of a Japanese keyboard settle it when they are
/// pressed (`KeyRouter::route`), and `keyboardLayout` in the settings sets it for good. (The raw input devices cannot
/// tell: a USB keyboard is type 81 whatever its layout.)
pub fn keyboard_is_japanese() -> bool {
    let kind = unsafe { GetKeyboardType(0) };
    dm_win::log!("keyboard type {kind} (7 is Japanese)");
    kind == 7
}

/// Whether apps are to be dark (Settings › Personalization › Colors).
pub fn is_dark_theme() -> bool {
    dm_win::theme::apps_use_dark_theme()
}

/// The local window history is independent of preferences and pairing data.
/// Launcher metadata has no pairing codes. The UUID is all a pinned shortcut carries.
pub fn load_launchers() -> dm_client_core::app_launch::Store {
    std::fs::read_to_string(roaming().join("app-launchers.json"))
        .map(|json| dm_client_core::app_launch::Store::from_json(&json)).unwrap_or_default()
}

pub fn save_launchers(launchers: &dm_client_core::app_launch::Store) -> std::io::Result<()> {
    save_launchers_at(launchers, &roaming().join("app-launchers.json"))
}

fn save_launchers_at(launchers: &dm_client_core::app_launch::Store, path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, launchers.to_json())?;
    std::fs::rename(temporary, path)
}

pub fn register_launcher(server_id: &str, bundle_id: &str, name: &str) -> Option<uuid::Uuid> {
    let saved = dm_client_core::saved_servers::SavedServerStore::load(&servers_path());
    if !saved.servers().iter().any(|server| server.id() == server_id) { return None; }
    let mut launchers = load_launchers();
    let key = launchers.register(server_id, bundle_id, name)?.key;
    if let Err(error) = save_launchers(&launchers) {
        dm_win::log!("cannot save launcher: {error}");
        return None;
    }
    Some(key)
}

pub fn forget_launchers(server_id: &str) {
    let mut launchers = load_launchers();
    match forget_launchers_at(&mut launchers, &roaming().join("app-launchers.json"), &local().join("LauncherIcons"), server_id) {
        Ok(errors) => for error in errors { dm_win::log!("cannot remove forgotten app icon: {error}"); },
        Err(error) => dm_win::log!("cannot forget launchers: {error}"),
    }
}

/// Commit metadata first. An unsuccessful save must not remove icons of still-registered launchers.
fn forget_launchers_at(launchers: &mut dm_client_core::app_launch::Store, path: &std::path::Path,
                       icons: &std::path::Path, server_id: &str) -> std::io::Result<Vec<std::io::Error>> {
    let removed = launchers.forget(server_id);
    save_launchers_at(launchers, path)?;
    let mut errors = Vec::new();
    for key in removed {
        match std::fs::remove_file(icons.join(format!("{key}.ico"))) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => errors.push(error),
        }
    }
    Ok(errors)
}

/// The widgets the user chose per server (G-102 / W-127), by `host:port`, in the roaming folder like the servers.
pub fn load_widget_selection() -> dm_client_core::widget_selection::Store {
    std::fs::read_to_string(roaming().join("widgets.json"))
        .map(|json| dm_client_core::widget_selection::Store::from_json(&json)).unwrap_or_default()
}

pub fn widget_keys(server_id: &str) -> Vec<String> {
    load_widget_selection().keys(server_id)
}

pub fn save_widget_keys(server_id: &str, keys: &[String]) {
    let mut store = load_widget_selection();
    store.set(server_id, keys);
    if let Err(error) = save_widget_selection(&store) {
        dm_win::log!("cannot save the chosen widgets: {error}");
    }
}

pub fn forget_widget_keys(server_id: &str) {
    let mut store = load_widget_selection();
    if store.forget(server_id) && let Err(error) = save_widget_selection(&store) {
        dm_win::log!("cannot forget the chosen widgets: {error}");
    }
}

fn save_widget_selection(store: &dm_client_core::widget_selection::Store) -> std::io::Result<()> {
    let path = roaming().join("widgets.json");
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, store.to_json())?;
    std::fs::rename(temporary, path)
}

pub fn launcher_icon_path(key: uuid::Uuid) -> PathBuf { local().join("LauncherIcons").join(format!("{key}.ico")) }


#[cfg(test)]
mod launcher_cache_tests {
    use super::*;

    #[test]
    fn forgetting_removes_only_its_owned_icons_after_metadata_is_saved() {
        let root = std::env::temp_dir().join(format!("deskmelt-icon-test-{}", uuid::Uuid::new_v4()));
        let icons = root.join("LauncherIcons");
        std::fs::create_dir_all(&icons).unwrap();
        let path = root.join("app-launchers.json");
        let mut store = dm_client_core::app_launch::Store::default();
        let a = store.register("a:1", "app", "App").unwrap().key;
        let a2 = store.register("a:1", "app.other", "Other").unwrap().key;
        let b = store.register("b:1", "app", "App").unwrap().key;
        for name in [format!("{a}.ico"), format!("{a2}.ico"), format!("{b}.ico"), "unrelated.ico".into()] { std::fs::write(icons.join(name), b"fixture").unwrap(); }
        save_launchers_at(&store, &path).unwrap();
        assert!(forget_launchers_at(&mut store, &path, &icons, "a:1").unwrap().is_empty());
        assert!(!icons.join(format!("{a}.ico")).exists());
        assert!(!icons.join(format!("{a2}.ico")).exists());
        assert!(icons.join(format!("{b}.ico")).exists());
        assert!(icons.join("unrelated.ico").exists());
        let saved = dm_client_core::app_launch::Store::from_json(&std::fs::read_to_string(&path).unwrap());
        assert!(saved.target(a).is_none());
        assert!(saved.target(b).is_some());
        assert!(forget_launchers_at(&mut store, &path, &icons, "a:1").unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_metadata_save_keeps_the_icon() {
        let root = std::env::temp_dir().join(format!("deskmelt-icon-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mut store = dm_client_core::app_launch::Store::default();
        let key = store.register("a:1", "app", "App").unwrap().key;
        let icon = root.join(format!("{key}.ico"));
        std::fs::write(&icon, b"fixture").unwrap();
        // A directory cannot be replaced with the metadata file.
        let path = root.join("blocked.json");
        std::fs::create_dir(&path).unwrap();
        assert!(forget_launchers_at(&mut store, &path, &root, "a:1").is_err());
        assert!(icon.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
