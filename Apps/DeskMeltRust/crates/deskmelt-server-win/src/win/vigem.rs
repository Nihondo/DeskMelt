//! Virtual Xbox 360 pads through ViGEmBus (G-45), the backend of `server::gamepad`.
//!
//! ViGEmBus is a driver the user installs (it is retired, but its signed build still installs and works; spike S26):
//! the server neither ships nor installs it, and offers the virtual pad only while the driver answers.

use std::{thread, time::Duration};

use dm_core::gamepad::{Backend, Device, XusbReport};
use vigem_client::{Client, Error as VigemError, TargetId, XButtons, XGamepad, Xbox360Wired};

/// `ERROR_NO_MORE_ITEMS` returned by `IOCTL_XUSB_SUBMIT_REPORT` right after `wait_ready()` finishes before the child
/// `xusb22`/PnP stack has queued its interrupt-in read IRP (G-45).
const ERROR_NO_MORE_ITEMS: u32 = 259;
const REPORT_RETRY_DELAY: Duration = Duration::from_millis(2);
const REPORT_RETRY_LIMIT: usize = 50; // 100ms budget; windows-pc settles in 1–3ms (1 retry).

/// Whether the driver is there, which is what `ServerCapability::VirtualGamepad` says.
pub fn is_available() -> bool {
    Client::connect().is_ok()
}

/// Connects to the driver for each pad, so that a driver installed while the server runs works at the next
/// connection and one that was removed fails there.
pub struct Vigem;

/// A plugged-in pad; dropping it unplugs it.
pub struct Pad(Xbox360Wired<Client>);

impl Backend for Vigem {
    type Device = Pad;

    fn plug_in(&mut self) -> Result<Pad, String> {
        let client = Client::connect().map_err(|error| format!("no ViGEmBus: {error}"))?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target.plugin().map_err(|error| format!("plugging in: {error}"))?;
        // Reports before this are refused.
        target.wait_ready().map_err(|error| format!("waiting for the pad: {error}"))?;
        Ok(Pad(target))
    }
}

impl Device for Pad {
    fn report(&mut self, report: &XusbReport) -> Result<(), String> {
        let state = XGamepad {
            buttons: XButtons { raw: report.buttons },
            left_trigger: report.left_trigger,
            right_trigger: report.right_trigger,
            thumb_lx: report.thumb_lx,
            thumb_ly: report.thumb_ly,
            thumb_rx: report.thumb_rx,
            thumb_ry: report.thumb_ry,
        };
        update_with_259_retry(|| self.0.update(&state), thread::sleep).map(|_| ()).map_err(|error| error.to_string())
    }
}

/// Retries transient `ERROR_NO_MORE_ITEMS` (259) on the same target while the child `xusb22` stack finishes queuing
/// its interrupt-in read IRP right after `wait_ready()`. Non-259 errors fail immediately.
fn update_with_259_retry(
    mut update: impl FnMut() -> Result<(), VigemError>,
    mut pause: impl FnMut(Duration),
) -> Result<usize, VigemError> {
    let mut retries = 0;
    loop {
        match update() {
            Ok(()) => return Ok(retries),
            Err(VigemError::WinError(ERROR_NO_MORE_ITEMS)) if retries < REPORT_RETRY_LIMIT => {
                retries += 1;
                pause(REPORT_RETRY_DELAY);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_transient_259_on_the_same_target_until_ready() {
        let mut attempts = 0;
        let mut pauses = Vec::new();
        let retries = update_with_259_retry(
            || {
                attempts += 1;
                if attempts < 3 { Err(VigemError::WinError(ERROR_NO_MORE_ITEMS)) } else { Ok(()) }
            },
            |delay| pauses.push(delay),
        )
        .unwrap();
        assert_eq!(attempts, 3);
        assert_eq!(retries, 2);
        assert_eq!(pauses, [REPORT_RETRY_DELAY, REPORT_RETRY_DELAY]);
    }

    #[test]
    fn stops_retrying_259_after_the_limit() {
        let mut attempts = 0;
        let mut pauses = 0;
        let err = update_with_259_retry(
            || {
                attempts += 1;
                Err(VigemError::WinError(ERROR_NO_MORE_ITEMS))
            },
            |_| pauses += 1,
        )
        .unwrap_err();
        assert_eq!(err, VigemError::WinError(ERROR_NO_MORE_ITEMS));
        assert_eq!(attempts, REPORT_RETRY_LIMIT + 1);
        assert_eq!(pauses, REPORT_RETRY_LIMIT);
    }

    #[test]
    fn fails_immediately_for_non_259_errors() {
        let mut attempts = 0;
        let mut pauses = 0;
        let err = update_with_259_retry(
            || {
                attempts += 1;
                Err(VigemError::NotPluggedIn)
            },
            |_| pauses += 1,
        )
        .unwrap_err();
        assert_eq!(err, VigemError::NotPluggedIn);
        assert_eq!(attempts, 1);
        assert_eq!(pauses, 0);
    }
}
