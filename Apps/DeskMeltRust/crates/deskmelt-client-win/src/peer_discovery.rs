//! Windows CLI adapter and UI-thread owner for tailnet discovery. The worker never reads APP or touches native UI.

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use dm_client_core::peer_discovery::{DiscoveryError, Event, Job, Provider, Snapshot};

const STATUS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Controller {
    provider: Provider,
    job: Option<Job>,
    generation: u64,
    dirty: bool,
}

thread_local! {
    static DISCOVERY: RefCell<Controller> = RefCell::new(Controller::default());
}

pub fn snapshot() -> Snapshot { DISCOVERY.with(|slot| slot.borrow().provider.snapshot.clone()) }

pub fn refresh_if_needed() {
    let has_started = DISCOVERY.with(|slot| slot.borrow().provider.has_started());
    if !has_started { refresh(); }
}

/// Coalesce repeated requests. All callbacks only post a wake-up; applying UI snapshots happens in the app's handler.
pub fn refresh() {
    let start = DISCOVERY.with(|slot| {
        let mut controller = slot.borrow_mut();
        let generation = controller.provider.begin()?;
        controller.generation = generation;
        controller.dirty = true;
        Some((generation, controller.job.take()))
    });
    let Some((generation, previous)) = start else { return };
    if let Some(previous) = previous { previous.stop(); }
    let job = Job::start(generation, run_status, crate::app::post_discovery_event);
    DISCOVERY.with(|slot| {
        let mut controller = slot.borrow_mut();
        match job {
            Ok(job) => controller.job = Some(job),
            Err(_) => { controller.provider.apply(Event::Finished(generation, Some(DiscoveryError::NotRunning))); }
        }
    });
    crate::app::post_discovery_event();
}

/// Drain without waiting. Release this owner's borrow before native UI/control updates or joining a finished job.
pub fn poll() -> Option<Snapshot> {
    let (snapshot, finished) = DISCOVERY.with(|slot| {
        let mut controller = slot.borrow_mut();
        let mut changed = std::mem::take(&mut controller.dirty);
        loop {
            let event = controller.job.as_ref().map(|job| job.events.try_recv());
            match event {
                Some(Ok(event)) => changed |= controller.provider.apply(event),
                Some(Err(mpsc::TryRecvError::Disconnected)) if controller.provider.snapshot.is_refreshing => {
                    let generation = controller.generation;
                    changed |= controller.provider.apply(Event::Finished(generation, Some(DiscoveryError::NotRunning)));
                    break;
                }
                _ => break,
            }
        }
        let finished = if controller.provider.snapshot.is_refreshing { None } else { controller.job.take() };
        (changed.then(|| controller.provider.snapshot.clone()), finished)
    });
    if let Some(finished) = finished { finished.stop(); }
    snapshot
}

/// Cancel and reap before the process exits, without holding UI, APP or the provider borrow.
pub fn stop() {
    let job = DISCOVERY.with(|slot| slot.borrow_mut().job.take());
    if let Some(job) = job { job.stop(); }
}

/// `tailscale status --json`, bounded in time and size (`dm_win::tailscale`, shared with the server).
fn run_status(cancelled: &AtomicBool) -> Result<Vec<u8>, DiscoveryError> {
    dm_win::tailscale::run(&["status", "--json"], STATUS_TIMEOUT, Some(cancelled)).map_err(discovery_error)
}

fn discovery_error(error: dm_win::tailscale::RunError) -> DiscoveryError {
    use dm_win::tailscale::RunError;
    match error {
        RunError::NotInstalled => DiscoveryError::NotInstalled,
        RunError::TimedOut => DiscoveryError::TimedOut,
        RunError::Oversized => DiscoveryError::UnexpectedOutput,
        RunError::Failed(_) | RunError::Cancelled => DiscoveryError::NotRunning,
    }
}

#[cfg(test)]
pub(crate) fn set_snapshot(snapshot: Snapshot) {
    DISCOVERY.with(|slot| slot.borrow_mut().provider.snapshot = snapshot);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const MAX_OUTPUT: u64 = dm_win::tailscale::MAX_OUTPUT;

    #[test]
    fn status_fixture() {
        let Ok(mode) = std::env::var("DESKMELT_DISCOVERY_FIXTURE") else { return };
        match mode.as_str() {
            "ok" => { std::io::stdout().write_all(b"status-fixture-ok").unwrap(); }
            "fail" => std::process::exit(7),
            "flood" => { let _ = std::io::stdout().write_all(&vec![b'x'; MAX_OUTPUT as usize + 4096]); }
            "wait" => std::thread::sleep(Duration::from_secs(10)),
            _ => panic!("unknown fixture"),
        }
    }

    #[test]
    fn native_cli_execution_bounds_output_time_errors_and_cancellation() {
        let command = |mode| {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", "peer_discovery::tests::status_fixture", "--nocapture"])
                .env("DESKMELT_DISCOVERY_FIXTURE", mode).creation_flags(CREATE_NO_WINDOW);
            command
        };
        let run_command = |command, cancel: &AtomicBool, timeout| {
            dm_win::tailscale::run_command(command, timeout, Some(cancel)).map_err(discovery_error)
        };
        let cancel = AtomicBool::new(false);
        assert!(run_command(command("ok"), &cancel, STATUS_TIMEOUT).unwrap().windows(17).any(|bytes| bytes == b"status-fixture-ok"));
        assert_eq!(run_command(command("fail"), &cancel, STATUS_TIMEOUT), Err(DiscoveryError::NotRunning));
        assert_eq!(run_command(command("flood"), &cancel, STATUS_TIMEOUT), Err(DiscoveryError::UnexpectedOutput));
        assert_eq!(run_command(command("wait"), &cancel, Duration::from_millis(200)), Err(DiscoveryError::TimedOut));
        assert_eq!(run_command(Command::new("nonexistent-discovery-fixture.exe"), &AtomicBool::new(true), STATUS_TIMEOUT), Err(DiscoveryError::NotRunning));
    }
}
