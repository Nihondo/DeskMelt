//! Window-card sorting and bounded local history; no server or wire changes.
use std::collections::{HashMap, HashSet};

use dm_protocol::WindowInfo;
use serde::{Deserialize, Serialize};

use crate::localized::Text;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowListSortOrder {
    #[default]
    AppName,
    Name,
    LastOpened,
}

impl WindowListSortOrder {
    pub const ALL: [Self; 3] = [Self::AppName, Self::Name, Self::LastOpened];

    pub fn title(self) -> crate::settings_form::Text {
        match self {
            Self::AppName => Text("App Name"),
            Self::Name => Text("Window Name"),
            Self::LastOpened => Text("Last Opened"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    host_key: String,
    instance_id: Option<Uuid>,
    window_id: u32,
    process_id: i32,
}

// parity: P-list-history
#[derive(Clone, Default)]
pub struct WindowListHistory {
    entries: Vec<Entry>,
}

impl WindowListHistory {
    pub const PER_SERVER_LIMIT: usize = 100;
    pub const TOTAL_LIMIT: usize = 1_000;

    pub fn from_json(text: &str) -> Self {
        let mut history = Self { entries: serde_json::from_str(text).unwrap_or_default() };
        history.entries.retain(|entry| entry.instance_id.is_some());
        history.bound();
        history
    }

    pub fn to_json(&self) -> String {
        let persistent: Vec<_> = self.entries.iter().filter(|entry| entry.instance_id.is_some()).collect();
        serde_json::to_string(&persistent).expect("history is plain data")
    }

    /// A legacy server's IDs are valid only for this connection.
    pub fn begin(&mut self, host_key: &str, instance_id: Option<Uuid>) {
        self.entries.retain(|entry| entry.host_key != host_key || (instance_id.is_some() && entry.instance_id == instance_id));
    }

    pub fn forget(&mut self, host_key: &str) {
        self.entries.retain(|entry| entry.host_key != host_key);
    }

    pub fn record(&mut self, host_key: &str, instance_id: Option<Uuid>, window_id: u32, process_id: i32) {
        let entry = Entry { host_key: host_key.to_string(), instance_id, window_id, process_id };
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

    /// Preserves display order and the source catalog; only a presentation copy is sorted.
    pub fn sorted(&self, windows: &[WindowInfo], order: WindowListSortOrder, host_key: &str, instance_id: Option<Uuid>) -> Vec<WindowInfo> {
        let ranks: HashMap<_, _> = self.entries.iter().enumerate()
            .filter(|(_, entry)| entry.host_key == host_key && entry.instance_id == instance_id)
            .map(|(rank, entry)| ((entry.window_id, entry.process_id), rank)).collect();
        let rank = |window: &WindowInfo| ranks.get(&(window.window_id, window.process_id)).copied().unwrap_or(usize::MAX);
        let mut regular: Vec<_> = windows.iter().filter(|window| window.display_id.is_none()).cloned().collect();
        regular.sort_by(|a, b| {
            let primary = match order {
                WindowListSortOrder::AppName => std::cmp::Ordering::Equal,
                WindowListSortOrder::Name => {
                    let a_name = if a.title.is_empty() { &a.app_name } else { &a.title };
                    let b_name = if b.title.is_empty() { &b.app_name } else { &b.title };
                    a_name.cmp(b_name)
                }
                WindowListSortOrder::LastOpened => rank(a).cmp(&rank(b)),
            };
            primary.then_with(|| (&a.app_name, &a.title, a.window_id).cmp(&(&b.app_name, &b.title, b.window_id)))
        });
        windows.iter().filter(|window| window.display_id.is_some()).cloned().chain(regular).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::Rect;

    fn window(id: u32, app: &str, title: &str) -> WindowInfo {
        WindowInfo { window_id: id, process_id: 1, bundle_id: None, app_name: app.into(), title: title.into(),
            frame: Rect::new(0.0, 0.0, 100.0, 100.0), close_button_origin: None, close_button_bounds: None, button_background: None,
            display_id: None, is_minimized: None , is_frontmost: None, is_input_blocked: None }
    }
    fn ids(windows: &[WindowInfo]) -> Vec<u32> { windows.iter().map(|window| window.window_id).collect() }

    /// The window scenarios of `Tests/Fixtures/client/list-history.json`, run by the Swift `ListHistoryFixtureTests` too.
    #[test]
    fn shared_scenarios() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/list-history.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let instance = |value: &serde_json::Value| value.as_u64().map(|n| Uuid::from_u128(u128::from(n)));
        for scenario in fixture["window"].as_array().unwrap() {
            let name = scenario["name"].as_str().unwrap();
            let mut history = WindowListHistory::default();
            for op in scenario["ops"].as_array().unwrap() {
                if let Some(r) = op.get("record") {
                    history.record(r["host"].as_str().unwrap(), instance(&r["instance"]), r["window"].as_u64().unwrap() as u32,
                                   r["process"].as_i64().unwrap() as i32);
                } else if let Some(r) = op.get("recordRange") {
                    for id in r["from"].as_u64().unwrap()..=r["to"].as_u64().unwrap() {
                        history.record(r["host"].as_str().unwrap(), instance(&r["instance"]), id as u32, 1);
                    }
                } else if let Some(r) = op.get("begin") {
                    history.begin(r["host"].as_str().unwrap(), instance(&r["instance"]));
                } else if let Some(host) = op.get("forget") {
                    history.forget(host.as_str().unwrap());
                } else if op.get("reload").is_some() {
                    history = WindowListHistory::from_json(&history.to_json());
                } else {
                    let sort = &op["sort"];
                    let order = serde_json::from_value(sort["order"].clone()).unwrap();
                    let windows: Vec<_> = sort["windows"].as_array().unwrap().iter().map(|w| {
                        let mut info = window(w[0].as_u64().unwrap() as u32, w[1].as_str().unwrap(), w[2].as_str().unwrap());
                        if w[3].as_bool().unwrap() { info.display_id = Some(1); }
                        info
                    }).collect();
                    let want: Vec<u32> = serde_json::from_value(op["expected"].clone()).unwrap();
                    assert_eq!(ids(&history.sorted(&windows, order, sort["host"].as_str().unwrap(), instance(&sort["instance"]))), want, "{name}");
                }
            }
        }
    }

    #[test]
    fn sort_orders_match_apple_including_empty_titles_and_displays() {
        let history = WindowListHistory::default();
        let mut display = window(99, "Z", "Screen"); display.display_id = Some(1);
        let input = vec![window(4, "B", "A"), display, window(3, "A", "B"), window(2, "A", "B"), window(1, "A", ""), window(5, "日本語", "あ")];
        assert_eq!(ids(&history.sorted(&input, WindowListSortOrder::AppName, "s", None)), [99, 1, 2, 3, 4, 5]);
        assert_eq!(ids(&history.sorted(&input, WindowListSortOrder::Name, "s", None)), [99, 1, 4, 2, 3, 5]);
        assert_eq!(ids(&input), [4, 99, 3, 2, 1, 5]);
        let filtered: Vec<_> = input.into_iter().filter(|w| w.title == "B").collect();
        assert_eq!(ids(&history.sorted(&filtered, WindowListSortOrder::Name, "s", None)), [2, 3]);
    }

    #[test]
    fn rename_reload_reopen_and_identity() {
        let instance = Some(Uuid::from_u128(1));
        let mut history = WindowListHistory::default();
        for id in [1, 2, 1] { history.record("s", instance, id, 1); }
        assert_eq!(history.entries.len(), 2);
        let mut loaded = WindowListHistory::from_json(&history.to_json());
        loaded.begin("s", instance);
        let input = vec![window(2, "App", ""), window(1, "App", "Renamed"), window(3, "App", "")];
        assert_eq!(ids(&loaded.sorted(&input, WindowListSortOrder::LastOpened, "s", instance)), [1, 2, 3]);
        let mut reused = window(1, "App", ""); reused.process_id = 2;
        assert_eq!(ids(&loaded.sorted(&[reused, window(2, "App", "")], WindowListSortOrder::LastOpened, "s", instance)), [2, 1]);
        loaded.begin("s", Some(Uuid::from_u128(2)));
        assert!(loaded.entries.is_empty());
    }

    #[test]
    fn limits_remove_history_not_windows_and_reopen_moves_to_front() {
        let mut history = WindowListHistory::default();
        let instance = Some(Uuid::from_u128(1));
        for id in 0..=100 { history.record("s", instance, id, 1); }
        assert_eq!(history.entries.len(), 100);
        assert_eq!(history.entries.last().unwrap().window_id, 1);
        history.record("s", instance, 1, 1);
        history.record("s", instance, 101, 1);
        assert_eq!(history.entries[0].window_id, 101);
        assert!(!history.entries.iter().any(|entry| entry.window_id == 2));
        let cards: Vec<_> = (0..=101).map(|id| window(id, "App", "")).collect();
        assert_eq!(history.sorted(&cards, WindowListSortOrder::LastOpened, "s", instance).len(), 102);
        for host in 1..=9 { for id in 0..100 { history.record(&format!("s{host}"), instance, id, 1); } }
        assert_eq!(history.entries.len(), 1_000);
        let oldest = history.entries.last().unwrap().clone();
        history.record("extra", instance, 1, 1);
        assert_eq!(history.entries.len(), 1_000);
        assert!(!history.entries.contains(&oldest));
    }

    #[test]
    fn reading_enforces_both_limits_and_removes_duplicates() {
        let mut entries: Vec<_> = (0..1_212).map(|id| Entry { host_key: format!("s{}", id / 101), instance_id: Some(Uuid::from_u128(1)), window_id: id, process_id: 1 }).collect();
        entries.insert(0, entries[0].clone());
        let history = WindowListHistory::from_json(&serde_json::to_string(&entries).unwrap());
        assert_eq!(history.entries.len(), 1_000);
        assert_eq!(history.entries.iter().filter(|entry| entry.host_key == "s0").count(), 100);
        assert_eq!(history.entries[0].window_id, 0);
    }

    #[test]
    fn legacy_forget_corruption_and_unknown_settings() {
        let mut history = WindowListHistory::default();
        history.record("legacy", None, 1, 1);
        history.record("other", Some(Uuid::from_u128(1)), 2, 1);
        assert_eq!(WindowListHistory::from_json(&history.to_json()).entries.len(), 1);
        history.begin("legacy", None);
        assert_eq!(history.entries.len(), 1);
        history.forget("other");
        assert!(WindowListHistory::from_json(&history.to_json()).entries.is_empty());
        assert!(WindowListHistory::from_json("broken").entries.is_empty());
        use crate::settings::ClientSettings;
        let settings = ClientSettings { window_list_sort_order: WindowListSortOrder::LastOpened, ..Default::default() };
        assert_eq!(ClientSettings::from_json(&settings.to_json()), settings);
        assert_eq!(ClientSettings::from_json(r#"{"windowListSortOrder":"future","shareClipboard":false}"#).window_list_sort_order, WindowListSortOrder::AppName);
        assert!(!ClientSettings::from_json(r#"{"windowListSortOrder":"future","shareClipboard":false}"#).shares_clipboard);
    }
}
