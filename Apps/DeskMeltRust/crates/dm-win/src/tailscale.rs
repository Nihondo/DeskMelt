//! Running the Tailscale command-line interface, shared by the server (the tailnet check of a hello, the pairing QR) and
//! the client (peer discovery). Every run is bounded: a Tailscale service that does not answer must not hold a
//! connection's hello or the discovery forever (G-75 L4; the Mac's `TailscaleCLI` has the same limit).

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long one run may take (as `TailscaleCLI.timeout` on the Mac).
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// The most standard output kept (a large tailnet's `status --json` is well below this).
pub const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// The most standard error kept for a message.
const MAX_ERROR: u64 = 4 * 1024;

/// Why a run gave no output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// `tailscale.exe` is not there.
    NotInstalled,
    /// It ran and failed (the trimmed standard error), or could not be started or waited for.
    Failed(String),
    /// It did not finish within the time limit and was stopped.
    TimedOut,
    /// It wrote more than `MAX_OUTPUT`.
    Oversized,
    /// The caller cancelled it.
    Cancelled,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => formatter.write_str("Tailscale is not installed"),
            Self::Failed(message) => write!(formatter, "tailscale failed: {message}"),
            Self::TimedOut => formatter.write_str("tailscale did not answer in time"),
            Self::Oversized => formatter.write_str("tailscale wrote more than expected"),
            Self::Cancelled => formatter.write_str("cancelled"),
        }
    }
}

/// The installed `tailscale.exe`, else the name for a search of `PATH`.
pub fn executable() -> PathBuf {
    let installed = PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
        .join("Tailscale")
        .join("tailscale.exe");
    if installed.is_file() { installed } else { "tailscale.exe".into() }
}

/// Runs `tailscale <arguments>` without a console window and returns its standard output, within `timeout`.
pub fn run(arguments: &[&str], timeout: Duration, cancelled: Option<&AtomicBool>) -> Result<Vec<u8>, RunError> {
    let mut command = Command::new(executable());
    command.args(arguments).creation_flags(CREATE_NO_WINDOW);
    run_command(command, timeout, cancelled)
}

/// Runs a prepared command (tests give a fixture process) and returns its standard output, within `timeout`.
/// `cancelled` stops it early (checked every 10 ms). The process is killed and reaped and the readers joined on every
/// way out, so a full pipe never blocks it.
pub fn run_command(mut command: Command, timeout: Duration, cancelled: Option<&AtomicBool>) -> Result<Vec<u8>, RunError> {
    let is_cancelled = || cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if is_cancelled() {
        return Err(RunError::Cancelled);
    }
    let started = Instant::now();
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound { RunError::NotInstalled } else { RunError::Failed(error.to_string()) }
    })?;
    let oversized = Arc::new(AtomicBool::new(false));
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let overflow = oversized.clone();
    let output = std::thread::Builder::new().name("tailscale-stdout".into()).spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
        overflow.store(bytes.len() as u64 > MAX_OUTPUT, Ordering::Relaxed);
        bytes
    });
    let errors = std::thread::Builder::new().name("tailscale-stderr".into()).spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.take(MAX_ERROR).read_to_end(&mut bytes);
        bytes
    });
    let (Ok(output), Ok(errors)) = (output, errors) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(RunError::Failed("cannot read its output".into()));
    };
    let status = loop {
        let stop = if is_cancelled() {
            Some(RunError::Cancelled)
        } else if oversized.load(Ordering::Relaxed) {
            Some(RunError::Oversized)
        } else if started.elapsed() >= timeout {
            Some(RunError::TimedOut)
        } else {
            None
        };
        if let Some(error) = stop {
            break Err(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => break Err(RunError::Failed(error.to_string())),
        }
    };
    if status.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let bytes = output.join().unwrap_or_default();
    let message = errors.join().unwrap_or_default();
    let status = status?;
    if bytes.len() as u64 > MAX_OUTPUT {
        return Err(RunError::Oversized);
    }
    if !status.success() {
        return Err(RunError::Failed(format!("{} ({status})", String::from_utf8_lossy(&message).trim())));
    }
    Ok(bytes)
}

/// Summary status shown in Settings › About › System Information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeStatus {
    Connected(String),
    NotLoggedIn,
    NotRunning,
    NotInstalled,
}

/// Probes `tailscale status --json` once. Run off the UI thread.
pub fn probe_status() -> ProbeStatus {
    match run(&["status", "--json"], TIMEOUT, None) {
        Ok(bytes) => match dm_core::tailnet::self_address(&bytes) {
            Ok(Some(address)) => ProbeStatus::Connected(address),
            Ok(None) => ProbeStatus::NotLoggedIn,
            Err(_) => ProbeStatus::NotRunning,
        },
        Err(RunError::NotInstalled) => ProbeStatus::NotInstalled,
        Err(_) => ProbeStatus::NotRunning,
    }
}
