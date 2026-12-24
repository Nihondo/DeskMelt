//! The cases of `Packages/DeskMeltKit/Tests/Fixtures/transport/one-time-pairing-code.json` (P-one-time-pairing-code),
//! run by the Swift `OneTimePairingCodeFixtureTests` too: both servers let a six-digit code in, renew it and lock it
//! alike.

use dm_core::one_time_pairing_code::{
    from_random, is_short_code, OneTimePairingCode, Outcome, GRACE, LIFETIME, MAX_FAILURES, MAX_OPEN,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../Packages/DeskMeltKit/Tests/Fixtures/transport/one-time-pairing-code.json"
    ))
    .unwrap()
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Accepted => "accepted",
        Outcome::Wrong => "wrong",
        Outcome::Expired => "expired",
        Outcome::TooManyAttempts => "tooManyAttempts",
        Outcome::NotShown => "notShown",
    }
}

#[test]
fn limits() {
    let limits = &fixture()["limits"];
    assert_eq!(LIFETIME, limits["lifetime"].as_f64().unwrap());
    assert_eq!(GRACE, limits["grace"].as_f64().unwrap());
    assert_eq!(u64::from(MAX_FAILURES), limits["maxFailures"].as_u64().unwrap());
    assert_eq!(MAX_OPEN, limits["maxOpen"].as_f64().unwrap());
}

#[test]
fn short_codes() {
    for case in fixture()["shortCodes"].as_array().unwrap() {
        let candidate = case["candidate"].as_str().unwrap();
        assert_eq!(is_short_code(candidate), case["isShort"].as_bool().unwrap(), "{candidate}");
    }
}

#[test]
fn codes_from_random_numbers() {
    for case in fixture()["fromRandom"].as_array().unwrap() {
        let value = u32::try_from(case["value"].as_u64().unwrap()).unwrap();
        assert_eq!(from_random(value).as_deref(), case["code"].as_str(), "{value}");
    }
}

#[test]
fn scenarios() {
    for scenario in fixture()["scenarios"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let mut shown = OneTimePairingCode::with_code(
            scenario["code"].as_str().unwrap().to_owned(),
            scenario["openedAt"].as_f64().unwrap(),
        );
        for step in scenario["steps"].as_array().unwrap() {
            let now = step["at"].as_f64().unwrap();
            if let Some(candidate) = step["check"].as_str() {
                let outcome = shown.check(candidate, now);
                assert_eq!(outcome_name(outcome), step["outcome"].as_str().unwrap(), "{name}: check {candidate} at {now}");
            } else if let Some(code) = step["renew"].as_str() {
                let renewed = shown.renew_if_due(now, || code.to_owned());
                assert_eq!(renewed, step["renewed"].as_bool().unwrap(), "{name}: renew at {now}");
            } else if let Some(remaining) = step["remaining"].as_f64() {
                assert_eq!(shown.remaining(now), remaining, "{name}: remaining at {now}");
            } else if let Some(too_long) = step["openTooLong"].as_bool() {
                assert_eq!(shown.is_open_too_long(now), too_long, "{name}: open too long at {now}");
            } else {
                panic!("{name}: unknown step {step}");
            }
        }
    }
}
