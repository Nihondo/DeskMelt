//! Tailnet discovery (`PeerDiscovery` / `TailscaleStatus.serverPeers` on the Mac). A TCP listener is only a connection
//! candidate: pairing and server identity still belong to the normal connection protocol.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_protocol::ServerPlatform;
use serde::Deserialize;

pub const DEFAULT_PORT: u16 = 47800;
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_WORKERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerState { Checking, Available, Unavailable, Offline }

#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub host: String,
    pub name: String,
    pub addresses: Vec<IpAddr>,
    pub platform: ServerPlatform,
    pub state: ServerState,
}

impl Peer {
    /// Saved DNS/IP endpoints are omitted from the discovery sidebar, without changing the saved records.
    pub fn matches_host(&self, host: &str) -> bool {
        let host = host.trim().trim_end_matches('.');
        self.host.eq_ignore_ascii_case(host)
            || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok_and(|ip| self.addresses.contains(&ip))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryError { NotInstalled, NotRunning, UnexpectedOutput, TimedOut, Empty }

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub peers: Vec<Peer>,
    pub message: Option<DiscoveryError>,
    pub is_refreshing: bool,
}

impl Snapshot {
    /// Unsaved peers, listening candidates first, then online/offline/name order.
    pub fn sidebar<'a>(&'a self, saved_hosts: &[&str]) -> Vec<&'a Peer> {
        let mut peers: Vec<_> = self.peers.iter().filter(|peer| !saved_hosts.iter().any(|host| peer.matches_host(host))).collect();
        let rank = |state| match state { ServerState::Available => 0, ServerState::Checking => 1, ServerState::Unavailable => 2, ServerState::Offline => 3 };
        peers.sort_by_key(|peer| (rank(peer.state), peer.name.to_lowercase(), peer.host.clone()));
        peers
    }
}

#[derive(Deserialize)]
struct Status {
    #[serde(rename = "BackendState")]
    backend: Option<String>,
    #[serde(rename = "Peer")]
    peers: Option<HashMap<String, Node>>,
    #[serde(rename = "Self")]
    this: Option<Node>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Node {
    #[serde(rename = "DNSName")]
    host: String,
    #[serde(rename = "OS")]
    os: String,
    #[serde(rename = "Online")]
    online: bool,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<String>>,
}

/// Parse the CLI's machine output. Unsupported OSes, nameless nodes and this computer are not server candidates.
pub fn parse_status(bytes: &[u8]) -> Result<Vec<Peer>, DiscoveryError> {
    let status: Status = serde_json::from_slice(bytes).map_err(|_| DiscoveryError::UnexpectedOutput)?;
    if status.backend.as_deref().is_some_and(|state| state != "Running") { return Err(DiscoveryError::NotRunning); }
    let own_host = status.this.map(|node| node.host.trim_end_matches('.').to_lowercase());
    let mut seen = HashSet::new();
    let mut peers: Vec<_> = status.peers.unwrap_or_default().into_values().filter_map(|node| {
        let platform = match node.os.as_str() { "macOS" => ServerPlatform::MacOs, "windows" => ServerPlatform::Windows, _ => return None };
        let host = node.host.trim().trim_end_matches('.').to_lowercase();
        if host.is_empty() || own_host.as_ref() == Some(&host) { return None; }
        let name = host.split('.').next()?.to_string();
        Some(Peer { host, name, platform, state: if node.online { ServerState::Checking } else { ServerState::Offline },
            addresses: node.addresses.unwrap_or_default().iter().filter_map(|ip| ip.parse().ok()).collect() })
    }).collect();
    peers.sort_by_key(|peer| (peer.state == ServerState::Offline, peer.name.clone(), peer.host.clone(),
        matches!(peer.platform, ServerPlatform::Windows), peer.addresses.clone()));
    // Deterministic even if a malformed catalog has duplicate names under different public keys.
    peers.retain(|peer| seen.insert(peer.host.clone()));
    Ok(peers)
}

#[derive(Debug)]
pub enum Event {
    Catalog(u64, Vec<Peer>),
    Probed(u64, String, bool),
    Finished(u64, Option<DiscoveryError>),
}

#[derive(Default)]
pub struct Provider {
    pub snapshot: Snapshot,
    generation: u64,
}

impl Provider {
    /// Start one refresh. A second request while it is running does not create another worker.
    pub fn begin(&mut self) -> Option<u64> {
        if self.snapshot.is_refreshing { return None; }
        self.generation = self.generation.wrapping_add(1).max(1);
        self.snapshot.is_refreshing = true;
        self.snapshot.message = None;
        for peer in &mut self.snapshot.peers {
            if peer.state != ServerState::Offline { peer.state = ServerState::Checking; }
        }
        Some(self.generation)
    }

    /// Apply only this refresh's results. Late packets and results for a missing/offline peer cannot change the UI.
    pub fn apply(&mut self, event: Event) -> bool {
        let generation = match &event { Event::Catalog(g, _) | Event::Probed(g, _, _) | Event::Finished(g, _) => *g };
        if generation != self.generation || !self.snapshot.is_refreshing { return false; }
        match event {
            Event::Catalog(_, peers) => self.snapshot.peers = peers,
            Event::Probed(_, host, available) => {
                let Some(peer) = self.snapshot.peers.iter_mut().find(|peer| peer.host == host && peer.state == ServerState::Checking) else { return false };
                peer.state = if available { ServerState::Available } else { ServerState::Unavailable };
            }
            Event::Finished(_, error) => {
                self.snapshot.is_refreshing = false;
                if let Some(error) = error {
                    self.snapshot.peers.clear();
                    self.snapshot.message = Some(error);
                } else if self.snapshot.peers.is_empty() {
                    self.snapshot.message = Some(DiscoveryError::Empty);
                }
            }
        }
        true
    }

    /// Whether an initial refresh has been requested (opening another view must not repeatedly scan).
    pub fn has_started(&self) -> bool { self.generation != 0 }
}

/// A deadline shared by every literal address of one peer; no unbounded DNS resolution runs on the UI thread.
pub fn probe_peer(peer: &Peer, port: u16, timeout: Duration, cancelled: &AtomicBool) -> bool {
    let start = Instant::now();
    for (index, ip) in peer.addresses.iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) { return false; }
        let Some(remaining) = timeout.checked_sub(start.elapsed()).filter(|remaining| !remaining.is_zero()) else { return false };
        // Reserve a chance for later addresses: an unreachable first address must not consume the whole deadline.
        let attempt = remaining.div_f64((peer.addresses.len() - index) as f64);
        if attempt.is_zero() { return false; }
        if TcpStream::connect_timeout(&SocketAddr::new(*ip, port), attempt).is_ok() { return true; }
    }
    false
}

/// One bounded group of workers. The platform supplies its CLI runner and a nonblocking UI wake-up callback.
pub struct Job {
    pub events: mpsc::Receiver<Event>,
    cancelled: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Job {
    /// Run a platform CLI adapter and the default two-second listener probes on background threads. The adapter must
    /// bound its own process execution and honor cancellation, as the Windows adapter does.
    pub fn start(
        generation: u64,
        runner: impl FnOnce(&AtomicBool) -> Result<Vec<u8>, DiscoveryError> + Send + 'static,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::start_with(generation, runner, |peer, cancelled| probe_peer(peer, DEFAULT_PORT, PROBE_TIMEOUT, cancelled), notify)
    }

    fn start_with(
        generation: u64,
        runner: impl FnOnce(&AtomicBool) -> Result<Vec<u8>, DiscoveryError> + Send + 'static,
        probe: impl Fn(&Peer, &AtomicBool) -> bool + Send + Sync + 'static,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (sender, events) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let thread = thread::Builder::new().name("tailnet-discovery".into()).spawn(move || {
            let emit = |event| { let _ = sender.send(event); notify(); };
            let peers = match runner(&cancel).and_then(|bytes| parse_status(&bytes)) {
                Ok(peers) => peers,
                Err(error) => { emit(Event::Finished(generation, Some(error))); return; }
            };
            if cancel.load(Ordering::Relaxed) { return; }
            emit(Event::Catalog(generation, peers.clone()));
            let cursor = AtomicUsize::new(0);
            thread::scope(|scope| {
                for _ in 0..PROBE_WORKERS.min(peers.len()) {
                    let (peers, probe, cursor, cancel, emit) = (&peers, &probe, &cursor, &cancel, &emit);
                    scope.spawn(move || loop {
                        if cancel.load(Ordering::Relaxed) { break; }
                        let Some(peer) = peers.get(cursor.fetch_add(1, Ordering::Relaxed)) else { break };
                        if peer.state == ServerState::Offline { continue; }
                        let available = probe(peer, cancel);
                        if !cancel.load(Ordering::Relaxed) { emit(Event::Probed(generation, peer.host.clone(), available)); }
                    });
                }
            });
            if !cancel.load(Ordering::Relaxed) { emit(Event::Finished(generation, None)); }
        })?;
        Ok(Self { events, cancelled, thread: Some(thread) })
    }

    /// Called during app shutdown, outside UI/provider borrows, so no CLI process is abandoned on exit.
    pub fn stop(mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

impl Drop for Job {
    fn drop(&mut self) { self.cancelled.store(true, Ordering::Relaxed); }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: &[u8] = br#"{"BackendState":"Running","Self":{"DNSName":"self.test."},"Peer":{
      "a":{"DNSName":"Zeta.test.","OS":"windows","Online":true,"TailscaleIPs":["100.64.0.2","fd7a::2","bad"]},
      "b":{"DNSName":"alpha.test.","OS":"macOS","Online":false},
      "c":{"DNSName":"phone.test.","OS":"iOS","Online":true},"d":{"DNSName":"self.test.","OS":"windows","Online":true},
      "e":{"DNSName":"","OS":"macOS","Online":true},"f":{"DNSName":"linux.test.","OS":"linux","Online":true}}}"#;

    #[test]
    fn reads_only_other_supported_computers_and_normalizes_names_and_addresses() {
        let peers = parse_status(CATALOG).unwrap();
        assert_eq!(peers.iter().map(|peer| peer.host.as_str()).collect::<Vec<_>>(), ["zeta.test", "alpha.test"]);
        assert_eq!(peers[0].state, ServerState::Checking);
        assert_eq!(peers[0].addresses.len(), 2);
        assert_eq!(peers[1].state, ServerState::Offline);
        assert_eq!(peers[1].platform, ServerPlatform::MacOs);
        assert!(parse_status(br#"{"Peer":null}"#).unwrap().is_empty());
        assert_eq!(parse_status(br#"{"BackendState":"NeedsLogin","Peer":null}"#), Err(DiscoveryError::NotRunning));
        assert_eq!(parse_status(b"not json"), Err(DiscoveryError::UnexpectedOutput));
    }

    #[test]
    fn sidebar_omits_saved_dns_or_ip_aliases_and_puts_available_first() {
        let mut snapshot = Snapshot { peers: parse_status(CATALOG).unwrap(), ..Default::default() };
        snapshot.peers[1].state = ServerState::Available;
        assert_eq!(snapshot.sidebar(&[])[0].host, "alpha.test");
        assert_eq!(snapshot.sidebar(&["ZETA.TEST."])[0].host, "alpha.test");
        assert_eq!(snapshot.sidebar(&["100.64.0.2", "alpha.test"]).len(), 0);
        assert!(snapshot.peers[0].matches_host("[fd7a::2]"));
        assert!(!snapshot.peers[0].matches_host("other.test"));
    }

    #[test]
    fn duplicate_dns_entries_are_deterministic_and_unknown_fields_are_tolerated() {
        let json = br#"{"BackendState":"Running","Version":"future","Peer":{
          "z":{"DNSName":"PC.test.","OS":"windows","Online":false},
          "a":{"DNSName":"pc.test.","OS":"windows","Online":true,"Future":true,"TailscaleIPs":null}}}"#;
        let peers = parse_status(json).unwrap();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].state, ServerState::Checking);
        assert!(peers[0].addresses.is_empty());
        assert_eq!(parse_status(br#"{"Peer":{"x":{"Online":"invalid"}}}"#), Err(DiscoveryError::UnexpectedOutput));
    }

    #[test]
    fn refresh_coalesces_and_rejects_old_generations_missing_peers_and_late_results() {
        let mut provider = Provider::default();
        let first = provider.begin().unwrap();
        assert_eq!(provider.begin(), None);
        assert!(provider.apply(Event::Catalog(first, parse_status(CATALOG).unwrap())));
        assert!(!provider.apply(Event::Probed(first, "alpha.test".into(), true)));
        assert!(!provider.apply(Event::Probed(first, "missing.test".into(), true)));
        assert!(provider.apply(Event::Probed(first, "zeta.test".into(), true)));
        assert!(provider.apply(Event::Finished(first, None)));
        assert!(!provider.apply(Event::Probed(first, "zeta.test".into(), false)));
        let second = provider.begin().unwrap();
        assert_eq!(provider.snapshot.peers[0].state, ServerState::Checking);
        assert!(!provider.apply(Event::Finished(first, Some(DiscoveryError::NotRunning))));
        assert!(provider.apply(Event::Finished(second, Some(DiscoveryError::TimedOut))));
        assert!(provider.snapshot.peers.is_empty());
        assert!(!provider.snapshot.is_refreshing);
        assert_eq!(provider.snapshot.message, Some(DiscoveryError::TimedOut));
    }

    #[test]
    fn empty_catalog_and_worker_failure_always_finish_refreshing() {
        let mut provider = Provider::default();
        let generation = provider.begin().unwrap();
        provider.apply(Event::Finished(generation, None));
        assert_eq!(provider.snapshot.message, Some(DiscoveryError::Empty));
        let job = Job::start(generation, |_| Err(DiscoveryError::NotInstalled), || {}).unwrap();
        let event = job.events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(event, Event::Finished(_, Some(DiscoveryError::NotInstalled))));
        job.stop();
    }

    #[test]
    fn worker_emits_catalog_then_online_probes_and_completion_without_probing_offline_nodes() {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let job = Job::start_with(5, |_| Ok(CATALOG.to_vec()), move |peer, _| {
            counted.fetch_add(1, Ordering::Relaxed);
            assert_eq!(peer.host, "zeta.test");
            true
        }, || {}).unwrap();
        assert!(matches!(job.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::Catalog(5, _)));
        assert!(matches!(job.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::Probed(5, _, true)));
        assert!(matches!(job.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::Finished(5, None)));
        assert_eq!(count.load(Ordering::Relaxed), 1);
        job.stop();
    }

    #[test]
    fn tcp_probe_tries_literal_addresses_and_cancellation_without_a_protocol_handshake() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = parse_status(CATALOG).unwrap().remove(0);
        peer.addresses = vec!["127.0.0.2".parse().unwrap(), "127.0.0.1".parse().unwrap()];
        let cancel = AtomicBool::new(false);
        assert!(probe_peer(&peer, listener.local_addr().unwrap().port(), Duration::from_millis(500), &cancel));
        cancel.store(true, Ordering::Relaxed);
        assert!(!probe_peer(&peer, listener.local_addr().unwrap().port(), Duration::from_millis(500), &cancel));
        assert!(!probe_peer(&peer, 1, Duration::ZERO, &AtomicBool::new(false)));
    }
}
