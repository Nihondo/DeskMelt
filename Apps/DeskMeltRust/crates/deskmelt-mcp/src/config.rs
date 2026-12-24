//! Configuration loading, validation, pairing-code resolution, and secret redaction.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use dm_protocol::DEFAULT_SERVER_PORT;
use serde::Deserialize;

use crate::regex::Regex;

// parity: P-pairing-code-keychain
pub const KEYCHAIN_SERVICE: &str = "com.dmng.deskmelt.DeskMeltClient.pairingCode";
pub const DEFAULT_MAX_IMAGE_DIMENSION: u32 = 1568;

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum CodeSource {
    Env { env: String },
    Keychain { keychain: bool },
    Value { value: String },
}

impl fmt::Debug for CodeSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Env { env } => f.debug_struct("Env").field("env", env).finish(),
            Self::Keychain { keychain } => f.debug_struct("Keychain").field("keychain", keychain).finish(),
            Self::Value { .. } => f.write_str("Value([REDACTED])"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AllowConfig {
    pub apps: Vec<String>,
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub code: CodeSource,
    #[serde(default)]
    pub allow: AllowConfig,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_destructive: bool,
    #[serde(default)]
    pub allow_displays: bool,
    #[serde(default)]
    pub allow_display_input: bool,
    /// Lets the `server_logs` tool read recent lines of the server's own log. Off by default: logs can name windows,
    /// apps and errors the allowlist does not cover.
    #[serde(default)]
    pub allow_server_logs: bool,
    /// The largest picture, in pixels, this connection says its decoder takes (`Hello.maxVideoWidth/Height`), so that a
    /// second entry for the same host can stand for a client with a small decoder (an Android tablet): the server then
    /// fits what it encodes into it (G-59 / W-84). Absent: no limit, as a Mac or Windows client.
    #[serde(default)]
    pub max_video_size: Option<MaxVideoSize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct MaxVideoSize {
    pub width: i64,
    pub height: i64,
}

fn default_port() -> u16 {
    DEFAULT_SERVER_PORT
}

fn default_max_image_dimension() -> u32 {
    DEFAULT_MAX_IMAGE_DIMENSION
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
    #[serde(default = "default_max_image_dimension")]
    pub max_image_dimension: u32,
}

#[derive(Clone, Debug)]
pub struct LoadedConfig {
    pub config: Config,
    pub warnings: Vec<String>,
}

pub fn default_config_path() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").ok_or_else(|| "HOME is not set".to_string())?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("DeskMelt")
            .join("MCP")
            .join("config.json"))
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").ok_or_else(|| "APPDATA is not set".to_string())?;
        Ok(PathBuf::from(appdata).join("DeskMelt").join("MCP").join("config.json"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Ok(PathBuf::from(xdg).join("deskmelt").join("mcp").join("config.json"));
        }
        let home = std::env::var_os("HOME").ok_or_else(|| "HOME is not set".to_string())?;
        Ok(PathBuf::from(home).join(".config").join("deskmelt").join("mcp").join("config.json"))
    }
}

/// What `--init-config` writes: no servers yet, so nothing is reachable until the user adds one with an allowlist.
pub const TEMPLATE_JSON: &str = "{\n  \"servers\": [],\n  \"maxImageDimension\": 1568\n}\n";

#[derive(Debug, PartialEq, Eq)]
pub enum InitOutcome {
    Created,
    AlreadyExists,
}

/// Creates the template at `path` (owner-only on Unix) unless a file is already there; an existing file is never touched.
pub fn init_config(path: &Path) -> Result<InitOutcome, String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(TEMPLATE_JSON.as_bytes())
                .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
            Ok(InitOutcome::Created)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(InitOutcome::AlreadyExists),
        Err(e) => Err(format!("failed to create {}: {e}", path.display())),
    }
}

#[derive(Debug)]
pub struct CheckReport {
    pub lines: Vec<String>,
    pub is_ok: bool,
}

/// Validates the file and tries to resolve every server's pairing code without connecting. Codes are never printed.
pub fn check(path: &Path, read_env: impl Fn(&str) -> Option<String>) -> CheckReport {
    let mut lines = vec![format!("config: {}", path.display())];
    if !path.exists() {
        lines.push("error: the file does not exist (run with --init-config to create it)".into());
        return CheckReport { lines, is_ok: false };
    }
    let loaded = match load_from_path(path) {
        Ok(loaded) => loaded,
        Err(error) => {
            lines.push(format!("error: {error}"));
            return CheckReport { lines, is_ok: false };
        }
    };
    for warning in &loaded.warnings {
        lines.push(format!("warning: {warning}"));
    }
    let mut is_ok = true;
    for server in &loaded.config.servers {
        match resolve_code(server, &read_env) {
            Ok(_) => lines.push(format!("server '{}': pairing code found", server.name)),
            Err(error) => {
                is_ok = false;
                lines.push(format!("server '{}': error: {error}", server.name));
            }
        }
    }
    if is_ok {
        lines.push(format!("ok: {} server(s) configured", loaded.config.servers.len()));
    }
    CheckReport { lines, is_ok }
}

pub fn load_from_path_and_raw(
    #[cfg_attr(not(unix), allow(unused_variables))] path: &Path,
    json_text: &str,
) -> Result<LoadedConfig, String> {
    let mut warnings = Vec::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mode = meta.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                warnings.push(format!(
                    "config file {} has permissions {:04o}; recommend 0600 (chmod 600)",
                    path.display(),
                    mode
                ));
            }
        }
    }
    let loaded = parse_and_validate(json_text)?;
    warnings.extend(loaded.warnings);
    Ok(LoadedConfig { config: loaded.config, warnings })
}

pub fn load_from_path_with_raw(path: &Path) -> Result<(LoadedConfig, String), String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let loaded = load_from_path_and_raw(path, &raw)?;
    Ok((loaded, raw))
}

pub fn load_from_path(path: &Path) -> Result<LoadedConfig, String> {
    Ok(load_from_path_with_raw(path)?.0)
}

pub fn parse_and_validate(json_text: &str) -> Result<LoadedConfig, String> {
    let config: Config = serde_json::from_str(json_text).map_err(|e| format!("invalid config JSON: {e}"))?;
    let mut warnings = Vec::new();
    if config.max_image_dimension == 0 {
        return Err("maxImageDimension must be greater than 0".into());
    }
    if config.servers.is_empty() {
        warnings.push("no servers configured in config.json".into());
    }
    let mut names = HashSet::new();
    for server in &config.servers {
        let trimmed = server.name.trim();
        if trimmed.is_empty() {
            return Err("server name must not be empty".into());
        }
        if !names.insert(trimmed.to_string()) {
            return Err(format!("duplicate server name '{}'", server.name));
        }
        if server.host.trim().is_empty() {
            return Err(format!("server '{}' has empty host", server.name));
        }
        if server.port == 0 {
            return Err(format!("server '{}' has invalid port 0", server.name));
        }
        for pattern in &server.allow.titles {
            Regex::new(pattern)
                .map_err(|e| format!("server '{}' has invalid title regex '{}': {e}", server.name, pattern))?;
        }
        if server.allow.apps.is_empty() && server.allow.titles.is_empty() && !server.allow_displays {
            warnings.push(format!(
                "server '{}' has an empty allowlist and allowDisplays=false; no windows will be accessible",
                server.name
            ));
        }
        if server.allow_display_input && !server.allow_displays {
            warnings.push(format!(
                "server '{}' has allowDisplayInput=true while allowDisplays=false; display input remains disabled",
                server.name
            ));
        }
    }
    Ok(LoadedConfig { config, warnings })
}

/// Resolves the pairing code for a server. `read_env` is injected for testability.
pub fn resolve_code(
    server: &ServerConfig,
    read_env: impl Fn(&str) -> Option<String>,
) -> Result<String, String> {
    match &server.code {
        CodeSource::Env { env } => {
            let value = read_env(env).ok_or_else(|| format!("environment variable '{env}' is not set"))?;
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() {
                return Err(format!("environment variable '{env}' is empty"));
            }
            Ok(trimmed)
        }
        CodeSource::Value { value } => {
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() {
                return Err("configured pairing code value is empty".into());
            }
            Ok(trimmed)
        }
        CodeSource::Keychain { keychain } => {
            if !*keychain {
                return Err("code.keychain is false and no other code source was given".into());
            }
            read_keychain_code(&server.host, server.port)
        }
    }
}

pub fn keychain_account(host: &str, port: u16) -> String {
    format!("{host}:{port}")
}

/// How long a Keychain read may take before the helper reports that it waits for a person (G-101): the first read by
/// `security` of an item the Mac client saved asks for permission in a SecurityAgent dialog, and the call would otherwise
/// hang, silently, until someone at the Mac answers it.
#[cfg(target_os = "macos")]
const KEYCHAIN_PROMPT_WAIT: std::time::Duration = std::time::Duration::from_secs(KEYCHAIN_PROMPT_SECONDS);

#[cfg(target_os = "macos")]
static KEYCHAIN_READS: std::sync::LazyLock<SlowReads> = std::sync::LazyLock::new(SlowReads::default);

#[cfg(target_os = "macos")]
fn read_keychain_code(host: &str, port: u16) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let account = keychain_account(host, port);
    let output = KEYCHAIN_READS
        .read(&account, KEYCHAIN_PROMPT_WAIT, || {
            Command::new("security")
                .args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", &account, "-w"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        })
        .map_err(|e| format!("failed to run security CLI: {e}"))?
        .ok_or_else(|| keychain_prompt_message(&account))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "keychain lookup failed for service '{KEYCHAIN_SERVICE}' account '{account}': {}",
            stderr.trim()
        ));
    }
    let code = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if code.is_empty() {
        return Err(format!("keychain entry for '{account}' is empty"));
    }
    Ok(code)
}

/// What a call returns while the Keychain waits for permission (G-101). It is written for the agent: a person has to
/// answer the dialog, possibly through DeskMelt from another device.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn keychain_prompt_message(account: &str) -> String {
    format!(
        "waiting for a macOS Keychain permission dialog on the computer that runs this MCP helper: reading the pairing \
         code '{account}' did not finish within {} s, most likely because the Keychain asks whether 'security' may use \
         it. Tell the user to answer it at that Mac (when they see it through DeskMelt, a remote window shows \"Open \
         Entire Screen\" for it) and to choose Always Allow so that it is not asked again; never click it with \
         automation. The read stays pending: call again after the user answered.",
        KEYCHAIN_PROMPT_SECONDS
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const KEYCHAIN_PROMPT_SECONDS: u64 = 10;

/// Reads that did not finish in time, by key (a Keychain account), kept running (G-101): an answer to the permission
/// dialog counts only while its `security` runs. Ended, it leaves the dialog on screen, and Always Allow given there
/// later is not kept (checked 2026-12-19, so nothing ends them, not even the helper's exit). Starting another would show
/// a second dialog: a later read of the same key waits for the kept process instead.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Default)]
struct SlowReads {
    pending: std::sync::Mutex<std::collections::HashMap<String, std::process::Child>>,
}

#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl SlowReads {
    /// The output of the process for `key` (the kept one, or one `spawn` starts), or `None` when it is still running
    /// after `wait`; it is then kept for the next read.
    fn read(
        &self,
        key: &str,
        wait: std::time::Duration,
        spawn: impl FnOnce() -> std::io::Result<std::process::Child>,
    ) -> std::io::Result<Option<std::process::Output>> {
        let kept = self.pending.lock().unwrap().remove(key);
        let mut child = match kept {
            Some(child) => child,
            None => spawn()?,
        };
        let deadline = std::time::Instant::now() + wait;
        loop {
            if child.try_wait()?.is_some() {
                return child.wait_with_output().map(Some);
            }
            if std::time::Instant::now() >= deadline {
                self.pending.lock().unwrap().insert(key.to_string(), child);
                return Ok(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[cfg(windows)]
fn read_keychain_code(host: &str, port: u16) -> Result<String, String> {
    let account = keychain_account(host, port);
    let target = dm_win::credential::pairing_code_target(&account);
    dm_win::credential::read(&target)
        .ok_or_else(|| format!("Credential Manager has no pairing code '{target}'; connect once with the DeskMelt client first"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn read_keychain_code(_host: &str, _port: u16) -> Result<String, String> {
    Err("keychain pairing code lookup is only supported on macOS and Windows".into())
}

pub fn redact_secrets(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for secret in secrets {
        if !secret.is_empty() && out.contains(secret.as_str()) {
            out = out.replace(secret.as_str(), "[REDACTED]");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn shell(script: &str) -> std::io::Result<std::process::Child> {
        std::process::Command::new("sh")
            .args(["-c", script])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
    }

    // G-101: a read that outlives the wait is kept, and the next read of the key takes its answer without a second process.
    #[cfg(unix)]
    #[test]
    fn slow_read_is_kept_and_answered_by_the_next_read_without_a_second_process() {
        use std::time::Duration;
        let reads = SlowReads::default();
        let started = std::cell::Cell::new(0);
        let start = || {
            started.set(started.get() + 1);
            shell("sleep 0.5; echo 7KQ2-M9XD")
        };
        assert!(reads.read("host:47800", Duration::from_millis(50), start).unwrap().is_none());
        assert_eq!(started.get(), 1);
        let output = reads.read("host:47800", Duration::from_secs(5), start).unwrap().expect("the kept read finishes");
        assert_eq!(started.get(), 1, "the kept process answers, no second prompt");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "7KQ2-M9XD");
        assert!(reads.pending.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn quick_read_returns_its_output_and_keeps_nothing() {
        let reads = SlowReads::default();
        let output = reads
            .read("a:1", std::time::Duration::from_secs(5), || shell("echo nope >&2; exit 44"))
            .unwrap()
            .unwrap();
        assert_eq!(output.status.code(), Some(44));
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "nope");
        assert!(reads.pending.lock().unwrap().is_empty());
    }

    #[test]
    fn keychain_prompt_message_names_the_account_and_says_a_person_answers() {
        let message = keychain_prompt_message("mac-server:47800");
        assert!(message.contains("'mac-server:47800'"));
        assert!(message.contains("Always Allow"));
        assert!(message.contains("never click it with automation"));
    }

    #[test]
    fn max_video_size_is_optional_and_read_from_the_server_entry() {
        let json = r#"{ "servers": [
            { "name": "a", "host": "h", "code": {"value": "1"}, "allow": {"apps": ["x"]} },
            { "name": "b", "host": "h", "code": {"value": "1"}, "allow": {"apps": ["x"]},
              "maxVideoSize": {"width": 1920, "height": 1088} }
        ] }"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.servers[0].max_video_size, None);
        assert_eq!(config.servers[1].max_video_size, Some(MaxVideoSize { width: 1920, height: 1088 }));
    }

    #[test]
    fn parses_valid_config_with_defaults_and_validates_regex() {
        let json = r#"{
            "servers": [
                {
                    "name": "windows-pc",
                    "host": "windows-pc",
                    "code": {"env": "DESKMELT_WINDOWS_PC_CODE"},
                    "allow": { "apps": ["notepad.exe"], "titles": ["^Untitled"] }
                },
                {
                    "name": "mac",
                    "host": "mac-server",
                    "port": 47801,
                    "code": {"keychain": true},
                    "allow": { "apps": ["com.apple.TextEdit"] },
                    "readOnly": true,
                    "allowDestructive": false,
                    "allowDisplays": true,
                    "allowDisplayInput": false
                }
            ]
        }"#;
        let loaded = parse_and_validate(json).unwrap();
        assert_eq!(loaded.config.max_image_dimension, DEFAULT_MAX_IMAGE_DIMENSION);
        assert_eq!(loaded.config.servers.len(), 2);
        assert_eq!(loaded.config.servers[0].port, DEFAULT_SERVER_PORT);
        assert!(!loaded.config.servers[0].read_only);
        assert!(loaded.config.servers[1].read_only);
        assert!(loaded.config.servers[1].allow_displays);
        assert!(!loaded.config.servers[1].allow_display_input);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn rejects_invalid_regex_and_duplicate_server_names() {
        let bad_regex = r#"{
            "servers": [{ "name": "a", "host": "h", "code": {"value": "1234"}, "allow": {"titles": ["[unclosed"]} }]
        }"#;
        assert!(parse_and_validate(bad_regex).is_err());

        let dup = r#"{
            "servers": [
                { "name": "a", "host": "h1", "code": {"value": "1234"} },
                { "name": "a", "host": "h2", "code": {"value": "5678"} }
            ]
        }"#;
        assert!(parse_and_validate(dup).is_err());
    }

    #[test]
    fn resolves_env_and_value_and_redacts_secrets() {
        let cfg = parse_and_validate(
            r#"{"servers":[{"name":"s","host":"h","code":{"env":"MY_CODE"}}]}"#,
        )
        .unwrap();
        let code = resolve_code(&cfg.config.servers[0], |k| (k == "MY_CODE").then(|| "7KQ2-M9XD".into())).unwrap();
        assert_eq!(code, "7KQ2-M9XD");
        assert!(resolve_code(&cfg.config.servers[0], |_| None).is_err());

        let redacted = redact_secrets("hello failed with code 7KQ2-M9XD!", &[code]);
        assert_eq!(redacted, "hello failed with code [REDACTED]!");
        assert_eq!(keychain_account("mac-server", 47800), "mac-server:47800");
    }

    fn temp_config_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("deskmelt-mcp-{label}-{}", std::process::id())).join("MCP").join("config.json")
    }

    #[test]
    fn init_config_creates_a_valid_template_and_never_overwrites() {
        let path = temp_config_path("init");
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
        assert_eq!(init_config(&path).unwrap(), InitOutcome::Created);
        let loaded = load_from_path(&path).unwrap();
        assert_eq!(loaded.config.max_image_dimension, DEFAULT_MAX_IMAGE_DIMENSION);
        assert!(loaded.warnings.iter().any(|w| w.contains("no servers configured")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert!(loaded.warnings.iter().all(|w| !w.contains("0600")));
        }
        fs::write(&path, "{\"servers\": []} ").unwrap();
        assert_eq!(init_config(&path).unwrap(), InitOutcome::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"servers\": []} ");
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn check_reports_missing_file_invalid_json_and_unresolved_codes() {
        let path = temp_config_path("check");
        let root = path.parent().unwrap().parent().unwrap().to_path_buf();
        let _ = fs::remove_dir_all(&root);
        let missing = check(&path, |_| None);
        assert!(!missing.is_ok);
        assert!(missing.lines.iter().any(|l| l.contains("--init-config")));

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not json").unwrap();
        assert!(!check(&path, |_| None).is_ok);

        fs::write(
            &path,
            r#"{"servers":[{"name":"s","host":"h","code":{"env":"MY_CODE"},"allow":{"apps":["a"]}}]}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let unresolved = check(&path, |_| None);
        assert!(!unresolved.is_ok);
        assert!(unresolved.lines.iter().any(|l| l.contains("server 's': error")));
        let resolved = check(&path, |k| (k == "MY_CODE").then(|| "SECRET-CODE".into()));
        assert!(resolved.is_ok);
        assert!(resolved.lines.iter().all(|l| !l.contains("SECRET-CODE")));
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn warns_when_config_permissions_are_too_open() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("deskmelt-mcp-cfg-test-{}.json", std::process::id()));
        fs::write(&path, r#"{"servers":[{"name":"s","host":"h","code":{"value":"X"},"allow":{"apps":["a"]}}]}"#).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let loaded = load_from_path(&path).unwrap();
        assert!(loaded.warnings.iter().any(|w| w.contains("0600")));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let clean = load_from_path(&path).unwrap();
        assert!(clean.warnings.is_empty());
        let _ = fs::remove_file(&path);
    }
}
