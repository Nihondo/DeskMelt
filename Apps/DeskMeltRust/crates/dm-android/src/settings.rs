//! The choices the app keeps (A-12): `dm_client_core::settings::ClientSettings`, a JSON file (`settings.json` in the app's
//! files folder) with the iPad's keys, shown to Kotlin as a flat record of what the settings screen edits. Every other
//! setting in the file is left as it is (the file is read, one field changed, and written back whole).
//!
//! The file is written through a temporary one, so a crash never leaves half a file, and a file that cannot be read gives
//! the defaults.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use dm_client_core::app_list::AppListSortOrder;
use dm_client_core::hardware_keys::KeyInput;
use dm_client_core::keyboard_identification::{resolve, ResolvedLayout};
use dm_client_core::keys::KeyboardLayout;
use dm_client_core::settings::{ClientSettings, KeyboardIdentificationEntry, OverlayCorner};
use dm_client_core::touch::TouchMode;
use dm_client_core::viewport::SizeMode;
use dm_client_core::window_list::WindowListSortOrder;
use dm_protocol::AudioMode;

use crate::screen_keyboard::ScreenKeyboardStyle;

/// Which sound of the remote machine plays here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SoundMode {
    Off,
    ViewedApps,
    EntireComputer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyLayout {
    Automatic,
    Jis,
    Ansi,
    Iso,
}

/// The order of the window cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WindowSort {
    AppName,
    WindowName,
    LastOpened,
}

/// The order of the app tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AppSort {
    Registered,
    AppName,
    LastOpened,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StatisticsCorner {
    TopLeading,
    TopTrailing,
    BottomLeading,
    BottomTrailing,
}

/// The shared streamPriority choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VideoQuality { Smoothness, Sharpness, LowQuality }

/// What the settings screen edits.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeviceSettings {
    pub sound: SoundMode,
    pub video_quality: VideoQuality,
    pub closes_remote_window: bool,
    pub detailed_statistics: bool,
    pub shows_diagnostics: bool,
    /// The paste button of the stage and the server's clipboard (the iPad's `shareClipboard`, A-33).
    pub shares_clipboard: bool,
    /// Files can be sent to the server's windows (the iPad's `transferFiles`, A-34).
    pub transfers_files: bool,
    /// The server's notifications are shown as Android notifications (`showRemoteNotifications`, A-33).
    pub shows_remote_notifications: bool,
    /// Windows keep the remote size (keep mode) instead of being fitted to the screen.
    pub keeps_window_size: bool,
    /// A finger moves a cursor (trackpad mode) instead of pointing where it touches.
    pub touch_is_trackpad: bool,
    pub trackpad_edge_scroll: bool,
    /// How long a finger rests before it is a long press, in seconds, 0.3…1.2 (the iPad's `longPressDuration`, I-36).
    pub long_press_duration: f64,
    pub keyboard_layout: KeyLayout,
    /// A physical keyboard types with the device's own input method (Gboard) instead of the server's: the text it composes is
    /// sent, not the keys (the Mac client's "Use Local Input Method", A-43). The starting value of each window; the stage's
    /// button changes it for one window.
    pub uses_local_input_method: bool,
    /// For a Windows server, the right ⌘ is the Windows key (the iPad's `rightCommandIsWindowsKey`, A-28); takes effect at
    /// the next connection.
    pub right_command_is_windows_key: bool,
    pub shows_statistics: bool,
    pub statistics_corner: StatisticsCorner,
    pub window_sort: WindowSort,
    pub app_sort: AppSort,
    /// The size of the window cards of the server screen, 0.5…2 (the iPad's `windowCardScale`).
    pub window_card_scale: f64,
    /// The welcome tutorial opens at launch (the iPad's `showsWelcomeOnLaunch`, A-53).
    pub shows_welcome_on_launch: bool,
    /// The keyboard drawn in the lower half of the stage (A-75): its layout (automatic: the attached keyboard's, or the
    /// language's) and whose keys it has (the iPad's `screenKeyboardLayout` / `screenKeyboardStyle`).
    pub screen_keyboard_layout: KeyLayout,
    pub screen_keyboard_style: ScreenKeyboardStyle,
    /// The upper half's share of the stage, as the grip was left (`stageSplitShare`).
    pub stage_split_share: f64,
    /// Leaving the app with a window on the stage shows its picture over the other apps (`startsPictureInPictureOnLeave`).
    pub starts_picture_in_picture_on_leave: bool,
}

fn key_layout(layout: KeyboardLayout) -> KeyLayout {
    match layout {
        KeyboardLayout::Automatic => KeyLayout::Automatic,
        KeyboardLayout::Jis => KeyLayout::Jis,
        KeyboardLayout::Ansi => KeyLayout::Ansi,
        KeyboardLayout::Iso => KeyLayout::Iso,
    }
}

pub(crate) fn keyboard_layout(layout: KeyLayout) -> KeyboardLayout {
    match layout {
        KeyLayout::Automatic => KeyboardLayout::Automatic,
        KeyLayout::Jis => KeyboardLayout::Jis,
        KeyLayout::Ansi => KeyboardLayout::Ansi,
        KeyLayout::Iso => KeyboardLayout::Iso,
    }
}

impl From<&ClientSettings> for DeviceSettings {
    fn from(settings: &ClientSettings) -> Self {
        Self {
            video_quality: match settings.priority { dm_protocol::StreamPriority::Smoothness => VideoQuality::Smoothness, dm_protocol::StreamPriority::Sharpness => VideoQuality::Sharpness, dm_protocol::StreamPriority::LowQuality => VideoQuality::LowQuality },
            closes_remote_window: settings.close_button_action == dm_client_core::settings::CloseButtonAction::CloseRemote,
            detailed_statistics: settings.statistics_style == dm_client_core::settings::StatisticsStyle::Detailed,
            shows_diagnostics: settings.shows_diagnostics,
            shares_clipboard: settings.shares_clipboard,
            transfers_files: settings.transfers_files,
            shows_remote_notifications: settings.shows_remote_notifications,
            sound: match settings.audio_mode {
                AudioMode::Off => SoundMode::Off,
                AudioMode::ViewedApps => SoundMode::ViewedApps,
                AudioMode::EntireMac => SoundMode::EntireComputer,
            },
            keeps_window_size: settings.window_size_mode == SizeMode::Keep,
            touch_is_trackpad: settings.touch_mode == TouchMode::Trackpad,
            trackpad_edge_scroll: settings.trackpad_edge_scroll,
            long_press_duration: settings.long_press_duration,
            keyboard_layout: key_layout(settings.keyboard_layout),
            uses_local_input_method: settings.uses_local_input_method,
            right_command_is_windows_key: settings.right_command_is_windows_key,
            shows_statistics: settings.shows_statistics,
            statistics_corner: match settings.statistics_corner {
                OverlayCorner::TopLeading => StatisticsCorner::TopLeading,
                OverlayCorner::TopTrailing => StatisticsCorner::TopTrailing,
                OverlayCorner::BottomLeading => StatisticsCorner::BottomLeading,
                OverlayCorner::BottomTrailing => StatisticsCorner::BottomTrailing,
            },
            window_sort: match settings.window_list_sort_order {
                WindowListSortOrder::AppName => WindowSort::AppName,
                WindowListSortOrder::Name => WindowSort::WindowName,
                WindowListSortOrder::LastOpened => WindowSort::LastOpened,
            },
            app_sort: match settings.app_list_sort_order {
                AppListSortOrder::Registered => AppSort::Registered,
                AppListSortOrder::AppName => AppSort::AppName,
                AppListSortOrder::LastOpened => AppSort::LastOpened,
            },
            window_card_scale: settings.window_card_scale,
            shows_welcome_on_launch: settings.shows_welcome_on_launch,
            screen_keyboard_layout: key_layout(settings.screen_keyboard_layout),
            screen_keyboard_style: settings.screen_keyboard_style.into(),
            stage_split_share: settings.stage_split_share,
            starts_picture_in_picture_on_leave: settings.starts_picture_in_picture_on_leave,
        }
    }
}

impl DeviceSettings {
    /// `settings` with what this record edits changed.
    pub(crate) fn apply_to(&self, settings: &mut ClientSettings) {
        settings.priority = match self.video_quality { VideoQuality::Smoothness => dm_protocol::StreamPriority::Smoothness, VideoQuality::Sharpness => dm_protocol::StreamPriority::Sharpness, VideoQuality::LowQuality => dm_protocol::StreamPriority::LowQuality };
        settings.close_button_action = if self.closes_remote_window { dm_client_core::settings::CloseButtonAction::CloseRemote } else { dm_client_core::settings::CloseButtonAction::StopViewing };
        settings.statistics_style = if self.detailed_statistics { dm_client_core::settings::StatisticsStyle::Detailed } else { dm_client_core::settings::StatisticsStyle::Compact };
        settings.shows_diagnostics = self.shows_diagnostics;
        settings.shares_clipboard = self.shares_clipboard;
        settings.transfers_files = self.transfers_files;
        settings.shows_remote_notifications = self.shows_remote_notifications;
        settings.audio_mode = match self.sound {
            SoundMode::Off => AudioMode::Off,
            SoundMode::ViewedApps => AudioMode::ViewedApps,
            SoundMode::EntireComputer => AudioMode::EntireMac,
        };
        settings.window_size_mode = if self.keeps_window_size { SizeMode::Keep } else { SizeMode::Fit };
        settings.touch_mode = if self.touch_is_trackpad { TouchMode::Trackpad } else { TouchMode::Touch };
        settings.trackpad_edge_scroll = self.trackpad_edge_scroll;
        settings.long_press_duration = ClientSettings::clamped_long_press_duration(self.long_press_duration);
        settings.keyboard_layout = keyboard_layout(self.keyboard_layout);
        settings.uses_local_input_method = self.uses_local_input_method;
        settings.right_command_is_windows_key = self.right_command_is_windows_key;
        settings.shows_statistics = self.shows_statistics;
        settings.statistics_corner = match self.statistics_corner {
            StatisticsCorner::TopLeading => OverlayCorner::TopLeading,
            StatisticsCorner::TopTrailing => OverlayCorner::TopTrailing,
            StatisticsCorner::BottomLeading => OverlayCorner::BottomLeading,
            StatisticsCorner::BottomTrailing => OverlayCorner::BottomTrailing,
        };
        settings.window_list_sort_order = match self.window_sort {
            WindowSort::AppName => WindowListSortOrder::AppName,
            WindowSort::WindowName => WindowListSortOrder::Name,
            WindowSort::LastOpened => WindowListSortOrder::LastOpened,
        };
        settings.app_list_sort_order = match self.app_sort {
            AppSort::Registered => AppListSortOrder::Registered,
            AppSort::AppName => AppListSortOrder::AppName,
            AppSort::LastOpened => AppListSortOrder::LastOpened,
        };
        settings.window_card_scale = ClientSettings::clamped_window_card_scale(self.window_card_scale);
        settings.shows_welcome_on_launch = self.shows_welcome_on_launch;
        settings.screen_keyboard_layout = keyboard_layout(self.screen_keyboard_layout);
        settings.screen_keyboard_style = self.screen_keyboard_style.into();
        settings.stage_split_share = dm_client_core::fold_layout::clamped_share(self.stage_split_share);
        settings.starts_picture_in_picture_on_leave = self.starts_picture_in_picture_on_leave;
    }
}

/// What can show a hint (`dm_client_core::onboarding::Event`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum OnboardingEvent {
    StageOpened,
    KeyPaletteShown,
    ServerShown,
}

impl From<OnboardingEvent> for dm_client_core::onboarding::Event {
    fn from(event: OnboardingEvent) -> Self {
        match event {
            OnboardingEvent::StageOpened => Self::StageOpened,
            OnboardingEvent::KeyPaletteShown => Self::KeyPaletteShown,
            OnboardingEvent::ServerShown => Self::ServerShown,
        }
    }
}

#[derive(uniffi::Object)]
pub struct SettingsStore {
    path: PathBuf,
    settings: Mutex<ClientSettings>,
    /// The key palette library next to the settings (`key_palette.json`), shared by every connection.
    palette: Arc<crate::palette_store::PaletteStore>,
    /// The key remapping rules next to the settings (`key_remap.json`), shared by every connection (A-44).
    key_remap: Arc<crate::key_remap_store::KeyRemapStore>,
    /// The attached keyboards and what each has shown (A-47): runtime state, never saved.
    keyboards: Mutex<crate::keyboards::KeyboardRuntime>,
}

// parity: P-settings-schema
impl SettingsStore {
    /// The whole settings, for a connection (`HostConnection::new`).
    pub fn client_settings(&self) -> ClientSettings {
        self.settings.lock().expect("settings").clone()
    }

    /// The key palette library of this device.
    pub fn palette(&self) -> Arc<crate::palette_store::PaletteStore> {
        Arc::clone(&self.palette)
    }

    /// The key remapping rules of this device.
    pub fn key_remap(&self) -> Arc<crate::key_remap_store::KeyRemapStore> {
        Arc::clone(&self.key_remap)
    }
}

#[uniffi::export]
impl SettingsStore {
    /// `directory` is the app's private files folder; the file is `settings.json` in it.
    #[uniffi::constructor]
    pub fn new(directory: String) -> Arc<Self> {
        let directory = PathBuf::from(directory);
        let palette = Arc::new(crate::palette_store::PaletteStore::open(&directory));
        let key_remap = Arc::new(crate::key_remap_store::KeyRemapStore::open(&directory));
        let path = directory.join("settings.json");
        let mut settings = ClientSettings::load(&path);
        // The core's default is the Windows client's; a phone starts as the iPad does, with the right ⌘ left alone.
        if !has_saved_key(&path, "rightCommandIsWindowsKey") {
            settings.right_command_is_windows_key = false;
        }
        Arc::new(Self { path, settings: Mutex::new(settings), palette, key_remap, keyboards: Mutex::default() })
    }

    /// Like [`SettingsStore::new`] for a device whose windows are better kept at their own size until the user chooses
    /// (`keeps_window_size_by_default`: a phone or a handheld, whose smallest screen side is under 600 dp). Such a device
    /// starts as the iPhone does (`ClientSettings.registerDefaults` there): windows kept at their size, and typing through
    /// this device's input method (G-75 2-1, decided 2026-11-30). The choice of the file wins; without one the default is
    /// kept in memory, and goes to the file with the next save of any setting.
    #[uniffi::constructor(name = "for_device")]
    pub fn for_device(directory: String, keeps_window_size_by_default: bool) -> Arc<Self> {
        let store = Self::new(directory);
        if keeps_window_size_by_default {
            let mut settings = store.settings.lock().expect("settings");
            if !has_window_size_choice(&store.path) {
                settings.window_size_mode = SizeMode::Keep;
            }
            if !has_saved_key(&store.path, "usesLocalInputMethod") {
                settings.uses_local_input_method = true;
            }
        }
        store
    }

    pub fn settings(&self) -> DeviceSettings {
        DeviceSettings::from(&*self.settings.lock().expect("settings"))
    }

    /// Keeps `settings` and writes the file. False when the file could not be written (the choice still holds until the
    /// app is closed).
    pub fn update(&self, settings: DeviceSettings) -> bool {
        let mut current = self.settings.lock().expect("settings");
        settings.apply_to(&mut current);
        current.save(&self.path).is_ok()
    }

    // MARK: The welcome tutorial and hints (A-53, P-onboarding)

    /// Whether the welcome tutorial opens at launch; `is_suppressed` when the UI tests asked for none.
    pub fn shows_welcome_at_launch(&self, is_suppressed: bool) -> bool {
        dm_client_core::onboarding::shows_welcome(self.settings.lock().expect("settings").shows_welcome_on_launch, is_suppressed)
    }

    /// The hint `event` shows (its name), if it has not been shown yet. Showing it is `mark_hint_seen`.
    pub fn hint_for(&self, event: OnboardingEvent) -> Option<String> {
        let seen = self.settings.lock().expect("settings").seen_hints.clone();
        dm_client_core::onboarding::hint_for(event.into(), &seen).map(|hint| hint.name().to_string())
    }

    /// Remembers that the hint named `name` was shown, and writes the file.
    pub fn mark_hint_seen(&self, name: String) {
        let Some(hint) = dm_client_core::onboarding::Hint::from_name(&name) else { return };
        let mut current = self.settings.lock().expect("settings");
        current.seen_hints = dm_client_core::onboarding::marking(hint, &current.seen_hints);
        let _ = current.save(&self.path);
    }

    /// Whether a hint was shown already ("Show Hints Again" is dimmed while none was).
    pub fn has_seen_hints(&self) -> bool {
        !self.settings.lock().expect("settings").seen_hints.is_empty()
    }

    /// Settings › General › "Show Hints Again".
    pub fn reset_hints(&self) {
        let mut current = self.settings.lock().expect("settings");
        current.seen_hints.clear();
        let _ = current.save(&self.path);
    }

    // MARK: The key palette's editor (A-18b)

    /// The built-in presets, then the user's.
    pub fn palette_presets(&self) -> Vec<crate::palette_edit::PalettePresetInfo> {
        self.palette.presets().iter().map(crate::palette_edit::preset_info).collect()
    }

    /// The keys of a preset; empty for an unknown id.
    pub fn palette_preset_keys(&self, id: String) -> Vec<crate::palette_edit::PaletteKeyInfo> {
        crate::palette_edit::parse_id(&id)
            .and_then(|id| self.palette.preset(id))
            .map(|preset| preset.keys.iter().map(crate::palette_edit::key_info).collect())
            .unwrap_or_default()
    }

    /// What the key picker offers.
    pub fn palette_key_options(&self) -> crate::palette_edit::PaletteKeyOptions {
        crate::palette_edit::key_options()
    }

    /// A copy of a preset (the standard one for a new preset) with `name`, for the user to change. Its id; none for an
    /// unknown preset.
    pub fn palette_duplicate(&self, id: String, name: String) -> Option<String> {
        let id = crate::palette_edit::parse_id(&id)?;
        self.palette.duplicate(id, &name).map(|preset| preset.id.to_string())
    }

    /// False for a built-in or unknown preset.
    pub fn palette_rename(&self, id: String, name: String) -> bool {
        crate::palette_edit::parse_id(&id).is_some_and(|id| self.palette.rename(id, &name))
    }

    /// Removes one of the user's presets; the apps that used it use the standard one again.
    pub fn palette_delete(&self, id: String) {
        if let Some(id) = crate::palette_edit::parse_id(&id) {
            self.palette.delete(id);
        }
    }

    /// Adds a key at the end of one of the user's presets. False when the spec names no key or the preset is not the
    /// user's.
    pub fn palette_add_key(&self, id: String, spec: crate::palette_edit::PaletteKeySpec) -> bool {
        match (crate::palette_edit::parse_id(&id), crate::palette_edit::key_from_spec(&spec)) {
            (Some(id), Some(key)) => self.palette.add_key(id, key),
            _ => false,
        }
    }

    /// Puts the key a spec describes (with its title) in the place of the key at `index`. False when the preset is a
    /// built-in or unknown one, `index` is past the end, or the spec names no key.
    pub fn palette_replace_key(&self, id: String, index: u32, spec: crate::palette_edit::PaletteKeySpec) -> bool {
        match (crate::palette_edit::parse_id(&id), crate::palette_edit::key_from_spec(&spec)) {
            (Some(id), Some(key)) => self.palette.replace_key(id, index as usize, key),
            _ => false,
        }
    }

    pub fn palette_remove_key(&self, id: String, index: u32) -> bool {
        crate::palette_edit::parse_id(&id).is_some_and(|id| self.palette.remove_key(id, index as usize))
    }

    /// Takes the key at `from` and puts it at `to`.
    pub fn palette_move_key(&self, id: String, from: u32, to: u32) -> bool {
        crate::palette_edit::parse_id(&id).is_some_and(|id| self.palette.move_key(id, from as usize, to as usize))
    }

    /// What each remote app remembers, by the app's name.
    pub fn palette_assignments(&self) -> Vec<crate::palette_edit::PaletteAssignmentInfo> {
        self.palette
            .assignments()
            .into_iter()
            .map(|(app_key, assignment)| {
                let preset = self.palette.preset(assignment.preset_id).unwrap_or_else(dm_client_core::key_palette::KeyPalettePreset::standard);
                let gamepad = assignment.gamepad_profile_id.and_then(|id| self.palette.gamepad_profile(id));
                let touch_is_trackpad = self.palette.touch_override(&app_key);
                crate::palette_edit::PaletteAssignmentInfo {
                    app_key,
                    app_name: assignment.app_name,
                    preset_name: preset.name,
                    is_preset_built_in: preset.is_built_in,
                    is_floating: assignment.is_floating,
                    touch_is_trackpad,
                    gamepad_profile_name: gamepad.as_ref().map(|profile| profile.name.clone()),
                    is_gamepad_profile_built_in: gamepad.as_ref().is_some_and(|profile| profile.is_built_in),
                    shows_virtual_gamepad: assignment.shows_virtual_gamepad,
                }
            })
            .collect()
    }

    /// The id of the preset the app uses (the standard one when none is remembered).
    pub fn palette_preset_id(&self, app_key: String) -> String {
        self.palette.preset_for_app(&app_key).id.to_string()
    }

    /// Gives the app a preset, remembered for the app on every server. False for an unknown preset.
    pub fn palette_choose(&self, app_key: String, app_name: String, preset_id: String) -> bool {
        crate::palette_edit::parse_id(&preset_id).is_some_and(|id| self.palette.choose(&app_key, &app_name, id))
    }

    /// Whether the app's bar floats over the window.
    pub fn palette_is_floating(&self, app_key: String) -> bool {
        self.palette.is_floating(&app_key)
    }

    pub fn palette_set_floating(&self, app_key: String, app_name: String, is_floating: bool) {
        self.palette.set_floating(&app_key, &app_name, is_floating);
    }

    /// Where the floating bar was left and whether it is folded.
    pub fn palette_floating_layout(&self) -> crate::keys::FloatingLayout {
        let ((x, y), is_collapsed) = self.palette.floating_layout();
        crate::keys::FloatingLayout { x, y, is_collapsed }
    }

    /// Remembers where the floating bar was left (fractions of its area).
    pub fn palette_set_floating_position(&self, x: f64, y: f64) {
        self.palette.set_floating_position((x, y));
    }

    pub fn palette_set_floating_collapsed(&self, is_collapsed: bool) {
        self.palette.set_floating_collapsed(is_collapsed);
    }

    // MARK: Touch mode of an app (A-18)

    /// The touch mode chosen for the app: trackpad (true) or touch (false); none when it follows the default (the setting).
    pub fn palette_touch_override(&self, app_key: String) -> Option<bool> {
        self.palette.touch_override(&app_key)
    }

    /// Chooses the touch mode of the app, remembered for the app on every server; none removes the choice.
    pub fn palette_set_touch_override(&self, app_key: String, app_name: String, is_trackpad: Option<bool>) {
        self.palette.set_touch_override(&app_key, &app_name, is_trackpad);
    }

    // MARK: Game controller profiles (A-18d)

    /// The built-in profiles, then the user's.
    pub fn palette_gamepad_profiles(&self) -> Vec<crate::palette_edit::GamepadProfileInfo> {
        self.palette.gamepad_profiles().iter().map(crate::palette_edit::profile_info).collect()
    }

    /// Every control of the pad with what a profile binds it to; empty for an unknown profile.
    pub fn palette_gamepad_controls(&self, profile_id: String) -> Vec<crate::palette_edit::GamepadControlInfo> {
        crate::palette_edit::parse_id(&profile_id)
            .and_then(|id| self.palette.gamepad_profile(id))
            .map(|profile| crate::palette_edit::control_infos(&profile))
            .unwrap_or_default()
    }

    /// A copy of a profile with `name`, for the user to change. Its id; none for an unknown profile.
    pub fn palette_duplicate_gamepad_profile(&self, profile_id: String, name: String) -> Option<String> {
        let id = crate::palette_edit::parse_id(&profile_id)?;
        self.palette.duplicate_gamepad_profile(id, &name).map(|profile| profile.id.to_string())
    }

    /// False for a built-in or unknown profile.
    pub fn palette_rename_gamepad_profile(&self, profile_id: String, name: String) -> bool {
        crate::palette_edit::parse_id(&profile_id).is_some_and(|id| self.palette.rename_gamepad_profile(id, &name))
    }

    /// Removes one of the user's profiles; the apps that used it use the default one again.
    pub fn palette_delete_gamepad_profile(&self, profile_id: String) {
        if let Some(id) = crate::palette_edit::parse_id(&profile_id) {
            self.palette.delete_gamepad_profile(id);
        }
    }

    /// Binds a control of one of the user's profiles to a key, or (`spec` none) to nothing. False when the profile is a
    /// built-in or unknown one, the control is unknown, or the spec names no key.
    pub fn palette_bind_gamepad_control(&self, profile_id: String, control_id: String, spec: Option<crate::palette_edit::PaletteKeySpec>) -> bool {
        let (Some(id), Some(control)) = (crate::palette_edit::parse_id(&profile_id), dm_client_core::gamepad_keys::PadControl::from_id(&control_id)) else {
            return false;
        };
        let key = match spec {
            Some(spec) => match crate::palette_edit::key_from_spec(&spec) {
                Some(key) => Some(key),
                None => return false,
            },
            None => None,
        };
        self.palette.bind_gamepad_control(id, control, key)
    }

    /// The id of the profile the app uses (the default one when none is remembered).
    pub fn palette_gamepad_profile_id(&self, app_key: String) -> String {
        self.palette.gamepad_profile_for_app(&app_key).id.to_string()
    }

    /// Gives the app a profile, remembered for the app on every server. False for an unknown profile.
    pub fn palette_choose_gamepad_profile(&self, app_key: String, app_name: String, profile_id: String) -> bool {
        crate::palette_edit::parse_id(&profile_id).is_some_and(|id| self.palette.choose_gamepad_profile(&app_key, &app_name, id))
    }

    /// Whether the app gets the pad as the server's virtual controller (true) or as keys (false, until it is chosen).
    pub fn palette_sends_controller(&self, app_key: String) -> bool {
        self.palette.sends_controller_directly(&app_key)
    }

    /// Whether the on-screen game pad is shown over the app's windows (false until it is chosen).
    pub fn palette_shows_virtual_gamepad(&self, app_key: String) -> bool {
        self.palette.shows_virtual_gamepad(&app_key)
    }

    pub fn palette_set_shows_virtual_gamepad(&self, app_key: String, app_name: String, is_shown: bool) {
        self.palette.set_shows_virtual_gamepad(&app_key, &app_name, is_shown);
    }

    pub fn palette_set_sends_controller(&self, app_key: String, app_name: String, is_direct: bool) {
        self.palette.set_sends_controller_directly(&app_key, &app_name, is_direct);
    }

    /// Forgets what an app remembered: it uses the defaults again.
    pub fn palette_remove_assignment(&self, app_key: String) {
        self.palette.remove_assignment(&app_key);
    }

    /// The keyboard type to tell a server in the hello (`LMGetKbdType`), or none when nothing is known: the setting if the user
    /// chose one, else what "Identify Keyboard" found for the keyboard used last (or the only one attached), else what that
    /// keyboard showed. Keys that come later tell the server the same way (`Session::hardware_key`, protocol 26).
    pub fn keyboard_type(&self) -> Option<u32> {
        let descriptor = self.keyboards.lock().expect("keyboards").hello_descriptor();
        self.resolve_layout(&descriptor).keyboard_type
    }

    /// The keyboard to draw in the lower half of the stage: its own setting, else the keyboard layout setting, else the attached
    /// keyboard's, else by the device's language (the iPad's `StageView.screenKeyboardLayout`).
    pub fn screen_keyboard_kind(&self, is_japanese: bool) -> crate::screen_keyboard::ScreenKeyboardKind {
        let setting = {
            let current = self.settings.lock().expect("settings");
            if current.screen_keyboard_layout == KeyboardLayout::Automatic { current.keyboard_layout } else { current.screen_keyboard_layout }
        };
        dm_client_core::on_screen_keyboard_layout::Kind::new(setting, self.keyboard_type(), is_japanese).into()
    }

    /// What "Identify Keyboard" found for keyboard `descriptor`, or none when it was not asked about.
    pub fn keyboard_identification(&self, descriptor: String) -> Option<crate::keyboards::KeyboardIdentified> {
        let current = self.settings.lock().expect("settings");
        current.keyboard_identifications.get(&descriptor).map(|entry| entry.result.into())
    }

    /// Keeps what "Identify Keyboard" found for keyboard `descriptor` (`name` is what the settings show it as), or that it was
    /// skipped, and writes the file. What the keyboard showed before is forgotten: the finding counts from now on. False when
    /// the file could not be written (the finding still holds until the app is closed).
    pub fn set_keyboard_identification(&self, descriptor: String, name: String, result: crate::keyboards::KeyboardIdentified) -> bool {
        let is_saved = {
            let mut current = self.settings.lock().expect("settings");
            current.keyboard_identifications.insert(descriptor.clone(), KeyboardIdentificationEntry { name, result: result.into() });
            current.save(&self.path).is_ok()
        };
        self.keyboards.lock().expect("keyboards").forget(&descriptor);
        is_saved
    }

    /// Forgets what "Identify Keyboard" found for keyboard `descriptor`, or that it was skipped (G-98), and writes the file: the
    /// keyboard counts as never asked about again. What it showed is kept. False when the file could not be written.
    pub fn forget_keyboard_identification(&self, descriptor: String) -> bool {
        let mut current = self.settings.lock().expect("settings");
        current.keyboard_identifications.remove(&descriptor);
        current.save(&self.path).is_ok()
    }

    /// The keyboards that are attached now (the ones "Identify Keyboard" can be asked about), as Kotlin lists them: the
    /// hello speaks for the only one, and what a keyboard that is gone showed is forgotten.
    pub fn set_connected_keyboards(&self, descriptors: Vec<String>) {
        self.keyboards.lock().expect("keyboards").set_connected(descriptors);
    }

    /// Forgets what keyboard `descriptor` showed (it was unplugged).
    pub fn forget_keyboard_evidence(&self, descriptor: String) {
        self.keyboards.lock().expect("keyboards").forget(&descriptor);
    }
}

impl SettingsStore {
    /// A key of keyboard `descriptor` is about to be used: a press may be evidence of what the keyboard is (a key only a
    /// Japanese keyboard has, the character of a symbol key). `unicode_char`: `KeyEvent.getUnicodeChar(0)`, 0 if unknown.
    pub(crate) fn note_key(&self, descriptor: &str, input: &KeyInput, unicode_char: i32) {
        self.keyboards.lock().expect("keyboards").note_key(descriptor, input, unicode_char);
    }

    /// The layout that applies to keyboard `descriptor` now: the type to type with on a Mac server, and whether the
    /// grave accent's position is 半角/全角. The one decision all of the key handling asks (`keyboard_identification::resolve`).
    pub(crate) fn resolve_layout(&self, descriptor: &str) -> ResolvedLayout {
        let (layout, identified) = {
            let current = self.settings.lock().expect("settings");
            let identified = current.keyboard_identifications.get(descriptor).and_then(|entry| entry.result.keyboard_type());
            (current.keyboard_layout, identified)
        };
        let evidence = self.keyboards.lock().expect("keyboards").evidence(descriptor);
        resolve(layout, identified, &evidence)
    }

    /// What a key recording writes down about keyboard `descriptor` (G-89): the layout setting, what "Identify Keyboard" found
    /// for it and what it has shown so far.
    pub(crate) fn keyboard_facts(&self, descriptor: &str) -> (dm_client_core::keys::KeyboardLayout, Option<u32>, dm_client_core::keyboard_identification::KeyboardEvidence) {
        let (layout, identified) = {
            let current = self.settings.lock().expect("settings");
            let identified = current.keyboard_identifications.get(descriptor).and_then(|entry| entry.result.keyboard_type());
            (current.keyboard_layout, identified)
        };
        (layout, identified, self.keyboards.lock().expect("keyboards").evidence(descriptor))
    }

    /// The layout of the keyboard the hello speaks for (the one used last, or the only one attached).
    pub(crate) fn current_layout(&self) -> ResolvedLayout {
        let descriptor = self.keyboards.lock().expect("keyboards").hello_descriptor();
        self.resolve_layout(&descriptor)
    }
}

/// Whether the settings file already holds a choice of fit or keep (a missing or unreadable file holds none).
fn has_window_size_choice(path: &std::path::Path) -> bool {
    has_saved_key(path, "windowSizeMode")
}

/// Whether the settings file holds a value for `key` (a missing or unreadable file holds none).
fn has_saved_key(path: &std::path::Path, key: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(&format!("\"{key}\"")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("deskmelt-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_new_store_has_the_defaults() {
        let store = SettingsStore::new(folder("defaults"));
        let settings = store.settings();
        assert_eq!(settings.sound, SoundMode::ViewedApps);
        assert!(!settings.keeps_window_size && !settings.touch_is_trackpad && settings.trackpad_edge_scroll);
        assert_eq!(settings.long_press_duration, 0.5);
        assert_eq!(settings.keyboard_layout, KeyLayout::Automatic);
        assert!(!settings.uses_local_input_method, "a physical keyboard sends keys, as before");
        assert!(!settings.right_command_is_windows_key, "the iPad's default, not the Windows client's");
        assert!(settings.shows_statistics);
        assert_eq!(settings.statistics_corner, StatisticsCorner::BottomLeading);
        assert_eq!((settings.window_sort, settings.app_sort), (WindowSort::AppName, AppSort::Registered));
        assert_eq!(store.keyboard_type(), None);
    }

    #[test]
    fn a_presets_key_is_replaced_and_the_picker_opens_on_the_new_one() {
        use crate::palette_edit::{PaletteKeyKind, PaletteKeySpec};
        let directory = folder("replacekey");
        let store = SettingsStore::new(directory.clone());
        let id = store.palette_duplicate(dm_client_core::key_palette::KeyPalettePreset::STANDARD_ID.to_string(), "Mine".into()).unwrap();
        let count = store.palette_preset_keys(id.clone()).len();
        let spec = PaletteKeySpec { kind: PaletteKeyKind::Text, target: "ls".into(), modifiers: Vec::new(), title: Some("List".into()) };
        assert!(store.palette_replace_key(id.clone(), 1, spec.clone()));
        assert!(!store.palette_replace_key(id.clone(), 99, spec.clone()));
        let keys = SettingsStore::new(directory).palette_preset_keys(id);
        assert_eq!(keys.len(), count);
        assert_eq!(keys[1].title.as_deref(), Some("List"));
        assert_eq!(keys[1].spec, Some(spec));
    }

    #[test]
    fn a_gamepad_controls_title_is_kept_and_the_picker_opens_on_it() {
        use crate::palette_edit::{PaletteKeyKind, PaletteKeySpec};
        let directory = folder("padtitle");
        let store = SettingsStore::new(directory.clone());
        let id = store.palette_duplicate_gamepad_profile(dm_client_core::gamepad_keys::GamepadProfile::ARROW_KEYS_ID.to_string(), "Mine".into()).unwrap();
        let spec = PaletteKeySpec { kind: PaletteKeyKind::Special, target: "36".into(), modifiers: Vec::new(), title: Some("Go".into()) };
        assert!(store.palette_bind_gamepad_control(id.clone(), "a".into(), Some(spec.clone())));
        let again = SettingsStore::new(directory);
        let control = again.palette_gamepad_controls(id).into_iter().find(|control| control.id == "a").unwrap();
        let binding = control.binding.unwrap();
        assert_eq!(binding.title.as_deref(), Some("Go"));
        assert_eq!(binding.spec, Some(spec));
    }

    #[test]
    fn the_local_input_method_choice_is_kept_in_the_shared_settings_file() {
        let directory = folder("localime");
        let store = SettingsStore::new(directory.clone());
        let mut settings = store.settings();
        settings.uses_local_input_method = true;
        assert!(store.update(settings));
        let again = SettingsStore::new(directory);
        assert!(again.settings().uses_local_input_method);
        assert!(again.client_settings().uses_local_input_method, "the core's own setting, the Mac client's key");
    }

    #[test]
    fn the_right_command_choice_is_kept_and_the_hello_follows_it() {
        let directory = folder("rightcmd");
        let store = SettingsStore::new(directory.clone());
        let mut settings = store.settings();
        settings.right_command_is_windows_key = true;
        assert!(store.update(settings));
        let again = SettingsStore::new(directory);
        assert!(again.settings().right_command_is_windows_key);
        assert!(again.client_settings().right_command_is_windows_key);
    }

    #[test]
    fn a_small_screen_keeps_the_windows_size_until_the_user_chooses() {
        // No file: the device's default (a phone keeps, a tablet fits).
        assert!(SettingsStore::for_device(folder("phone"), true).settings().keeps_window_size);
        // A phone types through its own input method by default, as the iPhone does; a tablet does not.
        assert!(SettingsStore::for_device(folder("phone-ime"), true).settings().uses_local_input_method);
        assert!(!SettingsStore::for_device(folder("tablet-ime"), false).settings().uses_local_input_method);
        assert!(!SettingsStore::for_device(folder("tablet"), false).settings().keeps_window_size);
        // A file with a choice wins over the default, whichever it is.
        let directory = folder("chosen");
        std::fs::write(PathBuf::from(&directory).join("settings.json"), r#"{"windowSizeMode":"fit"}"#).unwrap();
        assert!(!SettingsStore::for_device(directory, true).settings().keeps_window_size);
        // A file without one (the user changed something else) gets the default.
        let directory = folder("other");
        std::fs::write(PathBuf::from(&directory).join("settings.json"), r#"{"windowCardScale":1.5}"#).unwrap();
        assert!(SettingsStore::for_device(directory, true).settings().keeps_window_size);
    }

    #[test]
    fn a_choice_is_kept_after_the_app_starts_again() {
        let directory = folder("kept");
        let store = SettingsStore::new(directory.clone());
        let mut settings = store.settings();
        settings.video_quality = VideoQuality::Sharpness;
        settings.closes_remote_window = true;
        settings.detailed_statistics = true;
        settings.shows_diagnostics = true;
        settings.touch_is_trackpad = true;
        settings.keeps_window_size = true;
        settings.sound = SoundMode::EntireComputer;
        settings.keyboard_layout = KeyLayout::Jis;
        settings.statistics_corner = StatisticsCorner::TopTrailing;
        settings.window_sort = WindowSort::LastOpened;
        settings.app_sort = AppSort::AppName;
        settings.window_card_scale = 1.25;
        settings.long_press_duration = 0.8;
        assert!(store.update(settings.clone()));
        let again = SettingsStore::new(directory);
        assert_eq!(again.settings(), settings);
        assert_eq!(again.client_settings().window_card_scale, 1.25);
        assert_eq!(again.client_settings().long_press_millis(), 800);
        assert_eq!(again.keyboard_type(), Some(42));
        assert!(again.client_settings().touch_mode == TouchMode::Trackpad);
        assert_eq!(again.client_settings().audio_mode, AudioMode::EntireMac);
    }

    #[test]
    fn what_the_screen_does_not_edit_stays_as_it_was_in_the_file() {
        let directory = folder("rest");
        std::fs::write(
            PathBuf::from(&directory).join("settings.json"),
            r#"{"shareClipboard":false,"windowCardScale":1.5,"aFutureKey":1}"#,
        )
        .unwrap();
        let store = SettingsStore::new(directory.clone());
        let mut settings = store.settings();
        settings.touch_is_trackpad = true;
        assert!(store.update(settings));
        let saved = ClientSettings::load(&PathBuf::from(&directory).join("settings.json"));
        assert!(!saved.shares_clipboard);
        assert_eq!(saved.window_card_scale, 1.5);
        assert_eq!(saved.touch_mode, TouchMode::Trackpad);
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_the_defaults() {
        let directory = folder("broken");
        std::fs::write(PathBuf::from(&directory).join("settings.json"), "{ nonsense").unwrap();
        let store = SettingsStore::new(directory);
        assert_eq!(store.settings().sound, SoundMode::ViewedApps);
    }

    fn press(scan_code: i32) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state: 0, is_down: true, is_repeat: false }
    }

    #[test]
    fn what_identify_keyboard_found_is_kept_for_that_keyboard_and_after_a_restart() {
        let directory = folder("identified");
        let store = SettingsStore::new(directory.clone());
        assert_eq!(store.keyboard_identification("A".into()), None);
        assert!(store.set_keyboard_identification("A".into(), "Comet".into(), crate::keyboards::KeyboardIdentified::Jis));
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(42), is_jis: true });
        assert_eq!(store.resolve_layout("B"), ResolvedLayout::default(), "another keyboard knows nothing");
        // After a restart nothing was pressed yet, and the first key may be 半角/全角: the saved result alone says JIS.
        let restarted = SettingsStore::new(directory);
        assert_eq!(restarted.keyboard_identification("A".into()), Some(crate::keyboards::KeyboardIdentified::Jis));
        assert_eq!(restarted.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(42), is_jis: true });
    }

    #[test]
    fn a_forgotten_keyboard_is_not_identified_any_more_after_a_restart_and_the_others_stay() {
        let directory = folder("forget-identified");
        let store = SettingsStore::new(directory.clone());
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Skipped);
        store.set_keyboard_identification("B".into(), "B".into(), crate::keyboards::KeyboardIdentified::Ansi);
        assert!(store.forget_keyboard_identification("A".into()));
        assert_eq!(store.keyboard_identification("A".into()), None);
        let restarted = SettingsStore::new(directory);
        assert_eq!(restarted.keyboard_identification("A".into()), None);
        assert_eq!(restarted.keyboard_identification("B".into()), Some(crate::keyboards::KeyboardIdentified::Ansi));
    }

    #[test]
    fn a_japanese_key_of_one_keyboard_does_not_change_another() {
        let store = SettingsStore::new(folder("two-keyboards"));
        store.set_keyboard_identification("B".into(), "B".into(), crate::keyboards::KeyboardIdentified::Ansi);
        store.note_key("A", &press(92), 0); // 変換 on keyboard A
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(42), is_jis: true });
        assert_eq!(store.resolve_layout("B"), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
        // Typing on B, then A, then B again: each gets its own answer.
        store.note_key("B", &press(30), 'a' as i32);
        assert_eq!(store.resolve_layout("B").keyboard_type, Some(40));
        store.note_key("A", &press(30), 'a' as i32);
        assert_eq!(store.resolve_layout("A").keyboard_type, Some(42));
        assert_eq!(store.resolve_layout("B").keyboard_type, Some(40));
        // A is unplugged: B is the same and A, when it comes back, starts without evidence.
        store.set_connected_keyboards(vec!["B".into()]);
        assert_eq!(store.resolve_layout("B"), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
        store.set_connected_keyboards(vec!["A".into(), "B".into()]);
        assert_eq!(store.resolve_layout("A"), ResolvedLayout::default());
    }

    #[test]
    fn identifying_a_keyboard_again_beats_what_its_keys_showed_in_the_same_run() {
        let store = SettingsStore::new(folder("identify-again"));
        store.note_key("A", &press(89), 0); // ろ: a JIS keyboard
        assert_eq!(store.resolve_layout("A").keyboard_type, Some(42));
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Ansi);
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Iso);
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(41), is_jis: false });
    }

    #[test]
    fn a_skipped_keyboard_is_decided_by_its_keys() {
        let store = SettingsStore::new(folder("skipped"));
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Skipped);
        assert_eq!(store.resolve_layout("A"), ResolvedLayout::default());
        store.note_key("A", &press(26), '@' as i32); // the key of "@" types "@": the OS knows a JIS keyboard
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(42), is_jis: false });
        assert_eq!(store.keyboard_identification("A".into()), Some(crate::keyboards::KeyboardIdentified::Skipped));
    }

    #[test]
    fn the_layout_setting_beats_what_was_found() {
        let store = SettingsStore::new(folder("setting-wins"));
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Jis);
        let mut settings = store.settings();
        settings.keyboard_layout = KeyLayout::Ansi;
        assert!(store.update(settings));
        assert_eq!(store.resolve_layout("A"), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
    }

    #[test]
    fn the_hello_speaks_for_the_keyboard_in_use() {
        let store = SettingsStore::new(folder("hello"));
        store.set_keyboard_identification("A".into(), "A".into(), crate::keyboards::KeyboardIdentified::Jis);
        store.set_keyboard_identification("B".into(), "B".into(), crate::keyboards::KeyboardIdentified::Ansi);
        store.set_connected_keyboards(vec!["A".into(), "B".into()]);
        assert_eq!(store.keyboard_type(), None, "two keyboards and none used");
        store.note_key("B", &press(30), 0);
        assert_eq!(store.keyboard_type(), Some(40));
        store.note_key("A", &press(30), 0);
        assert_eq!(store.keyboard_type(), Some(42));
        // One keyboard attached and not used yet: the hello speaks for it.
        store.set_connected_keyboards(vec!["B".into()]);
        assert_eq!(store.keyboard_type(), Some(40));
    }
    #[test]
    fn a_hint_shows_once_until_the_hints_are_reset() {
        let store = SettingsStore::new(folder("hints"));
        assert_eq!(store.hint_for(OnboardingEvent::StageOpened).as_deref(), Some("stage.firstOpen"));
        store.mark_hint_seen("stage.firstOpen".into());
        assert_eq!(store.hint_for(OnboardingEvent::StageOpened), None);
        assert_eq!(store.hint_for(OnboardingEvent::KeyPaletteShown).as_deref(), Some("keyPalette.firstShow"));
        assert_eq!(store.hint_for(OnboardingEvent::ServerShown).as_deref(), Some("server.firstShow"));
        let reopened = SettingsStore::new(store.path.parent().unwrap().to_string_lossy().into_owned());
        assert_eq!(reopened.hint_for(OnboardingEvent::StageOpened), None);
        reopened.reset_hints();
        assert_eq!(reopened.hint_for(OnboardingEvent::StageOpened).as_deref(), Some("stage.firstOpen"));
        assert!(reopened.shows_welcome_at_launch(false));
        assert!(!reopened.shows_welcome_at_launch(true));
    }

    /// A tablet's and a phone's defaults are those of `Tests/Fixtures/settings/schema.json` (P-settings-schema).
    #[test]
    fn defaults_match_the_shared_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/settings/schema.json")).unwrap();
        for (platform, is_phone) in [("android", false), ("androidPhone", true)] {
            let store = SettingsStore::for_device(folder(&format!("schema-{platform}")), is_phone);
            let values: serde_json::Value = serde_json::from_str(&store.client_settings().to_json()).unwrap();
            for (key, entry) in schema["settings"].as_object().unwrap() {
                let expected = entry.get(platform).or_else(|| entry.get("android")).or_else(|| entry.get("all"));
                let Some(expected) = expected else { continue };
                assert_eq!(&values[key], expected, "{platform} {key}");
            }
        }
    }
}
