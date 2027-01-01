//! Debounced Windows notifications and bounded background DNS/route snapshots.
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wezterm_ssh::forward_network::{self, Path};

const QUIET_PERIOD: Duration = Duration::from_secs(1);
const MAX_WAIT: Duration = Duration::from_secs(3);

pub(super) struct Routes {
    epoch: u64,
    revision: u64,
    last_change: Option<Instant>,
    force_at: Instant,
    refresh: Instant,
    previous: Instant,
    cache: HashMap<String, Path>,
    pending: HashSet<String>,
    tx: mpsc::Sender<(String, u64, Path)>,
    rx: mpsc::Receiver<(String, u64, Path)>,
}
impl Default for Routes {
    fn default() -> Self {
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        Self {
            epoch: 0,
            revision: forward_network::revision(),
            last_change: None,
            force_at: now,
            refresh: now + Duration::from_secs(30),
            previous: now,
            cache: HashMap::new(),
            pending: HashSet::new(),
            tx,
            rx,
        }
    }
}
impl Routes {
    pub fn tick(&mut self, now: Instant) {
        self.observe(now, forward_network::revision());
    }
    fn observe(&mut self, now: Instant, revision: u64) {
        let resumed = now.duration_since(self.previous) > Duration::from_secs(5);
        self.previous = now;
        if resumed || revision != self.revision {
            self.revision = revision;
            if resumed || self.last_change.is_none_or(|last| now - last >= MAX_WAIT) {
                self.force_at = now + MAX_WAIT;
            }
            self.last_change = Some(now);
            if now < self.force_at {
                self.epoch = self.epoch.wrapping_add(1);
                self.refresh = now;
            } else {
                // Unrelated adapters can notify on every tick. During sustained
                // churn, sample periodically and let in-flight probes finish.
                // connect() checks the first hop again before opening SSH.
                self.refresh = self.refresh.min(now + MAX_WAIT);
            }
        }
        if now >= self.refresh {
            self.cache.clear();
            self.refresh = now + Duration::from_secs(30);
        }
        while let Ok((host, epoch, result)) = self.rx.try_recv() {
            self.pending.remove(&host);
            if epoch == self.epoch {
                self.cache.insert(host, result);
            }
        }
    }
    pub fn forget(&mut self, host: &str) {
        self.cache.remove(host);
    }
    pub fn get(&mut self, host: &str, now: Instant) -> Option<Path> {
        if let Some(path) = self.cache.get(host) {
            return Some(*path);
        }
        if now < self.force_at
            && self
                .last_change
                .is_some_and(|last| now - last < QUIET_PERIOD)
        {
            return None;
        }
        if self.pending.len() < 4 && self.pending.insert(host.to_owned()) {
            let host = host.to_owned();
            let epoch = self.epoch;
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let result = forward_network::path_to(&host);
                let _ = tx.send((host, epoch, result));
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_events_debounce_and_old_route_answers_are_discarded() {
        let mut routes = Routes::default();
        let now = routes.previous;
        let revision = routes.revision;
        let old = routes.epoch;
        routes.cache.insert("vpn".into(), Path::Available);
        routes.observe(now, revision + 1);
        routes
            .tx
            .send(("vpn".into(), old, Path::Available))
            .unwrap();
        routes.observe(now + Duration::from_millis(500), revision + 2);
        assert_eq!(routes.get("vpn", now + Duration::from_secs(1)), None);
        assert!(routes.pending.is_empty());
        assert!(routes.cache.is_empty());
        routes.get("127.0.0.1", now + Duration::from_millis(1500));
        assert!(routes.pending.contains("127.0.0.1"));
    }
    #[test]
    fn notifications_between_probe_and_reply_cannot_starve_checks() {
        let mut routes = Routes::default();
        let start = routes.previous;
        let revision = routes.revision;
        routes.observe(start, revision + 1);
        // A quiet second allows a probe, but the next tick invalidates it.
        for tick in 1..=2 {
            let now = start + Duration::from_millis(1500 * tick);
            routes
                .tx
                .send(("vpn".into(), routes.epoch, Path::Available))
                .unwrap();
            routes.observe(now, revision + tick + 1);
            assert_eq!(routes.cache.contains_key("vpn"), tick == 2);
        }
        // A separate burst after a quiet interval gets a fresh debounce.
        let now = start + Duration::from_secs(7);
        routes.observe(now, revision + 4);
        assert_eq!(routes.get("vpn", now), None);
        assert!(routes.pending.is_empty());
    }
    #[test]
    fn continuous_notifications_allow_a_probe_and_its_reply() {
        let mut routes = Routes::default();
        let start = routes.previous;
        let revision = routes.revision;
        let host = "127.0.0.1";
        for tick in 0..=6 {
            let now = start + Duration::from_millis(500 * tick);
            routes.observe(now, revision + tick + 1);
            assert_eq!(routes.get(host, now), None);
            assert_eq!(routes.pending.contains(host), tick == 6);
        }
        let reply = routes.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let path = reply.2;
        routes.tx.send(reply).unwrap();
        let now = start + Duration::from_millis(3500);
        routes.observe(now, revision + 8);
        assert_eq!(routes.get(host, now), Some(path));
        assert!(routes.pending.is_empty());
    }
    #[test]
    fn sustained_changes_refresh_offline_routes_and_wake_invalidates_old_probes() {
        let mut routes = Routes::default();
        let start = routes.previous;
        let revision = routes.revision;
        for tick in 0..=3 {
            routes.observe(start + Duration::from_secs(tick), revision + tick + 1);
        }
        routes.cache.insert("vpn".into(), Path::Offline);
        let epoch = routes.epoch;
        for tick in 4..=6 {
            routes.observe(start + Duration::from_secs(tick), revision + tick + 1);
        }
        assert!(routes.cache.is_empty());
        routes
            .tx
            .send(("vpn".into(), epoch, Path::Available))
            .unwrap();
        let wake = start + Duration::from_secs(12);
        routes.observe(wake, routes.revision);
        assert_eq!(routes.get("vpn", wake), None);
        assert!(routes.pending.is_empty());
    }
    #[test]
    fn periodic_snapshot_rechecks_offline_without_a_notification() {
        let mut routes = Routes::default();
        let now = routes.previous;
        routes.cache.insert("vpn".into(), Path::Offline);
        for seconds in 1..=30 {
            routes.observe(now + Duration::from_secs(seconds), routes.revision);
        }
        assert!(routes.cache.is_empty());
    }
}
