//! The registry: what the controller knows about every machine (the
//! module doc of `link::controller` says how it is kept).

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;

use super::grants::{Binding, Guard};
use crate::api::wire::{
    ActionOutcome, ApiEvent, Capability, ClaudeSessionSent, CommandOk, DesiredState, NodeClaude,
    NodeClaudeRoster, NodeDetail, NodeIntegration, NodeLeft, NodePolicyRequest, NodeProviders,
    NodeRunners, NodeSummary, ProviderInstallSent, ProviderModelSent, ProviderPowerSent,
    RunnerSent, SetDesiredOk,
};
use crate::claude::{Report, Roster, SessionAction};
use crate::core::state::now_rfc3339;
use crate::core::status::StatusDocument;
use crate::identity::{fingerprint, node_id_of};
use crate::ipc::rpc::{ApiError, ErrorCode, Events};
use crate::link::asked::Asked;
use crate::link::wire::PolicyRequest;
use crate::link::wire::{
    self, name, ClaudeSessionParams, Command, CommandParams, ControllerId, Hello, NodeState,
    StateEvent, Welcome, PROTO,
};
use crate::link::wire::{NodeKind, Policy, SessionHost};
use crate::link::{
    DEAD_AFTER, HEARTBEAT, MAX_CONNECTIONS, MAX_PENDING, MAX_PREAUTH, PENDING_PER_IP, PENDING_TTL,
    POLICY_REQUESTS_PER_MINUTE, PREAUTH_BUDGET, PREAUTH_PER_IP, UNKNOWN_ADDRESSES,
    UNKNOWN_PER_MINUTE,
};
use crate::node::providers::{ProviderKind, ProviderReport};
use crate::telemetry::Telemetry;
use crate::util::LockExt;
use daedalus_core::jobs::{Job, JobHome};
use daedalus_store::ownership::enrollment::grants::belonging::Belongs;

/// How long `command` waits for the machine's acknowledgement.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);
/// Keys neither decided nor connected that are still remembered.
pub const MAX_FORGOTTEN: usize = 256;

/// How long a computer an owner let in by a code may take to its first line,
/// when its own last word was lost: as long as a code lives.
const EXPECTED: Duration = daedalus_core::meeting::LIFE;

/// A computer an owner said yes to, in a meeting (controller/meeting.rs),
/// before it was heard on a line.
struct Expected {
    /// What it said of itself there.
    hello: Hello,
    session: [u8; 32],
    since: Instant,
}

/// How long an address an owner said no to brings no unknown key.
const TURNED_AWAY: Duration = Duration::from_secs(600);

/// The limits a registry and its connections keep; `Default` is the
/// module's constants, the tests shrink them.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_connections: usize,
    pub max_preauth: usize,
    pub preauth_per_ip: usize,
    pub preauth_budget: Duration,
    pub max_pending: usize,
    pub pending_per_ip: usize,
    pub pending_ttl: Duration,
    pub unknown_per_minute: usize,
    pub heartbeat: Duration,
    pub dead_after: Duration,
    pub ack_timeout: Duration,
    pub policy_requests_per_minute: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: MAX_CONNECTIONS,
            max_preauth: MAX_PREAUTH,
            preauth_per_ip: PREAUTH_PER_IP,
            preauth_budget: PREAUTH_BUDGET,
            max_pending: MAX_PENDING,
            pending_per_ip: PENDING_PER_IP,
            pending_ttl: PENDING_TTL,
            unknown_per_minute: UNKNOWN_PER_MINUTE,
            heartbeat: HEARTBEAT,
            dead_after: DEAD_AFTER,
            ack_timeout: ACK_TIMEOUT,
            policy_requests_per_minute: POLICY_REQUESTS_PER_MINUTE,
        }
    }
}

/// The address a limit counts: an IPv4 address as it is (an IPv4-mapped
/// IPv6 one as its IPv4), an IPv6 address by its /64 — one host has a whole
/// /64 to pick from.
pub fn ip_bucket(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
    }
}

/// What a connection's thread is asked to do.
pub(super) enum Out {
    Line(String),
    Close,
}

/// One open connection, as the registry reaches it.
struct Conn {
    grant: Binding,
    id: u64,
    tx: Sender<Out>,
    since: String,
    opened: Instant,
    /// The address it came from, as the limits count it (`ip_bucket`).
    bucket: IpAddr,
    /// Requests sent and not yet answered, by request id.
    acks: HashMap<u64, SyncSender<Result<Value, ApiError>>>,
    /// The six digits this waiting connection's machine shows.
    code: Option<String>,
    /// The list of who belongs this computer has by now; None until it asked.
    who: Option<[u8; 32]>,
}

/// A machine, as observed.
struct Entry {
    public_key: [u8; 32],
    /// From its last `hello`, kept when the rest of an unknown key's hello
    /// is dropped.
    hostname: Option<String>,
    hello: Option<Hello>,
    status: Option<(StatusDocument, String)>,
    telemetry: Option<(Telemetry, String)>,
    claude: Option<(Option<Report>, String)>,
    roster: Option<(Option<Roster>, String)>,
    providers: Option<(Vec<ProviderReport>, String)>,
    runners: Option<(crate::node::runners::RunnersReport, String)>,
    /// What it may still send of the integrations, and why the last of their
    /// messages was dropped, said once.
    rate: crate::integrations::accept::Rate,
    dropped: Option<String>,
    conn: Option<Conn>,
    last_seen: Option<String>,
    last_seen_at: Option<Instant>,
}

impl Entry {
    fn new(public_key: [u8; 32]) -> Self {
        Self {
            public_key,
            hostname: None,
            hello: None,
            status: None,
            telemetry: None,
            claude: None,
            roster: None,
            providers: None,
            runners: None,
            rate: Default::default(),
            dropped: None,
            conn: None,
            last_seen: None,
            last_seen_at: None,
        }
    }

    fn touch(&mut self) {
        self.last_seen = Some(now_rfc3339());
        self.last_seen_at = Some(Instant::now());
    }

    fn send(&self, line: String) {
        if let Some(c) = &self.conn {
            let _ = c.tx.send(Out::Line(line));
        }
    }

    fn close(&self) {
        if let Some(c) = &self.conn {
            let _ = c.tx.send(Out::Close);
        }
    }

    /// What the machine no longer allows (core/allow.rs) is not shown from
    /// what it said before. An older agent still sends what it refuses, and
    /// is shown as it was.
    fn hold_to(&mut self, allow: &crate::core::allow::View) {
        use crate::core::allow::Entry as E;
        if !allow.complete {
            return;
        }
        if !allow.permits(E::State) {
            self.telemetry = None;
        }
        if !allow.permits(E::ClaudeSessions) {
            self.roster = None;
            if !allow.permits(E::RemoteControl) {
                self.claude = None;
            }
        }
        if !allow.permits(E::Providers) {
            self.providers = None;
        }
        if !allow.permits(E::Runners) {
            self.runners = None;
        }
    }

    /// An unknown key that left: its id (the map's key), fingerprint (from
    /// `public_key`), hostname and last-seen stay; nothing else.
    fn forget_details(&mut self) {
        self.hello = None;
        self.status = None;
        self.telemetry = None;
        self.claude = None;
        self.roster = None;
        self.providers = None;
        self.runners = None;
    }
}

/// A machine, as the app decided.
#[derive(Clone, Debug, PartialEq)]
struct Desired {
    public_key: [u8; 32],
    state: DesiredState,
    policy: Policy,
    /// What the app says the key is; a light one is held to `light_entry`.
    kind: NodeKind,
    /// What the pages call the machine; `/nodes/metrics` labels it `machine`.
    name: Option<String>,
    /// The app offers its lemonade to the gateway; `/nodes/metrics` labels
    /// that `provider_up` `offered="1"`.
    offer_lemonade: bool,
    /// Its link going down should alert: `/nodes/metrics`'
    /// `daedalus_agent_link_alert`, which Machine Link Down reads.
    alert_link: bool,
}

/// One entry of the app's set, checked (controller/api/mod.rs parses and validates).
#[derive(Clone, Debug, PartialEq)]
pub struct DesiredEntry {
    pub id: String,
    pub public_key: [u8; 32],
    pub state: DesiredState,
    pub policy: Policy,
    /// What kind of node the app says this key is (api/wire.rs
    /// `DesiredNode::kind`).
    pub kind: NodeKind,
    pub name: Option<String>,
    /// The app offers its lemonade to the gateway (`/nodes/metrics`); the
    /// machine is not told.
    pub offer_lemonade: bool,
    /// Its link going down should alert (`/nodes/metrics`); the machine is
    /// not told.
    pub alert_link: bool,
}

#[derive(Default)]
pub(super) struct Reg {
    nodes: HashMap<String, Entry>,
    desired: HashMap<String, Desired>,
    queued: HashMap<String, Vec<(Binding, Command)>>,
    /// Where the session host is and its key, from its status file
    /// (session_host.rs): handed to every machine whose policy turns santree
    /// on (`effective`).
    session_host: Option<SessionHost>,
    /// The home's list of tools (controller/tools.rs): each machine is sent its
    /// own lines. None: the home says nothing of them.
    tools: Option<daedalus_tools::list::List>,
    /// Models are asked over the lines alone: no computer opens its model server
    /// to its network (`ProviderPolicy::only_here`).
    models_by_line: bool,
    /// Unknown keys presented per address, within the last minute.
    pub(super) unknown_by_ip: HashMap<IpAddr, VecDeque<Instant>>,
    /// Addresses an owner said no to (`turn_away`), and when.
    turned_away: HashMap<IpAddr, Instant>,
    /// By key: computers met by a code and not yet let in (`expect`).
    expected: HashMap<[u8; 32], Expected>,
    /// By key: phones met by a code, on their way in (`phone_joins`).
    joining: HashMap<[u8; 32], Instant>,
    /// Settings requests per approved machine, within the last minute.
    policy_requests: HashMap<String, VecDeque<Instant>>,
    /// When each approved machine last asked for a tunnel.
    tunnels: HashMap<String, Instant>,
}

impl Reg {
    fn take_queued(&mut self, id: &str, grant: Binding) -> Vec<Command> {
        self.queued
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(b, c)| (b == grant).then_some(c))
            .collect()
    }

    /// The policy machine `id` is sent: the app's, with the session host filled
    /// in while santree is on (and never otherwise), and its lines of the list
    /// of tools.
    fn effective(&self, id: &str, d: &Desired) -> Policy {
        let mut p = d.policy.clone();
        p.session_host = if p.santree {
            self.session_host.clone()
        } else {
            None
        };
        p.tools = (self.tools.as_ref()).map(|l| crate::controller::tools::lines(l, id));
        if self.models_by_line {
            let its = p.providers.lemonade.get_or_insert_with(Default::default);
            its.only_here = true;
        }
        p
    }

    /// Whether `id` is a light node (link/wire.rs `NodeKind`): the app's set
    /// says so, or its own hello does (`light_hello`). It gets no policy and no command,
    /// nothing it pushes but its telemetry is kept, and its link going
    /// down never alerts.
    fn light(&self, id: &str) -> bool {
        self.decided(id).is_some_and(|d| d.kind == NodeKind::Light)
            || self
                .nodes
                .get(id)
                .and_then(|e| e.hello.as_ref())
                .is_some_and(light_hello)
    }

    /// The app's decision for `id` — if it was made for the key this entry
    /// holds (or there is no entry): a decision is for a key, not an id.
    fn decided(&self, id: &str) -> Option<&Desired> {
        let d = self.desired.get(id)?;
        match self.nodes.get(id) {
            Some(e) if e.public_key != d.public_key => None,
            _ => Some(d),
        }
    }

    fn state_of(&self, id: &str) -> NodeState {
        // Signed light links have no machine assignment. Their approval
        // lasts only for the connection authenticated by the device grant.
        if self
            .nodes
            .get(id)
            .and_then(|e| e.conn.as_ref())
            .is_some_and(|c| c.grant.device())
        {
            return NodeState::Approved;
        }
        // A waiting connection has no right, whatever the set says of its
        // key: approved, the machine comes back under its grant.
        let waits = self
            .nodes
            .get(id)
            .and_then(|e| e.conn.as_ref())
            .is_some_and(|c| c.grant.waits());
        match self.decided(id).map(|d| d.state) {
            Some(DesiredState::Approved) if waits => NodeState::Pending,
            Some(DesiredState::Approved) => NodeState::Approved,
            Some(DesiredState::Revoked) => NodeState::Revoked,
            None if self.nodes.get(id).is_some_and(|e| e.conn.is_some()) => NodeState::Pending,
            None => NodeState::Unknown,
        }
    }

    fn close_waiting(&self, id: &str) {
        if let Some(e) = self.nodes.get(id) {
            if e.conn.as_ref().is_some_and(|c| c.grant.waits()) {
                e.close();
            }
        }
    }

    /// Pending connections, oldest first: (id, opened, address).
    fn pending(&self) -> Vec<(String, Instant, IpAddr)> {
        let mut v: Vec<(String, Instant, IpAddr)> = self
            .nodes
            .iter()
            .filter(|(id, _)| self.state_of(id) == NodeState::Pending)
            .filter_map(|(id, e)| e.conn.as_ref().map(|c| (id.clone(), c.opened, c.bucket)))
            .collect();
        v.sort_by_key(|(_, at, _)| *at);
        v
    }

    fn connected(&self) -> usize {
        self.nodes.values().filter(|e| e.conn.is_some()).count()
    }

    fn summary(&self, id: &str) -> NodeSummary {
        let e = self.nodes.get(id);
        let key = e
            .map(|e| e.public_key)
            .or_else(|| self.desired.get(id).map(|d| d.public_key))
            .unwrap_or([0; 32]);
        let h = e.and_then(|e| e.hello.as_ref());
        let machine = e
            .and_then(|e| e.telemetry.as_ref())
            .map(|(t, _)| &t.machine);
        NodeSummary {
            id: id.to_string(),
            public_key: hex::encode(key),
            fingerprint: fingerprint(&key),
            state: self.state_of(id),
            kind: if self.light(id) {
                NodeKind::Light
            } else {
                NodeKind::Agent
            },
            connected: e.is_some_and(|e| e.conn.is_some()),
            since: e.and_then(|e| e.conn.as_ref()).map(|c| c.since.clone()),
            pairing_code: e.and_then(|e| e.conn.as_ref()).and_then(|c| c.code.clone()),
            last_seen: e.and_then(|e| e.last_seen.clone()),
            hostname: e.and_then(|e| e.hostname.clone()),
            os: h.map(|h| h.os.clone()),
            arch: h.map(|h| h.arch.clone()),
            agent_version: h.map(|h| h.agent_version.clone()),
            lan_ip: h.and_then(|h| h.lan_ip.clone()),
            mac: h.and_then(|h| h.mac.clone()),
            claude: e
                .and_then(|e| e.claude.as_ref())
                .and_then(|(r, _)| r.as_ref())
                .map(Report::summary),
            form: machine.and_then(|m| m.form.clone()),
            model: machine
                .and_then(|m| m.board_product.clone().or_else(|| m.model.clone()))
                .or_else(|| h.and_then(|h| h.facts.model.clone())),
            status: e.and_then(|e| e.status.as_ref()).map(|(s, _)| s.clone()),
            status_at: e.and_then(|e| e.status.as_ref()).map(|(_, at)| at.clone()),
        }
    }

    /// Forget the oldest keys that are neither decided nor connected, past
    /// `MAX_FORGOTTEN`.
    fn prune(&mut self) {
        let mut idle: Vec<(String, Option<Instant>)> = self
            .nodes
            .iter()
            .filter(|(id, e)| e.conn.is_none() && !self.desired.contains_key(*id))
            .map(|(id, e)| (id.clone(), e.last_seen_at))
            .collect();
        if idle.len() <= MAX_FORGOTTEN {
            return;
        }
        idle.sort_by_key(|(_, at)| *at);
        for (id, _) in idle.iter().take(idle.len() - MAX_FORGOTTEN) {
            self.nodes.remove(id);
        }
    }
}

/// What `admit` decided about a new connection.
pub(super) enum Admission {
    Welcome {
        id: String,
        conn_id: u64,
        rx: Receiver<Out>,
        welcome: Box<Welcome>,
        queued: Vec<Command>,
    },
    Refuse(ApiError),
}

/// Holds one pre-auth slot (in all and for its address) until dropped; the
/// listener takes it before it spawns the connection's thread, which owns it.
pub(super) struct PreauthSlot {
    registry: Arc<Registry>,
    bucket: IpAddr,
}

impl Drop for PreauthSlot {
    fn drop(&mut self) {
        self.registry.preauth_open.fetch_sub(1, Ordering::AcqRel);
        let mut per = self.registry.preauth.lock_ok();
        if let Some(n) = per.get_mut(&self.bucket) {
            *n -= 1;
            if *n == 0 {
                per.remove(&self.bucket);
            }
        }
    }
}

pub(super) fn busy(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Busy, msg)
}

/// Whether a hello is a light node's: it says so (`kind`), or its OS does —
/// "ios" and "ipados" run no agent.
fn light_hello(h: &Hello) -> bool {
    h.kind == Some(NodeKind::Light) || matches!(h.os.as_str(), "ios" | "ipados")
}

/// What a verb for a light node answers: it takes none.
/// A machine's error answer, for the app: `unavailable` with its words —
/// unless the machine's own `allow` refused it (core/allow.rs), whose
/// `refused` code is kept so the app can say "refused by the machine".
fn refused_by(id: &str, e: ApiError) -> ApiError {
    let code = match e.code {
        ErrorCode::Refused => ErrorCode::Refused,
        _ => ErrorCode::Unavailable,
    };
    ApiError::new(code, format!("machine {id} refused it: {}", e.msg))
}

fn light_takes_none(id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Unsupported,
        format!("machine {id} is a light node: it reports its telemetry and takes no commands"),
    )
}

impl DesiredEntry {
    /// A light node's entry as the registry keeps it: a policy that asks
    /// for nothing and grants nothing, no lemonade offered, no link alert.
    fn hold_light(&mut self) {
        self.policy = Policy {
            awake_hold: false,
            claude_remote_control: false,
            ..Policy::default()
        };
        self.offer_lemonade = false;
        self.alert_link = false;
    }
}

/// What the controller knows about the machines (module doc).
pub struct Registry {
    pub(super) grants: Guard,
    me: ControllerId,
    pub(super) limits: Limits,
    inner: Mutex<Reg>,
    events: Arc<Events>,
    next_conn: AtomicU64,
    pub(super) next_request: AtomicU64,
    /// Pre-auth connections, in all and per address.
    preauth_open: AtomicUsize,
    preauth: Mutex<HashMap<IpAddr, usize>>,
    /// The session host's allow-list, where this box has one
    /// (session_host.rs).
    allow: Option<crate::controller::session_host::AllowList>,
    /// The jobs this computer does, told to each one that joined (`jobs_at`).
    holds: Vec<Job>,
    /// The codes computers join by, where the home has them.
    meetings: Option<Arc<crate::controller::meeting::Meetings>>,
    /// The list of who belongs (controller/who.rs).
    who: Option<Arc<crate::controller::who::Home>>,
    placed: Option<Arc<crate::controller::placed::Places>>,
    /// The home's direct lines, once opened (controller/line.rs).
    line: std::sync::OnceLock<std::sync::Weak<crate::controller::line::HomeLine>>,
    /// One `set_desired` at a time: the allow-list is written and the set
    /// applied in the order the sets came, so the file never ends on an
    /// older set than the registry.
    apply: Mutex<Vec<(Binding, DesiredEntry)>>,
}

impl Registry {
    pub fn new(events: Arc<Events>, limits: Limits) -> Self {
        Self {
            // The fingerprint is the key each connection was served
            // (accept.rs), set as its welcome is sent.
            grants: Guard::default(),
            me: ControllerId {
                version: crate::VERSION.into(),
                hostname: crate::core::facts::hostname(),
                fingerprint: String::new(),
            },
            limits,
            inner: Mutex::new(Reg::default()),
            events,
            next_conn: AtomicU64::new(1),
            next_request: AtomicU64::new(1),
            preauth_open: AtomicUsize::new(0),
            preauth: Mutex::new(HashMap::new()),
            allow: None,
            holds: vec![],
            meetings: None,
            who: None,
            placed: None,
            line: std::sync::OnceLock::new(),
            apply: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn with_enrollment_guard(
        mut self,
        identity: crate::identity::Identity,
    ) -> Result<Self> {
        self.grants = Guard::new(identity)?;
        Ok(self)
    }

    /// The jobs config.toml says this computer does.
    pub fn with_jobs(mut self, holds: Vec<Job>) -> Self {
        self.holds = holds;
        self
    }

    /// Without it no computer has a direct line.
    pub fn with_who(mut self, who: Arc<crate::controller::who::Home>) -> Self {
        self.who = Some(who);
        self
    }
    /// The person a computer of this home belongs to.
    pub fn owner_of(&self, key: &[u8; 32]) -> Option<i64> {
        let all = self.belonging().ok()?;
        all.into_iter().find(|b| b.key == *key)?.owner
    }
    pub fn with_placed(mut self, placed: Arc<crate::controller::placed::Places>) -> Self {
        self.placed = Some(placed);
        self
    }
    /// Which app is on which computer.
    pub fn placed(&self) -> Option<&Arc<crate::controller::placed::Places>> {
        self.placed.as_ref()
    }
    pub fn who(&self) -> Option<&Arc<crate::controller::who::Home>> {
        self.who.as_ref()
    }

    pub fn with_meetings(mut self, meetings: crate::controller::meeting::Meetings) -> Self {
        self.meetings = Some(Arc::new(meetings));
        self
    }
    pub fn meetings(&self) -> Option<&Arc<crate::controller::meeting::Meetings>> {
        self.meetings.as_ref()
    }

    /// Where each job lives, for a computer served with `key`. Every job is
    /// here until one can move.
    pub(super) fn jobs_at(&self, key: &str) -> Vec<JobHome> {
        self.holds
            .iter()
            .map(|job| JobHome {
                job: *job,
                node_id: key.chars().filter(|c| *c != ':').take(16).collect(),
                name: self.me.hostname.clone(),
                key: key.into(),
            })
            .collect()
    }

    /// A home without a server: nothing there asks a model but the controller.
    pub fn with_models_by_line(self) -> Self {
        self.lock().models_by_line = true;
        self
    }

    /// Keep the session host's allow-list at `path` (session_host.rs).
    pub fn with_allow_list(mut self, path: std::path::PathBuf) -> Self {
        self.allow = Some(crate::controller::session_host::AllowList::new(path));
        if self.grants.enabled() {
            self.retry_allow_list();
        }
        self
    }

    /// Why the allow-list could not be written last time, if it could not.
    pub fn allow_list_error(&self) -> Option<String> {
        self.allow.as_ref().and_then(|a| a.error())
    }

    /// Recheck the exact grants behind the last set on every session host
    /// poll. A rejoined machine needs a fresh policy before gaining access.
    pub fn retry_allow_list(&self) {
        if let Some(allow) = &self.allow {
            if self.grants.enabled() {
                let applied = self.apply.lock_ok();
                let current: Vec<_> = applied
                    .iter()
                    .filter(|(grant, d)| {
                        self.grants
                            .binding(&d.public_key)
                            .is_ok_and(|b| b == *grant)
                    })
                    .map(|(_, d)| d.clone())
                    .collect();
                allow.write(&current);
            } else {
                allow.retry();
            }
        }
    }

    /// The session host machines are told of; None until its status file
    /// named a key.
    pub fn session_host(&self) -> Option<SessionHost> {
        self.lock().session_host.clone()
    }

    /// Where the session host is and its key moved: every connected, approved
    /// machine with santree on gets its policy again, with it.
    pub fn set_session_host(&self, pin: SessionHost) {
        let mut reg = self.lock();
        if reg.session_host.as_ref() == Some(&pin) {
            return;
        }
        tracing::info!(address = %pin.address, key = %pin.public_key, "session host: machines with santree on are told of it");
        reg.session_host = Some(pin);
        for (id, d) in &reg.desired {
            if d.state != DesiredState::Approved || !d.policy.santree {
                continue;
            }
            if reg.state_of(id) != NodeState::Approved || reg.light(id) {
                continue;
            }
            if let Some(e) = reg.nodes.get(id) {
                e.send(wire::event(name::POLICY, &reg.effective(id, d)));
            }
        }
    }

    /// The home's list of tools moved: each connected, approved machine whose
    /// lines are others now gets its policy again. One that sleeps is sent them
    /// when it connects.
    pub fn set_tools(&self, list: Option<daedalus_tools::list::List>) {
        let mut reg = self.lock();
        if reg.tools == list {
            return;
        }
        let before = std::mem::replace(&mut reg.tools, list);
        for (id, d) in &reg.desired {
            let same = match (&before, &reg.tools) {
                (Some(a), Some(b)) => a.of(id) == b.of(id),
                _ => false,
            };
            if same || reg.state_of(id) != NodeState::Approved || reg.light(id) {
                continue;
            }
            if let Some(e) = reg.nodes.get(id) {
                e.send(wire::event(name::POLICY, &reg.effective(id, d)));
            }
        }
    }

    /// Each approved computer and how its tools stand.
    pub fn tools_reports(&self) -> Vec<crate::api::wire::ToolComputer> {
        let nodes = (self.list().into_iter())
            .filter(|n| n.state == NodeState::Approved && n.kind == NodeKind::Agent);
        nodes
            .map(|n| crate::api::wire::ToolComputer {
                name: (self.node_name(&n.id)).unwrap_or_else(|| n.id.clone()),
                state: crate::controller::tools::reach(n.connected, n.status.as_ref()),
                report: n.status.and_then(|s| s.tools),
                os: n.os,
                id: n.id,
            })
            .collect()
    }

    /// Ask that a copy on the machine be updated by the installer that brought
    /// it. The outcome rides its tools report under `request`.
    pub fn tool_update(
        &self,
        id: &str,
        params: &crate::link::wire::ToolUpdateParams,
    ) -> Result<(), ApiError> {
        self.deliver(
            id,
            Capability::Tools,
            "an update of a tool",
            "its agent is from before the list of tools",
            Asked::ToolUpdate,
            params,
        )
        .map(drop)
    }

    /// What the pages call machine `id`: the app's name, else its hostname.
    pub fn node_name(&self, id: &str) -> Option<String> {
        let reg = self.lock();
        reg.desired
            .get(id)
            .and_then(|d| d.name.clone())
            .or_else(|| reg.nodes.get(id).and_then(|e| e.hostname.clone()))
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Reg> {
        self.inner.lock_ok()
    }

    /// A pre-auth slot for a connection from `bucket`, or None when the
    /// pool, or this address's share of it, is full.
    pub(super) fn preauth_slot(self: &Arc<Self>, bucket: IpAddr) -> Option<PreauthSlot> {
        let mut per = self.preauth.lock_ok();
        let mine = per.get(&bucket).copied().unwrap_or(0);
        if mine >= self.limits.preauth_per_ip
            || self.preauth_open.load(Ordering::Acquire) >= self.limits.max_preauth
        {
            return None;
        }
        per.insert(bucket, mine + 1);
        self.preauth_open.fetch_add(1, Ordering::AcqRel);
        Some(PreauthSlot {
            registry: Arc::clone(self),
            bucket,
        })
    }

    /// Whether `key` is one the app decided (approved or revoked): such a
    /// key is never counted against its address.
    pub(super) fn decided_key(&self, key: &[u8; 32]) -> bool {
        self.lock()
            .desired
            .get(&node_id_of(key))
            .is_some_and(|d| d.public_key == *key)
    }

    /// Count an unknown key from `bucket`; false when the address already
    /// presented `unknown_per_minute` within the last minute. The table
    /// holds at most `UNKNOWN_ADDRESSES` addresses, the least recently seen
    /// going first.
    pub(super) fn allow_unknown(&self, bucket: IpAddr) -> bool {
        let mut reg = self.lock();
        let window = Duration::from_secs(60);
        reg.turned_away.retain(|_, at| at.elapsed() < TURNED_AWAY);
        if reg.turned_away.contains_key(&bucket) {
            return false;
        }
        let table = &mut reg.unknown_by_ip;
        if !table.contains_key(&bucket) && table.len() >= UNKNOWN_ADDRESSES {
            let oldest = table
                .iter()
                .min_by_key(|(_, q)| q.back().copied())
                .map(|(ip, _)| *ip);
            if let Some(ip) = oldest {
                table.remove(&ip);
            }
        }
        let q = table.entry(bucket).or_default();
        while q.front().is_some_and(|t| t.elapsed() > window) {
            q.pop_front();
        }
        if q.len() >= self.limits.unknown_per_minute {
            return false;
        }
        q.push_back(Instant::now());
        true
    }

    /// Serialize the first approved entry with full desired-set updates.
    /// New invitations start with Remote Control and link alerts off. No command or
    /// session-host grant is carried forward from its previous enrollment.
    pub(super) fn opening(&self, key: &[u8; 32], hello: &Hello) -> Result<Binding> {
        if !self.grants.enabled() {
            return Ok(self.grants.opening(key, hello)?.0);
        }
        let mut applied = self.apply.lock_ok();
        let (binding, created) = self.grants.opening(key, hello)?;
        if created {
            self.enter(&mut applied, key);
        }
        // Met by a code, its last word lost: this line says it.
        if let Some(expected) = binding.waits().then(|| self.take_expected(key)).flatten() {
            match self.grants.approve(key, hello, &expected.session) {
                Ok(()) => {
                    self.enter(&mut applied, key);
                    tracing::info!(node = %hello.node_id, "link: a computer met by a code came");
                    return Ok(self.grants.opening(key, hello)?.0);
                }
                Err(e) => {
                    tracing::warn!(node = %hello.node_id, error = %format!("{e:#}"), "link: a computer met by a code waits for approval")
                }
            }
        }
        Ok(binding)
    }

    /// The owner behind `session`, their password just asked, said in a
    /// meeting that the computer with this key is theirs. It is in as soon as
    /// it says the same (`let_in`), or at its first line within `EXPECTED`.
    fn expect(&self, card: &daedalus_core::meeting::talk::Card, session: [u8; 32]) -> Result<()> {
        let key = card.key.0;
        if !self.grants.may_expect(&key)? {
            return Ok(());
        }
        // Its own first line says the rest; the row follows it.
        let hello = Hello {
            node_id: node_id_of(&key),
            hostname: card.name.clone(),
            os: card.system.name().into(),
            arch: "unknown".into(),
            agent_version: "unknown".into(),
            ..Hello::default()
        };
        let since = Instant::now();
        let mut reg = self.lock();
        reg.expected.retain(|_, e| e.since.elapsed() < EXPECTED);
        reg.expected.insert(
            key,
            Expected {
                hello,
                session,
                since,
            },
        );
        Ok(())
    }
    fn take_expected(&self, key: &[u8; 32]) -> Option<Expected> {
        let expected = self.lock().expected.remove(key);
        expected.filter(|e| e.since.elapsed() < EXPECTED)
    }
    /// What an owner's yes to a computer met by a code does here. Its key is
    /// in from then on, and it may do nothing: the computer's own switches
    /// (core/allow.rs) say what the home may use it for.
    pub fn welcome(self: &Arc<Self>, session: [u8; 32]) -> crate::controller::meeting::Yes {
        use crate::controller::meeting::{Heard, Yes};
        let (first, then) = (self.clone(), self.clone());
        Yes {
            before: Box::new(move |card, _| first.expect(card, session)),
            after: Box::new(move |card, heard| match heard {
                Heard::Same => then.let_in(&card.key.0),
                Heard::Nothing => Ok(()),
                Heard::No => {
                    then.lock().expected.remove(&card.key.0);
                    Ok(())
                }
            }),
        }
    }
    /// Both people said the same: the computer is in now, wherever it is.
    fn let_in(&self, key: &[u8; 32]) -> Result<()> {
        let mut applied = self.apply.lock_ok();
        // None: its first line was faster.
        let Some(e) = self.take_expected(key) else {
            return Ok(());
        };
        self.grants.approve(key, &e.hello, &e.session)?;
        self.enter(&mut applied, key);
        tracing::info!(node = %e.hello.node_id, "link: a computer joined by a code");
        Ok(())
    }

    /// An owner said this phone, met by a code, is theirs: until it is in it
    /// may ask over the link for its way in, and for nothing else. None: not
    /// any more.
    pub fn expect_phone(&self, key: [u8; 32], theirs: bool) {
        let mut reg = self.lock();
        reg.joining.retain(|_, since| since.elapsed() < EXPECTED);
        match theirs {
            true => drop(reg.joining.insert(key, Instant::now())),
            false => drop(reg.joining.remove(&key)),
        }
    }
    pub(super) fn phone_joins(&self, key: &[u8; 32]) -> bool {
        let joining = self.lock().joining.get(key).copied();
        joining.is_some_and(|since| since.elapsed() < EXPECTED)
    }

    /// Whether the computer with this key may speak over the direct line
    /// (controller/line.rs): it is on the list the home signs, or an owner
    /// just said by a code that it is theirs. No answer from the store is a
    /// no.
    pub fn may_speak(&self, key: &[u8; 32]) -> bool {
        // Asked again behind whoever writes: between being expected and being
        // in, a computer is for a moment neither.
        self.speaks_now(key) || {
            let _writing = self.apply.lock_ok();
            self.speaks_now(key)
        }
    }
    fn speaks_now(&self, key: &[u8; 32]) -> bool {
        {
            let reg = self.lock();
            let expected = reg.expected.get(key);
            if expected.is_some_and(|e| e.since.elapsed() < EXPECTED) {
                return true;
            }
            let decided = reg.desired.get(&node_id_of(key));
            if decided.is_some_and(|d| d.public_key != *key || d.state != DesiredState::Approved) {
                return false;
            }
        }
        let Some(who) = &self.who else {
            return false;
        };
        match self.refresh_who() {
            Ok(all) => all.iter().any(|b| b.key == *key && !b.device) && who.has_computer(key),
            Err(e) => {
                tracing::warn!(node = %node_id_of(key), error = format!("{e:#}"), "who belongs: not known now");
                false
            }
        }
    }

    /// Who belongs now, signed where it changed, and told to every computer
    /// that keeps the list. Called at every change and every second
    /// (service/controller.rs), for one made elsewhere: a person switched
    /// off takes their computers along.
    pub fn refresh_who(&self) -> Result<Vec<Belongs>> {
        let Some(who) = &self.who else {
            return Ok(vec![]);
        };
        let all = who.refresh(|| self.belonging())?;
        self.tell_who(who);
        Ok(all)
    }
    fn belonging(&self) -> Result<Vec<Belongs>> {
        #[cfg(any(test, feature = "testing"))]
        if self.grants.open() {
            let reg = self.lock();
            let approved = reg
                .desired
                .iter()
                .filter(|(_, d)| d.state == DesiredState::Approved);
            return Ok(approved
                .map(|(id, d)| Belongs {
                    key: d.public_key,
                    device: d.kind == NodeKind::Light,
                    name: d.name.clone().unwrap_or_else(|| id.clone()),
                    // A test's other person.
                    owner: Some(match d.name.as_deref() {
                        Some(name) if name.starts_with("bob-") => 2,
                        _ => 1,
                    }),
                })
                .collect());
        }
        self.grants.belonging()
    }
    /// What the pages say of who belongs; None before a home has a list.
    pub fn who_page(&self) -> Option<crate::controller::who::Page> {
        let who = self.who.as_ref()?;
        let reg = self.lock();
        let on: Vec<[u8; 32]> = reg
            .nodes
            .values()
            .filter(|e| e.conn.is_some())
            .map(|e| e.public_key)
            .collect();
        drop(reg);
        Some(who.page(|key| on.contains(key)))
    }
    fn changed_who(&self) {
        if let Err(e) = self.refresh_who() {
            tracing::warn!(
                error = format!("{e:#}"),
                "who belongs: signed again within a second"
            );
        }
    }
    fn tell_who(&self, who: &crate::controller::who::Home) {
        let Some((mark, told)) = who.list() else {
            return;
        };
        let mut reg = self.lock();
        for e in reg.nodes.values_mut() {
            let conn = e.conn.as_mut();
            if let Some(conn) = conn.filter(|c| c.who.is_some_and(|has| has != mark)) {
                conn.who = Some(mark);
                let _ = conn.tx.send(Out::Line(wire::event(name::WHO, &told)));
            }
        }
    }

    /// The link's `who`: which list this computer holds. It is told every
    /// newer one from then on, over the same connection.
    pub(super) fn hear_who(
        &self,
        id: &str,
        conn_id: u64,
        key: &[u8; 32],
        p: Value,
    ) -> Result<crate::who::Told, ApiError> {
        if !self.is_approved(id) {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "this computer is not approved",
            ));
        }
        let (told, mark) = self.answer_who(key, p)?;
        let mut reg = self.lock();
        let conn = reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut());
        if let Some(conn) = conn.filter(|c| c.id == conn_id) {
            conn.who = Some(mark);
        }
        Ok(told)
    }
    /// The same, asked before any `hello` by a computer that belongs and
    /// trusts another key than this home has.
    pub(super) fn answer_who(
        &self,
        key: &[u8; 32],
        p: Value,
    ) -> Result<(crate::who::Told, [u8; 32]), ApiError> {
        let Some(who) = &self.who else {
            return Err(ApiError::new(ErrorCode::UnknownMethod, "no list here"));
        };
        let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("who: {e}"));
        let ask: crate::who::Ask = serde_json::from_value(p).map_err(|e| bad(e.to_string()))?;
        let mut heard = who.hear(key, &ask).map_err(|e| bad(format!("{e:#}")))?;
        if heard.2 {
            self.changed_who();
            heard = who.hear(key, &ask).map_err(|e| bad(format!("{e:#}")))?;
        }
        Ok((heard.0, heard.1))
    }

    /// Where a computer's `sessions` talk goes: the session host, for one
    /// that was told of it.
    pub(crate) fn sessions_for(&self, key: &[u8; 32]) -> Option<String> {
        let reg = self.lock();
        let told = reg.desired.get(&node_id_of(key)).filter(|d| {
            d.public_key == *key && d.state == DesiredState::Approved && d.policy.santree
        });
        told.and(reg.session_host.as_ref())
            .map(|host| host.address.clone())
    }

    pub(crate) fn answer_line(&self, line: &Arc<crate::controller::line::HomeLine>) {
        let _ = self.line.set(Arc::downgrade(line));
    }
    /// The home's direct lines, while it has them.
    pub fn line(&self) -> Option<Arc<crate::controller::line::HomeLine>> {
        self.line.get().and_then(std::sync::Weak::upgrade)
    }

    /// The link's `line`: how an approved computer calls its home.
    pub(super) fn tell_line(
        &self,
        id: &str,
        key: &[u8; 32],
        p: Value,
    ) -> Result<crate::line::Told, ApiError> {
        let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("line: {e}"));
        let ask: crate::line::Ask = serde_json::from_value(p).map_err(|e| bad(e.to_string()))?;
        if !self.is_approved(id) {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "this computer is not approved",
            ));
        }
        self.line().map_or_else(
            || Ok(Default::default()),
            |line| line.tell(key, &ask).map_err(|e| bad(format!("{e:#}"))),
        )
    }

    /// The link's `meeting`: an approved computer shows the home's code.
    pub(super) fn show_meeting(
        &self,
        id: &str,
        p: Value,
    ) -> Result<crate::meeting::Shown, ApiError> {
        let ask: crate::meeting::ShowParams = serde_json::from_value(p)
            .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("meeting: {e}")))?;
        if !self.is_approved(id) {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "this computer is not approved",
            ));
        }
        Ok(self
            .meetings
            .as_ref()
            .map_or_else(Default::default, |m| m.shown(ask.show)))
    }

    /// A machine's first approved entry, its row just written. A connection
    /// that waited goes: the machine comes back under its grant.
    fn enter(&self, applied: &mut Vec<(Binding, DesiredEntry)>, key: &[u8; 32]) {
        let id = node_id_of(key);
        applied.retain(|(_, d)| d.id != id);
        if let Some(allow) = &self.allow {
            allow.write(
                &applied
                    .iter()
                    .filter(|(b, d)| self.grants.binding(&d.public_key).is_ok_and(|g| g == *b))
                    .map(|(_, d)| d.clone())
                    .collect::<Vec<_>>(),
            );
        }
        let mut reg = self.lock();
        reg.queued.remove(&id);
        reg.desired.insert(
            id.clone(),
            Desired {
                public_key: *key,
                state: DesiredState::Approved,
                policy: Policy {
                    claude_remote_control: false,
                    ..Policy::default()
                },
                kind: NodeKind::Agent,
                name: None,
                offer_lemonade: false,
                alert_link: false,
            },
        );
        reg.close_waiting(&id);
        drop(reg);
        self.changed_who();
    }

    /// The owner behind `session`, their password just asked, approves the
    /// key they were shown. Only a key that waits here now, whole: false
    /// when `id` waits with another key, or does not wait, and then nothing
    /// is written.
    pub fn approve(&self, id: &str, key: &[u8; 32], session: &[u8; 32]) -> Result<bool> {
        let mut applied = self.apply.lock_ok();
        let hello = {
            let reg = self.lock();
            reg.nodes
                .get(id)
                .filter(|e| {
                    e.public_key == *key && e.conn.as_ref().is_some_and(|c| c.grant.waits())
                })
                .and_then(|e| e.hello.clone())
        };
        let Some(hello) = hello else {
            return Ok(false);
        };
        self.grants.approve(key, &hello, session)?;
        self.enter(&mut applied, key);
        tracing::info!(node = id, "link: a waiting machine was approved");
        Ok(true)
    }

    /// "Not mine": the waiting link of this exact key ends, and its address
    /// brings no unknown key for `TURNED_AWAY`. Nothing is written, and no
    /// decided machine there is touched. False when that key waits no more.
    pub fn turn_away(&self, id: &str, key: &[u8; 32]) -> bool {
        let mut reg = self.lock();
        let Some(bucket) = reg
            .nodes
            .get(id)
            .filter(|e| e.public_key == *key)
            .and_then(|e| e.conn.as_ref())
            .filter(|c| c.grant.waits())
            .map(|c| c.bucket)
        else {
            return false;
        };
        if reg.turned_away.len() >= UNKNOWN_ADDRESSES {
            let oldest = reg.turned_away.iter().min_by_key(|(_, at)| **at);
            if let Some(ip) = oldest.map(|(ip, _)| *ip) {
                reg.turned_away.remove(&ip);
            }
        }
        reg.turned_away.insert(bucket, Instant::now());
        reg.close_waiting(id);
        tracing::info!(node = id, "link: a waiting machine was turned away");
        true
    }

    /// A tunnel for the approved machine `id` (enroll.rs), for the WireGuard
    /// key it sent. Once a minute each: the box holds the enrollment writer
    /// while the VPN works.
    pub(super) fn tunnel(
        &self,
        id: &str,
        key: &[u8; 32],
        grant: Binding,
        p: Value,
    ) -> Result<daedalus_core::wireguard::Remote, ApiError> {
        let ask: crate::link::wire::TunnelRequest = serde_json::from_value(p)
            .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("tunnel: {e}")))?;
        {
            let mut reg = self.lock();
            if reg.state_of(id) != NodeState::Approved {
                return Err(ApiError::new(
                    ErrorCode::Unavailable,
                    "this computer is not approved",
                ));
            }
            let now = Instant::now();
            if reg
                .tunnels
                .get(id)
                .is_some_and(|t| now.duration_since(*t) < Duration::from_secs(60))
            {
                return Err(busy("asked a moment ago; try again in a minute"));
            }
            reg.tunnels.insert(id.to_string(), now);
        }
        self.grants
            .tunnel(key, grant, &ask.public_key)
            .map_err(|e| {
                tracing::warn!(node = id, error = %format!("{e:#}"), "link: no tunnel made");
                ApiError::new(ErrorCode::Unavailable, "your home could not make a tunnel")
            })
    }

    /// The digits of waiting connection `conn_id`, for the page. False when
    /// another waiting machine shows them already: nothing is shown then.
    pub(super) fn show_code(&self, id: &str, conn_id: u64, code: String) -> bool {
        let mut reg = self.lock();
        let shown = |(other, e): (&String, &Entry)| {
            other != id
                && e.conn
                    .as_ref()
                    .is_some_and(|c| c.code.as_deref() == Some(code.as_str()))
        };
        if reg.nodes.iter().any(shown) {
            return false;
        }
        if let Some(c) = reg
            .nodes
            .get_mut(id)
            .and_then(|e| e.conn.as_mut())
            .filter(|c| c.id == conn_id)
        {
            c.code = Some(code);
        }
        true
    }

    pub(super) fn admit(
        &self,
        key: [u8; 32],
        hello: Hello,
        bucket: IpAddr,
        grant: Binding,
    ) -> Admission {
        let id = node_id_of(&key);
        if hello.node_id != id {
            return Admission::Refuse(ApiError::new(
                ErrorCode::BadRequest,
                format!(
                    "hello names node {:?}, but the key this connection proved is node {id}",
                    hello.node_id
                ),
            ));
        }
        let mut reg = self.lock();
        // A device has no desired machine row to protect it against a
        // different public key with the same short node id.
        if reg.nodes.get(&id).is_some_and(|e| {
            e.public_key != key
                && (grant.device() || e.conn.as_ref().is_some_and(|c| c.grant.device()))
        }) {
            return Admission::Refuse(ApiError::new(
                ErrorCode::Forbidden,
                "conflicting link identity",
            ));
        }
        let mut evict: Option<String> = None;
        let already = reg.nodes.get(&id).is_some_and(|e| e.conn.is_some());
        let full = !already && reg.connected() >= self.limits.max_connections;
        let state = match reg.desired.get(&id) {
            Some(d) if d.public_key != key => {
                return Admission::Refuse(ApiError::new(
                    ErrorCode::Forbidden,
                    format!("node id {id} is decided for another key; this key is not it"),
                ))
            }
            Some(d) if d.state == DesiredState::Revoked => {
                return Admission::Refuse(ApiError::new(
                    ErrorCode::Revoked,
                    "revoked: your home has turned this computer's key away",
                ))
            }
            // Decided between the store's answer and now: it comes back.
            Some(_) if grant.waits() => {
                return Admission::Refuse(busy("just decided; connect again"))
            }
            Some(_) => {
                if full {
                    // An approved key takes the oldest pending one's place.
                    match reg.pending().into_iter().next() {
                        Some((pid, _, _)) => evict = Some(pid),
                        None => {
                            return Admission::Refuse(busy(format!(
                                "{} machines are connected; try again later",
                                self.limits.max_connections
                            )))
                        }
                    }
                }
                NodeState::Approved
            }
            None if grant.device() => {
                if full {
                    return Admission::Refuse(busy("connection limit reached"));
                }
                NodeState::Approved
            }
            None => {
                let pending = reg.pending();
                if !already {
                    if full {
                        return Admission::Refuse(busy(format!(
                            "{} machines are connected; try again later",
                            self.limits.max_connections
                        )));
                    }
                    if pending.len() >= self.limits.max_pending {
                        return Admission::Refuse(busy(format!(
                            "{} machines already wait for approval; try again later",
                            self.limits.max_pending
                        )));
                    }
                    let here = pending.iter().filter(|(_, _, b)| *b == bucket).count();
                    if here >= self.limits.pending_per_ip {
                        return Admission::Refuse(busy(format!(
                            "{} machines from this address already wait for approval",
                            self.limits.pending_per_ip
                        )));
                    }
                }
                NodeState::Pending
            }
        };
        if let Some(pid) = &evict {
            if let Some(e) = reg.nodes.get(pid) {
                tracing::info!(node = %pid, "link: a pending machine makes room for an approved one");
                e.close();
            }
        }
        // A light node is sent no policy and no command (`Reg::light`).
        let light = light_hello(&hello)
            || reg
                .desired
                .get(&id)
                .is_some_and(|d| d.kind == NodeKind::Light);
        let policy = reg
            .desired
            .get(&id)
            .filter(|d| d.state == DesiredState::Approved && !light)
            .map(|d| reg.effective(&id, d));
        let queued = if state == NodeState::Approved {
            let queued = reg.take_queued(&id, grant);
            if light {
                Vec::new()
            } else {
                queued
            }
        } else {
            Vec::new()
        };
        let conn_id = self.next_conn.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let entry = reg
            .nodes
            .entry(id.clone())
            .or_insert_with(|| Entry::new(key));
        let replaced_device = entry.conn.as_ref().is_some_and(|c| c.grant.device());
        if let Some(old) = entry.conn.take() {
            // The same machine again (a network blip, a restart): the new
            // connection wins.
            let _ = old.tx.send(Out::Close);
        }
        if grant.device() || grant.waits() || replaced_device {
            // Never transfer documents from an earlier exchange.
            *entry = Entry::new(key);
        }
        entry.public_key = key;
        entry.hostname = Some(hello.hostname.clone());
        entry.hello = Some(hello);
        entry.conn = Some(Conn {
            grant,
            id: conn_id,
            tx,
            since: now_rfc3339(),
            opened: Instant::now(),
            bucket,
            acks: HashMap::new(),
            code: None,
            who: None,
        });
        entry.touch();
        drop(reg);
        Admission::Welcome {
            welcome: Box::new(Welcome {
                proto: PROTO,
                node_id: id.clone(),
                state,
                controller: self.me.clone(),
                policy,
                pairing: None,
                app_url: None,
                jobs: vec![],
            }),
            id,
            conn_id,
            rx,
            queued,
        }
    }

    /// Whether machine `id` is pending (for the connection's TTL).
    pub(super) fn is_pending(&self, id: &str) -> bool {
        self.lock().state_of(id) == NodeState::Pending
    }

    /// Whether machine `id` is approved (a `leave` is heard from no other).
    pub(super) fn is_approved(&self, id: &str) -> bool {
        self.lock().state_of(id) == NodeState::Approved
    }

    /// An approved machine logged out (enroll.rs, the link's `leave`): the
    /// app hears `nodes.left`, deletes its tunnel's client and forgets it;
    /// its next set is what removes the machine here. Refused as
    /// `unavailable` when no subscriber's queue took the event, as
    /// `policy_request` is: nobody heard it, so it is not acknowledged.
    pub(super) fn left(&self, id: &str) -> Result<(), ApiError> {
        let told = self
            .events
            .publish(&ApiEvent::NodesLeft(NodeLeft { id: id.to_string() }));
        tracing::info!(
            node = id,
            told,
            "link: the machine logged out and asks to be forgotten"
        );
        if told == 0 {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "Daedalus is not listening (the app is down); the log-out was not heard",
            ));
        }
        Ok(())
    }

    /// An approved machine's user asks the box to change one of its
    /// settings (wire.rs `PolicyRequest`). Checked — at least one setting,
    /// santree only ever off — and counted against the machine's
    /// `policy_requests_per_minute`; then the app hears
    /// `nodes.policy_request`, writes the keys into the machine's policy and
    /// hands the set over again, which is what changes the machine. The
    /// controller keeps nothing and changes no policy itself. Refused as
    /// `unavailable` when no subscriber's queue took the event: the app is
    /// not listening, and the machine says so rather than wait.
    pub(super) fn policy_request(&self, id: &str, req: &PolicyRequest) -> Result<(), ApiError> {
        if self.lock().light(id) {
            return Err(light_takes_none(id));
        }
        req.check()
            .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
        {
            let mut reg = self.lock();
            let now = Instant::now();
            let seen = reg.policy_requests.entry(id.to_string()).or_default();
            while seen
                .front()
                .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
            {
                seen.pop_front();
            }
            if seen.len() >= self.limits.policy_requests_per_minute {
                return Err(busy(format!(
                    "at most {} settings requests a minute from one machine",
                    self.limits.policy_requests_per_minute
                )));
            }
            seen.push_back(now);
        }
        let told = self
            .events
            .publish(&ApiEvent::NodesPolicyRequest(NodePolicyRequest {
                id: id.to_string(),
                changes: req.clone(),
            }));
        tracing::info!(
            node = id,
            ?req,
            told,
            "link: the machine asks to change its settings"
        );
        if told == 0 {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "Daedalus is not listening (the app is down)",
            ));
        }
        Ok(())
    }
    /// A line from connection `conn_id` of machine `id`: it is alive, and
    /// what it pushed is kept — if it is approved.
    pub(super) fn record(&self, id: &str, conn_id: u64, e: &str, p: Value) {
        let mut reg = self.lock();
        let approved = reg.state_of(id) == NodeState::Approved;
        let light = reg.light(id);
        // What this machine is asked for: what it may send of them.
        let asked = (e == name::INTEGRATION)
            .then(|| reg.desired.get(id).map(|d| d.policy.clone()))
            .flatten();
        let Some(entry) = reg.nodes.get_mut(id) else {
            return;
        };
        if entry.conn.as_ref().map(|c| c.id) != Some(conn_id) {
            return;
        }
        entry.touch();
        // A light node reports its telemetry and a status that says what
        // its hello did; no other document is its to push, and none is kept.
        if !approved || (light && !matches!(e, name::TELEMETRY | name::STATUS)) {
            return;
        }
        let at = now_rfc3339();
        let bad = |what: &str, err: serde_json::Error| {
            tracing::warn!(node = id, error = %err, "link: a {what} that does not parse; dropped");
        };
        match e {
            name::STATUS => match serde_json::from_value::<StatusDocument>(p) {
                Ok(s) => {
                    entry.hold_to(&s.allow);
                    entry.status = Some((s, at));
                }
                Err(err) => bad("status document", err),
            },
            name::TELEMETRY => match serde_json::from_value::<Telemetry>(p) {
                Ok(t) => entry.telemetry = Some((t.bounded(), at)),
                Err(err) => bad("telemetry document", err),
            },
            name::CLAUDE => match serde_json::from_value::<Option<Report>>(p) {
                Ok(r) => entry.claude = Some((r, at)),
                Err(err) => bad("Claude report", err),
            },
            name::CLAUDE_ROSTER => match serde_json::from_value::<Option<Roster>>(p) {
                Ok(r) => entry.roster = Some((r, at)),
                Err(err) => bad("Claude roster", err),
            },
            name::PROVIDERS => match serde_json::from_value::<Vec<ProviderReport>>(p) {
                Ok(v) => match crate::node::providers::check(&v) {
                    Ok(()) => entry.providers = Some((v, at)),
                    Err(why) => {
                        tracing::warn!(
                            node = id,
                            why,
                            "link: a providers document refused; dropped"
                        );
                    }
                },
                Err(err) => bad("providers document", err),
            },
            name::RUNNERS => {
                match serde_json::from_value::<crate::node::runners::RunnersReport>(p) {
                    Ok(v) => match crate::node::runners::check(&v) {
                        Ok(()) => entry.runners = Some((v, at)),
                        Err(why) => {
                            tracing::warn!(
                                node = id,
                                why,
                                "link: a runners document refused; dropped"
                            );
                        }
                    },
                    Err(err) => bad("runners document", err),
                }
            }
            name::INTEGRATION => {
                match serde_json::from_value::<crate::link::wire::IntegrationMessage>(p) {
                    Ok(m) => {
                        let taken = crate::integrations::accept::accept(
                            id,
                            asked.as_ref(),
                            &mut entry.rate,
                            Instant::now(),
                            m,
                        );
                        match taken {
                            Ok(event) => {
                                entry.dropped = None;
                                self.events.publish(&event);
                            }
                            Err(why) if entry.dropped.as_deref() != Some(why.as_str()) => {
                                tracing::warn!(
                                    node = id,
                                    why,
                                    "link: an integration's message dropped"
                                );
                                entry.dropped = Some(why);
                            }
                            Err(_) => {}
                        }
                    }
                    Err(err) => bad("integration message", err),
                }
            }
            _ => {}
        }
    }

    /// The machine answered request `req` on connection `conn_id`.
    pub(super) fn ack(&self, id: &str, conn_id: u64, req: u64, result: Result<Value, ApiError>) {
        let mut reg = self.lock();
        let Some(conn) = reg
            .nodes
            .get_mut(id)
            .and_then(|e| e.conn.as_mut())
            .filter(|c| c.id == conn_id)
        else {
            return;
        };
        if let Some(tx) = conn.acks.remove(&req) {
            let _ = tx.try_send(result);
        }
    }

    /// Keep what a phone paired with a code last said (grants.rs). It
    /// decides nothing, so a write that fails never ends the link: the next
    /// report writes it.
    pub(super) fn keep_phone(&self, id: &str, exchange: &[u8; 32]) {
        let kept = self
            .get(id, true)
            .map_err(|e| anyhow::anyhow!(e.msg))
            .and_then(|d| Ok(serde_json::to_value(d)?))
            .and_then(|d| self.grants.keep_phone(exchange, &d));
        if let Err(e) = kept {
            tracing::warn!(node = id, error = %format!("{e:#}"), "link: a phone's facts were not kept");
        }
    }

    /// The phones paired with a code (grants.rs `phones`).
    pub fn phones(&self) -> Result<Vec<Value>> {
        self.grants.phones()
    }

    /// Connection `conn_id` of machine `id` ended.
    pub(super) fn detach(&self, id: &str, conn_id: u64) {
        let mut reg = self.lock();
        let Some(entry) = reg.nodes.get_mut(id) else {
            return;
        };
        if entry.conn.as_ref().map(|c| c.id) != Some(conn_id) {
            // Replaced by a newer connection, which stays.
            return;
        }
        if entry.conn.as_ref().is_some_and(|c| c.grant.device()) {
            reg.nodes.remove(id);
            return;
        }
        entry.conn = None;
        entry.touch();
        let state = reg.state_of(id);
        if matches!(state, NodeState::Unknown) {
            if let Some(e) = reg.nodes.get_mut(id) {
                e.forget_details();
            }
        }
        reg.prune();
    }

    /// The app's complete set of decided keys (module doc). The caller
    /// has checked each entry (ids are their keys' node ids, no id twice).
    pub fn set_desired(&self, mut set: Vec<DesiredEntry>) -> SetDesiredOk {
        // A light node's entry, whatever policy came with it: none it could
        // serve, so no santree grant reaches the allow-list below.
        for d in set.iter_mut().filter(|d| d.kind == NodeKind::Light) {
            d.hold_light();
        }
        // One set at a time, the session host's allow-list before the
        // registry and its policy events (session_host.rs).
        let mut applied = self.apply.lock_ok();
        if let Some(allow) = &self.allow {
            if self.grants.enabled() {
                *applied = set
                    .iter()
                    .filter(|d| d.policy.santree && d.state == DesiredState::Approved)
                    .filter_map(|d| {
                        self.grants
                            .binding(&d.public_key)
                            .ok()
                            .map(|b| (b, d.clone()))
                    })
                    .collect();
                allow.write(&applied.iter().map(|(_, d)| d.clone()).collect::<Vec<_>>());
            } else {
                allow.write(&set);
            }
        }
        let mut reg = self.lock();
        let before: HashMap<String, NodeState> = reg
            .nodes
            .keys()
            .chain(reg.desired.keys())
            .map(|id| (id.clone(), reg.state_of(id)))
            .collect();
        let old = std::mem::take(&mut reg.desired);
        reg.desired = set
            .into_iter()
            .map(|d| {
                (
                    d.id,
                    Desired {
                        public_key: d.public_key,
                        state: d.state,
                        kind: d.kind,
                        policy: d.policy,
                        name: d.name,
                        offer_lemonade: d.offer_lemonade,
                        alert_link: d.alert_link,
                    },
                )
            })
            .collect();
        let mut ok = SetDesiredOk {
            nodes: reg.desired.len(),
            ..Default::default()
        };
        let mut ids: Vec<String> = before.keys().cloned().collect();
        ids.extend(
            reg.desired
                .keys()
                .filter(|k| !before.contains_key(*k))
                .cloned(),
        );
        ids.sort();
        for id in ids {
            let was = before.get(&id).copied().unwrap_or(NodeState::Unknown);
            let now = reg.state_of(&id);
            let policy = reg.desired.get(&id).map(|d| reg.effective(&id, d));
            // What is no longer asked of it is told so: its messages stop,
            // whatever it was reading.
            for i in old.get(&id).iter().flat_map(|d| &d.policy.integrations) {
                if !policy.as_ref().is_some_and(|p| p.integrations.contains(i)) {
                    self.events
                        .publish(&ApiEvent::NodesIntegration(NodeIntegration {
                            id: id.clone(),
                            integration: i.clone(),
                            body: serde_json::Value::Null,
                        }));
                }
            }
            let connected = reg.nodes.get(&id).is_some_and(|e| e.conn.is_some());
            // Offline work belongs to this approved key while it can
            // receive commands. Restoring a capability is not a new request.
            let same_key = old
                .get(&id)
                .zip(reg.desired.get(&id))
                .is_some_and(|(prior, current)| prior.public_key == current.public_key);
            if now != NodeState::Approved || reg.light(&id) || !same_key {
                reg.queued.remove(&id);
            }
            // Connected with a key the app did not decide for this id: it is
            // not the machine the app means, and goes.
            let foreign = reg.nodes.get(&id).is_some_and(|e| {
                reg.desired
                    .get(&id)
                    .is_some_and(|d| d.public_key != e.public_key)
            });
            if connected && foreign {
                if let Some(e) = reg.nodes.get(&id) {
                    e.close();
                }
                continue;
            }
            if reg.desired.contains_key(&id) && now == NodeState::Pending {
                reg.close_waiting(&id);
                continue;
            }
            if connected {
                let queued = if now == NodeState::Approved && was != NodeState::Approved {
                    let grant = reg.nodes[&id].conn.as_ref().expect("connected").grant;
                    reg.take_queued(&id, grant)
                } else {
                    Vec::new()
                };
                let request_ids: Vec<u64> = queued
                    .iter()
                    .map(|_| self.next_request.fetch_add(1, Ordering::Relaxed))
                    .collect();
                let light = reg.light(&id);
                let entry = reg.nodes.get(&id).expect("connected");
                match (was, now) {
                    // A light node is told where it stands, and nothing else.
                    (w, NodeState::Approved) if w != NodeState::Approved && light => {
                        entry.send(wire::event(name::STATE, &StateEvent { state: now }));
                        ok.approved.push(id.clone());
                    }
                    (w, NodeState::Approved) if w != NodeState::Approved => {
                        entry.send(wire::event(name::STATE, &StateEvent { state: now }));
                        entry.send(wire::event(name::POLICY, &policy));
                        for (c, rid) in queued.iter().zip(request_ids) {
                            entry.send(Asked::Command.line(rid, &CommandParams { command: *c }));
                        }
                        ok.approved.push(id.clone());
                    }
                    (NodeState::Approved, NodeState::Approved) if !light => {
                        let old_policy = old.get(&id).map(|d| reg.effective(&id, d));
                        if old_policy != policy {
                            entry.send(wire::event(name::POLICY, &policy));
                            ok.policy.push(id.clone());
                        }
                    }
                    (_, NodeState::Revoked) => {
                        entry.send(wire::event(name::STATE, &StateEvent { state: now }));
                        if let Some(c) = &entry.conn {
                            let _ = c.tx.send(Out::Close);
                        }
                        ok.revoked.push(id.clone());
                    }
                    (NodeState::Approved, NodeState::Pending) => {
                        entry.send(wire::event(name::STATE, &StateEvent { state: now }));
                        ok.pending.push(id.clone());
                    }
                    _ => {}
                }
            }
        }
        reg.prune();
        drop(reg);
        self.changed_who();
        ok
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn queued_commands(&self) -> usize {
        self.lock().queued.values().map(Vec::len).sum()
    }

    fn command_grant(&self, reg: &Reg, id: &str) -> Result<Binding, ApiError> {
        let refused = || ApiError::new(ErrorCode::Unavailable, "current enrollment required");
        let key = reg.decided(id).ok_or_else(refused)?.public_key;
        let grant = self.grants.binding(&key).map_err(|_| refused())?;
        if reg
            .nodes
            .get(id)
            .and_then(|e| e.conn.as_ref())
            .is_some_and(|c| c.grant != grant)
        {
            return Err(refused());
        }
        Ok(grant)
    }

    /// Deliver `command` to machine `id` (module doc).
    pub fn command(&self, id: &str, command: Command) -> Result<CommandOk, ApiError> {
        let mut reg = self.lock();
        match reg.state_of(id) {
            NodeState::Approved => {}
            NodeState::Unknown if !reg.desired.contains_key(id) && !reg.nodes.contains_key(id) => {
                return Err(ApiError::new(
                    ErrorCode::NotFound,
                    format!("no machine {id}"),
                ))
            }
            other => {
                return Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!("machine {id} is {}, not approved", other.as_str()),
                ))
            }
        }
        if reg.light(id) {
            return Err(light_takes_none(id));
        }
        let grant = self.command_grant(&reg, id)?;
        let req = self.next_request.fetch_add(1, Ordering::Relaxed);
        let waiting = match reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut()) {
            Some(conn) => {
                let (tx, rx) = mpsc::sync_channel(1);
                conn.acks.insert(req, tx);
                let line = Asked::Command.line(req, &CommandParams { command });
                let _ = conn.tx.send(Out::Line(line));
                Some(rx)
            }
            None => None,
        };
        let Some(rx) = waiting else {
            let q = reg.queued.entry(id.to_string()).or_default();
            q.retain(|(b, _)| *b == grant);
            if !q.contains(&(grant, command)) {
                q.push((grant, command));
            }
            return Ok(CommandOk {
                delivered: false,
                queued: true,
            });
        };
        drop(reg);
        match rx.recv_timeout(self.limits.ack_timeout) {
            Ok(Ok(_)) => Ok(CommandOk {
                delivered: true,
                queued: false,
            }),
            Ok(Err(e)) => Err(refused_by(id, e)),
            // After dispatch the peer may already have acted. Requeueing
            // here could repeat a restart, or resurrect a revoked request.
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::new(
                ErrorCode::Unavailable,
                format!("machine {id} disconnected before acknowledging the command. Outcome unknown. Check the computer before retrying."),
            )),
            Err(RecvTimeoutError::Timeout) => {
                let mut reg = self.lock();
                if let Some(c) = reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut()) {
                    c.acks.remove(&req);
                }
                Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!(
                        "machine {id} did not acknowledge within {} s. Outcome unknown. Check the computer before retrying.",
                        self.limits.ack_timeout.as_secs()
                    ),
                ))
            }
        }
    }

    /// Every machine known: decided by the app, connected, or seen.
    pub fn list(&self) -> Vec<NodeSummary> {
        let reg = self.lock();
        let mut ids: Vec<&String> = reg.nodes.keys().collect();
        ids.extend(reg.desired.keys().filter(|k| !reg.nodes.contains_key(*k)));
        ids.sort();
        ids.into_iter().map(|id| reg.summary(id)).collect()
    }

    fn known(reg: &Reg, id: &str) -> Result<(), ApiError> {
        if reg.nodes.contains_key(id) || reg.desired.contains_key(id) {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::NotFound,
                format!("no machine {id}"),
            ))
        }
    }

    /// One machine; with `full`, its telemetry and providers document too.
    pub fn get(&self, id: &str, full: bool) -> Result<NodeDetail, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let node = reg.summary(id);
        let e = reg.nodes.get(id);
        Ok(NodeDetail {
            node,
            hello: e.and_then(|e| e.hello.clone()),
            telemetry: e
                .and_then(|e| e.telemetry.as_ref())
                .filter(|_| full)
                .map(|(t, _)| t.clone()),
            telemetry_at: e
                .and_then(|e| e.telemetry.as_ref())
                .filter(|_| full)
                .map(|(_, at)| at.clone()),
            providers: e
                .and_then(|e| e.providers.as_ref())
                .filter(|_| full)
                .map(|(p, _)| p.clone()),
            providers_at: e
                .and_then(|e| e.providers.as_ref())
                .filter(|_| full)
                .map(|(_, at)| at.clone()),
        })
    }

    /// The machine's providers as it last pushed them.
    pub fn providers(&self, id: &str) -> Result<NodeProviders, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let e = reg.nodes.get(id);
        let p = e.and_then(|e| e.providers.clone());
        Ok(NodeProviders {
            id: id.to_string(),
            connected: e.is_some_and(|e| e.conn.is_some()),
            received_at: p.as_ref().map(|(_, at)| at.clone()),
            providers: p.map(|(p, _)| p),
        })
    }

    /// How a verb request to the machine stands, from its roster or its
    /// providers document; None while neither lists it.
    pub fn action(&self, id: &str, request: &str) -> Result<Option<ActionOutcome>, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let e = reg.nodes.get(id);
        let roster = e
            .and_then(|e| e.roster.as_ref())
            .and_then(|(r, _)| r.as_ref());
        let providers = e
            .and_then(|e| e.providers.as_ref())
            .map(|(p, _)| p.as_slice());
        Ok(ActionOutcome::find(request, roster, providers))
    }

    /// The machine's roster of Claude sessions, as it last pushed it.
    pub fn claude_roster(&self, id: &str) -> Result<NodeClaudeRoster, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let r = reg.nodes.get(id).and_then(|e| e.roster.clone());
        Ok(NodeClaudeRoster {
            id: id.to_string(),
            received_at: r.as_ref().map(|(_, at)| at.clone()),
            roster: r.and_then(|(r, _)| r),
        })
    }

    /// One verb on one of the machine's Claude sessions: delivered to a
    /// connected, approved machine that offers `claude.sessions`, and
    /// acknowledged within `ACK_TIMEOUT` — never queued for later, since a
    /// resume that fires when the machine next connects is one nobody is
    /// watching. The outcome rides the machine's roster under `request`.
    pub fn claude_session(
        &self,
        id: &str,
        action: SessionAction,
        session: &str,
    ) -> Result<ClaudeSessionSent, ApiError> {
        let request = crate::util::mint_id();
        self.deliver(
            id,
            Capability::ClaudeSessions,
            "a session verb",
            "Claude is not run there",
            Asked::ClaudeSession,
            &ClaudeSessionParams {
                action,
                id: session.to_string(),
                request: request.clone(),
            },
        )?;
        Ok(ClaudeSessionSent {
            delivered: true,
            request,
        })
    }

    /// One residency verb on one model of one of the machine's providers:
    /// delivered to a connected, approved machine that offers
    /// `providers.residency`, acknowledged within `ACK_TIMEOUT`, never
    /// queued. The outcome rides the machine's providers document under
    /// `request` (`actions`).
    pub fn provider_model(
        &self,
        id: &str,
        params: crate::node::providers::ProviderModelParams,
    ) -> Result<ProviderModelSent, ApiError> {
        self.deliver(
            id,
            Capability::ProvidersResidency,
            "a residency verb",
            "it reads no providers",
            Asked::ProviderModel,
            &params,
        )?;
        Ok(ProviderModelSent {
            delivered: true,
            request: params.request,
        })
    }

    /// Install or update one of the machine's providers to one release:
    /// delivered to a connected, approved machine that offers
    /// `providers.lifecycle`, acknowledged within `ACK_TIMEOUT`, never
    /// queued. It runs for minutes on the machine; its phases ride the
    /// providers document (`lifecycle`), the outcome `actions` under
    /// `request`.
    pub fn provider_install(
        &self,
        id: &str,
        params: crate::node::providers::ProviderInstallParams,
    ) -> Result<ProviderInstallSent, ApiError> {
        self.deliver(
            id,
            Capability::ProvidersLifecycle,
            "an install",
            "it manages no providers",
            Asked::ProviderInstall,
            &params,
        )?;
        Ok(ProviderInstallSent {
            delivered: true,
            request: params.request,
        })
    }

    /// Start or stop one of the machine's providers, delivered as
    /// `provider_install` is; the outcome rides `actions` under `request`.
    pub fn provider_power(
        &self,
        id: &str,
        params: crate::node::providers::ProviderPowerParams,
    ) -> Result<ProviderPowerSent, ApiError> {
        self.deliver(
            id,
            Capability::ProvidersLifecycle,
            "a power verb",
            "it manages no providers",
            Asked::ProviderPower,
            &params,
        )?;
        Ok(ProviderPowerSent {
            delivered: true,
            request: params.request,
        })
    }

    /// The machine's runners document as it last pushed it.
    pub fn runners(&self, id: &str) -> Result<NodeRunners, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let e = reg.nodes.get(id);
        let r = e.and_then(|e| e.runners.clone());
        Ok(NodeRunners {
            id: id.to_string(),
            connected: e.is_some_and(|e| e.conn.is_some()),
            received_at: r.as_ref().map(|(_, at)| at.clone()),
            runners: r.map(|(r, _)| r),
        })
    }

    /// What the machine has (node/inventory/), asked now and handed on: the
    /// registry keeps nothing of it.
    pub fn inventory(&self, id: &str) -> Result<crate::node::inventory::Inventory, ApiError> {
        let said = self.deliver(
            id,
            Capability::Inventory,
            "a look at what it has",
            "an agent before 0.51",
            Asked::Inventory,
            &serde_json::json!({}),
        )?;
        serde_json::from_value(said).map_err(|e| {
            ApiError::new(
                ErrorCode::Unavailable,
                format!("machine {id} answered what is no inventory: {e}"),
            )
        })
    }

    /// One just-in-time GitHub runner on the machine: delivered to a
    /// connected, approved machine that offers `runners`, acknowledged
    /// within `ACK_TIMEOUT`, never queued — its config is a credential
    /// GitHub expects used at once, and nothing here keeps it. The run's
    /// phases ride the machine's runners document under its name.
    pub fn runner_start(
        &self,
        id: &str,
        params: crate::node::runners::RunnerStartParams,
    ) -> Result<RunnerSent, ApiError> {
        self.deliver(
            id,
            Capability::Runners,
            "a runner",
            "its agent runs no GitHub runners on its OS",
            Asked::RunnerStart,
            &params,
        )?;
        Ok(RunnerSent {
            delivered: true,
            name: params.name,
        })
    }

    /// End one of the machine's runners, delivered as `runner_start` is.
    pub fn runner_stop(
        &self,
        id: &str,
        params: crate::node::runners::RunnerStopParams,
    ) -> Result<RunnerSent, ApiError> {
        self.deliver(
            id,
            Capability::Runners,
            "a runner's stop",
            "its agent runs no GitHub runners on its OS",
            Asked::RunnerStop,
            &params,
        )?;
        Ok(RunnerSent {
            delivered: true,
            name: params.name,
        })
    }

    /// Any request, whatever the machine offers: a server that asks what it
    /// should not (tests.rs).
    #[cfg(test)]
    pub(super) fn ask_anyway(&self, id: &str, m: Asked, p: &Value) -> Result<(), ErrorCode> {
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut reg = self.lock();
            let conn = reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut());
            let conn = conn.ok_or(ErrorCode::NotFound)?;
            let req = self.next_request.fetch_add(1, Ordering::Relaxed);
            conn.acks.insert(req, tx);
            let _ = conn.tx.send(Out::Line(m.line(req, p)));
        }
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(r) => r.map(|_| ()).map_err(|e| e.code),
            Err(_) => Err(ErrorCode::Unavailable),
        }
    }

    /// Send request `m` to a connected, approved machine that offers
    /// `capability`, and wait for its answer. `what` names the request in the
    /// errors, `without` says why a machine may lack the capability.
    fn deliver<P: serde::Serialize>(
        &self,
        id: &str,
        capability: Capability,
        what: &str,
        without: &str,
        m: Asked,
        params: &P,
    ) -> Result<Value, ApiError> {
        let mut reg = self.lock();
        match reg.state_of(id) {
            NodeState::Approved => {}
            NodeState::Unknown if !reg.desired.contains_key(id) && !reg.nodes.contains_key(id) => {
                return Err(ApiError::new(
                    ErrorCode::NotFound,
                    format!("no machine {id}"),
                ))
            }
            other => {
                return Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!("machine {id} is {}, not approved", other.as_str()),
                ))
            }
        }
        if reg.light(id) {
            return Err(light_takes_none(id));
        }
        self.command_grant(&reg, id)?;
        let offers = reg
            .nodes
            .get(id)
            .and_then(|e| e.hello.as_ref())
            .is_some_and(|h| h.capabilities.contains(&capability));
        let Some(conn) = reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut()) else {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                format!("machine {id} is not connected; {what} is never kept for later"),
            ));
        };
        if !offers {
            return Err(ApiError::new(
                ErrorCode::Unsupported,
                format!("machine {id} does not offer `{capability}` ({without})"),
            ));
        }
        let req = self.next_request.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        conn.acks.insert(req, tx);
        let _ = conn.tx.send(Out::Line(m.line(req, params)));
        drop(reg);
        // The others are answered before they are done; a look is its answer.
        let looks = if m == Asked::Inventory { 3 } else { 1 };
        let within = self.limits.ack_timeout * looks;
        match rx.recv_timeout(within) {
            Ok(Ok(said)) => Ok(said),
            Ok(Err(e)) => Err(refused_by(id, e)),
            Err(RecvTimeoutError::Disconnected) => Err(ApiError::new(
                ErrorCode::Unavailable,
                format!("machine {id} left before acknowledging it"),
            )),
            Err(RecvTimeoutError::Timeout) => {
                let mut reg = self.lock();
                if let Some(c) = reg.nodes.get_mut(id).and_then(|e| e.conn.as_mut()) {
                    c.acks.remove(&req);
                }
                Err(ApiError::new(
                    ErrorCode::Unavailable,
                    format!(
                        "machine {id} did not acknowledge within {} s",
                        within.as_secs()
                    ),
                ))
            }
        }
    }

    pub fn claude(&self, id: &str) -> Result<NodeClaude, ApiError> {
        let reg = self.lock();
        Self::known(&reg, id)?;
        let c = reg.nodes.get(id).and_then(|e| e.claude.clone());
        Ok(NodeClaude {
            id: id.to_string(),
            received_at: c.as_ref().map(|(_, at)| at.clone()),
            report: c.and_then(|(r, _)| r),
        })
    }

    /// Prometheus text for `/nodes/metrics`: every approved machine's
    /// `daedalus_agent_link_up` (1 while connected) and
    /// `daedalus_agent_link_alert` (1 unless the app turned its alert off;
    /// labelled `node` alone, and there before the machine's first hello
    /// since a restart), and the connected
    /// ones' telemetry and Claude series (telemetry/metrics.rs; the
    /// controller's own Claude is added by metrics_page.rs). Every series carries the
    /// machine's `node` id, `host` and `os` from its hello, and `machine`:
    /// the name the app gave it in `nodes.set_desired`, else its hostname.
    pub fn metrics(&self) -> String {
        /// One approved machine, copied out under the lock: the text is
        /// formatted after it is released, so a scrape never holds up the
        /// links (or an admission) for the time telemetry takes to render.
        struct Row {
            id: String,
            host: String,
            machine: String,
            os: String,
            agent_version: String,
            connected: bool,
            light: bool,
            offer_lemonade: bool,
            telemetry: Option<Telemetry>,
            claude: Option<Report>,
            providers: Option<Vec<ProviderReport>>,
        }
        let (rows, alerts): (Vec<Row>, Vec<(String, bool)>) = {
            let reg = self.lock();
            // Every approved machine's alert switch, hello or not: after a
            // restart a machine that has not connected since has no
            // `link_up`, and Machine Link Down counts it down from its
            // history, so the switch must be there to exclude it.
            let mut alerts: Vec<(String, bool)> = reg
                .desired
                .keys()
                .filter_map(|id| {
                    let d = reg.decided(id)?;
                    (d.state == DesiredState::Approved)
                        .then(|| (id.clone(), d.alert_link && !reg.light(id)))
                })
                .collect();
            alerts.sort();
            let mut ids: Vec<&String> = reg.nodes.keys().collect();
            ids.sort();
            let rows = ids
                .into_iter()
                .filter_map(|id| {
                    let d = reg.decided(id)?;
                    if reg.state_of(id) != NodeState::Approved {
                        return None;
                    }
                    let e = &reg.nodes[id];
                    let h = e.hello.as_ref()?;
                    let connected = e.conn.is_some();
                    Some(Row {
                        id: id.clone(),
                        host: h.hostname.clone(),
                        machine: d.name.clone().unwrap_or_else(|| h.hostname.clone()),
                        os: h.os.clone(),
                        agent_version: h.agent_version.clone(),
                        connected,
                        light: reg.light(id),
                        offer_lemonade: d.offer_lemonade,
                        // A machine that left says nothing but its `link_up`
                        // (below): only a connected one's are copied.
                        telemetry: e
                            .telemetry
                            .as_ref()
                            .filter(|_| connected)
                            .map(|(t, _)| t.clone()),
                        claude: e
                            .claude
                            .as_ref()
                            .filter(|_| connected)
                            .and_then(|(r, _)| r.clone()),
                        providers: e
                            .providers
                            .as_ref()
                            .filter(|_| connected)
                            .map(|(l, _)| l.clone()),
                    })
                })
                .collect();
            (rows, alerts)
        };
        let mut out = String::new();
        // Node ids are 16 hex digits (api/mod.rs `checked_id`): no escaping.
        for (id, on) in &alerts {
            out.push_str(&format!(
                "daedalus_agent_link_alert{{node=\"{id}\"}} {}\n",
                u8::from(*on)
            ));
        }
        for r in &rows {
            let labels = crate::telemetry::Labels {
                node: &r.id,
                host: &r.host,
                machine: &r.machine,
                os: &r.os,
            };
            out.push_str(&format!(
                "daedalus_agent_link_up{{{}}} {}\n",
                labels.render(),
                u8::from(r.connected)
            ));
            if let Some(t) = &r.telemetry {
                let text = if r.light {
                    crate::telemetry::light_metrics_text
                } else {
                    crate::telemetry::metrics_text
                };
                out.push_str(&text(t, &r.agent_version, &labels));
            }
            // A connected machine's Claude, from its last report; a machine
            // that left says nothing (its `link_up` is 0), rather than a
            // state it may no longer be in.
            // A light node runs no Claude and no providers: no series of
            // either, rather than a `claude_up` of 0.
            if r.connected && !r.light {
                out.push_str(&crate::telemetry::claude_text(r.claude.as_ref(), &labels));
                // Its providers likewise: an asleep machine's model server
                // is Machine Link Down's business, not Model Server Down's.
                if let Some(list) = &r.providers {
                    out.push_str(&crate::telemetry::providers_text(
                        list,
                        |k| k == ProviderKind::Lemonade && r.offer_lemonade,
                        &labels,
                    ));
                }
            }
        }
        out
    }

    /// How many machines are connected (admitted).
    pub fn open_connections(&self) -> usize {
        self.lock().connected()
    }

    /// How many connections wait before admission.
    pub fn preauth_connections(&self) -> usize {
        self.preauth_open.load(Ordering::Acquire)
    }
}
