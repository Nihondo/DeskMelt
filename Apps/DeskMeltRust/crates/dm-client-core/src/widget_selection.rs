//! Which of a server's desktop widgets to show (G-102), `DMClient/WidgetSelection.swift`: the user's choice is a list of
//! widget keys in the order chosen, kept per saved server (`host:port`).

use std::collections::{BTreeMap, HashMap, HashSet};

use dm_protocol::WidgetInfo;
use serde::{Deserialize, Serialize};

// parity: P-widget-selection
/// The chosen widgets the server has now, in the chosen order. A key the list lacks is skipped, not forgotten.
pub fn resolve<'a>(keys: &[String], widgets: &'a [WidgetInfo]) -> Vec<&'a WidgetInfo> {
    let mut by_key: HashMap<&str, &WidgetInfo> = HashMap::new();
    for widget in widgets {
        by_key.entry(widget.key.as_str()).or_insert(widget);
    }
    let mut seen = HashSet::new();
    keys.iter()
        .filter(|key| seen.insert(key.as_str()))
        .filter_map(|key| by_key.get(key.as_str()).copied())
        .collect()
}

/// Whether showing the widgets should ask the user to choose first: nothing chosen is on the server now.
pub fn needs_choosing(keys: &[String], widgets: &[WidgetInfo]) -> bool {
    resolve(keys, widgets).is_empty()
}

/// The choice with `key` added at the end, or removed when it was chosen.
pub fn toggled(keys: &[String], key: &str) -> Vec<String> {
    if keys.iter().any(|k| k == key) {
        keys.iter().filter(|k| *k != key).cloned().collect()
    } else {
        let mut result = keys.to_vec();
        result.push(key.to_string());
        result
    }
}

/// The choice with the key at `index` moved by `offset` places (−1 up, +1 down); unchanged when it cannot move.
pub fn moved(keys: &[String], index: usize, offset: isize) -> Vec<String> {
    let target = index as isize + offset;
    if offset == 0 || index >= keys.len() || target < 0 || target as usize >= keys.len() {
        return keys.to_vec();
    }
    let mut result = keys.to_vec();
    let key = result.remove(index);
    result.insert(target as usize, key);
    result
}

/// The chosen keys per saved server, as Android's `files/widgets.json` and Windows' roaming `widgets.json` keep them
/// (the Apple clients keep the same document in their defaults).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Store {
    version: u32,
    servers: BTreeMap<String, Vec<String>>,
}

impl Default for Store {
    fn default() -> Self {
        Self { version: 1, servers: BTreeMap::new() }
    }
}

impl Store {
    pub fn from_json(json: &str) -> Self {
        match serde_json::from_str::<Self>(json) {
            Ok(mut store) if store.version == 1 => {
                store.servers.retain(|server, keys| !server.is_empty() && !keys.is_empty());
                store
            }
            _ => Self::default(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("widget selection JSON")
    }

    pub fn keys(&self, server_id: &str) -> Vec<String> {
        self.servers.get(server_id).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, server_id: &str, keys: &[String]) {
        if server_id.is_empty() {
            return;
        }
        let mut unique: Vec<String> = Vec::new();
        for key in keys {
            if !key.is_empty() && !unique.contains(key) {
                unique.push(key.clone());
            }
        }
        if unique.is_empty() {
            self.servers.remove(server_id);
        } else {
            self.servers.insert(server_id.to_string(), unique);
        }
    }

    /// Whether anything was removed.
    pub fn forget(&mut self, server_id: &str) -> bool {
        self.servers.remove(server_id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::Size;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/widgets/selection.json")).unwrap()
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn shared_cases() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().unwrap() {
            let keys = strings(&case["keys"]);
            let widgets: Vec<WidgetInfo> = case["widgets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| WidgetInfo {
                    window_id: pair[0].as_u64().unwrap() as u32,
                    key: pair[1].as_str().unwrap().into(),
                    title: String::new(),
                    app_name: String::new(),
                    bundle_id: String::new(),
                    size: Size { width: 164.0, height: 164.0 },
                })
                .collect();
            let got: Vec<u64> = resolve(&keys, &widgets).iter().map(|w| w.window_id as u64).collect();
            let expected: Vec<u64> = case["expected"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
            assert_eq!(got, expected, "{}", case["name"]);
            assert_eq!(needs_choosing(&keys, &widgets), case["needsChoosing"].as_bool().unwrap(), "{}", case["name"]);
        }
        for case in fixture["toggled"].as_array().unwrap() {
            assert_eq!(toggled(&strings(&case["keys"]), case["key"].as_str().unwrap()), strings(&case["expected"]));
        }
        for case in fixture["moved"].as_array().unwrap() {
            let got = moved(&strings(&case["keys"]), case["index"].as_u64().unwrap() as usize, case["by"].as_i64().unwrap() as isize);
            assert_eq!(got, strings(&case["expected"]));
        }
    }

    #[test]
    fn the_store_keeps_each_servers_choice() {
        let mut store = Store::default();
        store.set("mac:47800", &["b".into(), "a".into(), "b".into(), String::new()]);
        store.set("pc:47800", &[]);
        assert_eq!(store.keys("mac:47800"), vec!["b".to_string(), "a".to_string()]);
        let again = Store::from_json(&store.to_json());
        assert_eq!(again, store);
        assert!(store.forget("mac:47800"));
        assert!(!store.forget("mac:47800"));
        assert!(store.keys("mac:47800").is_empty());
        assert_eq!(Store::from_json("{\"version\":2,\"servers\":{}}"), Store::default());
        assert_eq!(Store::from_json("not json"), Store::default());
    }
}
