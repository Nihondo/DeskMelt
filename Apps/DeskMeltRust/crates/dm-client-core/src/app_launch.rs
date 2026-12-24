//! Persistent opaque launch keys. Shortcuts carry only the UUID, not credentials or transient window IDs.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Target {
    pub key: Uuid,
    pub server_id: String,
    pub bundle_id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Store {
    version: u32,
    targets: Vec<Target>,
}

impl Default for Store {
    fn default() -> Self {
        Self { version: 1, targets: Vec::new() }
    }
}

impl Store {
    pub fn from_json(json: &str) -> Self {
        let Ok(store) = serde_json::from_str::<Self>(json) else { return Self::default() };
        let mut keys = std::collections::HashSet::new();
        let mut identities = std::collections::HashSet::new();
        if store.version != 1
            || store.targets.iter().any(|t| {
                t.server_id.is_empty()
                    || t.bundle_id.is_empty()
                    || !keys.insert(t.key)
                    || !identities.insert((&t.server_id, &t.bundle_id))
            })
        {
            return Self::default();
        }
        store
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("launcher JSON")
    }

    pub fn target(&self, key: Uuid) -> Option<&Target> {
        self.targets.iter().find(|t| t.key == key)
    }

    pub fn register(&mut self, server_id: &str, bundle_id: &str, name: &str) -> Option<&Target> {
        if server_id.is_empty() || bundle_id.is_empty() {
            return None;
        }
        let index = self.targets.iter().position(|t| t.server_id == server_id && t.bundle_id == bundle_id);
        let index = index.unwrap_or_else(|| {
            self.targets.push(Target {
                key: Uuid::new_v4(),
                server_id: server_id.into(),
                bundle_id: bundle_id.into(),
                name: name.into(),
            });
            self.targets.len() - 1
        });
        self.targets[index].name = name.into();
        Some(&self.targets[index])
    }

    /// The platform removes only these targets' cached icons after saving the updated metadata.
    pub fn forget(&mut self, server_id: &str) -> Vec<Uuid> {
        let mut removed = Vec::new();
        self.targets.retain(|target| {
            if target.server_id == server_id {
                removed.push(target.key);
                false
            } else {
                true
            }
        });
        removed
    }
}

/// Quotes one Windows command-line argument using the inverse of CommandLineToArgvW.
pub fn quote_argument(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        result.extend(std::iter::repeat_n('\\', slashes * if c == '"' { 2 } else { 1 }));
        if c == '"' {
            result.push('\\');
        }
        slashes = 0;
        result.push(c);
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

pub fn relaunch_command(exe: &str, key: Uuid) -> String {
    format!("{} --launch-app {key}", quote_argument(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_keys_survive_rename_round_trip_and_separate_servers() {
        let mut store = Store::default();
        let a = store.register("mac:47800", "app.note", "メモ").unwrap().key;
        assert_eq!(store.register("mac:47800", "app.note", "Notes").unwrap().key, a);
        let b = store.register("pc:47800", "app.note", "Notes").unwrap().key;
        assert_ne!(a, b);
        let c = store.register("mac:47801", "app.note", "Notes").unwrap().key;
        assert_ne!(a, c);
        let mut loaded = Store::from_json(&store.to_json());
        assert_eq!(loaded.target(a).unwrap().name, "Notes");
        assert_eq!(loaded.forget("mac:47800"), [a]);
        assert!(loaded.forget("mac:47800").is_empty());
        assert!(loaded.target(a).is_none());
        assert!(loaded.target(b).is_some());
        assert!(loaded.register("mac:47800", "", "Unknown").is_none());
    }

    #[test]
    fn malformed_unknown_version_and_duplicate_documents_are_empty() {
        for json in ["broken", r#"{"version":2,"targets":[]}"#] {
            assert_eq!(Store::from_json(json).targets.len(), 0);
        }
        let mut store = Store::default();
        let target = store.register("pc:1", "app", "App").unwrap().clone();
        store.targets.push(target);
        assert!(Store::from_json(&store.to_json()).targets.is_empty());
    }

    #[test]
    fn command_preserves_spaces_unicode_quotes_and_trailing_slashes() {
        let key = Uuid::nil();
        assert_eq!(
            relaunch_command("C:\\日本語 App\\client.exe", key),
            format!("\"C:\\日本語 App\\client.exe\" --launch-app {key}")
        );
        assert_eq!(quote_argument("a\"b\\"), "\"a\\\"b\\\\\"");
    }
}
