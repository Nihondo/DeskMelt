//! The server's settings (`ServerSettings` / `ServerInstanceConfig` on the Mac): one JSON file per instance in
//! `%APPDATA%\DeskMelt\<instance>\settings.json`. The pairing code is not in it (Credential Manager, `win::credential`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::encoding::{Capabilities, CodecChoice};
use dm_core::keymap::CommandKeyMapping;
use dm_protocol::{DEFAULT_SERVER_PORT, EncodingProfile, Scale};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `--instance NAME`, `--port N` and `-DMNoWelcome`, so that a second server can run beside the first for testing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceArguments {
    pub instance: Option<String>,
    pub port: Option<u16>,
    pub suppress_welcome: bool,
}

impl InstanceArguments {
    pub fn parse(arguments: &[String]) -> Self {
        let value = |name: &str| {
            let index = arguments.iter().position(|argument| argument == name)?;
            arguments.get(index + 1).cloned()
        };
        Self {
            instance: value("--instance").filter(|name| !name.is_empty()),
            port: value("--port").and_then(|port| port.parse().ok()),
            suppress_welcome: arguments.iter().any(|argument| argument == "-DMNoWelcome"),
        }
    }

    /// The folder of this instance's files inside `%APPDATA%\DeskMelt`.
    pub fn folder_name(&self) -> &str {
        self.instance.as_deref().unwrap_or("default")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandKey {
    #[default]
    Control,
    Windows,
    /// The left ⌘ is Ctrl, the right ⌘ the Windows key.
    LeftControlRightWindows,
}

impl CommandKey {
    /// In the order of the settings window's list.
    pub const ALL: [Self; 3] = [Self::Control, Self::Windows, Self::LeftControlRightWindows];

    /// What ⌘ becomes for one client: with ⌘ as Ctrl, a client that wants its right ⌘ to be the Windows key gets
    /// `Split`; the other settings already decide both keys.
    pub fn mapping_for(self, client_wants_right_command_as_windows: bool) -> CommandKeyMapping {
        match self {
            Self::Control if client_wants_right_command_as_windows => CommandKeyMapping::Split,
            _ => self.into(),
        }
    }

    /// Position in the settings window's list.
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&key| key == self).expect("listed in ALL")
    }

    /// What the left and the right ⌘ become on this PC with this setting, as the settings window's picture names them: `"Ctrl"` or
    /// `"Windows"`.
    pub fn targets(self) -> (&'static str, &'static str) {
        match self {
            Self::Control => ("Ctrl", "Ctrl"),
            Self::Windows => ("Windows", "Windows"),
            Self::LeftControlRightWindows => ("Ctrl", "Windows"),
        }
    }

    /// The choice at a position of the list; Control for anything else (no selection).
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }
}

impl From<CommandKey> for CommandKeyMapping {
    fn from(key: CommandKey) -> Self {
        match key {
            CommandKey::Control => Self::Control,
            CommandKey::Windows => Self::Windows,
            CommandKey::LeftControlRightWindows => Self::Split,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Identifies the server to clients across restarts and address changes.
    pub server_id: Uuid,
    /// Empty: the computer's name.
    pub server_name: String,
    pub port: u16,
    pub allows_other_tailscale_users: bool,
    pub codec: CodecChoice,
    pub max_frame_rate: i64,
    pub command_key: CommandKey,
    /// Files dropped on the server's windows are accepted, and files can be dragged out of them.
    pub allows_file_transfer: bool,
    /// Toasts that appear on this PC are sent to clients that ask for them (protocol 18).
    pub forwards_notifications: bool,
    /// Where received files are kept when no app takes them; empty: the Downloads folder.
    pub file_save_folder: String,
    /// The screen stays awake and unlocked also while no client is connected (the Mac server's "Keep Screen Unlocked").
    /// The Windows power worker honors OS idle-reset policy and never unlocks an already locked session.
    pub keeps_screen_unlocked: bool,
    /// Input for windows of apps that run as administrator goes through the elevated input helper (`deskmelt-input-service`),
    /// when that service is installed (W-136). Off, and with no switch in the settings window until the identity check and
    /// the consent of each connection are there (Phase 2 of `docs/plan/w136-elevated-input-design-20261230.md`).
    pub allows_elevated_input: bool,
    /// Whether the user has completed the first-run setup guide (`hasCompletedSetup` on the Mac server).
    pub has_completed_setup: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_id: Uuid::new_v4(),
            server_name: String::new(),
            port: DEFAULT_SERVER_PORT,
            allows_other_tailscale_users: false,
            codec: CodecChoice::Automatic,
            max_frame_rate: 60,
            command_key: CommandKey::Control,
            allows_file_transfer: true,
            forwards_notifications: true,
            file_save_folder: String::new(),
            keeps_screen_unlocked: false,
            allows_elevated_input: false,
            has_completed_setup: false,
        }
    }
}

/// Whether the setup guide opens automatically at launch (matches Mac `ServerController.opensSetupAtLaunch`):
/// until its "Done" is clicked, except for named test instances and `-DMNoWelcome`.
pub fn opens_setup_at_launch(settings: &Settings, arguments: &InstanceArguments) -> bool {
    !settings.has_completed_setup && arguments.instance.is_none() && !arguments.suppress_welcome
}

impl Settings {
    /// Reads the file; a missing or unreadable file gives the defaults (with a new server ID), which are saved.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        if let Ok(data) = fs::read(path)
            && let Ok(settings) = serde_json::from_slice(&data)
        {
            return Ok(settings);
        }
        let settings = Self::default();
        settings.save(path)?;
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let data = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        // Written beside and renamed, so that a crash never leaves half a file.
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, data)?;
        fs::rename(temporary, path)
    }

    pub fn display_name(&self, computer_name: &str) -> String {
        if self.server_name.trim().is_empty() { computer_name.to_string() } else { self.server_name.clone() }
    }

    /// What `helloAck` offers. Low latency, at the monitor's own scale (S13: the Intel encoders keep up at 1440p60).
    pub fn encoding(&self, capabilities: &Capabilities) -> EncodingProfile {
        EncodingProfile {
            codec: self.codec.preferred(capabilities),
            low_latency: true,
            scale: Scale::Native,
            max_frame_rate: self.max_frame_rate,
        }
    }
}

pub fn settings_path(base: &Path, arguments: &InstanceArguments) -> PathBuf {
    base.join(arguments.folder_name()).join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_command_key_picture_names_what_each_command_key_becomes() {
        assert_eq!(CommandKey::Control.targets(), ("Ctrl", "Ctrl"));
        assert_eq!(CommandKey::Windows.targets(), ("Windows", "Windows"));
        assert_eq!(CommandKey::LeftControlRightWindows.targets(), ("Ctrl", "Windows"));
        // Every choice of the list has a picture: the list and the targets agree with the mapping the server applies.
        for key in CommandKey::ALL {
            let mapping: CommandKeyMapping = key.into();
            let (left, right) = key.targets();
            assert_eq!(left == "Windows", mapping == CommandKeyMapping::Windows, "{key:?}");
            assert_eq!(right == "Windows", matches!(mapping, CommandKeyMapping::Windows | CommandKeyMapping::Split), "{key:?}");
        }
    }

    #[test]
    fn parses_instance_and_port() {
        let parsed = InstanceArguments::parse(&arguments("--instance test --port 47801"));
        assert_eq!(parsed, InstanceArguments { instance: Some("test".into()), port: Some(47801), suppress_welcome: false });
        assert_eq!(parsed.folder_name(), "test");
        assert_eq!(InstanceArguments::parse(&[]).folder_name(), "default");
        assert_eq!(InstanceArguments::parse(&arguments("--port nope")).port, None);
        assert!(InstanceArguments::parse(&arguments("-DMNoWelcome")).suppress_welcome);
    }

    #[test]
    fn opens_setup_at_launch_matches_first_run_rules() {
        let mut settings = Settings::default();
        assert!(opens_setup_at_launch(&settings, &InstanceArguments::default()));
        assert!(!opens_setup_at_launch(&settings, &InstanceArguments { instance: Some("dev".into()), ..Default::default() }));
        assert!(!opens_setup_at_launch(&settings, &InstanceArguments { suppress_welcome: true, ..Default::default() }));
        settings.has_completed_setup = true;
        assert!(!opens_setup_at_launch(&settings, &InstanceArguments::default()));
    }

    #[test]
    fn command_keys_match_the_settings_list_and_the_file() {
        for (index, key) in CommandKey::ALL.into_iter().enumerate() {
            assert_eq!(key.index(), index);
            assert_eq!(CommandKey::from_index(index), key);
        }
        assert_eq!(CommandKey::from_index(3), CommandKey::Control);
        assert_eq!(CommandKey::from_index(usize::MAX), CommandKey::Control);
        assert_eq!(CommandKeyMapping::from(CommandKey::LeftControlRightWindows), CommandKeyMapping::Split);
        // A client's wish only changes ⌘ as Ctrl.
        assert_eq!(CommandKey::Control.mapping_for(false), CommandKeyMapping::Control);
        assert_eq!(CommandKey::Control.mapping_for(true), CommandKeyMapping::Split);
        assert_eq!(CommandKey::Windows.mapping_for(true), CommandKeyMapping::Windows);
        assert_eq!(CommandKey::LeftControlRightWindows.mapping_for(false), CommandKeyMapping::Split);
        let json = serde_json::to_string(&CommandKey::LeftControlRightWindows).unwrap();
        assert_eq!(json, r#""leftControlRightWindows""#);
        assert_eq!(serde_json::from_str::<CommandKey>(&json).unwrap(), CommandKey::LeftControlRightWindows);
    }

    #[test]
    fn settings_survive_a_round_trip_and_missing_fields() {
        let folder = std::env::temp_dir().join(format!("deskmelt-settings-{}", Uuid::new_v4()));
        let path = settings_path(&folder, &InstanceArguments::default());
        let created = Settings::load_or_create(&path).unwrap();
        assert_eq!(Settings::load_or_create(&path).unwrap(), created);
        // A file from an older version without some fields keeps its ID and takes defaults for the rest.
        fs::write(&path, format!(r#"{{"serverId":"{}","port":47900}}"#, created.server_id)).unwrap();
        let older = Settings::load_or_create(&path).unwrap();
        assert_eq!(older.server_id, created.server_id);
        assert_eq!(older.port, 47900);
        assert_eq!(older.codec, CodecChoice::Automatic);
        assert!(!older.allows_elevated_input, "off unless chosen");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_default_to_the_computer() {
        let mut settings = Settings::default();
        assert_eq!(settings.display_name("WINDOWS-PC"), "WINDOWS-PC");
        settings.server_name = "Office PC".into();
        assert_eq!(settings.display_name("WINDOWS-PC"), "Office PC");
    }

    #[test]
    fn saved_codec_choices_survive_and_missing_codec_is_automatic() {
        for (text, choice) in
            [("h264", CodecChoice::H264), ("hevc", CodecChoice::Hevc), ("automatic", CodecChoice::Automatic)]
        {
            let settings: Settings = serde_json::from_str(&format!(r#"{{"codec":"{text}"}}"#)).unwrap();
            assert_eq!(settings.codec, choice);
            let encoded = serde_json::to_value(&settings).unwrap();
            assert_eq!(encoded["codec"], text);
        }
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap().codec, CodecChoice::Automatic);
    }
}
