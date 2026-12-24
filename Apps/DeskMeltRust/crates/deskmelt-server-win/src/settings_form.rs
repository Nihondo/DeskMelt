//! Settings-window input and transactional persistence, independent of Windows for regression tests.

use std::io;
use std::path::Path;

use crate::config::{CommandKey, Settings};
use crate::encoding::CodecChoice;

#[derive(Clone, Debug)]
pub struct SettingsForm {
    pub name: String,
    pub port: String,
    pub allows_other_users: bool,
    pub allows_file_transfer: bool,
    pub forwards_notifications: bool,
    pub keeps_screen_unlocked: bool,
    /// Where files no app takes are saved; empty is the Downloads folder.
    pub save_folder: String,
    pub frame_rate: i64,
    pub codec: CodecChoice,
    pub command_key: CommandKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidField {
    Port,
    FrameRate,
    Name,
}

impl From<&Settings> for SettingsForm {
    fn from(settings: &Settings) -> Self {
        Self {
            name: settings.server_name.clone(),
            port: settings.port.to_string(),
            allows_other_users: settings.allows_other_tailscale_users,
            allows_file_transfer: settings.allows_file_transfer,
            forwards_notifications: settings.forwards_notifications,
            keeps_screen_unlocked: settings.keeps_screen_unlocked,
            save_folder: settings.file_save_folder.clone(),
            frame_rate: settings.max_frame_rate,
            codec: settings.codec,
            command_key: settings.command_key,
        }
    }
}

impl SettingsForm {
    /// Applies only editable fields, preserving server identity and encoding settings not offered by the UI.
    pub fn validated(&self, current: &Settings) -> Result<Settings, InvalidField> {
        let port = self.port.trim().parse::<u16>().ok().filter(|port| *port != 0).ok_or(InvalidField::Port)?;
        if ![30, 60].contains(&self.frame_rate) {
            return Err(InvalidField::FrameRate);
        }
        if self.name.contains('\0') {
            return Err(InvalidField::Name);
        }
        let mut result = current.clone();
        result.server_name = self.name.trim().into();
        result.port = port;
        result.allows_other_tailscale_users = self.allows_other_users;
        result.allows_file_transfer = self.allows_file_transfer;
        result.forwards_notifications = self.forwards_notifications;
        result.keeps_screen_unlocked = self.keeps_screen_unlocked;
        result.file_save_folder = self.save_folder.trim().into();
        result.max_frame_rate = self.frame_rate;
        result.codec = self.codec;
        result.command_key = self.command_key;
        Ok(result)
    }
}

/// Publish the new snapshot only after it is safely on disk. A failed write leaves all running settings intact.
pub fn save_settings(current: &mut Settings, updated: Settings, path: &Path) -> io::Result<()> {
    if *current != updated {
        updated.save(path)?;
        *current = updated;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn rejects_invalid_ports_and_preserves_identity() {
        let original = Settings::default();
        let mut form = SettingsForm::from(&original);
        for port in ["", "0", "65536", "-1", "abc", "47,800"] {
            form.port = port.into();
            assert_eq!(form.validated(&original), Err(InvalidField::Port));
        }
        form.port = " 47801 ".into();
        form.name = " 作業用 PC ".into();
        form.command_key = CommandKey::LeftControlRightWindows;
        form.frame_rate = 30;
        form.allows_other_users = true;
        form.allows_file_transfer = false;
        form.forwards_notifications = false;
        form.keeps_screen_unlocked = true;
        let updated = form.validated(&original).unwrap();
        assert_eq!(updated.server_id, original.server_id);
        assert_eq!(updated.codec, original.codec);
        assert_eq!(updated.server_name, "作業用 PC");
        assert_eq!(updated.port, 47801);
        assert_eq!(updated.command_key, CommandKey::LeftControlRightWindows);
        assert_eq!(updated.max_frame_rate, 30);
        assert!(updated.allows_other_tailscale_users);
        assert!(!updated.allows_file_transfer);
        assert!(!updated.forwards_notifications);
        assert!(updated.keeps_screen_unlocked);
        assert!(!original.keeps_screen_unlocked, "off unless chosen");
        // The save folder is part of the form and comes back as it was entered, trimmed.
        assert_eq!(updated.file_save_folder, original.file_save_folder);
        form.save_folder = "  D:\\Received  ".into();
        assert_eq!(form.validated(&original).unwrap().file_save_folder, "D:\\Received");
        form.frame_rate = 0;
        assert_eq!(form.validated(&original), Err(InvalidField::FrameRate));
    }

    #[test]
    fn saves_changes_and_rolls_back_on_failure() {
        let folder = std::env::temp_dir().join(format!("deskmelt-form-{}", Uuid::new_v4()));
        let path = folder.join("settings.json");
        let mut current = Settings::default();
        let mut form = SettingsForm::from(&current);
        form.name = "Office".into();
        form.codec = CodecChoice::Hevc;
        let updated = form.validated(&current).unwrap();
        save_settings(&mut current, updated.clone(), &path).unwrap();
        assert_eq!(Settings::load_or_create(&path).unwrap(), updated);
        form.name = "Unsaved".into();
        form.codec = CodecChoice::H264;
        let failed = form.validated(&current).unwrap();
        // A regular file cannot be used as the settings directory (even when the test runs as administrator).
        assert!(save_settings(&mut current, failed, &path.join("settings.json")).is_err());
        assert_eq!(current, updated);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
