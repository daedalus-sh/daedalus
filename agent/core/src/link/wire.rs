//! The link's wire types: every message between a machine and the
//! controller, as serde writes them, with golden tests pinning each one's
//! exact JSON — the same contract discipline as the local API's wire.rs,
//! whose envelope this reuses: a request `{"id","m","p"}`, an answer
//! `{"id","ok"}` or `{"id","err":{"code","msg"}}`, an event `{"e","p"}`,
//! one per line, at most `MAX_LINE` bytes.
//!
//! ```text
//! node → {"id":1,"m":"hello","p":{"proto":1,"node_id":"…","agent_version":"0.14.0",…}}
//! ctl  ← {"id":1,"ok":{"proto":1,"node_id":"…","state":"pending","controller":{…},"policy":null}}
//! ctl  ← {"e":"state","p":{"state":"approved"}}
//! ctl  ← {"e":"policy","p":{"awake_hold":true,"claude_remote_control":true}}
//! node → {"e":"status","p":{…}}   {"e":"telemetry","p":{…}}   {"e":"claude","p":{…}}
//! ctl  ← {"id":7,"m":"command","p":{"command":"claude_restart"}}
//! node → {"id":7,"ok":{"accepted":true}}
//! node → {"e":"claude_roster","p":{…}}
//! ctl  ← {"id":8,"m":"claude_session","p":{"action":"resume","id":"<uuid>","request":"<16 hex>"}}
//! node → {"id":8,"ok":{"accepted":true}}
//! ctl  ← {"id":9,"m":"provider_model","p":{"kind":"lemonade","action":"load","model":"…","pinned":false,"replacing":null,"request":"<16 hex>"}}
//! node → {"id":9,"ok":{"accepted":true}}
//! ctl  ← {"id":11,"m":"provider_install","p":{"request":"<16 hex>","kind":"lemonade","version":"v2026.40.0","url":"https://github.com/lemonade-sdk/…","size":…,"sha256":"<64 hex>"}}
//! ctl  ← {"id":12,"m":"provider_power","p":{"request":"<16 hex>","kind":"lemonade","wanted":"stop"}}
//! ctl  ← {"id":10,"m":"rotate","p":{"new_public_key":"<64 hex>","signature":"<128 hex>"}}
//! node → {"id":10,"ok":{"accepted":true}}      (re-pinned; it reconnects under the new key)
//! node → {"id":2,"m":"leave","p":{}}              (logging out; enroll.rs)
//! ctl  ← {"id":2,"ok":{}}                        (the app hears nodes.left; the node closes)
//! node → {"id":3,"m":"policy_request","p":{"awake_hold":false}}   (settings.rs)
//! ctl  ← {"id":3,"ok":{"accepted":true}}         (the app hears nodes.policy_request)
//! both → {"e":"hb"}
//! ```
//!
//! The protocol version (`PROTO`) rides the first request, `hello`; a
//! controller that speaks another answers `version` with the one it does,
//! and the machine says so on its status page and retries at the slowest
//! step. Fields a side does not know are ignored everywhere on this link:
//! the two ends are released separately (the box's with the lock bump, a
//! machine's when it updates), so an addition must never break the other.

use serde::{Deserialize, Serialize};

/// The link protocol this agent speaks.
pub const PROTO: u32 = 1;

/// The methods and events, all of them.
pub mod name {
    /// node → controller, the first request.
    pub const HELLO: &str = "hello";
    /// A phone's first word on a connection that then carries a request to
    /// an app of the home, and its answer, as they are (stream.rs).
    pub const VISIT: &str = "visit";
    /// controller → node: a one-shot instruction, acknowledged.
    pub const COMMAND: &str = "command";
    /// both ways, every `HEARTBEAT`.
    pub const HB: &str = "hb";
    /// node → controller: the status document (`shared::StatusDocument`).
    pub const STATUS: &str = "status";
    /// node → controller: the full telemetry document.
    pub const TELEMETRY: &str = "telemetry";
    /// node → controller: the session's full Claude report, or null.
    pub const CLAUDE: &str = "claude";
    /// node → controller: the providers on the machine.
    pub const PROVIDERS: &str = "providers";
    /// node → controller: the session's roster of Claude sessions, or null.
    pub const CLAUDE_ROSTER: &str = "claude_roster";
    /// controller → node: one verb on one Claude session, acknowledged.
    pub const CLAUDE_SESSION: &str = "claude_session";
    /// controller → node: one residency verb on one model, acknowledged;
    /// the outcome rides the next `providers` document (providers/).
    pub const PROVIDER_MODEL: &str = "provider_model";
    /// controller → node: install or update a provider to one release,
    /// acknowledged; it runs for minutes, and its phases and outcome ride
    /// the `providers` documents that follow (providers/install.rs).
    pub const PROVIDER_INSTALL: &str = "provider_install";
    /// controller → node: start or stop a provider, acknowledged; the
    /// outcome rides the next `providers` document.
    pub const PROVIDER_POWER: &str = "provider_power";
    /// node → controller: the GitHub Actions runners on the machine — what
    /// it may run, the release it holds, and its runs (node/runners/).
    pub const RUNNERS: &str = "runners";
    /// controller → node: run one just-in-time GitHub Actions runner, for
    /// one job, acknowledged; its phases ride the `runners` documents that
    /// follow, under the runner's name.
    pub const RUNNER_START: &str = "runner_start";
    /// controller → node: end one runner and remove what it left,
    /// acknowledged; the outcome rides the next `runners` document.
    pub const RUNNER_STOP: &str = "runner_stop";
    /// controller → node: what this computer has (node/inventory/), answered
    /// with it. Asked while somebody looks; neither side keeps it.
    pub const INVENTORY: &str = "inventory";
    /// controller → node: a tool that is there already is updated by the
    /// installer that brought it, acknowledged; the outcome rides the `status`
    /// documents that follow.
    pub const TOOL_UPDATE: &str = "tool_update";
    /// controller → node: where the machine stands.
    pub const STATE: &str = "state";
    /// controller → node: its key hands over to a new one — the statement
    /// signed by the key the node trusts (rotation.rs), acknowledged once
    /// the node has re-pinned.
    pub const ROTATE: &str = "rotate";
    /// controller → node: the box's policy for it.
    pub const POLICY: &str = "policy";
    /// node → controller: this machine logs out (enroll.rs) and asks to be
    /// forgotten; acknowledged, then the app hears `nodes.left`.
    pub const LEAVE: &str = "leave";
    /// node → controller: the machine's user asks the box to change one of
    /// its settings (`PolicyRequest`); acknowledged once the app was told
    /// (`nodes.policy_request`). The change is real only when the box's
    /// next `policy` carries it.
    pub const POLICY_REQUEST: &str = "policy_request";
    /// node → controller: an approved machine asks for a WireGuard tunnel of
    /// its own to the box, for the key it made (`TunnelRequest`); answered
    /// with where the link is inside it and the peer the box made.
    pub const TUNNEL: &str = "tunnel";
    /// node → controller: an approved machine asks for the code that lets
    /// another one join, or whether there could be one; answered with it.
    pub const MEETING: &str = "meeting";
    /// node → controller: an approved machine asks how its home is called by
    /// the direct line, with its own address there; answered with the home's
    /// note, relay and pass, or nothing while the home has no line.
    pub const LINE: &str = "line";
    /// node → controller: which list of who belongs the computer holds;
    /// answered with the newer one (daedalus_core::who). As an event, the
    /// home's: there is a newer one. Said before `hello` it is all there is.
    pub const WHO: &str = "who";
    /// Either way: one integration's own message (`IntegrationMessage`). An
    /// event from the machine; a request from the controller, answered with
    /// whatever the integration's reader says.
    pub const INTEGRATION: &str = "integration";
}

/// `tunnel`'s parameters: the public half of the WireGuard key the machine
/// just made. The private half stays there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TunnelRequest {
    pub public_key: String,
}

/// `policy_request`'s parameters: the settings a machine's own user may ask
/// the box to change, each an absolute value, so a retry or a replay changes
/// nothing twice. Nothing else of the policy is the machine's to ask for:
/// its names, its providers and its address are grants to it, and santree
/// may only be turned OFF here — turning it on grants a shell on the box,
/// which an admin does in the browser (settings.rs). Exact: an unknown key
/// is refused.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub awake_hold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_remote_control: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub santree: Option<bool>,
}

impl PolicyRequest {
    /// At least one setting, and santree only ever off.
    pub fn check(&self) -> Result<(), String> {
        if self.awake_hold.is_none()
            && self.claude_remote_control.is_none()
            && self.santree.is_none()
        {
            return Err("a policy request names at least one setting".into());
        }
        if self.santree == Some(true) {
            return Err("santree is turned on from Daedalus, not from the machine".into());
        }
        Ok(())
    }
}

/// Where a machine stands with the box: what the app decided, or pending
/// while it has decided nothing. `Unknown` is the controller's word, in its
/// own API, for a key it has seen but that is neither connected nor in the
/// app's set (controller/link/); a machine is never told it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    Pending,
    Approved,
    Revoked,
    Unknown,
}

impl NodeState {
    pub fn as_str(self) -> &'static str {
        match self {
            NodeState::Pending => "pending",
            NodeState::Approved => "approved",
            NodeState::Revoked => "revoked",
            NodeState::Unknown => "unknown",
        }
    }
}

/// What kind of node a machine is. An `agent` is the service this
/// repository releases: it takes the box's policy and its commands. A
/// `light` node — the iOS app — is on the link only while its app is open
/// and reports its telemetry: it runs no Claude, no providers and no
/// session host, so the controller sends it no policy and no command, and
/// its absence never alerts (controller/link/). `unknown`: a newer peer's
/// word.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Agent,
    Light,
    #[serde(other)]
    Unknown,
}

/// What an agent offers, from its role and config (api/mod.rs
/// `capabilities`): a method whose capability is absent answers
/// `unsupported`. `unknown`: a newer machine's word, read in its hello.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    /// Claude remote control runs in the user's session (`claude.status`,
    /// `claude.restart`).
    #[serde(rename = "claude.remote_control")]
    ClaudeRemoteControl,
    /// The agent keeps the tools of the home's list and finds those that are
    /// there already (`nodes.tool_update`).
    #[serde(rename = "tools")]
    Tools,
    /// The roster of Claude sessions and their verbs.
    #[serde(rename = "claude.sessions")]
    ClaudeSessions,
    #[serde(rename = "telemetry.full")]
    TelemetryFull,
    #[serde(rename = "telemetry.minimal")]
    TelemetryMinimal,
    /// A machine reads its providers and drives their residency for the box.
    #[serde(rename = "providers.residency")]
    ProvidersResidency,
    /// A machine installs, updates, starts and stops its providers for the
    /// box (`nodes.provider_install`, `nodes.provider_power`).
    #[serde(rename = "providers.lifecycle")]
    ProvidersLifecycle,
    /// A machine runs just-in-time GitHub Actions runners for the box
    /// (`nodes.runner_start`, `nodes.runner_stop`): offered where the
    /// agent has them for its OS.
    #[serde(rename = "runners")]
    Runners,
    /// A machine answers what it has: its open ports, DNS, SSH, shares and
    /// what starts by itself (`nodes.inventory`), where its `allow` says so.
    #[serde(rename = "inventory")]
    Inventory,
    /// The controller listens for machines (`nodes.*`).
    #[serde(rename = "nodes")]
    Nodes,
    /// The controller reaches the root helper (`root.*`).
    #[serde(rename = "root")]
    Root,
    /// The controller follows a session host (`santree.status`).
    #[serde(rename = "santree")]
    Santree,
    /// The controller holds its link key (`controller.rotate`).
    #[serde(rename = "controller")]
    Controller,
    /// The controller is the writer of `site/nodes.json`
    /// (`nodes.write_file`): nix turned it on and the root helper is named.
    #[serde(rename = "nodes.file")]
    NodesFile,
    /// The controller keeps the site draft (`site.draft.*`, wave 6.5.3):
    /// nix turned it on and named the store.
    #[serde(rename = "site.draft")]
    SiteDraft,
    /// The controller runs Apply (`apply.run`, wave 6.5.4): nix made it the
    /// owner, beside the draft in its store and the app's legacy socket.
    #[serde(rename = "apply.runner")]
    ApplyRunner,
    /// The controller keeps the update queue, runs and lists (`updates.*`,
    /// wave 6.7.3): nix moved them to its store.
    #[serde(rename = "updates.store")]
    UpdatesStore,
    #[serde(rename = "unknown", other)]
    Unknown,
}

impl std::fmt::Display for Capability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        crate::util::wire_name(self, f)
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TelemetryLevel {
    #[default]
    Full,
    Minimal,
    Off,
}

/// The three verbs on one session (sessions/).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionAction {
    /// `claude --resume <uuid>` in a job of its own.
    Resume,
    /// End a session this agent resumed, or a running background agent.
    Stop,
    /// `claude rm <short id>`: a background agent's record.
    Remove,
}

impl SessionAction {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionAction::Resume => "resume",
            SessionAction::Stop => "stop",
            SessionAction::Remove => "remove",
        }
    }
}

/// Whether the provider should run.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerWanted {
    Start,
    Stop,
}

impl std::fmt::Display for PowerWanted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        crate::util::wire_name(self, f)
    }
}

/// What a machine is, in `hello`'s facts.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HelloFacts {
    pub os_name: String,
    pub os_version: String,
    pub cpu: String,
    pub memory_bytes: Option<u64>,
    /// The model, as the device names it ("iPhone17,1"): a light node's,
    /// so a pending phone can be told from another before it may push
    /// telemetry. Absent from an agent's hello, whose telemetry carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
}

/// `hello`: who the machine is. Its key is the TLS client certificate's;
/// `node_id` must be that key's, or the controller refuses the connection.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub proto: u32,
    pub node_id: String,
    pub agent_version: String,
    /// "windows", "macos", "linux"; a light node: "ios", "ipados".
    pub os: String,
    pub arch: String,
    pub hostname: String,
    pub mac: Option<String>,
    pub lan_ip: Option<String>,
    pub facts: HelloFacts,
    /// What the agent offers (`api::capabilities` for its role).
    pub capabilities: Vec<Capability>,
    /// How much telemetry it reads.
    pub telemetry: TelemetryLevel,
    /// What kind of node it is; absent means an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<NodeKind>,
}

// ── Integrations ─────────────────────────────────────────────────────────

/// The most one message's body takes as JSON: well inside a line, and room
/// for one part of a picture (`MAX_SCREEN_DATA`).
pub const MAX_INTEGRATION_BODY: usize = 900 * 1024;

/// One message of an integration: which, the version of its messages, and
/// what it says. The link reads the first two and the size; the body is the
/// integration's own, which checks it. A body that is `{"picture":
/// ScreenPart}` is one part of a picture of its window.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationMessage {
    /// Its module id.
    pub integration: String,
    pub version: u32,
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub body: serde_json::Value,
}

impl IntegrationMessage {
    /// The link's half of the check, against the version this side speaks.
    pub fn check(&self, version: u32) -> Result<(), String> {
        if self.version != version {
            return Err(format!(
                "version {} of the integration's messages, not {version}",
                self.version
            ));
        }
        let size = serde_json::to_string(&self.body).map_or(usize::MAX, |s| s.len());
        if size > MAX_INTEGRATION_BODY {
            return Err(format!("{size} bytes is too large a message"));
        }
        Ok(())
    }
}

/// One part of one picture of an integration's window, taken every few
/// seconds while its game runs; it travels as its message's `picture`. A
/// picture is a JPEG at the window's own size, base64 encoded and cut into
/// `parts` lines, because one picture can be more than a line holds
/// (`MAX_SCREEN_DATA` each). Parts of one picture share its `id` and travel
/// together, in order; the controller keeps none of them and the app keeps
/// only the newest whole picture.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenPart {
    /// The picture: counts up within one run of the taker.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub id: u64,
    /// This part's place, from 0, and how many the picture has.
    pub part: u32,
    pub parts: u32,
    /// When it was taken, RFC 3339.
    pub at: String,
    /// The picture's size in pixels.
    pub width: u32,
    pub height: u32,
    /// Which window it shows (`game`).
    pub window: String,
    /// This part of the base64 JPEG.
    pub data: String,
}

/// The most base64 one part carries: well inside a line.
pub const MAX_SCREEN_DATA: usize = 700 * 1024;
/// The most parts one picture has (about 5.6 MB of JPEG).
pub const MAX_SCREEN_PARTS: u32 = 8;

impl ScreenPart {
    pub fn check(&self) -> Result<(), String> {
        if self.parts == 0 || self.parts > MAX_SCREEN_PARTS || self.part >= self.parts {
            return Err(format!(
                "a picture is 1 to {MAX_SCREEN_PARTS} parts, this one's place among them"
            ));
        }
        if self.data.is_empty() || self.data.len() > MAX_SCREEN_DATA {
            return Err(format!(
                "a picture's part carries 1 to {MAX_SCREEN_DATA} bytes"
            ));
        }
        if !self
            .data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        {
            return Err("a picture's part is base64".into());
        }
        if self.width == 0 || self.height == 0 || self.width > 16_384 || self.height > 16_384 {
            return Err("a picture is 1 to 16384 pixels a side".into());
        }
        if self.at.len() > 64
            || self.window.is_empty()
            || self.window.len() > 32
            || !self.window.bytes().all(|b| b.is_ascii_lowercase())
        {
            return Err("a picture's clock or window name is malformed".into());
        }
        Ok(())
    }
}

/// The longest `hello` line the controller reads before a key is admitted.
pub const MAX_HELLO_LINE: usize = 16 * 1024;
/// The longest hostname a `hello` may carry, in bytes.
pub const MAX_HOSTNAME: usize = 253;

/// A token: letters, digits and `.`, `_`, `+`, `-`, at most `max` bytes.
fn token(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.is_empty()
        || s.len() > max
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
    {
        return Err(format!("{what} is not a short token"));
    }
    Ok(())
}

/// Text a person reads: no control characters, at most `max` bytes.
fn text(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.len() > max || s.chars().any(char::is_control) {
        return Err(format!(
            "{what} is longer than {max} bytes or has control characters"
        ));
    }
    Ok(())
}

/// `aa:bb:cc:dd:ee:ff`, either case.
fn mac_ok(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Hello {
    /// The bounds the controller holds an unauthenticated `hello` to — what
    /// it keeps in memory and what the app renders. A hostname may be a
    /// Mac's own name ("Santiago’s MacBook Pro"), so it is text, not an RFC
    /// 1123 label: at most `MAX_HOSTNAME` bytes, trimmed, without control
    /// characters.
    pub fn check(&self) -> Result<(), String> {
        if self.node_id.len() != 16 || !self.node_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("node_id is not sixteen hex characters".into());
        }
        text("hostname", &self.hostname, MAX_HOSTNAME)?;
        if self.hostname.trim().is_empty() || self.hostname.trim() != self.hostname {
            return Err("hostname is empty or padded".into());
        }
        token("agent_version", &self.agent_version, 64)?;
        token("os", &self.os, 64)?;
        token("arch", &self.arch, 64)?;
        if let Some(m) = &self.mac {
            if !mac_ok(m) {
                return Err("mac is not six hex pairs joined by `:`".into());
            }
        }
        if let Some(ip) = &self.lan_ip {
            if ip.parse::<std::net::Ipv4Addr>().is_err() {
                return Err("lan_ip is not an IPv4 address".into());
            }
        }
        if self.capabilities.len() > 32 {
            return Err("more than 32 capabilities".into());
        }
        text("facts.os_name", &self.facts.os_name, 256)?;
        text("facts.os_version", &self.facts.os_version, 256)?;
        text("facts.cpu", &self.facts.cpu, 256)?;
        if let Some(m) = &self.facts.model {
            text("facts.model", m, 256)?;
        }
        Ok(())
    }
}

/// The controller as a machine is told it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerId {
    pub version: String,
    pub hostname: String,
    pub fingerprint: String,
}

/// `hello`'s answer. `policy` is the app's for an approved machine and null
/// otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub proto: u32,
    pub node_id: String,
    pub state: NodeState,
    #[serde(default)]
    pub controller: ControllerId,
    #[serde(default)]
    pub policy: Option<Policy>,
    /// For a machine that waits for its first approval: 32 random bytes, hex,
    /// drawn after it proved its key. Both sides make the six digits to
    /// compare from it (`pairing_code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<String>,
    /// Where the box's pages are, `https://host`: what a machine's "Open
    /// Daedalus" opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_url: Option<String>,
    /// Where each job of the home lives, told to an approved computer, which
    /// keeps it (node/link.rs). Since 0.48; `controller` above is what an older
    /// one reads, and goes with the next release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<crate::jobs::JobHome>,
}

/// What the box wants of a machine: the app's decision, sent by the
/// controller with `hello`'s answer and as the `policy` event. The defaults
/// stand until the controller has approved the machine; there is no local
/// copy.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Policy {
    /// Hold the machine awake (the agent's first job; off means the box
    /// decided this machine may sleep).
    pub awake_hold: bool,
    /// Run `claude remote-control` in the user's session.
    pub claude_remote_control: bool,
    /// The directory the server runs in; empty means the session picks the
    /// most recently used trusted project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_workdir: Option<String>,
    /// What the box wants of the providers on this machine: the port to
    /// look for each on, its pinned release, whether it runs and starts on
    /// its own. Absent when it names none.
    #[serde(default, skip_serializing_if = "ProvidersPolicy::is_empty")]
    pub providers: ProvidersPolicy,
    /// santree on this machine may open its projects on the box: the
    /// agent's santree socket pipes it to the session host (santree.rs).
    /// The app's toggle; absent means off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub santree: bool,
    /// Where the session host is and the key it proves: the controller's to
    /// fill, and only while `santree` is on (registry.rs `effective`).
    /// Strings, checked where they are used (`SessionHost::checked`), so a
    /// kept policy with a bad one still parses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_host: Option<SessionHost>,
    /// GitHub Actions runners on this machine: whether it may run them, how
    /// many at once, and the runner release it holds ready. Absent means
    /// none: a runner executes a repository's code as the machine's user.
    #[serde(default, skip_serializing_if = "RunnersPolicy::is_off")]
    pub runners: RunnersPolicy,
    /// The agent release the box applies on this machine, `<semver>`
    /// without the tag's `agent-v` (`0.40.0`); wave 6.3.8. From 0.40.0 the
    /// machine keeps the newest signed release ready and installs one only
    /// when this names it: absent or this agent's version, nothing is
    /// installed; newer, exactly that release; older, nothing (an update
    /// never downgrades, and the box refuses to store one). Only a release
    /// whose manifest is signed with a key it trusts (node/update/). An
    /// agent at 0.39.x reads it as a pin: absent, it installs
    /// the newest by itself; present, exactly that release. The machine's
    /// own `updates = "report"` still wins: then it is only reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_pin: Option<String>,
    /// The integrations the box wants read here, by module id. A list of
    /// what is on: absent, none. The machine leaves out what its `allow`
    /// refuses and what it does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub integrations: Vec<String>,
    /// This machine's lines of the home's list of tools. Absent: the home says
    /// nothing of them (one from before the list, or `allow` refuses it), and
    /// nothing here changes. Empty: it is to have none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<WantedTool>>,
}

/// One tool a machine is to have. It names no address: the machine asks at the
/// one in its own file of the tool, and refuses a fingerprint its maker does
/// not publish.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WantedTool {
    pub tool: String,
    pub version: String,
    /// Each system's build, by its name in the tool's file.
    pub builds: std::collections::BTreeMap<String, ToolPrint>,
    /// A person handed over the copy that was there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub take_over: bool,
}

/// A build's fingerprint.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPrint {
    pub sha256: String,
    pub size: u64,
}

/// `tool_update`'s parameters. `path` is one the machine reported; it runs
/// nothing for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolUpdateParams {
    pub request: String,
    pub tool: String,
    pub path: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The session host as a machine is told it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionHost {
    /// `host:port`.
    pub address: String,
    /// Its raw ed25519 key, 64 hex characters: what the agent pins.
    pub public_key: String,
}

impl SessionHost {
    /// The address and the key, checked: `host:port` of at most 255 bytes,
    /// and 32 bytes of hex.
    pub fn checked(&self) -> Result<(&str, [u8; 32]), String> {
        if self.address.len() > 255 || !crate::util::valid_host_port(&self.address) {
            return Err(format!(
                "the session host's address {:?} is not host:port",
                self.address
            ));
        }
        let key = crate::identity::parse_public_key(&self.public_key)
            .map_err(|e| format!("the session host's key: {e}"))?;
        Ok((&self.address, key))
    }
}

/// The providers half of the policy, one optional entry per kind.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ProvidersPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lemonade: Option<ProviderPolicy>,
}

impl ProvidersPolicy {
    pub fn is_empty(&self) -> bool {
        self.lemonade.is_none()
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ProviderPolicy {
    /// The port the provider answers on; None means the kind's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The release the box pins. Nothing installs it but `provider_install`,
    /// which the agent refuses for any other release while one is pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<ProviderPin>,
    /// Run it, or not: the agent starts it again when it is found stopped —
    /// unless its user stopped it (`manual_off`) — and stops it when this
    /// turns to `stop`. None leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<PowerWanted>,
    /// Start it with the user's logon (Windows) or the machine's boot, kept
    /// so by the agent. None leaves the startup as the install made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_on: Option<bool>,
    /// Every origin a browser may write to it from, as the box names the
    /// machine (its LAN name, its address, its published hostname). The
    /// agent keeps the server's own setting equal to it, so it REPLACES the
    /// server's same-origin rule: an origin missing here is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_origins: Vec<String>,
    /// Its home asks it over this computer's line alone, so the server answers
    /// this computer and not its network, where it would ask nobody for a key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_here: bool,
}

/// The runners half of the policy (node/runners/).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RunnersPolicy {
    /// The machine may run runners. Off, it refuses `runner_start` and
    /// keeps no release.
    pub enabled: bool,
    /// How many run at once; 0 means one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub parallel: u8,
    /// The release of GitHub's runner for this machine's OS and processor,
    /// as the box resolved it: downloaded when it changes and unpacked
    /// afresh for every run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<ProviderPin>,
}

impl RunnersPolicy {
    pub fn is_off(&self) -> bool {
        !self.enabled && self.pin.is_none() && self.parallel == 0
    }

    /// How many runners may run at once: 1 to `MAX_PARALLEL_RUNNERS`.
    pub fn slots(&self) -> usize {
        usize::from(self.parallel).clamp(1, MAX_PARALLEL_RUNNERS)
    }
}

/// The most runners one machine runs at once, whatever its policy says.
pub const MAX_PARALLEL_RUNNERS: usize = 4;

fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// One release of a provider or of GitHub's runner, as the box resolved it
/// for this machine's OS: the release, its asset and the asset's digest.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ProviderPin {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            awake_hold: true,
            claude_remote_control: true,
            claude_workdir: None,
            providers: ProvidersPolicy::default(),
            santree: false,
            session_host: None,
            runners: RunnersPolicy::default(),
            agent_pin: None,
            integrations: Vec::new(),
            tools: None,
        }
    }
}

/// The `state` event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateEvent {
    pub state: NodeState,
}

/// The one-shot instructions the controller sends a machine.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// The updater looks for a newer release now.
    CheckUpdate,
    /// The session restarts `claude remote-control` (ends its sessions).
    ClaudeRestart,
}

/// `command`'s parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandParams {
    pub command: Command,
}

/// `claude_session`'s parameters: the verb, its selector (`id`: a session
/// uuid or a background agent's short id) and the request id the
/// controller minted, under which the machine's roster reports the outcome
/// (`actions`). Exact: nothing else rides it, least of all a path or a flag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeSessionParams {
    pub action: SessionAction,
    pub id: String,
    pub request: String,
}

/// `rotate`'s parameters: the controller's new key, and the key the node
/// trusts vouching for it (identity.rs `sign_rotation`), both hex. Exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotateParams {
    pub new_public_key: String,
    pub signature: String,
}

/// `command`'s answer: the machine took the instruction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Accepted {
    pub accepted: bool,
}

pub use crate::ipc::rpc::Incoming;

/// A request as a line (no newline).
pub fn request<P: Serialize>(id: u64, m: &str, p: &P) -> String {
    #[derive(Serialize)]
    struct R<'a, P> {
        id: u64,
        m: &'a str,
        p: &'a P,
    }
    serde_json::to_string(&R { id, m, p }).expect("a request serialises")
}

/// An event as a line (no newline).
pub fn event<P: Serialize>(e: &str, p: &P) -> String {
    #[derive(Serialize)]
    struct E<'a, P> {
        e: &'a str,
        p: &'a P,
    }
    serde_json::to_string(&E { e, p }).expect("an event serialises")
}

/// The heartbeat line.
pub const HB_LINE: &str = r#"{"e":"hb"}"#;
