//! The servers the app has connected to (A-04): `dm_client_core::saved_servers::SavedServerStore` (a JSON file, shared
//! with the Windows client) with the pairing codes kept in a vault the Kotlin side implements on the Android Keystore.
//!
//! A server is recorded when the connection says hello successfully (`Output::RecordServer`), so a wrong code or a
//! server that is not a DeskMelt server is never saved. Nothing here prints a code.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use dm_client_core::connection::RecordedServer;
use dm_client_core::saved_servers::{PairingCodeStore, SavedServerStore};
use dm_core::pairing_link::PairingLink;
use crate::server_kind::ServerKind;

/// Where the pairing codes are kept: encrypted by the Keystore on Android. The account is `host:port`.
#[uniffi::export(with_foreign)]
pub trait PairingCodeVault: Send + Sync {
    fn read(&self, account: String) -> Option<String>;
    fn write(&self, account: String, code: String);
    fn delete(&self, account: String);
}

struct VaultAdapter(Arc<dyn PairingCodeVault>);

impl PairingCodeStore for VaultAdapter {
    fn read(&self, account: &str) -> Option<String> {
        self.0.read(account.to_string())
    }

    fn write(&self, account: &str, code: &str) {
        self.0.write(account.to_string(), code.to_string());
    }

    fn delete(&self, account: &str) {
        self.0.delete(account.to_string());
    }
}

/// One saved server for the list.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SavedServerEntry {
    /// `host:port`.
    pub id: String,
    pub host: String,
    pub port: u16,
    pub name: String,
    /// Mac, Windows or unknown (never reached).
    pub platform: ServerKind,
    /// Seconds since 1970.
    pub last_connected: u64,
    pub has_code: bool,
}

#[derive(uniffi::Object)]
pub struct ServerLibrary {
    path: PathBuf,
    vault: VaultAdapter,
    store: Mutex<SavedServerStore>,
}

#[uniffi::export]
impl ServerLibrary {
    /// `directory` is the app's private files folder; the list is `servers.json` in it.
    #[uniffi::constructor]
    pub fn new(directory: String, vault: Arc<dyn PairingCodeVault>) -> Arc<Self> {
        let path = PathBuf::from(directory).join("servers.json");
        let store = SavedServerStore::load(&path);
        Arc::new(Self { path, vault: VaultAdapter(vault), store: Mutex::new(store) })
    }

    /// Most recently connected first.
    pub fn servers(&self) -> Vec<SavedServerEntry> {
        let store = self.store.lock().expect("servers");
        store
            .servers()
            .iter()
            .map(|server| SavedServerEntry {
                id: server.id(),
                host: server.host.clone(),
                port: server.port,
                name: server.display_name().to_string(),
                platform: server.server_platform.into(),
                last_connected: server.last_connected,
                has_code: store.has_pairing_code(&self.vault, &server.host, server.port),
            })
            .collect()
    }

    /// The saved pairing code, to connect with.
    pub fn pairing_code(&self, host: String, port: u16) -> Option<String> {
        self.store.lock().expect("servers").pairing_code(&self.vault, &host, port)
    }

    /// Removes the server and its pairing code.
    pub fn forget(&self, id: String) {
        let mut store = self.store.lock().expect("servers");
        store.forget(&self.vault, &id);
        if let Err(error) = store.save(&self.path) {
            log::warn!("cannot save the server list: {error}");
        }
        // What was kept for it (the order things were opened in, its app icons) goes too.
        if let Some(directory) = self.path.parent() {
            crate::server_view::forget(&directory.to_string_lossy(), &id);
        }
    }
}

impl ServerLibrary {
    /// A successful hello: the server goes to the top and its code is kept.
    pub(crate) fn record(&self, server: &RecordedServer) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
        let mut store = self.store.lock().expect("servers");
        store.record(
            &self.vault,
            &server.host,
            server.port,
            &server.pairing_code,
            &server.name,
            server.server_id,
            Some(server.server_platform),
            now,
        );
        if let Err(error) = store.save(&self.path) {
            log::warn!("cannot save the server list: {error}");
        }
    }
}

/// What a `deskmelt://pair?...` link carries.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PairingLinkInfo {
    pub host: String,
    pub port: u16,
    pub code: String,
    pub name: Option<String>,
}

/// `None` unless `text` is a DeskMelt pairing link. The app shows what it carries and asks before connecting: a link
/// comes from outside, and the code in it is the secret of whatever host it names.
#[uniffi::export]
pub fn parse_pairing_link(text: String) -> Option<PairingLinkInfo> {
    PairingLink::parse(&text).map(|link| PairingLinkInfo { host: link.host, port: link.port, code: link.code, name: link.name })
}

/// The digits of what was typed or pasted into the six boxes of the code a server's "Pair with Code" shows (G-94):
/// full-width ones too, at most six (`OneTimeCodeField` on the iPad). `old` is what the boxes held: six digits or more
/// pasted at once take every box, as the Windows client's boxes do (`code_boxes.rs` `paste`) and the iPad's field
/// (`OneTimeCodeField.digits(in:replacing:)`); fewer are added to what is there, up to six (review of 88e8c73..c31532d, R19).
#[uniffi::export]
pub fn six_digit_code(text: String, old: String) -> String {
    use dm_client_core::main_view::{SIX_DIGITS, six_digits};
    // Every digit of the text, one character at a time (`six_digits` maps full-width digits and drops the rest).
    let all: String = text.chars().map(|character| six_digits(character.encode_utf8(&mut [0; 4]))).collect();
    let old = six_digits(&old);
    if all.len() < old.len() + SIX_DIGITS {
        return six_digits(&all);
    }
    if let Some(added) = all.strip_prefix(old.as_str()) {
        return six_digits(added);
    }
    if let Some(added) = all.strip_suffix(old.as_str()) {
        return six_digits(added);
    }
    six_digits(&all)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dm_protocol::ServerPlatform;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn six_digits_pasted_over_six_take_every_box() {
        let code = |text: &str, old: &str| six_digit_code(text.into(), old.into());
        assert_eq!(code("1", ""), "1");
        assert_eq!(code("1234567", "123456"), "123456");
        assert_eq!(code("123456654321", "123456"), "654321");
        assert_eq!(code("654321123456", "123456"), "654321");
        assert_eq!(code("123６５４３２１", "123"), "654321");
        assert_eq!(code("12a3", "12"), "123");
        assert_eq!(code("999 999 999", ""), "999999");
        assert_eq!(code("12345", "123456"), "12345");
    }

    #[derive(Default)]
    struct MemoryVault(Mutex<BTreeMap<String, String>>);

    impl PairingCodeVault for MemoryVault {
        fn read(&self, account: String) -> Option<String> {
            self.0.lock().unwrap().get(&account).cloned()
        }
        fn write(&self, account: String, code: String) {
            self.0.lock().unwrap().insert(account, code);
        }
        fn delete(&self, account: String) {
            self.0.lock().unwrap().remove(&account);
        }
    }

    fn recorded(host: &str, code: &str) -> RecordedServer {
        RecordedServer {
            host: host.into(),
            port: 47800,
            pairing_code: code.into(),
            name: format!("server of {host}"),
            server_id: Uuid::from_u128(7),
            server_platform: ServerPlatform::Windows,
        }
    }

    /// A folder for one test, removed afterwards by the OS' temp cleanup (the test only writes `servers.json`).
    fn folder(name: &str) -> String {
        let folder = std::env::temp_dir().join(format!("dm-android-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder.to_string_lossy().into_owned()
    }

    #[test]
    fn a_recorded_server_is_listed_and_survives_a_restart_with_its_code() {
        let directory = folder("restart");
        let vault: Arc<dyn PairingCodeVault> = Arc::new(MemoryVault::default());
        let library = ServerLibrary::new(directory.clone(), Arc::clone(&vault));
        library.record(&recorded("100.1.1.1", "AAAA-BBBB"));
        library.record(&recorded("100.2.2.2", "CCCC-DDDD"));
        let listed = library.servers();
        assert_eq!(listed.iter().map(|server| server.host.as_str()).collect::<Vec<_>>(), ["100.2.2.2", "100.1.1.1"]);
        assert!(listed.iter().all(|server| server.has_code && server.platform == ServerKind::Windows));
        // A new library over the same folder and vault is what a restart is.
        let reopened = ServerLibrary::new(directory, vault);
        assert_eq!(reopened.servers().len(), 2);
        assert_eq!(reopened.pairing_code("100.1.1.1".into(), 47800).as_deref(), Some("AAAA-BBBB"));
    }

    #[test]
    fn forgetting_a_server_removes_its_code_too() {
        let vault: Arc<dyn PairingCodeVault> = Arc::new(MemoryVault::default());
        let library = ServerLibrary::new(folder("forget"), Arc::clone(&vault));
        library.record(&recorded("100.1.1.1", "AAAA-BBBB"));
        library.forget("100.1.1.1:47800".into());
        assert!(library.servers().is_empty());
        assert_eq!(vault.read("100.1.1.1:47800".into()), None);
    }

    #[test]
    fn a_pairing_link_is_parsed_and_anything_else_is_not() {
        let link = parse_pairing_link("deskmelt://pair?host=100.1.2.3&port=47800&code=AAAA-BBBB&name=Mac%20mini".into()).unwrap();
        assert_eq!((link.host.as_str(), link.port, link.code.as_str(), link.name.as_deref()), ("100.1.2.3", 47800, "AAAA-BBBB", Some("Mac mini")));
        assert_eq!(parse_pairing_link("https://example.com/?host=a&port=1&code=b".into()), None);
        assert_eq!(parse_pairing_link("deskmelt://pair?host=a&port=0&code=b".into()), None, "port 0");
        assert_eq!(parse_pairing_link("deskmelt://pair?host=a&port=47800".into()), None, "no code");
    }
}
