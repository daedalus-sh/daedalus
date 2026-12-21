//! What still reaches Node, counted (wave 6.10.1). The pass-through is
//! deleted only after a full day, across a nightly reboot, in which nothing
//! was passed to Node; this is the agent's end of that count.
//!
//! Each end keeps one ledger file in the directory `DAEDALUS_LEGACY_CALLS`
//! names, on a snapshotted dataset, so a count survives a restart and a
//! reboot: `agent.json` here, `node.json` written by Node itself (the app's
//! host/legacy-calls.ts, the receiving end). The two share one format:
//!
//! - `totals` and `hours` count calls by `"<kind> <class>"`, the hour
//!   buckets for the last eight days, so a reader can sum any 24 hours;
//! - `windows` are the times the end was counting: one per process start,
//!   its `last` moved by a heartbeat every 30 s, `clean` set at a graceful
//!   stop;
//! - `gaps` are the times the end knows it did not see: a stop that was not
//!   clean (counts after the last write may be lost), an unreadable ledger,
//!   and, recorded here, a Node that answers on its socket while its own
//!   ledger is stale (Node running without its counter).
//!
//! A reader tells "nothing happened" from "nobody was counting" by the
//! windows: a time not covered by one while the process ran is a gap too
//! (the stream's check script compares them with the units' journal).
//!
//! The agent's kinds: `forward` (Node answers the request), `authorize`
//! (Node only authorizes it, the agent answers), `compare` (Node answers,
//! the agent compares), `api` (Node called the controller's API socket: its
//! jobs at work), `event` (an event line the controller pushed to Node) and `own` (one of the audit's routes answered here, Node
//! not asked). Classes are route names (`classify`) or catalog ids: a
//! bounded set; nothing of a request but its route is ever kept.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The ledger format both ends write.
pub const FORMAT: u32 = 1;
/// A heartbeat moves the window's end this often.
const HEARTBEAT: u64 = 30;
/// A ledger whose heartbeat is older than this is not counting.
pub const STALE: u64 = 180;
/// The hour buckets kept: eight days.
const KEEP_HOURS: u64 = 8 * 24;
/// The windows and gaps kept, newest last.
const KEEP_ENTRIES: usize = 400;
/// The distinct keys a ledger holds; past it a call counts as `other`.
const MAX_KEYS: usize = 1024;

pub const FORWARD: &str = "forward";
pub const AUTHORIZE: &str = "authorize";
pub const COMPARE: &str = "compare";
pub const API: &str = "api";
pub const OWN: &str = "own";
/// An event line the controller pushed to Node on its API socket.
pub const EVENT: &str = "event";
/// The kinds that mean "passed to Node": the 24 hours must hold none.
pub const PASSED: [&str; 3] = [FORWARD, AUTHORIZE, COMPARE];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub boot: String,
    pub start: u64,
    pub last: u64,
    pub clean: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub from: u64,
    pub to: u64,
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Ledger {
    pub format: u32,
    pub end: String,
    /// When this end began counting.
    pub since: u64,
    pub windows: Vec<Window>,
    pub gaps: Vec<Gap>,
    pub totals: BTreeMap<String, u64>,
    pub hours: BTreeMap<u64, BTreeMap<String, u64>>,
}

/// A class as a label: route names and catalog ids only.
fn clean(class: &str) -> &str {
    let ok = !class.is_empty()
        && class.len() <= 96
        && class
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._:/-".contains(&b));
    if ok {
        class
    } else {
        "other"
    }
}

/// The route name of a path the web front forwards: the audit's fifteen
/// routes by name (docs audits/app.md), `page` for the UI's own paths,
/// `other` for anything else. Node's end names them the same.
pub fn classify(path: &str) -> &'static str {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        ["api", "healthz"] => "healthz",
        ["api", "auth", ..] => "auth",
        ["api", "github", "webhook"] => "github-webhook",
        ["api", "agent", "enroll", ..] => "agent-enroll",
        ["api", "device", "pair", ..] => "device-pair",
        ["api", "node", "pair"] => "node-pair",
        ["api", "v1", ..] => "v1",
        ["api", "app-icon", ..] => "app-icon",
        ["api", "profile-picture"] => "profile-picture",
        ["api", "shot-run", ..] => "shot-run",
        ["api", "deploy-shot", ..] => "deploy-shot",
        ["api", "grafana-embed", ..] => "grafana-embed",
        ["api", "controller", ..] => "controller",
        ["settings", "github", "callback"] => "github-callback",
        ["mcp"] => "mcp",
        ["mcp", "league"] => "mcp-league",
        ["mcp", "aoe"] => "mcp-aoe",
        ["access", ..] => "access",
        ["operations", ..] => "operations",
        ["api" | "mcp" | "_serverFn", ..] => "other",
        _ => "page",
    }
}

fn hour(t: u64) -> u64 {
    t - t % 3600
}

impl Ledger {
    /// The ledger a process counts into: the previous one carried on, a new
    /// window opened, and the gap the previous run left, if it left one.
    pub fn open(previous: Result<Option<Ledger>, String>, end: &str, boot: &str, now: u64) -> Self {
        let mut ledger = match previous {
            Ok(Some(l)) if l.format == FORMAT && l.end == end => l,
            Ok(Some(_)) => {
                let mut l = Ledger::fresh(end, now);
                l.gap(0, now, "ledger of another format or end");
                l
            }
            Ok(None) => Ledger::fresh(end, now),
            Err(error) => {
                let mut l = Ledger::fresh(end, now);
                l.gap(0, now, &format!("previous ledger unreadable: {error}"));
                l
            }
        };
        if let Some(w) = ledger.windows.last().cloned() {
            if !w.clean {
                let to = (w.last + HEARTBEAT).min(now).max(w.last);
                ledger.gap(
                    w.last,
                    to,
                    "stopped without a clean stop: counts after the last write may be lost",
                );
            }
        }
        ledger.windows.push(Window {
            boot: boot.to_owned(),
            start: now,
            last: now,
            clean: false,
        });
        ledger.prune(now);
        ledger
    }

    fn fresh(end: &str, now: u64) -> Self {
        Ledger {
            format: FORMAT,
            end: end.to_owned(),
            since: now,
            ..Default::default()
        }
    }

    /// One call; returns its running total.
    pub fn count(&mut self, kind: &str, class: &str, now: u64) -> u64 {
        let mut key = format!("{kind} {}", clean(class));
        if !self.totals.contains_key(&key) && self.totals.len() >= MAX_KEYS {
            key = format!("{kind} other");
        }
        *self
            .hours
            .entry(hour(now))
            .or_default()
            .entry(key.clone())
            .or_default() += 1;
        let total = self.totals.entry(key).or_default();
        *total += 1;
        *total
    }

    /// A gap, merged into the newest one of the same reason when it
    /// continues it.
    pub fn gap(&mut self, from: u64, to: u64, why: &str) {
        if let Some(g) = self.gaps.last_mut() {
            if g.why == why && from <= g.to + 2 * HEARTBEAT {
                g.to = g.to.max(to);
                return;
            }
        }
        self.gaps.push(Gap {
            from,
            to,
            why: why.to_owned(),
        });
    }

    /// The heartbeat: the window reaches `now`.
    pub fn beat(&mut self, now: u64) {
        if let Some(w) = self.windows.last_mut() {
            w.last = w.last.max(now);
        }
        self.prune(now);
    }

    /// A graceful stop.
    pub fn stop(&mut self, now: u64) {
        self.beat(now);
        if let Some(w) = self.windows.last_mut() {
            w.clean = true;
        }
    }

    fn prune(&mut self, now: u64) {
        let oldest = hour(now).saturating_sub(KEEP_HOURS * 3600);
        self.hours.retain(|h, _| *h >= oldest);
        if self.windows.len() > KEEP_ENTRIES {
            let n = self.windows.len() - KEEP_ENTRIES;
            self.windows.drain(..n);
        }
        if self.gaps.len() > KEEP_ENTRIES {
            let n = self.gaps.len() - KEEP_ENTRIES;
            self.gaps.drain(..n);
        }
    }

    /// The newest heartbeat.
    pub fn heartbeat(&self) -> Option<u64> {
        self.windows.last().map(|w| w.last)
    }

    /// Calls of the given kinds in the hours overlapping `[from, now]`.
    pub fn sum_since(&self, kinds: &[&str], from: u64) -> u64 {
        self.hours
            .range(hour(from)..)
            .flat_map(|(_, m)| m.iter())
            .filter(|(k, _)| kinds.iter().any(|kind| k.split(' ').next() == Some(kind)))
            .map(|(_, n)| n)
            .sum()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// The ledger at `path`: None when there is none yet.
pub fn read(path: &Path) -> Result<Option<Ledger>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Written whole beside it, then renamed into place.
fn write(path: &Path, ledger: &Ledger) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(ledger).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

struct Live {
    ledger: Ledger,
    path: PathBuf,
    dirty: bool,
    /// The minute each key last logged in, so a busy key logs once a minute.
    logged: BTreeMap<String, u64>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
/// Node's ledger and its socket, for the metrics and the gap check.
static NODE: Mutex<Option<(PathBuf, Option<PathBuf>)>> = Mutex::new(None);

/// One call through the agent, of `kind` (the constants above) and `class`.
/// Nothing is counted on a controller started without a ledger directory:
/// its missing heartbeat is the gap a reader sees.
pub fn record(kind: &str, class: &str) {
    let t = now();
    let Ok(mut live) = LIVE.lock() else {
        return;
    };
    let Some(live) = live.as_mut() else {
        return;
    };
    let total = live.ledger.count(kind, class, t);
    live.dirty = true;
    if kind == OWN {
        return;
    }
    let key = format!("{kind} {}", clean(class));
    let minute = t / 60;
    if live.logged.get(&key) != Some(&minute) {
        if live.logged.len() > MAX_KEYS {
            live.logged.clear();
        }
        live.logged.insert(key, minute);
        if kind == API {
            tracing::info!(
                kind,
                class = clean(class),
                total,
                "legacy calls: Node called the controller"
            );
        } else {
            tracing::info!(
                kind,
                class = clean(class),
                total,
                "legacy calls: passed to Node"
            );
        }
    }
}

/// The counter's thread; dropping it writes a clean stop.
pub struct Guard {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Ok(mut live) = LIVE.lock() {
            if let Some(live) = live.as_mut() {
                live.ledger.stop(now());
                if let Err(error) = write(&live.path, &live.ledger) {
                    tracing::warn!(%error, "legacy calls: the clean stop was not written");
                } else {
                    tracing::info!("legacy calls: stopped cleanly");
                }
            }
        }
    }
}

/// Start counting into `DAEDALUS_LEGACY_CALLS`/agent.json; None (and one
/// warning) without that directory.
pub fn start() -> Option<Guard> {
    let Some(dir) = std::env::var_os("DAEDALUS_LEGACY_CALLS").map(PathBuf::from) else {
        tracing::warn!("legacy calls: not counted (no DAEDALUS_LEGACY_CALLS)");
        return None;
    };
    let path = dir.join("agent.json");
    let t = now();
    let ledger = Ledger::open(read(&path), "agent", &boot_id(), t);
    for g in ledger.gaps.iter().filter(|g| g.to + HEARTBEAT >= t) {
        tracing::warn!(from = g.from, to = g.to, why = %g.why, "legacy calls: observation gap");
    }
    if let Err(error) = write(&path, &ledger) {
        tracing::error!(%error, path = %path.display(), "legacy calls: ledger unwritable");
        return None;
    }
    tracing::info!(since = ledger.since, path = %path.display(), "legacy calls: counting");
    if let Ok(mut live) = LIVE.lock() {
        *live = Some(Live {
            ledger,
            path,
            dirty: false,
            logged: BTreeMap::new(),
        });
    }
    let socket = std::env::var_os("DAEDALUS_WEB_LEGACY").map(PathBuf::from);
    if let Ok(mut node) = NODE.lock() {
        *node = Some((dir.join("node.json"), socket));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("legacy-calls".into())
        .spawn(move || run(&stopping))
        .ok();
    Some(Guard { stop, thread })
}

fn run(stop: &AtomicBool) {
    let mut beat = 0u64;
    let mut watched = 0u64;
    let mut summed = now() / 3600;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        let t = now();
        let node_stale = if t >= watched + 60 {
            watched = t;
            node_unobserved(t)
        } else {
            None
        };
        if let Ok(mut live) = LIVE.lock() {
            if let Some(live) = live.as_mut() {
                if let Some(why) = node_stale {
                    live.ledger.gap(t.saturating_sub(60), t, why);
                    live.dirty = true;
                }
                if t >= beat + HEARTBEAT {
                    beat = t;
                    live.ledger.beat(t);
                    live.dirty = true;
                }
                if live.dirty {
                    match write(&live.path, &live.ledger) {
                        Ok(()) => live.dirty = false,
                        Err(error) => tracing::warn!(%error, "legacy calls: ledger not written"),
                    }
                }
                if t / 3600 != summed {
                    summed = t / 3600;
                    summary(&live.ledger, t);
                }
            }
        }
    }
}

/// The hourly line: what passed in the last hour and day, at both ends.
fn summary(agent: &Ledger, t: u64) {
    let node = node_ledger();
    let node_received = node.as_ref().map(|n| n.sum_since(&["recv"], t - 86_400));
    let node_observed = node
        .as_ref()
        .and_then(Ledger::heartbeat)
        .is_some_and(|h| t.saturating_sub(h) <= STALE);
    tracing::info!(
        passed_last_hour = agent.sum_since(&PASSED, t - 3600),
        passed_last_day = agent.sum_since(&PASSED, t - 86_400),
        api_last_day = agent.sum_since(&[API], t - 86_400),
        node_received_last_day = node_received.unwrap_or(0),
        node_observed,
        gaps_last_day = agent.gaps.iter().filter(|g| g.to + 86_400 >= t).count(),
        "legacy calls"
    );
}

fn node_ledger() -> Option<Ledger> {
    let path = NODE.lock().ok()?.as_ref()?.0.clone();
    read(&path).ok().flatten()
}

/// A Node that accepts on its socket while its own ledger is stale or
/// missing runs without its counter: the reason, recorded as a gap.
fn node_unobserved(t: u64) -> Option<&'static str> {
    let (path, socket) = NODE.lock().ok()?.clone()?;
    let socket = socket?;
    let fresh = read(&path)
        .ok()
        .flatten()
        .and_then(|l| l.heartbeat())
        .is_some_and(|h| t.saturating_sub(h) <= STALE);
    if fresh {
        return None;
    }
    // A connect sends no request, so Node counts nothing.
    std::os::unix::net::UnixStream::connect(&socket)
        .is_ok()
        .then_some("Node answers on its socket without a current ledger")
}

/// Both ends as Prometheus text, for the controller's metrics page.
pub fn text() -> String {
    let t = now();
    let agent = LIVE
        .lock()
        .ok()
        .and_then(|l| l.as_ref().map(|l| l.ledger.clone()));
    let node = node_ledger();
    render(
        agent.as_ref(),
        node.as_ref(),
        NODE.lock().ok().is_some_and(|n| n.is_some()),
        t,
    )
}

fn render(agent: Option<&Ledger>, node: Option<&Ledger>, expect_node: bool, t: u64) -> String {
    let mut out = String::new();
    let ends: Vec<(&str, &Ledger)> = [("agent", agent), ("node", node)]
        .into_iter()
        .filter_map(|(e, l)| l.map(|l| (e, l)))
        .collect();
    for (end, l) in &ends {
        for (key, n) in &l.totals {
            let (kind, class) = key.split_once(' ').unwrap_or((key, "other"));
            let (kind, class) = (clean(kind), clean(class));
            out.push_str(&format!(
                "daedalus_legacy_calls_total{{end=\"{end}\",kind=\"{kind}\",class=\"{class}\"}} {n}\n"
            ));
        }
    }
    for (end, l) in &ends {
        let age = l.heartbeat().map_or(u64::MAX, |h| t.saturating_sub(h));
        out.push_str(&format!(
            "daedalus_legacy_calls_observed{{end=\"{end}\"}} {}\n",
            u8::from(age <= STALE)
        ));
        if age != u64::MAX {
            out.push_str(&format!(
                "daedalus_legacy_calls_heartbeat_age_seconds{{end=\"{end}\"}} {age}\n"
            ));
        }
        out.push_str(&format!(
            "daedalus_legacy_calls_since_seconds{{end=\"{end}\"}} {}\n",
            l.since
        ));
        out.push_str(&format!(
            "daedalus_legacy_calls_gaps{{end=\"{end}\"}} {}\n",
            l.gaps.len()
        ));
    }
    if node.is_none() && expect_node {
        out.push_str("daedalus_legacy_calls_observed{end=\"node\"} 0\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_start_opens_a_window_and_no_gap() {
        let l = Ledger::open(Ok(None), "agent", "b1", 1000);
        assert_eq!(l.since, 1000);
        assert_eq!(l.windows.len(), 1);
        assert!(l.gaps.is_empty());
    }

    #[test]
    fn counts_survive_a_clean_restart_without_a_gap() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 1000);
        l.count(FORWARD, "bootstrap", 1001);
        l.count(FORWARD, "bootstrap", 1002);
        l.stop(1100);
        let bytes = serde_json::to_vec(&l).unwrap();
        let back: Ledger = serde_json::from_slice(&bytes).unwrap();
        let l = Ledger::open(Ok(Some(back)), "agent", "b2", 5000);
        assert_eq!(l.totals["forward bootstrap"], 2);
        assert_eq!(l.since, 1000);
        assert_eq!(l.windows.len(), 2);
        assert!(l.gaps.is_empty());
    }

    #[test]
    fn a_crash_leaves_a_gap_after_the_last_beat() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 1000);
        l.beat(1060);
        let l = Ledger::open(Ok(Some(l)), "agent", "b1", 9000);
        assert_eq!(l.gaps.len(), 1);
        assert_eq!((l.gaps[0].from, l.gaps[0].to), (1060, 1060 + HEARTBEAT));
    }

    #[test]
    fn an_unreadable_ledger_is_a_gap_from_the_beginning() {
        let l = Ledger::open(Err("bad json".into()), "agent", "b1", 1000);
        assert_eq!(l.since, 1000);
        assert_eq!(l.gaps[0].from, 0);
        assert!(l.gaps[0].why.contains("unreadable"));
    }

    #[test]
    fn another_end_is_not_carried() {
        let mut node = Ledger::open(Ok(None), "node", "b1", 10);
        node.count("recv", "x", 11);
        let l = Ledger::open(Ok(Some(node)), "agent", "b1", 20);
        assert!(l.totals.is_empty());
        assert_eq!(l.gaps.len(), 1);
    }

    #[test]
    fn a_continuing_gap_is_merged() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 0);
        l.gap(100, 160, "x");
        l.gap(160, 220, "x");
        l.gap(1000, 1060, "x");
        assert_eq!(l.gaps.len(), 2);
        assert_eq!((l.gaps[0].from, l.gaps[0].to), (100, 220));
    }

    #[test]
    fn the_day_sums_only_the_passing_kinds() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 0);
        let day = 200_000;
        l.count(FORWARD, "auth", day - 90_000);
        l.count(AUTHORIZE, "operation:apps.list", day - 100);
        l.count(OWN, "healthz", day - 100);
        l.count(API, "nodes.list", day - 100);
        assert_eq!(l.sum_since(&PASSED, day - 86_400), 1);
        assert_eq!(l.sum_since(&[API], day - 86_400), 1);
    }

    #[test]
    fn old_hours_are_pruned_and_totals_kept() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 0);
        l.count(FORWARD, "auth", 10);
        l.beat(KEEP_HOURS * 3600 + 7200);
        assert!(l.hours.is_empty());
        assert_eq!(l.totals["forward auth"], 1);
    }

    #[test]
    fn classes_are_bounded_labels() {
        let mut l = Ledger::open(Ok(None), "agent", "b1", 0);
        l.count(FORWARD, "Evil\"}label", 1);
        assert!(l.totals.contains_key("forward other"));
        for i in 0..(MAX_KEYS + 10) {
            l.count(FORWARD, &format!("c{i}"), 1);
        }
        assert!(l.totals.len() <= MAX_KEYS + 1);
    }

    #[test]
    fn the_audit_routes_have_names() {
        assert_eq!(classify("/api/healthz"), "healthz");
        assert_eq!(classify("/api/auth/callback/pocket-id"), "auth");
        assert_eq!(classify("/api/github/webhook"), "github-webhook");
        assert_eq!(classify("/api/agent/enroll"), "agent-enroll");
        assert_eq!(classify("/api/node/pair"), "node-pair");
        assert_eq!(classify("/api/v1/status"), "v1");
        assert_eq!(classify("/api/app-icon/iris"), "app-icon");
        assert_eq!(classify("/api/profile-picture"), "profile-picture");
        assert_eq!(classify("/api/shot-run/r/a.png"), "shot-run");
        assert_eq!(classify("/api/deploy-shot/iris"), "deploy-shot");
        assert_eq!(classify("/api/grafana-embed"), "grafana-embed");
        assert_eq!(classify("/settings/github/callback"), "github-callback");
        assert_eq!(classify("/mcp"), "mcp");
        assert_eq!(classify("/mcp/league"), "mcp-league");
        assert_eq!(classify("/mcp/aoe"), "mcp-aoe");
        assert_eq!(classify("/apps"), "page");
        assert_eq!(classify("/api/unknown"), "other");
    }

    #[test]
    fn the_metrics_show_both_ends_and_a_missing_node() {
        let mut a = Ledger::open(Ok(None), "agent", "b1", 100);
        a.count(FORWARD, "bootstrap", 100);
        let text = render(Some(&a), None, true, 150);
        assert!(text.contains(
            "daedalus_legacy_calls_total{end=\"agent\",kind=\"forward\",class=\"bootstrap\"} 1"
        ));
        assert!(text.contains("daedalus_legacy_calls_observed{end=\"agent\"} 1"));
        assert!(text.contains("daedalus_legacy_calls_observed{end=\"node\"} 0"));
        let text = render(Some(&a), None, true, 100 + STALE + 1);
        assert!(text.contains("daedalus_legacy_calls_observed{end=\"agent\"} 0"));
    }

    #[test]
    fn the_ledger_is_written_and_read_back() {
        let dir = std::env::temp_dir().join(format!("legacy-calls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.json");
        assert_eq!(read(&path), Ok(None));
        let mut l = Ledger::open(Ok(None), "agent", "b1", 100);
        l.count(API, "nodes.list", 101);
        write(&path, &l).unwrap();
        assert_eq!(read(&path).unwrap().unwrap(), l);
        std::fs::write(&path, b"{").unwrap();
        assert!(read(&path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
