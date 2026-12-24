//! The command line. Until the main window exists (Step 15-4) it is how a server and a window are chosen.

use dm_protocol::DEFAULT_SERVER_PORT;

#[derive(Debug, Default)]
pub struct Arguments {
    pub host: Option<String>,
    /// An opaque key made when a remote app was first shown locally.
    pub launch_app: Option<uuid::Uuid>,
    pub port: u16,
    /// The pairing code; the saved one is used when it is left out.
    pub code: Option<String>,
    /// Open the window with this remote ID once the list is there.
    pub open_id: Option<u32>,
    /// Open the first window whose app name or title contains this text (case does not matter).
    pub open_match: Option<String>,
    /// Quit after this many seconds (for tests).
    pub exit_after: Option<u64>,
}

pub const USAGE: &str = "deskmelt --host <host> [--port 47800] [--code <pairing code>] [--open-id <window id>] \
[--open <text in the app name or title>] [--exit-after <seconds>]\n\
    deskmelt --launch-app <saved app key>\n\
The pairing code can also be in DESKMELT_PAIRING_CODE; a saved one is used when there is none.";

pub fn parse() -> Result<Arguments, String> {
    parse_values(std::env::args().skip(1), std::env::var("DESKMELT_PAIRING_CODE").ok())
}

fn parse_values(values: impl IntoIterator<Item = String>, code: Option<String>) -> Result<Arguments, String> {
    let mut arguments = Arguments { port: DEFAULT_SERVER_PORT, code, ..Default::default() };
    let mut iterator = values.into_iter();
    while let Some(argument) = iterator.next() {
        let mut value = |name: &str| iterator.next().ok_or(format!("{name} needs a value"));
        match argument.as_str() {
            "--launch-app" => arguments.launch_app = Some(value("--launch-app")?.parse().map_err(|_| "bad app launch key")?),
            "--host" => arguments.host = Some(value("--host")?),
            "--port" => arguments.port = value("--port")?.parse().map_err(|_| "bad port")?,
            "--code" => arguments.code = Some(value("--code")?),
            "--open-id" => arguments.open_id = Some(value("--open-id")?.parse().map_err(|_| "bad window id")?),
            "--open" => arguments.open_match = Some(value("--open")?),
            "--exit-after" => arguments.exit_after = Some(value("--exit-after")?.parse().map_err(|_| "bad seconds")?),
            "--help" | "-h" => return Err(USAGE.to_string()),
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    if arguments.launch_app.is_some() && arguments.is_automation() {
        return Err("--launch-app cannot be combined with connection or test arguments".into());
    }
    Ok(arguments)
}

impl Arguments {
    pub fn is_automation(&self) -> bool {
        self.host.is_some() || self.open_id.is_some() || self.open_match.is_some() || self.exit_after.is_some()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_launch_has_only_a_key_and_rejects_automation_arguments() {
        let key = uuid::Uuid::new_v4().to_string();
        let parse = |args: &[&str]| parse_values(args.iter().map(|s| s.to_string()), None);
        let app = parse(&["--launch-app", &key]).unwrap();
        assert_eq!(app.launch_app.unwrap().to_string(), key);
        assert!(!app.is_automation());
        assert!(parse(&["--launch-app", "bad"]).is_err());
        assert!(parse(&["--launch-app", &key, "--host", "pc"]).is_err());
        assert!(parse(&["--launch-app", &key, "--exit-after", "1"]).is_err());
        assert!(parse(&["--host", "pc", "--open-id", "1"]).unwrap().is_automation());
        assert!(!parse(&[]).unwrap().is_automation());
    }
}
