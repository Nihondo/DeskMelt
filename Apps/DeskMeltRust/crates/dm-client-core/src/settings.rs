//! `DMClient/ClientSettings.swift`: the client's preferences. The Windows client keeps them in a JSON file
//! (`%APPDATA%\DeskMelt\Client\settings.json`); the keys are the Mac client's where the setting is the same, so that a
//! reader of both knows them. A value that is missing or not understood is the default for that setting alone: a
//! file written by another version, or edited by hand, never loses the rest.
//!
//! The phone and tablet clients' own choices (`windowSizeMode`, `touchMode`, `trackpadEdgeScroll`, `longPressDuration`) are here too, with the
//! iPad's keys and raw values; the Windows client keeps them in its file untouched and does not use them. Left out on
//! purpose: the Dock (`showsRemoteAppsInDock`, which is `shows_remote_apps_in_taskbar` here).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use dm_protocol::{AudioMode, StreamPriority};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::keyboard_identification::KeyboardIdentificationResult;
use crate::keys::{KeyPolicy, KeyboardLayout, MacModifierMapping, ShortcutScope, SystemShortcut};
use dm_protocol::ServerPlatform;

/// The amount of information shown over each remote window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatisticsStyle {
    #[default]
    Compact,
    Detailed,
}

/// The corner used for a remote window's statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayCorner {
    TopLeading,
    TopTrailing,
    #[default]
    BottomLeading,
    BottomTrailing,
}

/// An optional inner border that tells remote windows apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowBorder {
    #[default]
    Off,
    Accent,
    Server,
}

/// What the close button of a remote window does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseButtonAction {
    /// Only the window here closes; the remote window stays open.
    #[default]
    StopViewing,
    /// The window closes on the remote machine (its app may ask to save first), and then here.
    CloseRemote,
}

/// The local title bar of windows from Windows servers, whose own title bar is part of the video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowsTitleBar {
    /// A standard Windows caption above the video, with the local close, minimize and maximize buttons (the Mac
    /// client's `.mac`, which is also its default).
    Standard,
    /// No local title bar: keep remote pixels; a verified close button follows close_button_action.
    #[default]
    RemoteOnly,
}

/// What the slider offers: a window fainter than this is hard to read, and 1 would be no fading.
pub const GHOSTED_WINDOW_OPACITY_RANGE: (f64, f64) = (0.2, 0.9);
pub const DEFAULT_GHOSTED_WINDOW_OPACITY: f64 = 0.4;

/// What the long press length (seconds) offers: shorter fires by mistake while a finger rests, longer is a wait.
pub const LONG_PRESS_DURATION_RANGE: (f64, f64) = (0.3, 1.2);
pub const DEFAULT_LONG_PRESS_DURATION: f64 = 0.5;

/// The result of "Identify Keyboard" for one keyboard (G-69): its name as the platform gave it (to show in the settings) and
/// what was found, or that the user skipped it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardIdentificationEntry {
    pub name: String,
    pub result: KeyboardIdentificationResult,
}

/// The entries of `keyboardIdentifications` that are understood: one that is not (an unknown result, no name) is dropped
/// alone, so that a single bad entry never loses the others.
fn keyboard_identifications_from(value: Option<&Value>) -> BTreeMap<String, KeyboardIdentificationEntry> {
    let Some(Value::Object(entries)) = value else { return BTreeMap::new() };
    entries
        .iter()
        .filter_map(|(descriptor, entry)| {
            let name = entry.get("name")?.as_str()?.to_string();
            let result = serde_json::from_value(entry.get("result")?.clone()).ok()?;
            Some((descriptor.clone(), KeyboardIdentificationEntry { name, result }))
        })
        .collect()
}

/// The key of this PC's keyboard in `keyboardIdentifications` (Windows): the low-level key hook does not say which keyboard a
/// key came from, so the PC has one entry (like the iPad), where Android has one per input device.
pub const PC_KEYBOARD_KEY: &str = "pc";

// parity: P-settings-schema
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSettings {
    /// Which sound of the remote machine plays here.
    pub audio_mode: AudioMode,
    /// What the server gives up when a large window is more than it can encode smoothly.
    #[serde(rename = "streamPriority")]
    pub priority: StreamPriority,
    #[serde(rename = "shareClipboard")]
    pub shares_clipboard: bool,
    /// Files dropped on remote windows are sent to the server, and files dragged out of them are received.
    #[serde(rename = "transferFiles")]
    pub transfers_files: bool,
    /// Notifications that appear on a server are shown here, and a click opens the app that sent them.
    #[serde(rename = "showRemoteNotifications")]
    pub shows_remote_notifications: bool,
    #[serde(rename = "showStatistics")]
    pub shows_statistics: bool,
    #[serde(rename = "showDiagnostics")]
    pub shows_diagnostics: bool,
    pub statistics_style: StatisticsStyle,
    pub statistics_corner: OverlayCorner,
    pub window_border: WindowBorder,
    pub window_list_sort_order: crate::window_list::WindowListSortOrder,
    pub app_list_sort_order: crate::app_list::AppListSortOrder,
    /// The main list card width relative to its original size.
    pub window_card_scale: f64,
    pub close_button_action: CloseButtonAction,
    /// For windows opened afterwards.
    pub windows_title_bar: WindowsTitleBar,
    /// Placement of the Windows individual-window menu button; updated in open windows too.
    pub viewer_menu_button_corner: OverlayCorner,
    /// Whether new windows start with typing through this PC's input method.
    pub uses_local_input_method: bool,
    /// How opaque a remote window stays while it is faded because another window is active.
    pub ghosted_window_opacity: f64,
    pub keyboard_layout: KeyboardLayout,
    /// What "Identify Keyboard" found for each keyboard (G-69), by the platform's id of the keyboard (Android's input device
    /// descriptor). Used while `keyboard_layout` is `Automatic`; empty (and left out of the file) where nothing was identified,
    /// as on the Windows client, which asks Windows for its keyboard type.
    #[serde(rename = "keyboardIdentifications", skip_serializing_if = "BTreeMap::is_empty")]
    pub keyboard_identifications: BTreeMap<String, KeyboardIdentificationEntry>,
    /// The right ⌘ is the Windows key to a Windows server (`rightCommandIsWindowsKey`, the Mac and iPad's setting). The
    /// Windows client and the MCP helper have no ⌘ to give, so their default is true; the phone and tablet clients follow the
    /// iPad and start with false (the Android store sets it when the file has no choice).
    pub right_command_is_windows_key: bool,
    /// What Ctrl and Win are to a Mac server (a Windows server always gets Ctrl as Ctrl and Win as Win).
    pub mac_modifier_mapping: MacModifierMapping,
    /// System shortcuts that go to the remote machine from a window. The others stay with this PC.
    pub window_shortcuts_sent_to_remote: BTreeSet<SystemShortcut>,
    /// The same for a window that shows a whole display.
    pub display_shortcuts_sent_to_remote: BTreeSet<SystemShortcut>,
    /// Each remote app gets a taskbar button of its own (the Mac's Dock proxies).
    pub shows_remote_apps_in_taskbar: bool,
    /// Phone and tablet clients: whether a window is fitted to the screen or keeps the remote size (`windowSizeMode`).
    pub window_size_mode: crate::viewport::SizeMode,
    /// Phone and tablet clients: how a finger points at a window (`touchMode`).
    pub touch_mode: crate::touch::TouchMode,
    /// Phone and tablet clients: the trackpad mode scrolls the view when the cursor is at its edge (I-35).
    pub trackpad_edge_scroll: bool,
    /// Phone and tablet clients: how long a finger rests before it is a long press, in seconds (I-36).
    pub long_press_duration: f64,
    /// Phone and tablet clients: the upper half's share of a stage in two halves (`fold_layout`).
    pub stage_split_share: f64,
    /// Phone and tablet clients: leaving the app with a window on the stage shows its picture over the other apps (A-79).
    pub starts_picture_in_picture_on_leave: bool,
    /// Phone and tablet clients: the keyboard drawn below the window, its layout and whose keys it has.
    pub screen_keyboard_layout: KeyboardLayout,
    pub screen_keyboard_style: crate::on_screen_keyboard_layout::Style,
    /// The welcome tutorial opens at launch until "Don't show this again" is checked (G-76).
    #[serde(rename = "showWelcomeOnLaunch")]
    pub shows_welcome_on_launch: bool,
    /// The hints already shown once (`onboarding::Hint::name`); names of a newer build are kept.
    pub seen_hints: Vec<String>,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            audio_mode: AudioMode::ViewedApps,
            priority: StreamPriority::Smoothness,
            shares_clipboard: true,
            transfers_files: true,
            shows_remote_notifications: true,
            shows_statistics: true,
            shows_diagnostics: false,
            statistics_style: StatisticsStyle::default(),
            statistics_corner: OverlayCorner::default(),
            window_border: WindowBorder::default(),
            window_list_sort_order: crate::window_list::WindowListSortOrder::default(),
            app_list_sort_order: crate::app_list::AppListSortOrder::default(),
            window_card_scale: 1.0,
            close_button_action: CloseButtonAction::default(),
            windows_title_bar: WindowsTitleBar::default(),
            viewer_menu_button_corner: OverlayCorner::BottomTrailing,
            uses_local_input_method: false,
            ghosted_window_opacity: DEFAULT_GHOSTED_WINDOW_OPACITY,
            keyboard_layout: KeyboardLayout::default(),
            keyboard_identifications: BTreeMap::new(),
            right_command_is_windows_key: true,
            mac_modifier_mapping: MacModifierMapping::default(),
            window_shortcuts_sent_to_remote: KeyPolicy::default_sent_shortcuts(),
            display_shortcuts_sent_to_remote: KeyPolicy::default_sent_shortcuts(),
            shows_remote_apps_in_taskbar: true,
            window_size_mode: crate::viewport::SizeMode::default(),
            touch_mode: crate::touch::TouchMode::default(),
            trackpad_edge_scroll: true,
            long_press_duration: DEFAULT_LONG_PRESS_DURATION,
            stage_split_share: crate::fold_layout::DEFAULT_SHARE,
            starts_picture_in_picture_on_leave: false,
            screen_keyboard_layout: KeyboardLayout::default(),
            screen_keyboard_style: crate::on_screen_keyboard_layout::Style::default(),
            shows_welcome_on_launch: true,
            seen_hints: Vec::new(),
        }
    }
}

/// Reads one setting, leaving `target` as it is when the value is missing or not what the setting takes.
fn take<T: DeserializeOwned>(object: &Map<String, Value>, key: &str, target: &mut T) {
    if let Some(value) = object.get(key).and_then(|value| serde_json::from_value(value.clone()).ok()) {
        *target = value;
    }
}

/// Reads a set of system shortcuts: names this build does not know are left out and the rest kept, as the Swift
/// `ClientSettings` reads them (G-75 2-1). A value that is not a list leaves `target` as it is.
fn take_shortcuts(object: &Map<String, Value>, key: &str, target: &mut BTreeSet<SystemShortcut>) {
    if let Some(names) = object.get(key).and_then(Value::as_array) {
        *target = names.iter().filter_map(|name| serde_json::from_value(name.clone()).ok()).collect();
    }
}

impl ClientSettings {
    /// What "Identify Keyboard" found for this PC's keyboard (Windows), if it was asked.
    pub fn pc_keyboard_identification(&self) -> Option<KeyboardIdentificationResult> {
        self.keyboard_identifications.get(PC_KEYBOARD_KEY).map(|entry| entry.result)
    }

    /// Keeps the result of "Identify Keyboard" for this PC's keyboard, replacing an earlier one.
    pub fn set_pc_keyboard_identification(&mut self, result: KeyboardIdentificationResult) {
        self.keyboard_identifications.insert(PC_KEYBOARD_KEY.to_string(), KeyboardIdentificationEntry { name: "Windows".to_string(), result });
    }

    /// Forgets what "Identify Keyboard" found for this PC's keyboard, or that it was skipped (G-98): the keyboard counts as never
    /// asked about again.
    pub fn forget_pc_keyboard_identification(&mut self) {
        self.keyboard_identifications.remove(PC_KEYBOARD_KEY);
    }

    /// Bounds the card width to 50–200%; invalid numbers use the original size.
    pub fn clamped_window_card_scale(value: f64) -> f64 {
        if value.is_finite() { value.clamp(0.5, 2.0) } else { 1.0 }
    }

    /// `ghosted_window_opacity` within what the slider offers; a value that is not a number is the default.
    pub fn clamped_ghosted_window_opacity(value: f64) -> f64 {
        if !value.is_finite() {
            return DEFAULT_GHOSTED_WINDOW_OPACITY;
        }
        value.clamp(GHOSTED_WINDOW_OPACITY_RANGE.0, GHOSTED_WINDOW_OPACITY_RANGE.1)
    }

    /// `long_press_duration` within what the setting offers, rounded to a tenth of a second (what the slider steps by);
    /// a value that is not a number is the default.
    pub fn clamped_long_press_duration(value: f64) -> f64 {
        if !value.is_finite() {
            return DEFAULT_LONG_PRESS_DURATION;
        }
        ((value * 10.0).round() / 10.0).clamp(LONG_PRESS_DURATION_RANGE.0, LONG_PRESS_DURATION_RANGE.1)
    }

    /// What the hello says about the right ⌘ (`sendsRightCommandAsWindowsKey`): the drawn keyboard's Win key is sent as it too.
    pub fn sends_right_command_as_windows_key(&self) -> bool {
        self.right_command_is_windows_key || self.screen_keyboard_style == crate::on_screen_keyboard_layout::Style::Windows
    }

    /// `long_press_duration` in milliseconds, for the gesture code.
    pub fn long_press_millis(&self) -> u64 {
        (Self::clamped_long_press_duration(self.long_press_duration) * 1000.0).round() as u64
    }

    /// The settings in a JSON text; anything that is not understood is left at its default.
    pub fn from_json(text: &str) -> Self {
        let mut settings = Self::default();
        let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) else { return settings };
        take(&object, "audioMode", &mut settings.audio_mode);
        take(&object, "streamPriority", &mut settings.priority);
        take(&object, "shareClipboard", &mut settings.shares_clipboard);
        take(&object, "transferFiles", &mut settings.transfers_files);
        take(&object, "showRemoteNotifications", &mut settings.shows_remote_notifications);
        take(&object, "showStatistics", &mut settings.shows_statistics);
        take(&object, "showDiagnostics", &mut settings.shows_diagnostics);
        take(&object, "statisticsStyle", &mut settings.statistics_style);
        take(&object, "statisticsCorner", &mut settings.statistics_corner);
        take(&object, "windowBorder", &mut settings.window_border);
        take(&object, "windowListSortOrder", &mut settings.window_list_sort_order);
        take(&object, "appListSortOrder", &mut settings.app_list_sort_order);
        take(&object, "windowCardScale", &mut settings.window_card_scale);
        settings.window_card_scale = Self::clamped_window_card_scale(settings.window_card_scale);
        take(&object, "closeButtonAction", &mut settings.close_button_action);
        take(&object, "windowsTitleBar", &mut settings.windows_title_bar);
        take(&object, "viewerMenuButtonCorner", &mut settings.viewer_menu_button_corner);
        take(&object, "usesLocalInputMethod", &mut settings.uses_local_input_method);
        take(&object, "ghostedWindowOpacity", &mut settings.ghosted_window_opacity);
        take(&object, "keyboardLayout", &mut settings.keyboard_layout);
        settings.keyboard_identifications = keyboard_identifications_from(object.get("keyboardIdentifications"));
        take(&object, "rightCommandIsWindowsKey", &mut settings.right_command_is_windows_key);
        take(&object, "macModifierMapping", &mut settings.mac_modifier_mapping);
        take_shortcuts(&object, "windowShortcutsSentToRemote", &mut settings.window_shortcuts_sent_to_remote);
        take_shortcuts(&object, "displayShortcutsSentToRemote", &mut settings.display_shortcuts_sent_to_remote);
        take(&object, "showsRemoteAppsInTaskbar", &mut settings.shows_remote_apps_in_taskbar);
        take(&object, "windowSizeMode", &mut settings.window_size_mode);
        take(&object, "touchMode", &mut settings.touch_mode);
        take(&object, "trackpadEdgeScroll", &mut settings.trackpad_edge_scroll);
        take(&object, "longPressDuration", &mut settings.long_press_duration);
        take(&object, "stageSplitShare", &mut settings.stage_split_share);
        settings.stage_split_share = crate::fold_layout::clamped_share(settings.stage_split_share);
        take(&object, "startsPictureInPictureOnLeave", &mut settings.starts_picture_in_picture_on_leave);
        take(&object, "screenKeyboardLayout", &mut settings.screen_keyboard_layout);
        take(&object, "screenKeyboardStyle", &mut settings.screen_keyboard_style);
        take(&object, "showWelcomeOnLaunch", &mut settings.shows_welcome_on_launch);
        take(&object, "seenHints", &mut settings.seen_hints);
        settings.long_press_duration = Self::clamped_long_press_duration(settings.long_press_duration);
        settings.ghosted_window_opacity = Self::clamped_ghosted_window_opacity(settings.ghosted_window_opacity);
        // A shortcut sent from a window only (the old "Window" switch alone) is sent from a display too: the settings page
        // has no such state (G-66). Only the value in memory changes; the file is rewritten with the next change.
        let from_windows = settings.window_shortcuts_sent_to_remote.clone();
        settings.display_shortcuts_sent_to_remote.extend(from_windows);
        settings
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("settings are plain data")
    }

    /// The saved settings, or the defaults when there is no file or it cannot be read.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|text| Self::from_json(&text)).unwrap_or_default()
    }

    /// Writes the file through a temporary one, so that a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, self.to_json())?;
        std::fs::rename(&temporary, path)
    }

    /// Where the shortcut goes, as the settings page shows it. A shortcut sent from a window is sent from a display too
    /// (`from_json` makes the sets so), so the window set decides `Always`.
    pub fn shortcut_scope(&self, shortcut: SystemShortcut) -> ShortcutScope {
        if self.window_shortcuts_sent_to_remote.contains(&shortcut) {
            ShortcutScope::Always
        } else if self.display_shortcuts_sent_to_remote.contains(&shortcut) {
            ShortcutScope::EntireScreen
        } else {
            ShortcutScope::Local
        }
    }

    /// Writes both sets for one shortcut and leaves the others as they are.
    pub fn set_shortcut_scope(&mut self, shortcut: SystemShortcut, scope: ShortcutScope) {
        if scope == ShortcutScope::Always {
            self.window_shortcuts_sent_to_remote.insert(shortcut);
        } else {
            self.window_shortcuts_sent_to_remote.remove(&shortcut);
        }
        if scope == ShortcutScope::Local {
            self.display_shortcuts_sent_to_remote.remove(&shortcut);
        } else {
            self.display_shortcuts_sent_to_remote.insert(shortcut);
        }
    }

    /// Which key presses stay with this PC while a remote window of this server is in front.
    pub fn key_policy(&self, target: ServerPlatform, is_display: bool) -> KeyPolicy {
        let sent = if is_display { &self.display_shortcuts_sent_to_remote } else { &self.window_shortcuts_sent_to_remote };
        KeyPolicy::new(target, sent.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_of_a_pc_is_one_entry_that_is_set_and_read_back() {
        let mut settings = ClientSettings::default();
        assert_eq!(settings.pc_keyboard_identification(), None);
        settings.set_pc_keyboard_identification(KeyboardIdentificationResult::Jis);
        assert_eq!(settings.pc_keyboard_identification(), Some(KeyboardIdentificationResult::Jis));
        // It is saved with the other keyboards' entries and read back from the file.
        let loaded = ClientSettings::from_json(&serde_json::to_string(&settings).unwrap());
        assert_eq!(loaded.pc_keyboard_identification(), Some(KeyboardIdentificationResult::Jis));
        // Identified again: the entry is replaced, not added.
        settings.set_pc_keyboard_identification(KeyboardIdentificationResult::Ansi);
        assert_eq!(settings.pc_keyboard_identification(), Some(KeyboardIdentificationResult::Ansi));
        assert_eq!(settings.keyboard_identifications.len(), 1);
        // Forgotten (G-98): nothing is kept, and the saved file has no entry either.
        settings.forget_pc_keyboard_identification();
        assert_eq!(settings.pc_keyboard_identification(), None);
        let loaded = ClientSettings::from_json(&serde_json::to_string(&settings).unwrap());
        assert_eq!(loaded.pc_keyboard_identification(), None);
    }

    #[test]
    fn keyboard_identifications_survive_a_save_and_a_load_and_are_left_out_when_empty() {
        assert!(!ClientSettings::default().to_json().contains("keyboardIdentifications"));
        let mut settings = ClientSettings::default();
        settings.keyboard_identifications.insert("usb-1".into(), KeyboardIdentificationEntry { name: "Comet".into(), result: KeyboardIdentificationResult::Jis });
        settings.keyboard_identifications.insert("bt-2".into(), KeyboardIdentificationEntry { name: "Keys".into(), result: KeyboardIdentificationResult::Skipped });
        let text = settings.to_json();
        assert!(text.contains("\"result\": \"jis\""));
        assert_eq!(ClientSettings::from_json(&text).keyboard_identifications, settings.keyboard_identifications);
    }

    #[test]
    fn a_bad_keyboard_identification_entry_is_dropped_alone() {
        let text = r#"{"keyboardIdentifications": {
            "good": {"name": "A", "result": "ansi"},
            "unknown result": {"name": "B", "result": "dvorak"},
            "no name": {"result": "iso"},
            "not an object": 7
        }}"#;
        let settings = ClientSettings::from_json(text);
        assert_eq!(settings.keyboard_identifications.len(), 1);
        assert_eq!(settings.keyboard_identifications["good"].result, KeyboardIdentificationResult::Ansi);
        // Not an object at all: nothing, and the rest of the settings are untouched.
        assert!(ClientSettings::from_json(r#"{"keyboardIdentifications": [1], "showStatistics": true}"#).keyboard_identifications.is_empty());
        assert!(ClientSettings::from_json(r#"{"keyboardIdentifications": [1], "showStatistics": true}"#).shows_statistics);
    }

    #[test]
    fn viewer_chrome_defaults_and_saved_choices_are_independent() {
        assert_eq!(ClientSettings::from_json("{}").windows_title_bar, WindowsTitleBar::RemoteOnly);
        for value in [WindowsTitleBar::Standard, WindowsTitleBar::RemoteOnly] {
            let original = ClientSettings { windows_title_bar: value, viewer_menu_button_corner: OverlayCorner::TopLeading, ..Default::default() };
            let decoded = ClientSettings::from_json(&original.to_json());
            assert_eq!(decoded.windows_title_bar, value);
            assert_eq!(decoded.viewer_menu_button_corner, OverlayCorner::TopLeading);
        }
        let bad = ClientSettings::from_json(r#"{"viewerMenuButtonCorner":"unknown","windowsTitleBar":"standard"}"#);
        assert_eq!(bad.viewer_menu_button_corner, OverlayCorner::BottomTrailing);
        assert_eq!(bad.windows_title_bar, WindowsTitleBar::Standard);
    }

    #[test]
    fn card_scale_persists_and_bounds_invalid_settings() {
        assert_eq!(ClientSettings::from_json("{}").window_card_scale, 1.0);
        let settings = ClientSettings { window_card_scale: 1.5, ..Default::default() };
        assert_eq!(ClientSettings::from_json(&serde_json::to_string(&settings).unwrap()).window_card_scale, 1.5);
        for (json, expected) in [("0.1", 0.5), ("9", 2.0), ("null", 1.0), ("\"broken\"", 1.0)] {
            let settings = ClientSettings::from_json(&format!(r#"{{"windowCardScale":{json},"shareClipboard":false}}"#));
            assert_eq!(settings.window_card_scale, expected);
            assert!(!settings.shares_clipboard);
        }
        assert_eq!(ClientSettings::clamped_window_card_scale(f64::NAN), 1.0);
        assert_eq!(ClientSettings::clamped_window_card_scale(f64::INFINITY), 1.0);
    }

    #[test]
    fn long_press_duration_persists_and_is_bounded() {
        assert_eq!(ClientSettings::from_json("{}").long_press_duration, 0.5);
        assert_eq!(ClientSettings::default().long_press_millis(), 500);
        let value: Value = serde_json::from_str(&ClientSettings::default().to_json()).unwrap();
        assert_eq!(value["longPressDuration"], 0.5);
        for (json, expected) in [("0.8", 0.8), ("0.05", 0.3), ("9", 1.2), ("0.74", 0.7), ("null", 0.5), ("\"slow\"", 0.5)] {
            let settings = ClientSettings::from_json(&format!(r#"{{"longPressDuration":{json},"shareClipboard":false}}"#));
            assert_eq!(settings.long_press_duration, expected, "{json}");
            assert!(!settings.shares_clipboard);
        }
        assert_eq!(ClientSettings { long_press_duration: 0.8, ..Default::default() }.long_press_millis(), 800);
        assert_eq!(ClientSettings::clamped_long_press_duration(f64::NAN), 0.5);
    }

    #[test]
    fn the_defaults() {
        let settings = ClientSettings::default();
        assert_eq!(settings.audio_mode, AudioMode::ViewedApps);
        assert_eq!(settings.priority, StreamPriority::Smoothness);
        assert!(settings.shares_clipboard && settings.transfers_files && settings.shows_remote_notifications);
        assert!(settings.shows_statistics && !settings.shows_diagnostics);
        assert_eq!(settings.statistics_style, StatisticsStyle::Compact);
        assert_eq!(settings.statistics_corner, OverlayCorner::BottomLeading);
        assert_eq!(settings.window_border, WindowBorder::Off);
        assert_eq!(settings.windows_title_bar, WindowsTitleBar::RemoteOnly, "new Windows viewers omit the local caption");
        assert_eq!(settings.close_button_action, CloseButtonAction::StopViewing);
        assert_eq!(settings.ghosted_window_opacity, 0.4);
        assert_eq!(settings.window_shortcuts_sent_to_remote, BTreeSet::from([SystemShortcut::InputSource]));
        assert_eq!(settings.mac_modifier_mapping, MacModifierMapping::CtrlIsCommand);
    }

    #[test]
    fn the_phone_choices_have_the_ipads_keys_and_values() {
        let defaults = ClientSettings::default();
        assert_eq!(defaults.window_size_mode, crate::viewport::SizeMode::Fit);
        assert_eq!(defaults.touch_mode, crate::touch::TouchMode::Touch);
        assert!(defaults.trackpad_edge_scroll);
        let value: Value = serde_json::from_str(&defaults.to_json()).unwrap();
        assert_eq!(value["windowSizeMode"], "fit");
        assert_eq!(value["touchMode"], "oneFingerScroll");
        assert_eq!(value["trackpadEdgeScroll"], true);
        let chosen = ClientSettings::from_json(r#"{"windowSizeMode":"keep","touchMode":"trackpad","trackpadEdgeScroll":false}"#);
        assert_eq!(chosen.window_size_mode, crate::viewport::SizeMode::Keep);
        assert_eq!(chosen.touch_mode, crate::touch::TouchMode::Trackpad);
        assert!(!chosen.trackpad_edge_scroll);
        // A value that is not understood leaves that setting at its default (the iPad's removed "direct" among them is
        // not a value here: the Mac and iPad read it as touch, and so would a client that wrote it).
        let odd = ClientSettings::from_json(r#"{"windowSizeMode":"huge","touchMode":"swipe","shareClipboard":false}"#);
        assert_eq!(odd.window_size_mode, crate::viewport::SizeMode::Fit);
        assert_eq!(odd.touch_mode, crate::touch::TouchMode::Touch);
        assert!(!odd.shares_clipboard);
        // The Windows client's file, with keys this version does not know, loses nothing it knows.
        let windows = ClientSettings::from_json(r#"{"showsRemoteAppsInTaskbar":false,"aFutureKey":{"x":1},"touchMode":"trackpad"}"#);
        assert!(!windows.shows_remote_apps_in_taskbar);
        assert_eq!(windows.touch_mode, crate::touch::TouchMode::Trackpad);
    }

    #[test]
    fn round_trips_through_json() {
        let settings = ClientSettings {
            audio_mode: AudioMode::EntireMac,
            priority: StreamPriority::LowQuality,
            shares_clipboard: false,
            statistics_style: StatisticsStyle::Detailed,
            statistics_corner: OverlayCorner::TopTrailing,
            window_border: WindowBorder::Server,
            windows_title_bar: WindowsTitleBar::RemoteOnly,
            ghosted_window_opacity: 0.65,
            keyboard_layout: KeyboardLayout::Jis,
            window_size_mode: crate::viewport::SizeMode::Keep,
            touch_mode: crate::touch::TouchMode::Trackpad,
            trackpad_edge_scroll: false,
            starts_picture_in_picture_on_leave: true,
            mac_modifier_mapping: MacModifierMapping::Physical,
            window_shortcuts_sent_to_remote: BTreeSet::from([SystemShortcut::AppSwitcher, SystemShortcut::WindowsKey]),
            display_shortcuts_sent_to_remote: BTreeSet::from([SystemShortcut::InputSource, SystemShortcut::AppSwitcher, SystemShortcut::WindowsKey]),
            ..Default::default()
        };
        assert_eq!(ClientSettings::from_json(&settings.to_json()), settings);
    }

    #[test]
    fn the_keys_are_the_mac_clients_where_the_settings_are_the_same() {
        let value: Value = serde_json::from_str(&ClientSettings::default().to_json()).unwrap();
        let object = value.as_object().unwrap();
        for key in [
            "audioMode",
            "streamPriority",
            "shareClipboard",
            "transferFiles",
            "showRemoteNotifications",
            "showStatistics",
            "showDiagnostics",
            "statisticsStyle",
            "statisticsCorner",
            "windowBorder",
            "closeButtonAction",
            "windowsTitleBar",
            "usesLocalInputMethod",
            "ghostedWindowOpacity",
            "keyboardLayout",
            "windowShortcutsSentToRemote",
            "displayShortcutsSentToRemote",
        ] {
            assert!(object.contains_key(key), "{key}");
        }
        assert_eq!(object["audioMode"], "viewedApps");
        assert_eq!(object["statisticsCorner"], "bottomLeading");
        assert_eq!(object["windowShortcutsSentToRemote"], serde_json::json!(["inputSource"]));
    }

    #[test]
    fn a_value_that_is_not_understood_is_the_default_for_that_setting_alone() {
        let settings = ClientSettings::from_json(
            r#"{ "audioMode": "loud", "statisticsStyle": "detailed", "shareClipboard": "yes", "futureSetting": 3,
                 "windowShortcutsSentToRemote": ["appSwitcher", "teleport"] }"#,
        );
        assert_eq!(settings.audio_mode, AudioMode::ViewedApps);
        assert_eq!(settings.statistics_style, StatisticsStyle::Detailed);
        assert!(settings.shares_clipboard);
        // An unknown name is left out and the known ones kept, as on the Mac and the iPad.
        assert_eq!(settings.window_shortcuts_sent_to_remote, BTreeSet::from([SystemShortcut::AppSwitcher]));
        assert_eq!(ClientSettings::from_json("not json"), ClientSettings::default());
        assert_eq!(ClientSettings::from_json("[1, 2]"), ClientSettings::default());
        assert_eq!(ClientSettings::from_json(""), ClientSettings::default());
    }

    /// The four states the two old switches could make: the page shows three, and what it shows is what the policy does.
    #[test]
    fn every_stored_pair_of_shortcut_switches_reads_as_one_scope_that_the_keys_follow() {
        let cases = [
            ("[]", "[]", ShortcutScope::Local),
            ("[]", r#"["appSwitcher"]"#, ShortcutScope::EntireScreen),
            (r#"["appSwitcher"]"#, "[]", ShortcutScope::Always),
            (r#"["appSwitcher"]"#, r#"["appSwitcher"]"#, ShortcutScope::Always),
        ];
        for (window, display, scope) in cases {
            let settings = ClientSettings::from_json(&format!(
                r#"{{ "windowShortcutsSentToRemote": {window}, "displayShortcutsSentToRemote": {display} }}"#
            ));
            assert_eq!(settings.shortcut_scope(SystemShortcut::AppSwitcher), scope, "{window} {display}");
            let in_window = settings.key_policy(ServerPlatform::Windows, false).sent_shortcuts.contains(&SystemShortcut::AppSwitcher);
            let in_display = settings.key_policy(ServerPlatform::Windows, true).sent_shortcuts.contains(&SystemShortcut::AppSwitcher);
            assert_eq!(in_window, scope == ShortcutScope::Always, "{window} {display}");
            assert_eq!(in_display, scope != ShortcutScope::Local, "{window} {display}");
        }
    }

    #[test]
    fn a_scope_writes_both_sets_and_leaves_the_other_shortcuts_alone() {
        let mut settings = ClientSettings::default();
        assert_eq!(settings.shortcut_scope(SystemShortcut::InputSource), ShortcutScope::Always);
        assert_eq!(settings.shortcut_scope(SystemShortcut::WindowsKey), ShortcutScope::Local);
        for scope in [ShortcutScope::EntireScreen, ShortcutScope::Always, ShortcutScope::Local, ShortcutScope::Always] {
            settings.set_shortcut_scope(SystemShortcut::WindowsKey, scope);
            assert_eq!(settings.shortcut_scope(SystemShortcut::WindowsKey), scope);
            assert_eq!(ClientSettings::from_json(&settings.to_json()).shortcut_scope(SystemShortcut::WindowsKey), scope);
            assert_eq!(settings.shortcut_scope(SystemShortcut::InputSource), ShortcutScope::Always);
            assert_eq!(settings.shortcut_scope(SystemShortcut::AppSwitcher), ShortcutScope::Local);
        }
    }

    #[test]
    fn the_faded_opacity_stays_within_what_the_slider_offers() {
        for (given, expected) in [(0.0, 0.2), (0.1, 0.2), (0.5, 0.5), (0.95, 0.9), (7.0, 0.9), (f64::NAN, 0.4), (f64::INFINITY, 0.4)] {
            assert_eq!(ClientSettings::clamped_ghosted_window_opacity(given), expected, "{given}");
        }
        assert_eq!(ClientSettings::from_json(r#"{ "ghostedWindowOpacity": 0.05 }"#).ghosted_window_opacity, 0.2);
        assert_eq!(ClientSettings::from_json(r#"{ "ghostedWindowOpacity": "x" }"#).ghosted_window_opacity, 0.4);
    }

    #[test]
    fn saves_and_loads_a_file() {
        let folder = std::env::temp_dir().join(format!("dm-client-core-settings-{}", std::process::id()));
        let path = folder.join("nested").join("settings.json");
        assert_eq!(ClientSettings::load(&path), ClientSettings::default(), "no file yet");
        let settings = ClientSettings { shows_diagnostics: true, ..Default::default() };
        settings.save(&path).unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(ClientSettings::load(&path), settings);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_key_policy_follows_windows_and_displays() {
        let settings = ClientSettings {
            window_shortcuts_sent_to_remote: BTreeSet::from([SystemShortcut::AppSwitcher]),
            display_shortcuts_sent_to_remote: BTreeSet::from([SystemShortcut::WindowsKey]),
            ..Default::default()
        };
        let window = settings.key_policy(ServerPlatform::Windows, false);
        let display = settings.key_policy(ServerPlatform::Windows, true);
        assert_eq!(window.sent_shortcuts, BTreeSet::from([SystemShortcut::AppSwitcher]));
        assert_eq!(display.sent_shortcuts, BTreeSet::from([SystemShortcut::WindowsKey]));
    }
    /// The Windows client's defaults are those of `Tests/Fixtures/settings/schema.json` (P-settings-schema), which the
    /// Swift `SettingsSchemaTests` and Android's `settings.rs` check for their platforms.
    #[test]
    fn defaults_match_the_shared_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/settings/schema.json")).unwrap();
        let values: serde_json::Value = serde_json::from_str(&ClientSettings::default().to_json()).unwrap();
        for (key, entry) in schema["settings"].as_object().unwrap() {
            let Some(expected) = entry.get("windows").or_else(|| entry.get("all")) else { continue };
            assert_eq!(&values[key], expected, "windows {key}");
        }
    }
}
