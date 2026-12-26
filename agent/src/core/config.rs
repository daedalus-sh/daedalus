//! Where the agent keeps things, and the few knobs it has.
//!
//! `install` writes config.toml once with the defaults below; after that the
//! file is the operator's. Every field has a default so a missing file or a
//! missing key never stops the service — a machine that lost its config
//! still stays awake, which is the one job. Keys the agent no longer knows
//! are ignored.
//!
//! The knobs, with their defaults:
//!
//! ```toml
//! log_level = "info"
//! search_domains = []         # more domains to ask where the settings live
//! updates = "self"            # self | report | nix
//! holds = []                  # the jobs this computer does for the home
//! telemetry = "full"          # full | minimal | off
//! data_dir = "…"              # where state, identity and logs live; absent = the OS default
//! settings_address = "…"      # the computer that keeps the settings, host:port; absent = its DNS record
//! settings_key = "…"          # its key's fingerprint; absent = unpaired
//! app_url = "…"               # the box's app, as the box last said it (node/link.rs): what "Open Daedalus" opens
//!
//! [controller]                # read only where `holds` has "settings"; nix writes it
//! claude_remote_control = false   # run Claude remote control on the box
//! claude_workdir = "…"        # where; absent = the most recent trusted project
//! claude_unit = "…"           # its transient user unit; absent = daedalus-claude-rc
//! listen = "0.0.0.0:7788"     # where machines' links are accepted; absent = none are
//! metrics_listen = "192.168.0.2:7787"  # the metrics page (metrics_page.rs); absent = none
//! advertise = ["box.lan:7788"]  # what machines should dial (one or a list), for the app
//! ```
//!
//! **Two names for one release.** Until 0.48 the two were called
//! `controller_address` and `controller_pin`, and `holds` was
//! `mode = "controller"`. This agent reads both and writes both: an update
//! that is rolled back finds its own names. Where both are there the old one
//! wins, since only an older agent leaves them apart. The next release stops
//! writing the old names and takes them out.
//!
//! `settings_address` and `settings_key` are a machine's way to the
//! controller (node/link.rs), the only party it talks to: `install
//! --at` and `--key` write them, into a file that exists too, and
//! so does `pair` (pair.rs). Without an address the machine asks DNS for
//! the controller's SRV record; without a pin it is unpaired and connects
//! nowhere, and the status page and the tray say so (node/link.rs). A pin that is not a fingerprint
//! does not stop the agent: the link says so on the status page and the
//! hold goes on.
//!
//! `holds` names the jobs this computer does for the home (core/src/jobs.rs)
//! and, with `updates`, decides which parts of the agent run; role.rs has the
//! table.
//! `telemetry` decides how much of the machine is read and reported:
//! `full` is everything telemetry.rs lists; `minimal` is the machine and
//! how it is doing — make, model, firmware, OS, processor, memory, volumes,
//! GPUs, temperatures, network, battery and what could not be
//! read — and never reads the drives (their serials and SMART), the
//! services, the browsers, the installed applications or the OS's pending
//! updates; processes are sampled for the count, but the list is not
//! reported (`Telemetry::minimal`); `off` reads nothing, so the page's
//! `telemetry` is null and the controller has no telemetry series for it. The
//! providers (providers/) are read whatever the level: the gateway needs
//! them. `updates` decides whether a
//! newer release is installed: `self` installs it, `report` only says on
//! the status page that one is available, `nix`: nix builds, configures and
//! moves this agent.
//! `allow` names what this machine accepts from the box — Claude sessions,
//! remote control, runners, model hosting, santree, the game readers,
//! screenshots — and is the machine's bound on the box's policy and
//! commands; its entries, and how a refusal shows, are allow.rs's. Absent,
//! everything is allowed.
//! How Claude remote control runs is not a knob: always as a job of the OS
//! that outlives the agent (jobs/). `install` writes the first five keys, and the controller's two when it
//! is given them.
//!
//! `[controller]` is the box's own policy. A node takes its policy from the
//! controller over the link; the controller has no one above it, so what
//! nix writes here stands in for it: whether Claude remote control runs (off
//! unless this says so — the box must never start a second Claude by
//! surprise) and where (`claude_workdir`, an absolute path). A controller
//! never holds the machine awake
//! (role.rs). `claude_unit` names Claude's transient user unit, so nix can
//! pick one that cannot collide with a unit the box already runs; without
//! it the controller uses the node's name (`claude_unit_name`).
//!
//! On a node the table is ignored, except that it must parse: a key it
//! does not know, or a value that is not what its key takes — a path that
//! is not absolute, an address that is not host:port — is an error in
//! every mode, so a typo in what nix writes fails loudly instead of leaving
//! a default in place. So is a `log_level` that is not a filter.
//!
//! The data directory is `C:\ProgramData\daedalus-agent` on Windows,
//! `/Library/Application Support/daedalus-agent` on macOS and
//! `/var/lib/daedalus-agent` on Linux (`os::default_data_dir`), with the
//! logs in its `logs/`. Two ways to move it, strongest first:
//!
//! - `DAEDALUS_AGENT_DATA_DIR` in the environment moves everything,
//!   config.toml included — for `serve` and development only (a Linux user
//!   run, a test machine). It moves only the process that has it: the SCM,
//!   launchd, the tray's Run key and `sudo` do not carry a shell's
//!   environment, so `install` and `uninstall` refuse to run while it is
//!   set rather than configure a service that would read elsewhere.
//! - `data_dir` in config.toml moves state, identity and logs — config.toml
//!   itself is always read from the default directory, since it cannot name
//!   where it is. This is the knob for an installed agent.
//!
//! Both must be absolute paths: a relative one would resolve against
//! whatever directory the process started in (System32 for a service, /
//! under launchd), and `load_or_default` refuses it with a message saying
//! so.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::core::paths::{
    claude_unit_name, config_path, env_data_dir, last_policy, non_empty, DATA_DIR_ENV,
};
use anyhow::{bail, Context, Result};
use daedalus_core::jobs::Job;
use serde::{Deserialize, Serialize};

/// The GitHub repository whose `agent-v<semver>` releases this agent
/// follows. Not a knob: every release is verified against the key compiled
/// into this binary (update.rs), so another feed would need another build.
pub const DEFAULT_REPO: &str = daedalus_names::REPO;

/// `allow_version` as this agent writes it: 2 since `state`, `apps`, `awake`
/// and `updates` are names of the list.
pub const ALLOW_VERSION: u32 = 2;

/// What the box decides — holding the machine awake, Claude remote control
/// and its directory, provider ports — is not here: it is the box's policy
/// (link/wire.rs `Policy`), with Remote Control off on an unpaired Mac.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, remote = "Self")]
pub struct Config {
    /// `info` by default; `debug` for a bug report.
    pub log_level: LogLevel,
    /// Search domains to ask for the record (discover.rs) besides the ones DHCP handed the adapters.
    pub search_domains: Vec<String>,
    /// Whether a newer release is installed, or only reported
    /// (`Config::self_update_off`).
    pub updates: UpdateMode,
    /// Where the computer that keeps the settings is, `host:port`, for the
    /// link (node/link.rs); absent means its DNS record (discover.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_address: Option<String>,
    /// The fingerprint of that computer's key (identity.rs `fingerprint`);
    /// without it this one is unpaired and trusts nobody (node/link.rs).
    /// `install --key` and `pair` write it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_key: Option<String>,
    /// The names before 0.48 (module doc): read into the ones above, and
    /// written beside them. Nothing else looks at these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) controller_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) controller_pin: Option<String>,
    #[serde(skip_serializing)]
    pub(crate) mode: Mode,
    /// The box's app, `https://host[:port]`, as the box last named it over
    /// the link: what the menu opens. Nothing dials it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_url: Option<String>,
    /// The jobs this computer does for the home; none on most.
    #[serde(skip_serializing_if = "is_default")]
    pub holds: Vec<Job>,
    /// How much of the machine the agent reads and reports (module doc).
    #[serde(skip_serializing_if = "is_default")]
    pub telemetry: TelemetryLevel,
    /// Where state, identity and logs live, instead of the OS default. The
    /// environment's `DAEDALUS_AGENT_DATA_DIR` wins over it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<PathBuf>,
    /// What this machine lets the server have (allow.rs), as written: the
    /// entries' names. Read with `Config::allow`; a node's service reads it
    /// through node/permit.rs, which writes down what a file without it meant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
    /// Which names `allow` knew when it was written (`ALLOW_VERSION`); 0 for a
    /// list, or none, from an agent of 0.46 or before.
    #[serde(skip_serializing_if = "is_default")]
    pub allow_version: u32,
    /// The controller's own policy and its local API; ignored on a node.
    #[serde(skip_serializing_if = "is_default")]
    pub controller: ControllerConfig,
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut c = Self::deserialize(d)?;
        // The old names, read into the new (module doc).
        c.settings_address = c.controller_address.take().or(c.settings_address);
        c.settings_key = c.controller_pin.take().or(c.settings_key);
        if std::mem::take(&mut c.mode) == Mode::Controller {
            c.holds = Job::ALL.to_vec();
            c.updates = UpdateMode::Nix;
        }
        Ok(c)
    }
}

impl Serialize for Config {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        // Written under both names (module doc).
        let both = Self {
            controller_address: self.settings_address.clone(),
            controller_pin: self.settings_key.clone(),
            ..self.clone()
        };
        Self::serialize(&both, s)
    }
}

/// `[controller]`: what nix decides for the box's agent, which has no
/// controller above it to bring it a policy (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ControllerConfig {
    /// Run Claude remote control. Off unless nix says so.
    pub claude_remote_control: bool,
    /// The directory it runs in; absent = the most recent trusted project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_workdir: Option<AbsPath>,
    /// Its job's name: the transient systemd user unit, without `.service`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_unit: Option<String>,
    /// The root helper's socket (root/): `root.run` is offered while this
    /// names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_socket: Option<PathBuf>,
    /// Where the machines' link is accepted, `address:port`; absent means
    /// the controller listens for no machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listen: Option<std::net::SocketAddr>,
    /// `false` keeps the direct line off (controller/line.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<bool>,
    /// Where the metrics page answers (controller/metrics_page.rs),
    /// `address:port`; absent means there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics_listen: Option<std::net::SocketAddr>,
    /// The `host:port`s machines should dial, as `system.info` names them
    /// to the app; one, or a list.
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub advertise: Vec<HostPort>,
    /// The session host on this box (`[controller.session_host]`): the
    /// controller writes its allow-list and reads its status file
    /// (session_host.rs). Absent means there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_host: Option<SessionHostConfig>,
    /// Keep the update queue, the update runs and the update lists in the
    /// controller's store (`updates.*`, wave 6.7.3). Absent unless nix says
    /// so: there is no update family then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates: Option<UpdatesConfig>,
    /// Apps of this computer that were moved to the agent's own front
    /// (`[[controller.front]]`, controller/visits.rs).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub front: Vec<MovedApp>,
}

/// `[[controller.front]]`: an app, and where it answers, on this computer
/// alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovedApp {
    pub id: String,
    pub name: String,
    pub at: std::net::SocketAddr,
}

/// `[controller.updates]`: where the update verbs write their status files
/// (verbs-lib.nix `verbsDir`), read to tell how a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatesConfig {
    pub verbs_dir: AbsPath,
}

/// `[controller.session_host]`: nix's, from session-host.nix, so the two
/// units name each file once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionHostConfig {
    /// Where machines dial it, `host:port`: handed to each santree node in
    /// its policy.
    pub address: HostPort,
    /// The allow-list the controller writes and the host reads.
    pub allow_list: AbsPath,
    /// The status file the host writes and the controller reads.
    pub status_file: AbsPath,
    /// The installed binary, as `/proc/self/exe` names it: a running host
    /// whose `exe` differs has an update waiting for a restart.
    pub bin: AbsPath,
    /// The installed host's `--config` file: a running host whose `config`
    /// differs was started on another one (a port, a root), and a restart
    /// applies it too.
    pub config: AbsPath,
}

/// `mode`, before `holds`: `controller` was every job at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Node,
    Controller,
}

pub use daedalus_core::link::wire::TelemetryLevel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    /// The agent installs a newer release itself.
    #[default]
    #[serde(rename = "self")]
    SelfInstall,
    /// The status page says a newer release is available; nothing is
    /// installed.
    Report,
    /// Nix builds, configures and moves this agent: it neither installs nor
    /// updates itself, or Claude Code.
    Nix,
}

/// `log_level`: a tracing filter (`info`, `debug`, `daedalus_agent=debug`),
/// checked when config.toml is read — one that does not parse stops the
/// agent with the reason rather than leaving it at `info` unsaid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LogLevel(String);

impl LogLevel {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for LogLevel {
    fn default() -> Self {
        Self("info".into())
    }
}

impl TryFrom<String> for LogLevel {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        tracing_subscriber::EnvFilter::try_new(&s).map_err(|e| {
            format!("log_level {s:?} is not a filter such as \"info\" or \"debug\": {e}")
        })?;
        Ok(Self(s))
    }
}

impl From<LogLevel> for String {
    fn from(l: LogLevel) -> Self {
        l.0
    }
}

/// `host:port`, `a.b.c.d:port` or `[v6]:port`, with a port that is not 0
/// (`valid_host_port`), at most 255 characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HostPort(String);

impl HostPort {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for HostPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for HostPort {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        if s.len() > 255 || !valid_host_port(&s) {
            return Err(format!("{s:?} is not host:port"));
        }
        Ok(Self(s))
    }
}

impl TryFrom<&str> for HostPort {
    type Error = String;
    fn try_from(s: &str) -> Result<Self, String> {
        s.to_string().try_into()
    }
}

impl From<HostPort> for String {
    fn from(h: HostPort) -> Self {
        h.0
    }
}

/// An absolute path: a relative one would resolve against whatever
/// directory the process started in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PathBuf", into = "PathBuf")]
pub struct AbsPath(PathBuf);

impl std::ops::Deref for AbsPath {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl TryFrom<PathBuf> for AbsPath {
    type Error = String;
    fn try_from(p: PathBuf) -> Result<Self, String> {
        if !p.is_absolute() {
            return Err(format!("{} is not an absolute path", p.display()));
        }
        Ok(Self(p))
    }
}

impl TryFrom<&str> for AbsPath {
    type Error = String;
    fn try_from(p: &str) -> Result<Self, String> {
        PathBuf::from(p).try_into()
    }
}

impl From<AbsPath> for PathBuf {
    fn from(p: AbsPath) -> Self {
        p.0
    }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Config {
    /// Which parts of the agent run on this machine (role.rs).
    pub fn role(&self) -> crate::core::role::Role {
        crate::core::role::Role::of(&self.holds, self.updates)
    }

    /// Whether this computer keeps the settings: what every other one links to.
    pub fn keeps_settings(&self) -> bool {
        self.holds.contains(&Job::Settings)
    }

    /// Whether this computer keeps a home of its own: the settings, on a system
    /// that nix does not write.
    pub fn keeps_own_home(&self) -> bool {
        self.keeps_settings() && self.updates != UpdateMode::Nix
    }

    /// The policy that stands at start. A node's is the last one the
    /// controller sent (`last_policy`, kept across restarts so a restart
    /// never briefly reverts Claude's directory or switch), else
    /// the node defaults (Remote Control off on an unpaired Mac). The controller's
    /// is `[controller]`'s
    /// for good — no awake hold, and Claude only when nix asked for it.
    pub fn initial_policy(&self) -> crate::link::wire::Policy {
        if !self.keeps_settings() {
            return crate::core::paths::node_policy(self.settings_key.is_some(), last_policy());
        }
        crate::link::wire::Policy {
            awake_hold: false,
            claude_remote_control: self.controller.claude_remote_control,
            claude_workdir: self
                .controller
                .claude_workdir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            providers: crate::link::wire::ProvidersPolicy {
                lemonade: self
                    .keeps_own_home()
                    .then(|| crate::link::wire::ProviderPolicy {
                        only_here: true,
                        ..Default::default()
                    }),
            },
            ..Default::default()
        }
    }

    /// The transient user unit Claude remote control runs in: the
    /// controller's `claude_unit` when nix names one, else
    /// `claude_unit_name` — a node's is never configurable.
    pub fn claude_unit(&self) -> String {
        non_empty_str(self.controller.claude_unit.as_deref())
            .filter(|_| self.keeps_settings())
            .map_or_else(claude_unit_name, str::to_string)
    }

    /// Where the controller accepts the machines' link; None when
    /// `[controller] listen` names nothing (or this is not the controller).
    pub fn controller_listen(&self) -> Option<std::net::SocketAddr> {
        self.controller.listen.filter(|_| self.keeps_settings())
    }

    /// Where the controller's metrics page answers; None when `[controller]
    /// metrics_listen` names nothing (or this is not the controller).
    pub fn metrics_listen(&self) -> Option<std::net::SocketAddr> {
        self.controller
            .metrics_listen
            .filter(|_| self.keeps_settings())
    }

    /// `allow`, read (allow.rs).
    pub fn allow(&self) -> crate::core::allow::Allow {
        crate::core::allow::Allow::of(self.allow.as_deref())
    }

    /// Why a newer release is only reported and not installed, as the
    /// status page words it; None when the agent installs it itself.
    pub fn self_update_off(&self) -> Option<&'static str> {
        match self.updates {
            UpdateMode::SelfInstall => None,
            UpdateMode::Report => Some("updates = report"),
            UpdateMode::Nix => Some("nix updates this agent"),
        }
    }

    /// What parsing cannot say: `data_dir`, when set, must be absolute — a
    /// relative one would resolve against the directory the process
    /// started in (System32 for a service, / under launchd).
    pub fn validate(&self) -> Result<()> {
        if let Some(p) = non_empty(self.data_dir.clone()) {
            if !p.is_absolute() {
                bail!("data_dir must be an absolute path, not {}", p.display());
            }
        }
        // `[controller]` is read only where the settings live, so only there
        // can it stop the agent.
        if self.keeps_settings() {
            if let Some(u) = non_empty_str(self.controller.claude_unit.as_deref()) {
                if !valid_unit_name(u) {
                    bail!(
                        "controller.claude_unit must be a plain unit name (letters, digits, \
                         `-`, `_`, `.`, `:`; not starting with `-`; without `.service`), not {u:?}"
                    );
                }
            }
        }
        Ok(())
    }
}

pub use daedalus_core::util::valid_host_port;

/// `advertise` as one string or a list of them.
fn one_or_many<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany<T> {
        One(T),
        Many(Vec<T>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(v) => v,
    })
}

/// A name `systemd-run --unit=` takes as it is and nothing else: no
/// template, no suffix, no option-looking first character.
fn valid_unit_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('-')
        && !name.ends_with(".service")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

/// A string from the file, when it says something.
fn non_empty_str(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

pub fn load_or_default() -> Result<Config> {
    load(false)
}

/// The same for a process that runs as the user (the tray, the session,
/// the verbs): where config.toml is the service's alone (Windows,
/// `os::CONFIG_ACCESS`) it reads the defaults, which is all a node's user
/// side needs of it.
pub fn load_for_user() -> Result<Config> {
    load(true)
}

fn load(user: bool) -> Result<Config> {
    env_data_dir()?;
    load_from(&config_path(), user)
}

/// config.toml at `path`, as the service reads it: what the link reads
/// again when it is paired while running (pair.rs `reload`).
pub fn load_at(path: &Path) -> Result<Config> {
    load_from(path, false)
}

fn load_from(path: &Path, user: bool) -> Result<Config> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) if user && e.kind() == std::io::ErrorKind::PermissionDenied => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let cfg: Config = match text {
        Some(text) => {
            // It names the controller this machine trusts (T4).
            crate::private::check_owner(path)?;
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?
        }
        None => Config::default(),
    };
    cfg.validate()
        .with_context(|| format!("checking {}", path.display()))?;
    Ok(cfg)
}

/// The pure half of `refuse_env_override`.
fn refuse_env_for(verb: &str, env: Option<OsString>) -> Result<()> {
    if non_empty(env.map(PathBuf::from)).is_some() {
        bail!(
            "{DATA_DIR_ENV} is set; `{verb}` refuses to run with it. The service, the tray and \
             sudo do not carry this shell's environment, so what `{verb}` wrote there would not \
             be what they read. It is for `serve` and development only; unset it and run again, \
             or move the data with `data_dir` in config.toml."
        );
    }
    Ok(())
}

/// `install` and `uninstall` refuse to run under `DAEDALUS_AGENT_DATA_DIR`:
/// it moves only the process that has it, so an install made with it would
/// split the config from the service it configures.
pub fn refuse_env_override(verb: &str) -> Result<()> {
    refuse_env_for(verb, std::env::var_os(DATA_DIR_ENV))
}

/// `write_link_config_at` at the OS's config.toml: what `install` writes.
pub fn write_for_install(cfg: &Config) -> Result<PathBuf> {
    let path = config_path();
    write_link_config_at(&path, cfg)?;
    Ok(path)
}

/// Writes the config file at `path` if there is none, so `install` never
/// overwrites an operator's edits on a reinstall — except the two keys
/// `--at` and `--key` name, which it sets in a file that exists
/// (`set_top_level_keys`), leaving the rest as it was. The one writer of
/// both keys: `install` and `pair` (pair.rs) call it; a signed rotation re-pins through
/// `set_settings_key_at`.
pub fn write_link_config_at(path: &Path, cfg: &Config) -> Result<()> {
    let dir = path.parent().context("config.toml has no directory")?;
    // A directory or a config.toml someone else made before the install is
    // not ours to adopt: it could name the controller this machine trusts
    // (audit D7). SYSTEM, Administrators, root or this user only.
    if dir.exists() {
        crate::private::check_owner(dir)?;
    }
    if path.exists() {
        crate::private::check_owner(path)?;
    }
    std::fs::create_dir_all(dir).context("creating the data directory")?;
    if !path.exists() {
        // Joining gives nothing: the owner names what may be used (allow.rs).
        let cfg = Config {
            allow: Some(cfg.allow.clone().unwrap_or_default()),
            allow_version: ALLOW_VERSION,
            ..cfg.clone()
        };
        let text = format!(
            "# daedalus-agent — written by `install`; edit and restart the service.\n\n{}",
            toml::to_string_pretty(&cfg)?
        );
        crate::util::write_atomic(path, text.as_bytes(), crate::os::CONFIG_ACCESS)
            .with_context(|| format!("writing {}", path.display()))?;
        return Ok(());
    }
    // Both names, in step (module doc).
    let (address, key) = (cfg.settings_address.as_deref(), cfg.settings_key.as_deref());
    let keys: Vec<(&str, &str)> = [
        ("settings_address", address),
        ("settings_key", key),
        ("controller_address", address),
        ("controller_pin", key),
        ("app_url", cfg.app_url.as_deref()),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| (k, v)))
    .collect();
    if !keys.is_empty() {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut edited = set_top_level_keys(&text, &keys)
            .with_context(|| format!("editing {}", path.display()))?;
        if let Some(pin) = key {
            if gives_nothing_yet(&text, pin) {
                edited = with_allow(&edited, &[])?;
            }
        }
        toml::from_str::<Config>(&edited)
            .with_context(|| format!("{} would not parse with the new keys", path.display()))?;
        crate::util::write_atomic(path, edited.as_bytes(), crate::os::CONFIG_ACCESS)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}

/// Whether trusting `pin` starts the machine's list over: another
/// controller than the one held was given none of it, and a file from before
/// the list, paired only now, never gave anything.
fn gives_nothing_yet(text: &str, pin: &str) -> bool {
    let held: Config = toml::from_str(text).unwrap_or_default();
    let key = |p: &str| crate::identity::parse_fingerprint(p.trim()).ok();
    match held.settings_key.as_deref() {
        Some(p) => key(p) != key(pin),
        None => held.allow_version < ALLOW_VERSION,
    }
}

/// `text` with `allow` as `list`, every other line as it was.
fn with_allow(text: &str, list: &[String]) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("the file is not TOML")?;
    doc["allow"] = toml_edit::value(list.iter().collect::<toml_edit::Array>());
    doc["allow_version"] = toml_edit::value(i64::from(ALLOW_VERSION));
    Ok(doc.to_string())
}

/// Write `allow` in the config.toml at `path` (node/permit.rs).
pub fn set_allow_at(path: &Path, list: &[String]) -> Result<()> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let edited = with_allow(&text, list)?;
    toml::from_str::<Config>(&edited)
        .with_context(|| format!("{} would not parse with the new list", path.display()))?;
    crate::util::write_atomic(path, edited.as_bytes(), crate::os::CONFIG_ACCESS)
        .with_context(|| format!("writing {}", path.display()))
}

/// This computer keeps its home from now on (controller/home.rs): every job of
/// one, the others' links on `listen`, and apps on itself; every
/// other line of the config.toml at `path` as it was.
#[cfg(feature = "controller")]
pub fn keep_home_at(path: &Path, listen: &str) -> Result<()> {
    use crate::core::allow::Entry;
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("the file is not TOML")?;
    let jobs = Job::ALL.iter().map(serde_json::to_value);
    let jobs: Vec<_> = jobs.collect::<Result<_, _>>()?;
    let jobs = jobs.iter().filter_map(|j| j.as_str());
    doc["holds"] = toml_edit::value(jobs.collect::<toml_edit::Array>());
    if !doc.contains_key("controller") {
        doc["controller"] = toml_edit::table();
    }
    doc["controller"]["listen"] = toml_edit::value(listen);
    // What a home is for. The rest its person switches on in the window.
    let given = [Entry::State, Entry::Updates, Entry::Apps].map(|e| e.name().to_string());
    let edited = with_allow(&doc.to_string(), &given)?;
    toml::from_str::<Config>(&edited)
        .with_context(|| format!("{} would not parse with a home", path.display()))?;
    crate::util::write_atomic(path, edited.as_bytes(), crate::os::CONFIG_ACCESS)
        .with_context(|| format!("writing {}", path.display()))
}

/// Set `settings_key` in the config.toml at `path` to `fingerprint`,
/// every other line as it was: what a signed controller key rotation does
/// where config.toml held the pin (node/link.rs). Refused, and nothing
/// written, when the result would not parse.
pub fn set_settings_key_at(path: &Path, fingerprint: &str) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let edited = set_top_level_keys(
        &text,
        &[
            ("settings_key", fingerprint),
            ("controller_pin", fingerprint),
        ],
    )
    .with_context(|| format!("editing {}", path.display()))?;
    toml::from_str::<Config>(&edited)
        .with_context(|| format!("{} would not parse with the new pin", path.display()))?;
    crate::util::write_atomic(path, edited.as_bytes(), crate::os::CONFIG_ACCESS)
        .with_context(|| format!("writing {}", path.display()))
}

/// Take `settings_key` and `settings_address`, under both names, out of the config.toml at
/// `path`, and empty its `allow`, every other line as it was: a log-out (enroll.rs), after which
/// the machine trusts no controller and dials nobody. Nothing to do when
/// there is no file, or neither key is in it.
pub fn clear_link_keys_at(path: &Path) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().context("the file is not TOML")?;
    let keys = [
        "settings_key",
        "settings_address",
        "controller_pin",
        "controller_address",
    ];
    let mut had = false;
    for k in keys {
        had |= doc.remove(k).is_some();
    }
    if !had {
        return Ok(());
    }
    // What the machine allowed, it allowed that controller.
    let edited = with_allow(&doc.to_string(), &[])?;
    toml::from_str::<Config>(&edited)
        .with_context(|| format!("{} would not parse without its link keys", path.display()))?;
    crate::util::write_atomic(path, edited.as_bytes(), crate::os::CONFIG_ACCESS)
        .with_context(|| format!("writing {}", path.display()))
}

/// `text` with each key set to its string value at the top level — a key
/// there replaced in place, a missing one added among the top-level keys —
/// through a format-preserving TOML editor (toml_edit), so comments, tables,
/// dotted keys and multi-line strings stay as they are. An error when
/// `text` is not TOML.
fn set_top_level_keys(text: &str, keys: &[(&str, &str)]) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("the file is not TOML")?;
    for (k, v) in keys {
        doc[k] = toml_edit::value(*v);
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::env_dir;

    /// What `install` writes without `--at` or `--key`, byte for byte.
    const WRITTEN_BY_INSTALL: &str =
        "log_level = \"info\"\nsearch_domains = []\nupdates = \"self\"\n";

    /// `allow`: absent is a file from before it (node/permit.rs), a list
    /// is that list, and a name this agent does not know stops nothing.
    #[test]
    fn allow_is_absent_by_default_and_read_as_a_list() {
        use crate::core::allow::Entry;
        let none: Config = toml::from_str(WRITTEN_BY_INSTALL).unwrap();
        assert_eq!(none.allow, None);
        assert!(Entry::all().all(|e| none.allow().permits(e)));
        let some: Config =
            toml::from_str("allow = [\"runners\", \"santree\", \"later_feature\"]").unwrap();
        let a = some.allow();
        assert_eq!(a.entries(), Some(vec![Entry::Runners, Entry::Santree]));
        assert_eq!(a.unknown(), ["later_feature"]);
        assert!(!a.permits(Entry::Screenshots));
        let empty: Config = toml::from_str("allow = []").unwrap();
        assert!(Entry::all().all(|e| !empty.allow().permits(e)));
        // Not a list of names: an error, as any key with the wrong value.
        assert!(toml::from_str::<Config>("allow = \"runners\"").is_err());
        // A pairing edits its own keys and leaves `allow` as it was.
        let text = "allow = [\"santree\"]\n";
        let edited = set_top_level_keys(text, &[("controller_pin", "x")]).unwrap();
        let back: Config = toml::from_str(&edited).unwrap();
        assert_eq!(back.allow, Some(vec!["santree".to_string()]));
    }

    #[test]
    fn install_writes_the_defaults_and_they_parse_back() {
        assert_eq!(
            toml::to_string_pretty(&Config::default()).unwrap(),
            WRITTEN_BY_INSTALL
        );
        let cfg: Config = toml::from_str(WRITTEN_BY_INSTALL).unwrap();
        assert_eq!(cfg, Config::default());
        assert!(cfg.holds.is_empty());
        assert_eq!(cfg.telemetry, TelemetryLevel::Full);
        assert_eq!(cfg.updates, UpdateMode::SelfInstall);
        assert_eq!(cfg.data_dir, None);
        assert_eq!(cfg.self_update_off(), None);
    }

    #[test]
    fn a_top_level_key_the_agent_does_not_know_is_ignored() {
        // The file on a machine the updater moved is the one an earlier
        // install wrote: it must still start the service.
        let edited = "port = 7790\nupdate_check_secs = 1200\nauto_update = false\n\
                      log_level = \"debug\"\nsearch_domains = [\"lan\"]\nhello_secs = 30\n";
        let cfg: Config = toml::from_str(edited).unwrap();
        assert_eq!(
            cfg,
            Config {
                log_level: "debug".to_string().try_into().unwrap(),
                search_domains: vec!["lan".into()],
                ..Config::default()
            }
        );
        assert_eq!(cfg.self_update_off(), None);
    }

    #[test]
    fn the_newer_keys_parse() {
        let cfg: Config = toml::from_str(
            "holds = [\"settings\", \"door\"]\ntelemetry = \"minimal\"\nupdates = \"report\"\n\
             data_dir = \"/srv/agent\"\n",
        )
        .unwrap();
        assert_eq!(cfg.holds, [Job::Settings, Job::Door]);
        assert_eq!(cfg.telemetry, TelemetryLevel::Minimal);
        assert_eq!(cfg.updates, UpdateMode::Report);
        assert_eq!(cfg.self_update_off(), Some("updates = report"));
        assert_eq!(cfg.data_dir.as_deref(), Some(Path::new("/srv/agent")));
        let off: Config = toml::from_str("telemetry = \"off\"").unwrap();
        assert_eq!(off.telemetry, TelemetryLevel::Off);
        for gone in ["staged", "external"] {
            assert!(toml::from_str::<Config>(&format!("updates = \"{gone}\"")).is_err());
        }
        let own: Config = toml::from_str("mode = \"node\"\nupdates = \"self\"").unwrap();
        assert!(own.holds.is_empty());
        assert_eq!(own.updates, UpdateMode::SelfInstall);
        assert!(toml::from_str::<Config>("mode = \"box\"").is_err());
        // Written back, a non-default value keeps its key.
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(
            text.contains("holds = [") && !text.contains("mode"),
            "{text}"
        );
        assert!(text.contains("updates = \"report\""), "{text}");
        assert!(text.contains("data_dir = \"/srv/agent\""), "{text}");
    }

    /// A `log_level` that is no filter stops the agent, saying so — never a
    /// silent `info`.
    #[test]
    fn a_log_level_is_a_filter_or_refused() {
        let ok: Config = toml::from_str("log_level = \"daedalus_agent=debug,info\"").unwrap();
        assert_eq!(ok.log_level.as_str(), "daedalus_agent=debug,info");
        for bad in ["verbose=7", "x=loud"] {
            let e = toml::from_str::<Config>(&format!("log_level = \"{bad}\"")).unwrap_err();
            assert!(e.to_string().contains("log_level"), "{bad}: {e}");
        }
    }

    #[test]
    fn this_release_reads_and_writes_both_names() {
        // What 0.46 and 0.47 left on a computer that joined.
        let old = "controller_address = \"home.example.org:7788\"\ncontroller_pin = \"aa:bb\"\n";
        let read: Config = toml::from_str(old).unwrap();
        assert_eq!(
            read.settings_address.as_deref(),
            Some("home.example.org:7788")
        );
        assert_eq!(read.settings_key.as_deref(), Some("aa:bb"));

        // What this one writes, as an older agent put back after a failed
        // update reads it.
        #[derive(Deserialize)]
        struct Before {
            controller_address: String,
            controller_pin: String,
        }
        let text = toml::to_string_pretty(&read).unwrap();
        let before: Before = toml::from_str(&text).unwrap();
        assert_eq!(before.controller_address, "home.example.org:7788");
        assert_eq!(before.controller_pin, "aa:bb");
        assert!(
            text.contains("settings_key") && !text.contains("mode"),
            "{text}"
        );
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), read);

        // The older one joined another home meanwhile: its word is the newer.
        let moved = text.replace("controller_pin = \"aa:bb\"", "controller_pin = \"cc:dd\"");
        let read: Config = toml::from_str(&moved).unwrap();
        assert_eq!(read.settings_key.as_deref(), Some("cc:dd"));
    }

    #[test]
    fn the_mode_parses_and_a_retired_key_is_ignored() {
        // `claude_rc` went in 0.17.0 (Claude is always a job of the OS); a
        // config.toml that still says it reads as if it did not.
        let cfg: Config = toml::from_str("claude_rc = \"child\"").unwrap();
        assert_eq!(cfg, Config::default());
        let cfg: Config = toml::from_str("mode = \"controller\"").unwrap();
        assert_eq!(
            (cfg.holds.as_slice(), cfg.updates),
            (&Job::ALL[..], UpdateMode::Nix)
        );
    }

    // Controller mode exists only on the box (unix): these paths are unix paths.
    #[cfg(unix)]
    #[test]
    fn the_controller_table_is_the_boxs_policy_and_a_node_ignores_it() {
        let text = "holds = [\"settings\"]\n[controller]\nclaude_remote_control = true\n\
                    claude_workdir = \"/srv/work\"\nclaude_unit = \"daedalus-claude\"\n";
        let cfg: Config = toml::from_str(text).unwrap();
        assert!(cfg.validate().is_ok());
        let p = cfg.initial_policy();
        assert!(!p.awake_hold, "a controller never holds the machine awake");
        assert!(p.claude_remote_control);
        assert_eq!(p.claude_workdir.as_deref(), Some("/srv/work"));
        assert_eq!(cfg.claude_unit(), "daedalus-claude");
        // Written back, the table keeps its keys.
        let back = toml::to_string_pretty(&cfg).unwrap();
        assert!(
            back.contains("[controller]") && back.contains("claude_unit"),
            "{back}"
        );

        // Absent: Claude stays off on the box — never a second Claude.
        let bare: Config = toml::from_str("mode = \"controller\"").unwrap();
        let p = bare.initial_policy();
        assert!(!p.awake_hold && !p.claude_remote_control && p.claude_workdir.is_none());
        assert_eq!(bare.claude_unit(), claude_unit_name());
        // Its own models are for itself, but on a server: its home asks nobody else.
        let only_here = |c: &Config| c.initial_policy().providers.lemonade.map(|l| l.only_here);
        assert_eq!(only_here(&cfg), Some(true));
        let nix: Config = toml::from_str("holds = [\"settings\"]\nupdates = \"nix\"").unwrap();
        assert_eq!(only_here(&nix), None);

        // The same table on a node changes nothing, and a value only the
        // controller checks (its unit's name) never stops it; one that is
        // not what its key takes does not parse, in any mode.
        let node: Config =
            toml::from_str("[controller]\nclaude_remote_control = false\nclaude_unit = \"-x\"\n")
                .unwrap();
        assert!(toml::from_str::<Config>("[controller]\nclaude_workdir = \"rel\"\n").is_err());
        assert!(node.validate().is_ok());
        assert_eq!(
            node.initial_policy(),
            crate::core::paths::node_policy(false, None)
        );
        assert_eq!(node.claude_unit(), claude_unit_name());
    }

    // Controller mode exists only on the box (unix): these paths are unix paths.
    #[cfg(unix)]
    #[test]
    fn the_controller_table_is_checked_in_controller_mode() {
        // Read as the agent reads it: parsed, then checked.
        let check = |table: &str| {
            toml::from_str::<Config>(&format!("holds = [\"settings\"]\n[controller]\n{table}"))
                .map_err(anyhow::Error::from)
                .and_then(|c| c.validate())
        };
        assert!(check("claude_unit = \"-rf\"").is_err());
        assert!(check("claude_unit = \"x.service\"").is_err());
        assert!(check("claude_unit = \"a b\"").is_err());
        assert!(check("claude_unit = \"daedalus-claude-rc@1\"").is_err());
        assert!(check("claude_unit = \"daedalus-claude_rc.box:1\"").is_ok());
        assert!(check("claude_unit = \"\"").is_ok());
        assert!(check("claude_workdir = \"projects/x\"").is_err());
        assert!(check("claude_workdir = \"/home/op/projects/x\"").is_ok());
        // The session host's table: all five keys, the address host:port, the
        // paths absolute.
        let host = |address: &str, allow: &str| {
            format!(
                "[controller.session_host]\naddress = \"{address}\"\nallow_list = \"{allow}\"\n\
                 status_file = \"/s/status.json\"\nbin = \"/nix/store/x/bin/daedalus-session-host\"\n\
                 config = \"/nix/store/y-daedalus-session-host.json\"\n"
            )
        };
        let ok = toml::from_str::<Config>(&format!(
            "holds = [\"settings\"]\n{}",
            host("box.example.org:7789", "/c/allow.json")
        ))
        .unwrap();
        assert!(ok.validate().is_ok());
        let s = ok.controller.session_host.as_ref().unwrap();
        assert_eq!(&*s.allow_list, Path::new("/c/allow.json"));
        assert!(check(&host("box.example.org", "/c/a.json")).is_err());
        assert!(check(&host("box.example.org:7789", "c/a.json")).is_err());
        assert!(check(
            &host("box.example.org:7789", "/c/a.json").replace("config = \"/", "config = \"")
        )
        .is_err());
        assert!(toml::from_str::<Config>(&format!(
            "holds = [\"settings\"]\n{}",
            host("b:1", "/c/a.json").replace("config = ", "# ")
        ))
        .is_err());
        assert!(toml::from_str::<Config>(
            "holds = [\"settings\"]\n[controller.session_host]\naddress = \"b:1\"\n"
        )
        .is_err());
        // A typo fails loudly, in either mode, at parse.
        for mode in ["controller", "node"] {
            let typo = format!("mode = \"{mode}\"\n[controller]\nclaude_remote_contrl = true\n");
            assert!(toml::from_str::<Config>(&typo).is_err(), "{mode}");
        }
    }

    /// An absolute path on the OS the tests run on ("/x" is not absolute on
    /// Windows, which has no drive in it).
    fn abs(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    #[test]
    fn relative_directories_are_refused() {
        assert_eq!(env_dir(None).unwrap(), None);
        assert_eq!(env_dir(Some(OsString::new())).unwrap(), None);
        assert_eq!(env_dir(Some(abs("env").into())).unwrap(), Some(abs("env")));
        let err = env_dir(Some("data".into())).unwrap_err().to_string();
        assert!(
            err.contains(DATA_DIR_ENV) && err.contains("absolute"),
            "{err}"
        );

        let cfg = |text: &str| toml::from_str::<Config>(text).unwrap().validate();
        assert!(cfg("").is_ok());
        assert!(cfg("data_dir = \"\"").is_ok());
        assert!(cfg("data_dir = \"data\"").is_err());
        assert!(cfg("data_dir = \"./data\"").is_err());
        let ok = Config {
            data_dir: Some(abs("cfg")),
            ..Config::default()
        };
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn install_sets_the_controller_keys_and_keeps_the_rest() {
        let file = "# daedalus-agent — written by `install`\n\nport = 7790 # the page\ncontroller_pin = \"old\"\n\n[controller]\nclaude_unit = \"x\"\n";
        let out = set_top_level_keys(
            file,
            &[
                ("controller_address", "box.lan:7788"),
                ("controller_pin", "aa:bb"),
            ],
        )
        .unwrap();
        assert!(
            out.starts_with("# daedalus-agent — written by `install`\n\nport = 7790 # the page\n"),
            "{out}"
        );
        assert!(
            out.contains("controller_pin = \"aa:bb\"") && !out.contains("old"),
            "{out}"
        );
        assert!(
            out.ends_with("[controller]\nclaude_unit = \"x\"\n"),
            "{out}"
        );
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.settings_address.as_deref(), Some("box.lan:7788"));
        assert_eq!(cfg.settings_key.as_deref(), Some("aa:bb"));
        assert_eq!(cfg.controller.claude_unit.as_deref(), Some("x"));
        // No table: added.
        let out = set_top_level_keys("port = 1\n", &[("controller_pin", "p")]).unwrap();
        assert_eq!(out, "port = 1\ncontroller_pin = \"p\"\n");
        // What the old line editor broke: a table on the first line, a
        // multi-line string holding `key =` text, a dotted key.
        let tricky = "[controller]\nclaude_unit = \"x\"\n";
        let out = set_top_level_keys(tricky, &[("controller_pin", "p")]).unwrap();
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.settings_key.as_deref(), Some("p"));
        assert_eq!(cfg.controller.claude_unit.as_deref(), Some("x"));
        let multi = "log_level = \"\"\"\ncontroller_pin = \"not a key\"\n\"\"\"\n";
        let out = set_top_level_keys(multi, &[("controller_pin", "p")]).unwrap();
        assert!(
            out.contains("controller_pin = \"not a key\"\n\"\"\""),
            "{out}"
        );
        assert!(set_top_level_keys("not = [toml", &[("a", "b")]).is_err());
        // What install writes without the flags is unchanged.
        assert!(!toml::to_string_pretty(&Config::default())
            .unwrap()
            .contains("controller"));
    }

    #[test]
    fn the_listener_and_its_addresses_are_checked_in_controller_mode() {
        for ok in [
            "box.lan:7788",
            "192.168.0.2:7788",
            "[fe80::1]:7788",
            "s2-server:1",
        ] {
            assert!(valid_host_port(ok), "{ok}");
        }
        for bad in [
            "box.lan",
            ":7788",
            "box.lan:0",
            "box.lan:99999",
            "a b:1",
            "[zz]:1",
            "box;rm:1",
        ] {
            assert!(!valid_host_port(bad), "{bad}");
        }
        // Read as the agent reads it: parsed, then checked.
        let check = |table: &str| {
            toml::from_str::<Config>(&format!("holds = [\"settings\"]\n[controller]\n{table}"))
                .map_err(anyhow::Error::from)
                .and_then(|c| c.validate())
        };
        assert!(check("listen = \"0.0.0.0:7788\"").is_ok());
        assert!(check("listen = \"box.lan:7788\"").is_err());
        assert!(check("advertise = \"box.lan:7788\"").is_ok());
        assert!(check("advertise = [\"box.lan:7788\", \"192.168.0.2:7788\"]").is_ok());
        assert!(check("advertise = [\"box.lan\"]").is_err());
        let cfg: Config = toml::from_str(
            "holds = [\"settings\"]\n[controller]\nlisten = \"127.0.0.1:7788\"\nadvertise = \"box.lan:7788\"\n",
        )
        .unwrap();
        assert_eq!(
            cfg.controller_listen(),
            Some("127.0.0.1:7788".parse().unwrap())
        );
        assert_eq!(
            cfg.controller.advertise,
            ["box.lan:7788".try_into().unwrap()]
        );
        // The metrics page: an address and port, like `listen`.
        assert!(check("metrics_listen = \"192.168.0.2:7787\"").is_ok());
        assert!(check("metrics_listen = \"box.lan:7787\"").is_err());
        let page: Config = toml::from_str(
            "holds = [\"settings\"]\n[controller]\nmetrics_listen = \"192.168.0.2:7787\"\n",
        )
        .unwrap();
        assert_eq!(
            page.metrics_listen(),
            Some("192.168.0.2:7787".parse().unwrap())
        );
        assert_eq!(cfg.metrics_listen(), None);
        // A node never listens, whatever the table says.
        let node: Config = toml::from_str("[controller]\nlisten = \"127.0.0.1:7788\"\n").unwrap();
        assert_eq!(node.controller_listen(), None);
        let node: Config =
            toml::from_str("[controller]\nmetrics_listen = \"192.168.0.2:7787\"\n").unwrap();
        assert_eq!(node.metrics_listen(), None);
    }

    #[test]
    fn install_and_uninstall_refuse_the_environment_override() {
        assert!(refuse_env_for("install", None).is_ok());
        assert!(refuse_env_for("install", Some(OsString::new())).is_ok());
        let err = refuse_env_for("uninstall", Some(abs("env").into()))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(DATA_DIR_ENV) && err.contains("`uninstall`"),
            "{err}"
        );
    }
}
