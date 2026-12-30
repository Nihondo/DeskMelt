//! The command line: which of its roles the exe takes.

use std::path::PathBuf;

use crate::placement::Placement;

#[cfg_attr(not(windows), allow(dead_code))]
pub const USAGE: &str = "usage: deskmelt-input-service --install-service --server PATH | --uninstall-service | --allow | --disallow";

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Command {
    Service,
    Helper(Placement),
    Install { server: PathBuf },
    Uninstall,
    Allow,
    Disallow,
}

/// None for anything else than exactly one of the forms: a service that runs as SYSTEM guesses nothing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse(arguments: &[String]) -> Option<Command> {
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        [] => Some(Command::Service),
        ["--install-service", "--server", server] if !server.is_empty() => Some(Command::Install { server: server.into() }),
        ["--uninstall-service"] => Some(Command::Uninstall),
        ["--allow"] => Some(Command::Allow),
        ["--disallow"] => Some(Command::Disallow),
        ["--helper", session, user_sid] => {
            Some(Command::Helper(Placement { session: session.parse().ok()?, user_sid: user_sid.into() }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Option<Command> {
        parse(&arguments.iter().map(|&argument| argument.into()).collect::<Vec<_>>())
    }

    #[test]
    fn each_role_has_one_form() {
        assert_eq!(parsed(&[]), Some(Command::Service));
        assert_eq!(
            parsed(&["--install-service", "--server", r"C:\a b\s.exe"]),
            Some(Command::Install { server: r"C:\a b\s.exe".into() })
        );
        assert_eq!(parsed(&["--uninstall-service"]), Some(Command::Uninstall));
        assert_eq!(parsed(&["--allow"]), Some(Command::Allow));
        assert_eq!(parsed(&["--disallow"]), Some(Command::Disallow));
        assert_eq!(
            parsed(&["--helper", "5", "S-1-5-21-1"]),
            Some(Command::Helper(Placement { session: 5, user_sid: "S-1-5-21-1".into() }))
        );
        for wrong in [
            &["--install-service"][..],
            &["--install-service", "--server"],
            &["--install-service", "--server", ""],
            &["--uninstall-service", "now"],
            &["--allow", "--quiet"],
            &["--helper", "x", "S-1-5-21-1"],
            &["--helper", "5"],
            &["--help"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }
}
