//! App-list sorting and bounded local history; no server or wire changes.
use std::collections::{HashMap, HashSet};

use dm_protocol::LaunchableApp;
use serde::{Deserialize, Serialize};

use crate::localized::Text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppListSortOrder {
    #[default]
    Registered,
    AppName,
    LastOpened,
}

impl AppListSortOrder {
    pub const ALL: [Self; 3] = [Self::Registered, Self::AppName, Self::LastOpened];

    pub fn title(self) -> crate::settings_form::Text {
        match self {
            Self::Registered => Text("Registered Order"),
            Self::AppName => Text("App Name"),
            Self::LastOpened => Text("Last Opened"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    host_key: String,
    bundle_id: String,
}

// parity: P-list-history
#[derive(Default)]
pub struct AppListHistory {
    entries: Vec<Entry>,
}

impl AppListHistory {
    pub const PER_SERVER_LIMIT: usize = 100;
    pub const TOTAL_LIMIT: usize = 1_000;

    pub fn from_json(text: &str) -> Self {
        let mut history = Self { entries: serde_json::from_str(text).unwrap_or_default() };
        history.bound();
        history
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.entries).expect("history is plain data")
    }

    pub fn forget(&mut self, host_key: &str) {
        self.entries.retain(|entry| entry.host_key != host_key);
    }

    pub fn record(&mut self, host_key: &str, bundle_id: &str) {
        if bundle_id.is_empty() {
            return;
        }
        let entry = Entry { host_key: host_key.to_string(), bundle_id: bundle_id.to_string() };
        self.entries.retain(|existing| existing != &entry);
        self.entries.insert(0, entry);
        self.bound();
    }

    fn bound(&mut self) {
        let mut seen = HashSet::new();
        let mut counts = HashMap::<String, usize>::new();
        self.entries.retain(|entry| {
            let count = counts.entry(entry.host_key.clone()).or_default();
            if !seen.insert(entry.clone()) || *count >= Self::PER_SERVER_LIMIT {
                return false;
            }
            *count += 1;
            true
        });
        self.entries.truncate(Self::TOTAL_LIMIT);
    }

    pub fn sorted(&self, apps: &[LaunchableApp], order: AppListSortOrder, host_key: &str) -> Vec<LaunchableApp> {
        let mut result = apps.to_vec();
        match order {
            AppListSortOrder::Registered => result,
            AppListSortOrder::AppName => {
                // A stable sort: apps of the same name keep the registered order, as on the Mac. The Mac compares names
                // for the user's language; lowercased code points give the same order for ASCII names.
                result.sort_by_cached_key(|app| app.name.to_lowercase());
                result
            }
            AppListSortOrder::LastOpened => {
                let ranks: HashMap<_, _> = self.entries.iter()
                    .filter(|entry| entry.host_key == host_key)
                    .enumerate()
                    .map(|(rank, entry)| (entry.bundle_id.as_str(), rank))
                    .collect();
                let rank = |app: &LaunchableApp| ranks.get(app.bundle_id.as_str()).copied().unwrap_or(usize::MAX);
                result.sort_by(|a, b| rank(a).cmp(&rank(b)));
                result
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> LaunchableApp {
        LaunchableApp { bundle_id: id.into(), name: name.into(), is_running: false, is_in_dock: true, modified_at: None }
    }
    fn ids(apps: &[LaunchableApp]) -> Vec<String> {
        apps.iter().map(|app| app.bundle_id.clone()).collect()
    }

    /// The app scenarios of `Tests/Fixtures/client/list-history.json`, run by the Swift `ListHistoryFixtureTests` too.
    #[test]
    fn shared_scenarios() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/list-history.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        for scenario in fixture["app"].as_array().unwrap() {
            let name = scenario["name"].as_str().unwrap();
            let mut history = AppListHistory::default();
            for op in scenario["ops"].as_array().unwrap() {
                if let Some(record) = op.get("record") {
                    history.record(record["host"].as_str().unwrap(), record["bundle"].as_str().unwrap());
                } else if let Some(range) = op.get("recordRange") {
                    for n in range["from"].as_u64().unwrap()..=range["to"].as_u64().unwrap() {
                        history.record(range["host"].as_str().unwrap(), &format!("{}{n}", range["prefix"].as_str().unwrap()));
                    }
                } else if let Some(host) = op.get("forget") {
                    history.forget(host.as_str().unwrap());
                } else if op.get("reload").is_some() {
                    history = AppListHistory::from_json(&history.to_json());
                } else {
                    let sort = &op["sort"];
                    let order = serde_json::from_value(sort["order"].clone()).unwrap();
                    let apps: Vec<_> = sort["apps"].as_array().unwrap().iter()
                        .map(|a| app(a[0].as_str().unwrap(), a[1].as_str().unwrap())).collect();
                    let want: Vec<String> = serde_json::from_value(op["expected"].clone()).unwrap();
                    assert_eq!(ids(&history.sorted(&apps, order, sort["host"].as_str().unwrap())), want, "{name}");
                }
            }
        }
    }
}
