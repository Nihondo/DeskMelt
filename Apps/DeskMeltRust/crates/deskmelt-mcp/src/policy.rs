//! Mandatory allowlist & safety policy enforcement per server.
//!
//! - Normal windows require a non-empty allowlist (`allow.apps` and/or `allow.titles`). If both are specified, both must
//!   match; if only one is specified, that rule must match.
//! - Display pseudo-windows (`display_id.is_some()`) require `allowDisplays: true` and are never shown otherwise.
//! - Input on a display stream requires `allowDisplays && allowDisplayInput && !readOnly`.
//! - Mutating tools require `!readOnly`; destructive tools (`close_window`, `quit_app`, `unlock`) additionally require
//!   `allowDestructive`.

use dm_protocol::{LaunchableApp, WindowInfo};

use crate::config::ServerConfig;
use crate::regex::Regex;

#[derive(Clone, Debug)]
pub struct ServerPolicy {
    pub apps: Vec<String>,
    pub titles: Vec<Regex>,
    pub read_only: bool,
    pub allow_destructive: bool,
    pub allow_displays: bool,
    pub allow_display_input: bool,
    pub allow_server_logs: bool,
}

impl ServerPolicy {
    pub fn from_config(config: &ServerConfig) -> Result<Self, String> {
        let mut titles = Vec::with_capacity(config.allow.titles.len());
        for pattern in &config.allow.titles {
            titles.push(Regex::new(pattern)?);
        }
        Ok(Self {
            apps: config.allow.apps.clone(),
            titles,
            read_only: config.read_only,
            allow_destructive: config.allow_destructive,
            allow_displays: config.allow_displays,
            allow_display_input: config.allow_display_input,
            allow_server_logs: config.allow_server_logs,
        })
    }

    /// Reading the server's log is a separate permission: it is not tied to any window.
    pub fn check_server_logs(&self) -> Result<(), String> {
        if self.allow_server_logs {
            Ok(())
        } else {
            Err("server logs are denied (allowServerLogs is false for this server)".into())
        }
    }

    pub fn has_window_allowlist(&self) -> bool {
        !self.apps.is_empty() || !self.titles.is_empty()
    }

    /// Checks whether an app (`bundle_id` / executable path / AUMID or display `app_name`) matches `allow.apps`.
    pub fn matches_app(&self, bundle_id: Option<&str>, app_name: &str) -> bool {
        if self.apps.is_empty() {
            return false;
        }
        self.apps.iter().any(|allowed| app_pattern_matches(allowed, bundle_id, app_name))
    }

    pub fn matches_title(&self, title: &str) -> bool {
        if self.titles.is_empty() {
            return false;
        }
        self.titles.iter().any(|regex| regex.is_match(title))
    }

    pub fn allows_window(&self, window: &WindowInfo) -> bool {
        if window.display_id.is_some() {
            return self.allow_displays;
        }
        if !self.has_window_allowlist() {
            return false;
        }
        let app_ok = self.apps.is_empty() || self.matches_app(window.bundle_id.as_deref(), &window.app_name);
        let title_ok = self.titles.is_empty() || self.matches_title(&window.title);
        app_ok && title_ok
    }

    pub fn allows_launchable_app(&self, app: &LaunchableApp) -> bool {
        self.matches_app(Some(&app.bundle_id), &app.name)
    }

    pub fn check_read_window(&self, window: &WindowInfo, is_inherited_child: bool) -> Result<(), String> {
        if window.display_id.is_some() {
            if self.allow_displays {
                return Ok(());
            }
            return Err(format!("display window {} is denied (allowDisplays is false)", window.window_id));
        }
        if is_inherited_child || self.allows_window(window) {
            return Ok(());
        }
        Err(format!(
            "window {} ({}, {:?}) is not in the server's allowlist",
            window.window_id, window.app_name, window.title
        ))
    }

    pub fn check_input(&self, window: &WindowInfo, is_inherited_child: bool) -> Result<(), String> {
        if self.read_only {
            return Err("server is configured as readOnly".into());
        }
        if window.display_id.is_some() {
            if !self.allow_displays {
                return Err("display access is denied (allowDisplays is false)".into());
            }
            if !self.allow_display_input {
                return Err("display input is denied (allowDisplayInput is false)".into());
            }
            return Ok(());
        }
        self.check_read_window(window, is_inherited_child)
    }

    pub fn check_mutating(&self) -> Result<(), String> {
        if self.read_only {
            return Err("server is configured as readOnly".into());
        }
        Ok(())
    }

    /// Unlocking opens the whole machine, not one allowlisted window, so it needs the same permission as closing.
    pub fn check_unlock(&self) -> Result<(), String> {
        if self.read_only {
            return Err("server is configured as readOnly".into());
        }
        if !self.allow_destructive {
            return Err("unlock is denied (allowDestructive is false)".into());
        }
        Ok(())
    }

    pub fn check_close_window(&self, window: &WindowInfo) -> Result<(), String> {
        if self.read_only {
            return Err("server is configured as readOnly".into());
        }
        if !self.allow_destructive {
            return Err("close_window is denied (allowDestructive is false)".into());
        }
        if window.display_id.is_some() {
            return Err("displays cannot be closed".into());
        }
        if !self.allows_window(window) {
            return Err(format!("window {} is not in the server's allowlist", window.window_id));
        }
        Ok(())
    }

    pub fn check_quit_app(&self, bundle_id: &str, app_name: &str) -> Result<(), String> {
        if self.read_only {
            return Err("server is configured as readOnly".into());
        }
        if !self.allow_destructive {
            return Err("quit_app is denied (allowDestructive is false)".into());
        }
        if !self.matches_app(Some(bundle_id), app_name) {
            return Err(format!("app '{bundle_id}' is not in the server's allowlist"));
        }
        Ok(())
    }
}

fn app_pattern_matches(allowed: &str, bundle_id: Option<&str>, app_name: &str) -> bool {
    let allowed = allowed.trim();
    if allowed.is_empty() {
        return false;
    }
    if let Some(id) = bundle_id {
        if id.eq_ignore_ascii_case(allowed) {
            return true;
        }
        if let Some(base) = path_basename(id)
            && base.eq_ignore_ascii_case(allowed)
        {
            return true;
        }
    }
    !app_name.is_empty() && app_name.eq_ignore_ascii_case(allowed)
}

fn path_basename(value: &str) -> Option<&str> {
    value.rsplit(['/', '\\']).next().filter(|part| !part.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AllowConfig, CodeSource};
    use dm_protocol::Rect;

    fn cfg(allow: AllowConfig) -> ServerConfig {
        ServerConfig {
            name: "s".into(),
            host: "h".into(),
            port: 47800,
            code: CodeSource::Value { value: "X".into() },
            allow,
            read_only: false,
            allow_destructive: false,
            allow_displays: false,
            allow_display_input: false,
            allow_server_logs: false,
            max_video_size: None,
        }
    }

    fn win(id: u32, bundle: Option<&str>, app: &str, title: &str, display_id: Option<u32>) -> WindowInfo {
        WindowInfo {
            window_id: id,
            process_id: 100,
            bundle_id: bundle.map(str::to_string),
            app_name: app.into(),
            title: title.into(),
            frame: Rect::new(0.0, 0.0, 800.0, 600.0),
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id,
            is_minimized: None, is_frontmost: None, is_input_blocked: None,
        }
    }

    #[test]
    fn empty_allowlist_denies_everything() {
        let policy = ServerPolicy::from_config(&cfg(AllowConfig::default())).unwrap();
        assert!(!policy.allows_window(&win(1, Some("com.apple.TextEdit"), "TextEdit", "Doc", None)));
        assert!(!policy.allows_window(&win(u32::MAX, None, "Display", "Main", Some(1))));
    }

    #[test]
    fn matches_mac_bundle_id_and_windows_exe_basename() {
        let policy = ServerPolicy::from_config(&cfg(AllowConfig {
            apps: vec!["notepad.exe".into(), "com.apple.TextEdit".into()],
            titles: vec![],
        }))
        .unwrap();
        assert!(policy.allows_window(&win(1, Some(r"C:\Windows\System32\notepad.exe"), "Notepad", "Untitled", None)));
        assert!(policy.allows_window(&win(2, Some("com.apple.TextEdit"), "TextEdit", "Notes.txt", None)));
        assert!(!policy.allows_window(&win(3, Some("com.apple.Terminal"), "Terminal", "zsh", None)));
    }

    #[test]
    fn apps_and_titles_both_required_when_both_specified() {
        let policy = ServerPolicy::from_config(&cfg(AllowConfig {
            apps: vec!["com.apple.TextEdit".into()],
            titles: vec![r"^Scratch".into()],
        }))
        .unwrap();
        assert!(policy.allows_window(&win(1, Some("com.apple.TextEdit"), "TextEdit", "Scratch 1", None)));
        assert!(!policy.allows_window(&win(2, Some("com.apple.TextEdit"), "TextEdit", "Secrets", None)));
        assert!(!policy.allows_window(&win(3, Some("com.apple.Notes"), "Notes", "Scratch", None)));
    }

    #[test]
    fn display_read_only_and_destructive_flags_are_enforced() {
        let mut sc = cfg(AllowConfig { apps: vec!["com.apple.TextEdit".into()], titles: vec![] });
        sc.allow_displays = true;
        sc.allow_display_input = false;
        sc.read_only = false;
        sc.allow_destructive = false;
        let policy = ServerPolicy::from_config(&sc).unwrap();

        let disp = win(u32::MAX, None, "Display", "Main", Some(1));
        let textedit = win(10, Some("com.apple.TextEdit"), "TextEdit", "Doc", None);
        assert!(policy.allows_window(&disp));
        assert!(policy.check_read_window(&disp, false).is_ok());
        assert!(policy.check_input(&disp, false).is_err());
        assert!(policy.check_input(&textedit, false).is_ok());
        assert!(policy.check_close_window(&textedit).is_err());
        assert!(policy.check_quit_app("com.apple.TextEdit", "TextEdit").is_err());

        sc.allow_display_input = true;
        sc.allow_destructive = true;
        sc.read_only = true;
        let ro_policy = ServerPolicy::from_config(&sc).unwrap();
        assert!(ro_policy.check_input(&disp, false).is_err());
        assert!(ro_policy.check_input(&textedit, false).is_err());
        assert!(ro_policy.check_close_window(&textedit).is_err());
        assert!(ro_policy.check_quit_app("com.apple.TextEdit", "TextEdit").is_err());

        sc.read_only = false;
        let rw_policy = ServerPolicy::from_config(&sc).unwrap();
        assert!(rw_policy.check_input(&disp, false).is_ok());
        assert!(rw_policy.check_close_window(&textedit).is_ok());
        assert!(rw_policy.check_close_window(&disp).is_err());
        assert!(rw_policy.check_quit_app("com.apple.TextEdit", "TextEdit").is_ok());
        assert!(rw_policy.check_quit_app("com.apple.Finder", "Finder").is_err());
    }
}
