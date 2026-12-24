use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use deskmelt_mcp::config;
use deskmelt_mcp::mcp;
use deskmelt_mcp::tools::ToolsHandler;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    /// Speak MCP on stdin/stdout (what an MCP host starts).
    Serve,
    PrintConfigPath,
    InitConfig,
    Check,
}

struct Args {
    command: Command,
    config_path: Option<PathBuf>,
}

const HELP: &str = "Usage:\n  deskmelt-mcp [--config <path>]\n  deskmelt-mcp --print-config-path | --init-config | --check [--config <path>]\n\nOptions:\n  -c, --config <path>   Path to DeskMelt MCP JSON config file\n      --print-config-path  Print the config file path and exit\n      --init-config     Create a template config file unless one exists, then exit\n      --check           Validate the config file and its pairing codes without connecting, then exit\n  -h, --help            Show help\n  -V, --version         Show version";

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let mut parsed = Args { command: Command::Serve, config_path: None };
    let set_command = |parsed: &mut Args, command: Command, flag: &str| -> Result<(), String> {
        if parsed.command != Command::Serve {
            return Err(format!("{flag} cannot be combined with another command option"));
        }
        parsed.command = command;
        Ok(())
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                let p = args.next().ok_or_else(|| format!("{arg} requires a file path"))?;
                parsed.config_path = Some(PathBuf::from(p));
            }
            "--print-config-path" => set_command(&mut parsed, Command::PrintConfigPath, "--print-config-path")?,
            "--init-config" => set_command(&mut parsed, Command::InitConfig, "--init-config")?,
            "--check" => set_command(&mut parsed, Command::Check, "--check")?,
            "--help" | "-h" => {
                println!("deskmelt-mcp {}\n\n{HELP}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--version" | "-V" => {
                println!("deskmelt-mcp {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(parsed)
}

fn serve(config_path: PathBuf) -> Result<(), String> {
    let (mut handler, warnings) = ToolsHandler::from_config_path(config_path)?;
    for warning in &warnings {
        eprintln!("[deskmelt-mcp] warning: {warning}");
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let serve_result = mcp::serve_stdio(stdin.lock(), stdout.lock(), &mut handler);
    let _ = handler.manager().release(None);
    serve_result.map_err(|e| format!("stdio loop failed: {e}"))
}

fn run() -> Result<ExitCode, String> {
    let args = parse_args(std::env::args().skip(1))?;
    let config_path = match args.config_path {
        Some(p) => p,
        None => config::default_config_path()?,
    };
    match args.command {
        Command::Serve => serve(config_path).map(|()| ExitCode::SUCCESS),
        Command::PrintConfigPath => {
            println!("{}", config_path.display());
            Ok(ExitCode::SUCCESS)
        }
        Command::InitConfig => {
            match config::init_config(&config_path)? {
                config::InitOutcome::Created => println!("created: {}", config_path.display()),
                config::InitOutcome::AlreadyExists => println!("exists: {}", config_path.display()),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Check => {
            let report = config::check(&config_path, |name| std::env::var(name).ok());
            for line in &report.lines {
                println!("{line}");
            }
            Ok(if report.is_ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("[deskmelt-mcp] error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_commands_and_config_path() {
        assert_eq!(parse(&[]).unwrap().command, Command::Serve);
        let args = parse(&["--check", "--config", "/tmp/c.json"]).unwrap();
        assert_eq!(args.command, Command::Check);
        assert_eq!(args.config_path, Some(PathBuf::from("/tmp/c.json")));
        assert_eq!(parse(&["--init-config"]).unwrap().command, Command::InitConfig);
        assert_eq!(parse(&["--print-config-path"]).unwrap().command, Command::PrintConfigPath);
    }

    #[test]
    fn rejects_conflicting_or_unknown_options() {
        assert!(parse(&["--check", "--init-config"]).is_err());
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
    }
}
