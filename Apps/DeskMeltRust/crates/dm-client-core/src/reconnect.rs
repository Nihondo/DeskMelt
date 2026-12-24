//! `DMClient/ReconnectPolicy.swift`: when a client tries to connect to a server again, without the connection itself;
//! `connection.rs` does what the steps say. Both pass `Packages/DeskMeltKit/Tests/Fixtures/client/reconnect.json`.

use std::time::Duration;

/// The delays before attempt 1, 2, 3, …; the last one repeats.
pub const DELAYS: [Duration; 5] =
    [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(15)];
pub const MAX_ATTEMPTS: u32 = 30;
/// An attempt not answered by then is given up, and the next one scheduled.
pub const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// Windows not reattached this long after reconnecting are gone on the server.
pub const REATTACH_TIMEOUT: Duration = Duration::from_secs(5);

// parity: P-reconnect
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The user disconnected: closed, and the windows close.
    Close,
    /// The connection never came up: failed with its reason (closed without one), and the windows close.
    Fail,
    /// Try again: attempt `attempt` after `delay`.
    Retry { attempt: u32, delay: Duration },
    /// Too many attempts: failed ("Could not reconnect."), and the windows close.
    GiveUp,
}

/// Attempt `attempt` (from 1), after its usual delay or after `delay`.
pub fn schedule(attempt: u32, delay: Option<Duration>) -> Step {
    if attempt > MAX_ATTEMPTS {
        return Step::GiveUp;
    }
    Step::Retry { attempt, delay: delay.unwrap_or(DELAYS[(attempt.max(1) as usize - 1).min(DELAYS.len() - 1)]) }
}

/// The connection ended. `attempt` is the reconnect attempt that was running, `None` when the client was connected.
pub fn after_close(is_disconnecting: bool, has_connected: bool, attempt: Option<u32>) -> Step {
    if is_disconnecting {
        return Step::Close;
    }
    if !has_connected {
        return Step::Fail;
    }
    schedule(attempt.map_or(1, |attempt| attempt + 1), None)
}

/// The app came back (wake, foreground): while reconnecting, the same attempt at once; `None` otherwise.
pub fn reconnect_now(attempt: Option<u32>) -> Option<Step> {
    attempt.map(|attempt| schedule(attempt, Some(Duration::ZERO)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn step(want: &Value) -> Option<Step> {
        Some(match want["step"].as_str()? {
            "close" => Step::Close,
            "fail" => Step::Fail,
            "giveUp" => Step::GiveUp,
            _ => Step::Retry {
                attempt: want["attempt"].as_u64().unwrap() as u32,
                delay: Duration::from_secs_f64(want["delay"].as_f64().unwrap()),
            },
        })
    }

    /// The cases of `Tests/Fixtures/client/reconnect.json`, run by the Swift `ReconnectPolicyTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/reconnect.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        let delays: Vec<Duration> =
            fixture["delays"].as_array().unwrap().iter().map(|d| Duration::from_secs_f64(d.as_f64().unwrap())).collect();
        assert_eq!(delays, DELAYS);
        assert_eq!(fixture["maxAttempts"].as_u64(), Some(u64::from(MAX_ATTEMPTS)));
        assert_eq!(fixture["attemptTimeout"].as_f64(), Some(ATTEMPT_TIMEOUT.as_secs_f64()));
        assert_eq!(fixture["reattachTimeout"].as_f64(), Some(REATTACH_TIMEOUT.as_secs_f64()));
        let attempt = |value: &Value| value["attempt"].as_u64().map(|a| a as u32);
        for case in fixture["cases"].as_array().unwrap() {
            let got = if let Some(input) = case.get("afterClose") {
                Some(after_close(input["isDisconnecting"].as_bool().unwrap(), input["hasConnected"].as_bool().unwrap(), attempt(input)))
            } else {
                reconnect_now(attempt(&case["reconnectNow"]))
            };
            assert_eq!(got, step(&case["expected"]), "{}", case["name"]);
        }
        let mut running = None;
        for want in fixture["walk"].as_array().unwrap() {
            let got = after_close(false, true, running);
            assert_eq!(Some(got), step(want));
            running = match got { Step::Retry { attempt, .. } => Some(attempt), _ => None };
        }
    }
}
