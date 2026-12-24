//! `TailnetAuthorizer` and `TailscaleCLI` of the Mac server: only devices of this computer's own Tailscale user may
//! connect, unless the settings allow others. Answers are cached for ten minutes, failures for fifteen seconds, and one
//! lookup runs at a time for each peer (review 88e8c73..c31532d, agy R8: any peer the address policy lets connect can
//! send hellos one after another before its code is checked).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dm_core::tailnet::{self, TailscaleUser};
use dm_win::tailscale::RunError;

use crate::localization::text;
use crate::log;

const CACHE_LIFETIME: Duration = Duration::from_secs(600);
/// How long a failed lookup is kept: short, so that a Tailscale that was just started is seen soon.
const FAILURE_LIFETIME: Duration = Duration::from_secs(15);
/// Peers kept before answers that are no longer fresh are dropped.
const KEPT_PEERS: usize = 256;

/// Runs `tailscale <arguments>` through `dm_win::tailscale` (bounded: a hello must not wait forever for a Tailscale
/// service that does not answer, G-75 L4).
fn run(arguments: &[&str]) -> Result<Vec<u8>, String> {
    run_lookup(arguments).map_err(|error| error.detail)
}

fn run_lookup(arguments: &[&str]) -> Result<Vec<u8>, LookupError> {
    dm_win::tailscale::run(arguments, dm_win::tailscale::TIMEOUT, None).map_err(|error| {
        let says_why = matches!(error, RunError::NotInstalled | RunError::TimedOut);
        let detail = match error {
            RunError::Failed(message) => format!("tailscale {}: {message}", arguments.join(" ")),
            other => other.to_string(),
        };
        LookupError { detail, says_why }
    })
}

/// How clients reach this PC over the tailnet (MagicDNS name, else IPv4), from `tailscale status --json`; `Ok(None)`
/// when Tailscale is not logged in. Runs the CLI, so call it off the UI thread.
pub fn self_address() -> Result<Option<String>, String> {
    let status = run(&["status", "--json"])?;
    tailnet::self_address(&status).map_err(|error| error.to_string())
}

/// A lookup that did not give an answer.
#[derive(Clone, Debug, PartialEq)]
struct LookupError {
    /// For this server's log only: what tailscale printed may say more than a peer that has not been let in should hear.
    detail: String,
    /// The detail is one of the CLI's own fixed sentences (not installed, no answer in time), which the client is told.
    says_why: bool,
}

impl LookupError {
    fn of(detail: impl Into<String>) -> Self {
        Self { detail: detail.into(), says_why: false }
    }

    /// What the client is told (the Mac server's `TailnetAuthorizer.publicReason`).
    fn message(&self) -> String {
        if self.says_why {
            text("error.tailscale_user", &[("error", self.detail.clone())])
        } else {
            text("error.tailscale_unverified", &[])
        }
    }
}

/// One lookup's answer and when it came.
struct Answer<T> {
    result: Result<T, LookupError>,
    at: Instant,
}

/// The answer of one lookup (this PC's user, or a peer's), asked again once it is old. Whoever asks while it runs waits
/// for it and takes its answer, so that two hellos from one peer start one `tailscale` process.
struct Lookup<T> {
    answer: Mutex<Option<Answer<T>>>,
}

impl<T: Clone> Lookup<T> {
    fn new() -> Self {
        Self { answer: Mutex::new(None) }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Answer<T>>> {
        self.answer.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fresh(answer: &Answer<T>, now: Instant) -> bool {
        let lifetime = if answer.result.is_ok() { CACHE_LIFETIME } else { FAILURE_LIFETIME };
        now.saturating_duration_since(answer.at) < lifetime
    }

    /// The answer, from `run` when there is none fresh. The lock is held while `run` runs.
    fn get(&self, run: impl FnOnce() -> Result<T, LookupError>) -> Result<T, LookupError> {
        let mut answer = self.lock();
        if let Some(kept) = answer.as_ref()
            && Self::fresh(kept, Instant::now())
        {
            return kept.result.clone();
        }
        let result = run();
        *answer = Some(Answer { result: result.clone(), at: Instant::now() });
        result
    }

    /// Whether the lookup has nothing worth keeping: no fresh answer, and nobody using it.
    fn is_stale(lookup: &Arc<Self>) -> bool {
        Arc::strong_count(lookup) == 1
            && lookup
                .answer
                .try_lock()
                .is_ok_and(|answer| answer.as_ref().is_none_or(|kept| !Self::fresh(kept, Instant::now())))
    }
}

pub struct Authorizer {
    own: Lookup<i64>,
    users: Mutex<HashMap<IpAddr, Arc<Lookup<TailscaleUser>>>>,
}

impl Default for Authorizer {
    fn default() -> Self {
        Self { own: Lookup::new(), users: Mutex::new(HashMap::new()) }
    }
}

impl Authorizer {
    /// `Err` carries the message for the client. What tailscale printed when it failed goes to the log only: the client
    /// may not have shown its code yet (G-94's six digits are checked after this).
    pub fn check(&self, peer: IpAddr, allows_other_users: bool) -> Result<(), String> {
        if dm_core::address::is_loopback(peer) || allows_other_users {
            return Ok(());
        }
        let address = dm_core::address::unmapped(peer);
        let looked_up = self.own_user_id().and_then(|own| Ok((own, self.user(address)?)));
        let (own, user) = looked_up.map_err(|error| {
            log!("{address}: could not verify the Tailscale user: {}", error.detail);
            error.message()
        })?;
        tailnet::decide(own, &user).map_err(|_| text("error.tailscale_refused", &[("user", user.login_name.clone())]))
    }

    fn own_user_id(&self) -> Result<i64, LookupError> {
        self.own.get(|| {
            let status = run_lookup(&["status", "--json"])?;
            tailnet::self_user_id(&status).map_err(|error| LookupError::of(error.to_string()))?.ok_or(LookupError::of("not logged in"))
        })
    }

    fn user(&self, address: IpAddr) -> Result<TailscaleUser, LookupError> {
        self.lookup_for(address).get(|| {
            let whois = run_lookup(&["whois", "--json", &address.to_string()])?;
            tailnet::whois_user(&whois).map_err(|error| LookupError::of(error.to_string()))
        })
    }

    /// The peer's lookup; answers of other peers that are no longer fresh are dropped once many are kept.
    fn lookup_for(&self, address: IpAddr) -> Arc<Lookup<TailscaleUser>> {
        let mut users = self.users.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if users.len() >= KEPT_PEERS && !users.contains_key(&address) {
            users.retain(|_, lookup| !Lookup::is_stale(lookup));
        }
        users.entry(address).or_insert_with(|| Arc::new(Lookup::new())).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    #[test]
    fn a_failure_is_kept_for_a_while_and_not_shown_to_the_client() {
        let lookup = Lookup::<i64>::new();
        let runs = AtomicUsize::new(0);
        let failing = || {
            runs.fetch_add(1, Ordering::SeqCst);
            Err(LookupError::of("tailscale whois --json 100.64.0.9: some private detail"))
        };
        let first = lookup.get(failing);
        let second = lookup.get(|| Ok(7));
        assert_eq!(first, second);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let message = first.unwrap_err().message();
        assert!(!message.contains("private detail"), "{message}");
        // An old failure is asked again.
        lookup.lock().as_mut().unwrap().at = Instant::now() - FAILURE_LIFETIME;
        assert_eq!(lookup.get(|| Ok(7)), Ok(7));
    }

    #[test]
    fn two_hellos_at_once_run_one_lookup() {
        let lookup = Arc::new(Lookup::<i64>::new());
        let runs = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (lookup, runs) = (lookup.clone(), runs.clone());
                thread::spawn(move || {
                    lookup.get(|| {
                        runs.fetch_add(1, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(100));
                        Err(LookupError::of("failed"))
                    })
                })
            })
            .collect();
        for thread in threads {
            assert!(thread.join().unwrap().is_err());
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_clis_own_sentences_are_shown() {
        let error = LookupError { detail: RunError::NotInstalled.to_string(), says_why: true };
        assert!(error.message().contains(&RunError::NotInstalled.to_string()));
    }
}
