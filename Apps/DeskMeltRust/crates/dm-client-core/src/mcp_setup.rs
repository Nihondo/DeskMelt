//! The MCP settings page of the Windows client (`MCPSettingsView` and `MCPRegistration` of `DMClient`/`DMClientUI` on
//! the Mac): the texts a user pastes into an AI tool to register `deskmelt-mcp.exe`, and the page's words. The tool starts
//! the program itself, so nothing here starts or stops it.

use crate::settings_form::Text;

/// The program's file name, next to the client's own executable.
pub const FILE_NAME: &str = "deskmelt-mcp.exe";

/// `claude mcp add deskmelt -- <path>`, the path in double quotes (PowerShell and cmd) only when it needs them.
pub fn claude_code_command(helper_path: &str) -> String {
    format!("claude mcp add deskmelt -- {}", quoted(helper_path))
}

/// The `mcpServers` entry for Claude Desktop's configuration file.
pub fn claude_desktop_json(helper_path: &str) -> String {
    let document = serde_json::json!({ "mcpServers": { "deskmelt": { "command": helper_path } } });
    serde_json::to_string_pretty(&document).unwrap_or_default()
}

fn quoted(text: &str) -> String {
    let is_plain = !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./\\-".contains(c));
    if is_plain { text.to_string() } else { format!("\"{text}\"") }
}

pub const MCP_SERVER: Text = Text("MCP Server");
pub const TAGLINE: Text = Text("The MCP server lets AI tools such as Claude see and operate the windows you allow. The tool starts it when needed. Servers and allowed windows are set in the configuration file.");
pub const COPY_PATH: Text = Text("Copy Path");
pub const COPY_CLAUDE_CODE: Text = Text("Copy Claude Code Command");
pub const COPY_CLAUDE_DESKTOP: Text = Text("Copy Claude Desktop JSON");
pub const OPEN_CONFIGURATION: Text = Text("Open Configuration File");
pub const SHOW_IN_EXPLORER: Text = Text("Show in File Explorer");
pub const CHECK_CONFIGURATION: Text = Text("Check Configuration");
pub const CHECKING: Text = Text("Checking…");

/// Shown instead of the path when the program is not beside the client.
pub fn not_found(language: crate::overlay::Language) -> String {
    crate::localized::text(language, "{file} was not found next to DeskMelt.", &[("file", FILE_NAME.into())])
}

/// Shown when the program did not answer in time and was stopped.
pub fn timed_out(language: crate::overlay::Language, seconds: u64) -> String {
    crate::localized::text(
        language,
        "{file} did not answer within {seconds} seconds and was stopped.",
        &[("file", FILE_NAME.into()), ("seconds", seconds.to_string())],
    )
}

/// How long the program may take: the check talks to the servers, the other commands only touch a file.
pub const CHECK_TIMEOUT_SECONDS: u64 = 30;
pub const COMMAND_TIMEOUT_SECONDS: u64 = 15;

/// Shown when the program could not prepare the configuration file or could not be run.
pub fn failed(language: crate::overlay::Language, reason: &str) -> String {
    crate::localized::text(language, "The configuration file could not be prepared: {reason}", &[("reason", reason.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_is_not_quoted_and_one_with_spaces_or_non_ascii_is() {
        assert_eq!(
            claude_code_command(r"C:\Users\operator\Desktop\deskmelt-mcp.exe"),
            r"claude mcp add deskmelt -- C:\Users\operator\Desktop\deskmelt-mcp.exe"
        );
        assert_eq!(claude_code_command(r"C:\Program Files\DeskMelt\deskmelt-mcp.exe"), r#"claude mcp add deskmelt -- "C:\Program Files\DeskMelt\deskmelt-mcp.exe""#);
        assert_eq!(claude_code_command(r"C:\ユーザー\x.exe"), "claude mcp add deskmelt -- \"C:\\ユーザー\\x.exe\"");
    }

    #[test]
    fn every_word_is_in_both_languages() {
        use crate::overlay::Language;
        for text in [MCP_SERVER, TAGLINE, COPY_PATH, COPY_CLAUDE_CODE, COPY_CLAUDE_DESKTOP, OPEN_CONFIGURATION, SHOW_IN_EXPLORER, CHECK_CONFIGURATION, CHECKING] {
            assert!(text.is_translated(), "{text:?}");
        }
        assert!(not_found(Language::English).contains(FILE_NAME) && not_found(Language::Japanese).contains(FILE_NAME));
        assert!(failed(Language::English, "x").ends_with(": x") && failed(Language::Japanese, "x").ends_with(": x"));
        assert!(timed_out(Language::English, 30).contains("30") && timed_out(Language::Japanese, 15).contains("15"));
    }

    #[test]
    fn the_claude_desktop_json_carries_the_path_unchanged() {
        for path in [r"C:\Users\operator\Desktop\deskmelt-mcp.exe", r#"C:\a "b"\日本 語\x.exe"#] {
            let value: serde_json::Value = serde_json::from_str(&claude_desktop_json(path)).unwrap();
            assert_eq!(value["mcpServers"]["deskmelt"]["command"], path);
        }
        assert!(claude_desktop_json(r"C:\x").contains(r"C:\\x"));
    }
}
