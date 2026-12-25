//! What the controller can be asked: its methods, called in its own process
//! by the web front (service/web/), the runner pass and the machines' owner.
//! No socket serves them: the one the Node app used went with it (wave
//! 6.10.2).
//!
//! **Fixed verbs.** The "no shell" rule: each method is a fixed verb with
//! typed parameters (wire.rs `ApiRequest`, one list with each method's
//! answer). None takes a command, a path or a flag from the caller, and
//! none ever will.
//!
//! | method             | answers                                               | needs                   |
//! |--------------------|-------------------------------------------------------|-------------------------|
//! | `system.info`      | `SystemInfo`: version, mode, OS, uptime, role, capabilities | —                  |
//! | `claude.status`    | `ClaudeStatus`: the session's last report              | `claude.remote_control` |
//! | `claude.restart`   | `Queued`; the session restarts the server (`unavailable` while off or no session reports) | `claude.remote_control` |
//! | `claude.roster`    | `ClaudeRosterGet`: the session's roster of Claude sessions (claude/roster/) | `claude.sessions` |
//! | `claude.session`   | `SessionQueued`: one verb `{action, id}` queued for the session; its roster's `actions` reports it under `request` | `claude.sessions` |
//! | `actions.get`      | `ActionOutcome` or null: how one verb request `{request, node?}` stands — the roster's `actions` (a session verb) or the providers' (a provider verb) of that machine, or of the controller's own session | `nodes`, or `claude.sessions` without `node` |
//! | `nodes.list`       | `NodesList`: every machine known, its standing, connection, shape and status document | `nodes` |
//! | `phones.list`      | `MachineRows`: the phones paired with a code that have reported, each as a machines-table row reads | `nodes` |
//! | `nodes.get`        | `NodeDetail`: one machine's key and hello; with `full`, its telemetry and providers document too `{id, full?}` | `nodes` |
//! | `nodes.providers`  | `NodeProviders`: its providers document `{id}`        | `nodes`                 |
//! | `nodes.claude`     | `NodeClaude`: its full Claude report `{id}`            | `nodes`                 |
//! | `nodes.claude_roster` | `NodeClaudeRoster`: its roster of Claude sessions `{id}` | `nodes`             |
//! | `nodes.claude_session` | `ClaudeSessionSent`: one verb `{id, action, session}` delivered and acknowledged | `nodes` |
//! | `nodes.provider_model` | `ProviderModelSent`: one residency verb `{id, kind, action, model, pinned?, replacing?}` delivered and acknowledged | `nodes` |
//! | `nodes.provider_install` | `ProviderInstallSent`: one install or update `{id, kind, version, url, size, sha256}` delivered and acknowledged; it runs on, its phases in the providers document | `nodes` |
//! | `nodes.provider_power` | `ProviderPowerSent`: start or stop `{id, kind, wanted}` delivered and acknowledged | `nodes` |
//! | `nodes.runners`    | `NodeRunners`: its runners document `{id}` — whether a GitHub runner can start there, the release it holds, its runs | `nodes` |
//! | `nodes.inventory`  | `Inventory`: what it has set up `{id}`, asked of it now and kept nowhere; `refused` where its owner does not allow it | `nodes` |
//! | `nodes.runner_start` | `RunnerSent`: one just-in-time GitHub runner `{id, name, repo, jitconfig}` delivered and acknowledged; it runs one job, its phases in the runners document under `name` | `nodes` |
//! | `nodes.runner_stop` | `RunnerSent`: end the runner `{id, name}`, delivered and acknowledged | `nodes` |
//! | `nodes.set_desired`| `SetDesiredOk`: the app's complete approved/revoked set with policies and names `{nodes:[…]}` | `nodes` |
//! | `nodes.command`    | `CommandOk`: delivered, or queued `{id, command}`      | `nodes`                 |
//! | `controller.rotate`| `ControllerInfo` with its `rotation`: a new controller key, the old one retired after `{grace_secs?}` (controller/rotation.rs) | `controller` |
//! | `nodes.write_file` | `NodesFileWritten`: site/nodes.json rendered here from the app's rows `{rows, base, actor}` and committed by the root helper's `nodes-file` under the rebuild lock, with one model binding changed when `bind` names it: `committed`, `unchanged`, `stale` (the file is not `base`), `binding_stale` (the binding is not at `bind.expected`) or `refused` | `nodes.file` |
//! | `machines.unknown` | `MachinesUnknownRuns`: the machines' runs that ended `unknown` (sent without an answer, nothing to inspect: neither applied nor cancelled, never sent again), newest first | `controller` |
//! | `machines.rows` | `MachineRows`: every row of `{table}` (`nodes`, `runners`, `runner_jobs`) the controller holds | `controller` |
//! | `apply.preview` | `ApplyPreviewed`: what the next Apply would carry, planned here (wave 6.5.4, apply.rs): `{changed, site, blocked, digest}`, the digest naming this plan | `site.draft` |
//! | `apply.run` | `ApplyRan`: reconcile the last operation, plan and approve the Apply as `{actor, digest}`, record its intent and start the helper's `apply`: `started` (with the run and the operation), `noop`, `busy`, `unavailable`, or `changed` when the digest is not this plan's (nothing written, the plan to review now in the answer) | `apply.runner` |
//! | `updates.queue.read` | `UpdatesQueue`: the update queue in the store (wave 6.7.3, updates.rs) | `updates.store` |
//! | `updates.queue.write` | `UpdatesQueueWritten`: replace the queue `{expected, queue, actor}` at the revision read: `written`, `conflict` or `not_owner` | `updates.store` |
//! | `updates.queue.run` | `RootRunOk`: the queue as one detached `image-update` run `{actor, sha256}`, its batch claimed in the store if it is the queue the caller read | `updates.store` |
//! | `updates.runs` | `UpdatesRunList`: the last few update runs: pending, running, uncertain, applied or cancelled | `updates.store` |
//! | `updates.list.write` | `UpdatesListWritten`: a list as last computed, kept `{name, body, checked_at}` | `updates.store` |
//! | `root.run`         | `RootRunOk`: one root verb `{verb, selectors?, payload?, detach?}` run by the root helper to its end — `done`, `refused` or `failed` with a detail; with `detach`, answered once its unit has started (outcome null); `status` lists the verbs (root/) | `root` |
//! | `root.follow`      | `RootFollowOk`: a run's lines past `{run, after?}` and how it stands, from the controller's run store (root/runs.rs); `not_found` for a run it does not hold | `root` |
//! | `tools.list`       | `HomeTools`: the home's list of tools and how they stand on every computer (tools.rs) | `nodes` |
//! | `tools.update_copy` | A copy found on a computer, updated by the installer that brought it | `nodes` |
//! | `santree.status`   | `SantreeStatus`: the session host from its status file — `running`, `stale`, `stopped` or `missing`, its version, whether a restart would apply a newer build, its live PTYs and connections by machine, and why the controller cannot read it or write its allow-list (session_host.rs) | `santree` |
//!
//! `root.run` answers when the verb's unit has finished, which can be
//! minutes: a caller asks `detach` and reads the rest with `root.follow`,
//! so a long verb holds nobody's wait. Every run's lines and outcome are
//! kept for an hour after it ends, whoever asked (root/runs.rs). It is the
//! only door to the root helper.
//!
//! The `nodes.*` methods read and steer the machines connected to the
//! controller (controller/link/). Their selector is a node id — sixteen
//! lowercase hex characters, checked before anything else — and their
//! parameters are exact; `command` is `check_update` or
//! `claude_restart`. A session verb (`claude.session`
//! and `nodes.claude_session`) is `resume`, `stop` or `remove` with the
//! selector each takes — a canonical lowercase uuid for `resume`, that or a
//! background agent's eight hex digits for `stop`, the eight digits for
//! `remove` (claude/sessions/ `check_selector`) — checked here, again by
//! the machine that takes it, and again by its session, which refuses
//! every verb while its policy keeps Claude off. `nodes.claude_session`
//! reaches only a connected, approved machine that offers
//! `claude.sessions`, and is never queued for later. `set_desired` checks
//! every entry (an id that is not its key's, a key twice, a policy that
//! names the session host, a `name` longer than `MAX_NODE_NAME` characters
//! or with a control character) before applying any. A machine the
//! controller has never heard of is `not_found`; a command for one that is
//! not approved is `unavailable`.
//!
//! **Capabilities** come from the role table, the config and what the
//! controller serves, never from the OS (`capabilities`):
//! `runners` alone is the OS's too (a machine whose agent runs GitHub's
//! runner on its OS), because the box places a job by it;
//! `claude.remote_control` where a session runs and may run Claude — on the
//! controller only when `[controller] claude_remote_control` says so, and
//! `claude.sessions` beside it (the roster and the session verbs);
//! `tools` on a node with a session, which keeps the site's tools there; `telemetry.full` or
//! `telemetry.minimal` as `telemetry` says (nothing at `off`); `nodes` where
//! the controller listens for machines (`[controller] listen`); `root`
//! where `[controller] root_socket` names the helper; `santree` where it
//! follows a session host; `controller` where it holds its link key. A
//! method whose capability is absent answers `unsupported`.
//!
//! **Events** (wire.rs `ApiEvent`), for whoever in the controller
//! subscribed: `nodes.left` `{id}` when an approved machine logs out (the
//! link's `leave`); `nodes.policy_request` `{id, changes}` when an approved
//! machine's user asks for one of its settings (the link's
//! `policy_request`; never santree on), and the games' readings
//! (service/machines_owner/tail.rs, service/web/{frames,games}.rs). The
//! machine that asked is answered only once a subscriber took the event. A
//! subscriber that does not read fills its queue (`EVENT_QUEUE`) and loses
//! the events after that.

pub(crate) mod apply;
mod builds;
mod calls;
mod deploy_effect;
pub(crate) mod phone;
mod updates;
pub(crate) use calls::declared as declared_call;
pub(crate) use updates::recover as recover_updates;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::api::wire::{self, ApiRequest, Capability, ClaudeStatus, OsInfo, Queued, SystemInfo};
use crate::api::{capabilities, Serves, API_VERSION};
use crate::core::config::{Config, TelemetryLevel};
use crate::core::role::Role;
use crate::core::shared::{ControllerParts, Shared};
use crate::ipc::rpc::{ApiError, ErrorCode};
use crate::link::wire::Policy;

/// The longest `root.run` waits for any one line from the root helper: a
/// backstop only — the helper answers within its verb's own timeout.
pub const ROOT_SILENCE: Duration = Duration::from_secs(2 * 60 * 60);
/// How long a `detach` run may take to start before `root.run` stops
/// waiting for it (the run goes on, and `root.follow` reads it).
pub const ROOT_DETACH_WAIT: Duration = Duration::from_secs(30);

/// The root helper's verb that commits site/nodes.json
/// (nix/stacks/daedalus/host/nodes-file.sh): `nodes.write_file`'s, and
/// refused to `root.run`.
pub const NODES_FILE_VERB: &str = "nodes-file";

/// `machines.rows` (wave 6.3.5): one table's rows as the registry holds
/// them; `unavailable` before the machines' tables are there.
fn machines_rows(p: wire::MachinesRowsAsk) -> Result<wire::MachineRows, ApiError> {
    use daedalus_store::{history::Table, ownership::machines::FAMILY, Store};
    use wire::MachineRowsTable as T;
    let unavailable = |m: &str| ApiError::new(ErrorCode::Unavailable, m.to_owned());
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .ok_or_else(|| unavailable("your home keeps no store"))?;
    let failed =
        |e: anyhow::Error| ApiError::new(ErrorCode::Internal, format!("`machines.rows`: {e:#}"));
    let store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    if !store.has_family(FAMILY).map_err(failed)? {
        return Err(unavailable("no machines on this store yet"));
    }
    let raw =
        |text: String| serde_json::value::RawValue::from_string(text).map_err(|e| failed(e.into()));
    let images = |table| -> Result<Vec<_>, ApiError> {
        let images = store.game_images(table).map_err(failed)?;
        images.into_iter().map(raw).collect()
    };
    let rows = match p.table {
        T::Nodes => store
            .machines()
            .map_err(failed)?
            .into_iter()
            .map(|row| raw(serde_json::Value::Object(row).to_string()))
            .collect::<Result<_, _>>()?,
        T::Runners => images(Table::Runners)?,
        T::RunnerJobs => images(Table::RunnerJobs)?,
    };
    Ok(wire::MachineRows { rows })
}

/// `machines.unknown` (wave 6.3.4): the runs that may or may not have run,
/// for Devices › Add and manage.
pub(crate) fn machines_unknown() -> Result<wire::MachinesUnknownRuns, ApiError> {
    use daedalus_store::{ownership::machines::FAMILY, Store};
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE") else {
        return Ok(wire::MachinesUnknownRuns { runs: vec![] });
    };
    let failed =
        |e: anyhow::Error| ApiError::new(ErrorCode::Internal, format!("`machines.unknown`: {e:#}"));
    let store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    if !store.has_family(FAMILY).map_err(failed)? {
        return Ok(wire::MachinesUnknownRuns { runs: vec![] });
    }
    let runs = store.unknown_runs(50).map_err(failed)?;
    Ok(wire::MachinesUnknownRuns {
        runs: runs
            .into_iter()
            .map(|r| wire::MachineUnknownRun {
                run: r.run,
                by: r.by,
                operation: r.operation,
                target: r.target,
                step: (!r.step.is_null()).then(|| r.step.to_string()),
                since: r.since,
            })
            .collect(),
    })
}

/// What the `nodes-file` verb's last word says: `done` with `committed
/// <commit>` or `unchanged`, `refused` with `stale: …` or another reason.
/// A failed run wrote nothing it did not put back, and reads as refused.
fn nodes_file_outcome(
    outcome: Option<wire::Outcome>,
    detail: &str,
) -> (wire::NodesFileOutcome, Option<String>) {
    use wire::NodesFileOutcome as O;
    let commit = |s: &str| {
        (matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .then(|| s.to_string())
    };
    match (outcome, detail.split_once(' ')) {
        (Some(wire::Outcome::Done), Some(("committed", c))) if commit(c).is_some() => {
            (O::Committed, commit(c))
        }
        (Some(wire::Outcome::Done), _) if detail == "unchanged" => (O::Unchanged, None),
        (Some(wire::Outcome::Refused), _) if detail.starts_with("stale:") => (O::Stale, None),
        _ => (O::Refused, None),
    }
}

/// What the methods read: the service's shared state and what this agent
/// is.
#[derive(Clone)]
pub struct Api {
    shared: Arc<Shared>,
    role: Role,
    holds: Vec<daedalus_core::jobs::Job>,
    telemetry: TelemetryLevel,
    capabilities: Vec<Capability>,
    /// The root helper's socket, where `root` is offered.
    root_socket: Option<std::path::PathBuf>,
    /// Every root run this controller asked for, while it keeps them.
    runs: Arc<crate::controller::root::runs::Runs>,
    /// The site directory whose nodes.json `nodes.write_file` reads first
    /// (`DAEDALUS_CONTROLLER_SITE`, the configuration checkout's site/).
    site: Option<std::path::PathBuf>,
    /// Where the update verbs write their status files, once the update
    /// family lives in the store (wave 6.7.3).
    updates_verbs: Option<std::path::PathBuf>,
}

impl Api {
    pub fn new(shared: Arc<Shared>, cfg: &Config) -> Self {
        let role = cfg.role();
        Self {
            capabilities: capabilities(
                cfg,
                Serves {
                    nodes: shared.nodes().is_some(),
                    santree: shared
                        .controller
                        .as_ref()
                        .is_some_and(|c| c.session_host.is_some()),
                    keys: shared.controller.is_some(),
                },
            ),
            shared,
            role,
            holds: cfg.holds.clone(),
            telemetry: cfg.telemetry,
            root_socket: cfg.controller.root_socket.clone(),
            runs: Arc::default(),
            site: std::env::var_os("DAEDALUS_CONTROLLER_SITE").map(Into::into),
            updates_verbs: cfg
                .controller
                .updates
                .as_ref()
                .map(|u| u.verbs_dir.to_path_buf()),
        }
    }

    /// The registry's `approve`: an owner's decision on a machine that
    /// waits, asked by the sign-in's door alone (web/access/machine.rs),
    /// which has just read their password. No [`ApiRequest`] reaches it.
    pub fn approve_machine(&self, id: &str, key: &[u8; 32], session: &[u8; 32]) -> Result<bool> {
        self.shared
            .nodes()
            .ok_or_else(|| anyhow::anyhow!("your home takes no machines"))?
            .approve(id, key, session)
    }

    /// The registry of computers, for the sign-in's door: joining by a code
    /// (web/access/meeting.rs).
    pub fn registry(&self) -> Option<&Arc<crate::controller::link::Registry>> {
        self.shared.nodes()
    }
    /// The home's keys, for what its web front signs.
    pub fn keys(&self) -> Option<Arc<crate::controller::rotation::Keys>> {
        self.shared.controller.as_ref().map(|c| Arc::clone(&c.keys))
    }

    /// The registry's `turn_away`, asked by the same door.
    pub fn turn_away_machine(&self, id: &str, key: &[u8; 32]) -> Result<bool> {
        Ok(self
            .shared
            .nodes()
            .ok_or_else(|| anyhow::anyhow!("your home takes no machines"))?
            .turn_away(id, key))
    }

    fn has(&self, capability: Capability) -> Result<(), ApiError> {
        if self.capabilities.contains(&capability) {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::Unsupported,
                format!("this agent does not offer `{capability}`"),
            ))
        }
    }

    /// One method.
    pub fn call(&self, req: ApiRequest) -> Result<Box<RawValue>, ApiError> {
        use ApiRequest as R;
        match req {
            R::SystemInfo => to_value(&self.system_info()),
            R::ClaudeStatus => {
                self.has(Capability::ClaudeRemoteControl)?;
                let report = self.shared.claude.report();
                to_value(&ClaudeStatus {
                    reporting: report.is_some(),
                    wanted: self.shared.settings.policy().claude_remote_control,
                    report,
                })
            }
            R::ClaudeRestart => {
                self.has(Capability::ClaudeRemoteControl)?;
                if !self.shared.settings.policy().claude_remote_control {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "Claude remote control is off on this computer; there is nothing to restart",
                    ));
                }
                // Queued for nobody, a restart would fire whenever a
                // session next came up — long after anyone asked.
                if self.shared.claude.report().is_none() {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "no session is reporting on this computer; there is nothing to restart",
                    ));
                }
                self.shared.claude.request_restart();
                to_value(&Queued { queued: true })
            }
            R::ClaudeRoster => {
                self.has(Capability::ClaudeSessions)?;
                let roster = self.shared.claude.roster();
                to_value(&wire::ClaudeRosterGet {
                    reporting: roster.is_some(),
                    roster,
                })
            }
            R::ClaudeSession(s) => {
                self.has(Capability::ClaudeSessions)?;
                crate::claude::sessions::check_selector(s.action, &s.id)
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                if !self.shared.settings.policy().claude_remote_control {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "Claude is off on this computer; no session verb runs",
                    ));
                }
                if self.shared.claude.report().is_none() {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "no session is reporting on this computer; there is nobody to run it",
                    ));
                }
                let request = self
                    .shared
                    .claude
                    .queue_session(s.action, s.id)
                    .ok_or_else(|| {
                        ApiError::new(
                            ErrorCode::Busy,
                            "the session has requests waiting that it has not taken",
                        )
                    })?;
                to_value(&wire::SessionQueued {
                    queued: true,
                    request,
                })
            }
            R::ActionsGet(q) => {
                // A request id is what `util::mint_id` makes: sixteen lowercase hex.
                if !wire::valid_node_id(&q.request) {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        "a request id is sixteen lowercase hex characters",
                    ));
                }
                match q.node {
                    None => {
                        self.has(Capability::ClaudeSessions)?;
                        let roster = self.shared.claude.roster();
                        to_value(&wire::ActionOutcome::find(
                            &q.request,
                            roster.as_ref(),
                            None,
                        ))
                    }
                    Some(id) => to_value(&self.nodes()?.action(checked_id(&id)?, &q.request)?),
                }
            }
            R::ControllerRotate(p) => {
                use crate::controller::rotation::{GRACE_DEFAULT, GRACE_MAX, GRACE_MIN};
                self.has(Capability::Controller)?;
                let c = self.shared.controller.as_ref().ok_or_else(|| {
                    ApiError::new(ErrorCode::Unsupported, "this agent holds no link key")
                })?;
                let grace = p.grace_secs.map_or(GRACE_DEFAULT, Duration::from_secs);
                if !(GRACE_MIN..=GRACE_MAX).contains(&grace) {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        format!(
                            "`controller.rotate`: grace_secs is {} to {}",
                            GRACE_MIN.as_secs(),
                            GRACE_MAX.as_secs()
                        ),
                    ));
                }
                c.keys
                    .start(grace, |_, new| c.who.new_key(new, None))
                    .map_err(|e| ApiError::new(ErrorCode::Unavailable, e))?;
                if let Some(nodes) = &c.nodes {
                    let _ = nodes.refresh_who();
                }
                to_value(&c.info())
            }
            R::SantreeStatus => {
                self.has(Capability::Santree)?;
                let host = self
                    .shared
                    .controller
                    .as_ref()
                    .and_then(|c| c.session_host.as_ref())
                    .ok_or_else(|| ApiError::new(ErrorCode::Unsupported, "no session host here"))?;
                to_value(&host.status())
            }
            R::ToolsList => {
                let file = crate::controller::tools::file();
                to_value(&crate::controller::tools::home_tools(
                    &self.shared,
                    self.nodes()?,
                    file.as_deref(),
                ))
            }
            R::ToolsUpdateCopy(p) => {
                let ask = crate::link::wire::ToolUpdateParams {
                    request: crate::util::mint_id(),
                    tool: p.tool,
                    path: p.path,
                };
                let request = ask.request.clone();
                if p.computer == daedalus_tools::list::HOME {
                    let refused = |e| ApiError::new(ErrorCode::Refused, e);
                    self.shared.tools.update(ask).map_err(refused)?;
                } else {
                    self.nodes()?.tool_update(checked_id(&p.computer)?, &ask)?;
                }
                to_value(&wire::ToolCopyAsked { request })
            }
            R::NodesWriteFile(p) => {
                self.has(Capability::NodesFile)?;
                to_value(&self.nodes_write_file(p)?)
            }
            R::MachinesUnknown => {
                self.has(Capability::Controller)?;
                to_value(&machines_unknown()?)
            }
            R::MachinesRows(p) => {
                self.has(Capability::Controller)?;
                to_value(&machines_rows(p)?)
            }
            R::ApplyPreview => {
                self.has(Capability::SiteDraft)?;
                to_value(&self.apply_preview()?)
            }
            R::ApplyRun(p) => {
                self.has(Capability::ApplyRunner)?;
                to_value(&self.apply_run(p)?)
            }
            R::UpdatesQueueRead => {
                self.has(Capability::UpdatesStore)?;
                to_value(&updates::read()?)
            }
            R::UpdatesQueueWrite(p) => {
                self.has(Capability::UpdatesStore)?;
                to_value(&updates::write(p)?)
            }
            R::UpdatesQueueRun(p) => {
                self.has(Capability::UpdatesStore)?;
                self.has(Capability::Root)?;
                to_value(&self.updates_queue_run(p)?)
            }
            R::UpdatesRuns => {
                self.has(Capability::UpdatesStore)?;
                self.updates_reconcile();
                to_value(&updates::runs()?)
            }
            R::UpdatesListWrite(p) => {
                self.has(Capability::UpdatesStore)?;
                to_value(&updates::list_write(p)?)
            }
            R::RootRun(p) => {
                self.has(Capability::Root)?;
                // The file's one writer is `nodes.write_file`, which renders
                // it here: no caller hands the helper its bytes.
                if p.verb == NODES_FILE_VERB {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        format!("`{NODES_FILE_VERB}` runs only through `nodes.write_file`"),
                    ));
                }
                to_value(&self.root_run(p)?)
            }
            R::RootFollow(p) => {
                self.has(Capability::Root)?;
                to_value(&self.root_follow(p)?)
            }
            R::NodesList => to_value(&wire::NodesList {
                nodes: self.nodes()?.list(),
            }),
            R::PhonesList => {
                let failed =
                    |e: String| ApiError::new(ErrorCode::Internal, format!("`phones.list`: {e}"));
                let phones = self
                    .nodes()?
                    .phones()
                    .map_err(|e| failed(format!("{e:#}")))?;
                let rows = phones
                    .into_iter()
                    .map(|p| {
                        RawValue::from_string(p.to_string()).map_err(|e| failed(e.to_string()))
                    })
                    .collect::<Result<_, _>>()?;
                to_value(&wire::MachineRows { rows })
            }
            R::NodesGet(p) => {
                let nodes = self.nodes()?;
                let mut node = nodes.get(checked_id(&p.id)?, p.full)?;
                let status = node.node.status.as_mut();
                if let (Some(front), Some(line)) =
                    (status.and_then(|s| s.front.as_mut()), nodes.line())
                {
                    line.addresses(&p.id, front);
                }
                to_value(&node)
            }
            R::NodesProviders(p) => to_value(&self.nodes()?.providers(checked_id(&p.id)?)?),
            R::NodesClaude(p) => to_value(&self.nodes()?.claude(checked_id(&p.id)?)?),
            R::NodesClaudeRoster(p) => to_value(&self.nodes()?.claude_roster(checked_id(&p.id)?)?),
            R::NodesClaudeSession(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                crate::claude::sessions::check_selector(c.action, &c.session)
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.claude_session(&c.id, c.action, &c.session)?)
            }
            R::NodesProviderModel(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                let p = crate::node::providers::ProviderModelParams {
                    kind: c.kind,
                    action: c.action,
                    model: c.model,
                    pinned: c.pinned.unwrap_or(false),
                    replacing: c.replacing,
                    request: crate::util::mint_id(),
                };
                p.check()
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.provider_model(&c.id, p)?)
            }
            R::NodesProviderInstall(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                let p = crate::node::providers::ProviderInstallParams {
                    request: crate::util::mint_id(),
                    kind: c.kind,
                    version: c.version,
                    url: c.url,
                    size: c.size,
                    sha256: c.sha256,
                };
                p.check()
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.provider_install(&c.id, p)?)
            }
            R::NodesProviderPower(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                let p = crate::node::providers::ProviderPowerParams {
                    request: crate::util::mint_id(),
                    kind: c.kind,
                    wanted: c.wanted,
                };
                p.check()
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.provider_power(&c.id, p)?)
            }
            R::NodesRunners(p) => to_value(&self.nodes()?.runners(checked_id(&p.id)?)?),
            R::NodesInventory(p) => to_value(&self.nodes()?.inventory(checked_id(&p.id)?)?),
            R::NodesRunnerStart(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                let p = crate::node::runners::RunnerStartParams {
                    name: c.name,
                    repo: c.repo,
                    jitconfig: c.jitconfig,
                };
                p.check()
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.runner_start(&c.id, p)?)
            }
            R::NodesRunnerStop(c) => {
                let nodes = self.nodes()?;
                checked_id(&c.id)?;
                let p = crate::node::runners::RunnerStopParams { name: c.name };
                p.check()
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
                to_value(&nodes.runner_stop(&c.id, p)?)
            }
            R::NodesSetDesired(set) => {
                let nodes = self.nodes()?;
                to_value(&nodes.set_desired(desired_entries(set)?))
            }
            R::NodesCommand(c) => {
                let nodes = self.nodes()?;
                to_value(&nodes.command(checked_id(&c.id)?, c.command)?)
            }
        }
    }

    /// The machines this controller serves, where `nodes` is offered.
    fn nodes(&self) -> Result<&Arc<crate::controller::link::Registry>, ApiError> {
        self.has(Capability::Nodes)?;
        self.shared
            .nodes()
            .ok_or_else(|| ApiError::new(ErrorCode::Unsupported, "this agent serves no machines"))
    }

    /// `root.run`: one verb on the root helper, its unit's lines kept in the
    /// run store while it runs (`root.follow` reads them), its outcome the
    /// answer — or, with `detach`, the answer as soon as the unit has
    /// started, the rest the store's (`root.follow`). The helper is the
    /// authority on what exists; the words are checked here only so nonsense
    /// costs no root process.
    ///
    /// With the update family in the store (wave 6.7.3), an update verb's
    /// run is admitted there first: one scheduler for every door, refused
    /// while its kind is held.
    fn root_run(&self, p: wire::RootRun) -> Result<wire::RootRunOk, ApiError> {
        if matches!(p.verb.as_str(), "apply" | "register") {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "your home publishes the site itself",
            ));
        }
        if matches!(
            p.verb.as_str(),
            "secret-set" | "task-run" | "workspace-clone" | "deploy"
        ) {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the deployment writer owns this verb",
            ));
        }
        if matches!(p.verb.as_str(), "build" | "build-cancel") {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the deploy scheduler owns builds",
            ));
        }
        let admitted = match updates::kind_of(&p.verb) {
            Some(_) if self.has(Capability::UpdatesStore).is_ok() => {
                self.updates_reconcile();
                updates::admit(
                    &p.verb,
                    &crate::util::mint_id(),
                    p.payload.as_deref(),
                    false,
                )?
                .id
                .into()
            }
            _ => None,
        };
        self.root_run_as(p, admitted, None)
    }

    /// Settle the update runs this controller lost (wave 6.7.3) from the
    /// status files their verbs left, before anything is admitted.
    fn updates_reconcile(&self) {
        if let Some(dir) = &self.updates_verbs {
            updates::reconcile(dir);
        }
    }

    /// `updates.queue.run` (wave 6.7.3): the batch the store holds, claimed
    /// by one detached `image-update` run. A member whose ceremony was not
    /// typed when it was queued releases the claim before anything runs.
    fn updates_queue_run(&self, p: wire::UpdatesQueueRun) -> Result<wire::RootRunOk, ApiError> {
        self.updates_reconcile();
        let request = serde_json::json!({ "actor": p.actor }).to_string();
        let admitted = updates::admit(
            "image-update",
            &crate::util::mint_id(),
            Some(&request),
            true,
        )?;
        let claim = admitted.claim.clone().unwrap_or_default();
        // The batch the caller checked (its ceremonies against today's pins),
        // or nothing: a queue that changed since that read is not run.
        if updates::sha256_of(&claim) != p.sha256 {
            updates::cancel(admitted.id);
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "the queue changed since it was read; read it again",
            ));
        }
        let payload = match updates::batch_payload(&claim, &p.actor) {
            Ok(payload) => payload,
            Err(why) => {
                updates::cancel(admitted.id);
                return Err(ApiError::new(ErrorCode::BadRequest, why));
            }
        };
        self.root_run_as(
            wire::RootRun {
                verb: "image-update".into(),
                selectors: Default::default(),
                payload: Some(payload),
                detach: Some(true),
            },
            Some(admitted.id),
            None,
        )
    }

    fn root_run_as(
        &self,
        p: wire::RootRun,
        admitted: Option<i64>,
        publication: Option<apply::publication::Lease>,
    ) -> Result<wire::RootRunOk, ApiError> {
        use crate::controller::root::{self, relay::RelayError, relay::Relayed};
        let socket = self
            .root_socket
            .clone()
            .ok_or_else(|| ApiError::new(ErrorCode::Unsupported, "no root helper is configured"))?;
        if !root::valid_name(&p.verb) {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "`root.run`: a verb is [a-z][a-z0-9-]{0,31}",
            ));
        }
        if p.selectors
            .iter()
            .any(|(k, v)| !root::valid_name(k) || !root::valid_free_value(v, root::MAX_PATTERN_LEN))
        {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "`root.run`: a selector is a name and a value of printable ASCII, at most 256, not starting with -",
            ));
        }
        if p.payload
            .as_ref()
            .is_some_and(|x| x.len() > root::MAX_PAYLOAD)
        {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!(
                    "`root.run`: a payload is at most {} bytes",
                    root::MAX_PAYLOAD
                ),
            ));
        }
        let run = publication
            .as_ref()
            .and_then(|l| l.registration_run())
            .unwrap_or_else(crate::util::mint_id);
        // The effect boundary: from here the store holds the run as begun.
        if let Some(id) = admitted {
            if let Err(e) = updates::begin(id, &run) {
                updates::cancel(id);
                return Err(e);
            }
        }
        if let Some(lease) = &publication {
            lease.check()?;
        }
        let verb = p.verb.clone();
        let request = root::Request {
            verb: p.verb,
            id: run.clone(),
            selectors: p.selectors,
            payload: p.payload,
        };
        tracing::info!(verb = %verb, run = %run, detach = ?p.detach, "root: asking the helper");
        self.runs.begin(&run, &verb);
        let relay = {
            let runs = Arc::clone(&self.runs);
            let (run, verb) = (run.clone(), verb.clone());
            move || {
                let answer = root::relay::run(&socket, &request, ROOT_SILENCE, |r| match r {
                    Relayed::Started => runs.started(&run),
                    Relayed::Progress(line) => runs.line(&run, line),
                });
                match answer {
                    Ok(a) => {
                        tracing::info!(verb = %verb, run = %run, outcome = ?a.outcome, detail = %a.detail, "root: answered");
                        Ok(wire::RootRunOk {
                            run,
                            verb,
                            outcome: Some(a.outcome),
                            detail: a.detail,
                            verbs: a.verbs,
                        })
                    }
                    Err(e) => {
                        tracing::warn!(verb = %verb, run = %run, error = %e, "root: no answer");
                        Err(match &e {
                            RelayError::Refused { code: c, .. }
                                if c == root::code::BAD_REQUEST
                                    || c == root::code::UNKNOWN_VERB =>
                            {
                                ApiError::new(ErrorCode::BadRequest, e.to_string())
                            }
                            _ => ApiError::new(ErrorCode::Unavailable, e.to_string()),
                        })
                    }
                }
            }
        };
        let record = {
            let runs = Arc::clone(&self.runs);
            let run = run.clone();
            let verb = verb.clone();
            let verbs_dir = self.updates_verbs.clone();
            let publisher = publication.map(|lease| (self.clone(), lease));
            move |r: &Result<wire::RootRunOk, ApiError>| {
                match r {
                    Ok(ok) => {
                        runs.finish(&run, ok.outcome.unwrap_or(wire::Outcome::Done), &ok.detail)
                    }
                    Err(e) => runs.finish(&run, wire::Outcome::Failed, &e.msg),
                }
                if let Some((api, lease)) = publisher {
                    lease.completed(&api, r.as_ref().ok());
                }
                if let (Some(id), Some(dir)) = (admitted, verbs_dir.as_deref()) {
                    let answer = r
                        .as_ref()
                        .ok()
                        .map(|ok| ok.outcome.unwrap_or(wire::Outcome::Done));
                    updates::settle(id, &run, &verb, dir, answer);
                }
            }
        };
        if p.detach != Some(true) {
            let answer = relay();
            record(&answer);
            return answer;
        }
        // The answer goes out first and the store moves after it, so a wait
        // the store's move ends finds the answer already there.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("root-run".into())
            .spawn(move || {
                let answer = relay();
                let _ = tx.send(answer.clone());
                record(&answer);
            })
            .map_err(|e| {
                ApiError::new(ErrorCode::Internal, format!("no thread for the run: {e}"))
            })?;
        let started = self.runs.wait_started(&run, ROOT_DETACH_WAIT);
        if let Ok(answer) = rx.try_recv() {
            return answer;
        }
        if !started {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                format!(
                    "the root helper did not start `{verb}` within {} s; root.follow {run} says what became of it",
                    ROOT_DETACH_WAIT.as_secs()
                ),
            ));
        }
        Ok(wire::RootRunOk {
            run,
            verb,
            outcome: None,
            detail: String::new(),
            verbs: None,
        })
    }

    /// `nodes.write_file` (wave 6.3.3): render site/nodes.json from the
    /// table's rows here (controller-core `nodes_file`), and commit it
    /// through the root helper's `nodes-file` verb, which takes the rebuild
    /// lock, checks the base again and commits that one path. The file read
    /// here is only the early answer and the words; it is never authority.
    fn nodes_write_file(
        &self,
        p: wire::NodesWriteFile,
    ) -> Result<wire::NodesFileWritten, ApiError> {
        use daedalus_controller_core::nodes_file::{self, Refusal};
        use wire::NodesFileOutcome as O;
        let bad =
            |m: &str| ApiError::new(ErrorCode::BadRequest, format!("`nodes.write_file`: {m}"));
        if !nodes_file::valid_base(&p.base) {
            return Err(bad("base is `absent` or a lowercase sha256"));
        }
        if p.actor.is_empty() || p.actor.len() > 200 || p.actor.chars().any(char::is_control) {
            return Err(bad(
                "actor is 1 to 200 characters, none a control character",
            ));
        }
        let answer = |outcome, detail: &str| wire::NodesFileWritten {
            outcome,
            commit: None,
            sha256: None,
            fields: vec![],
            conflicts: vec![],
            detail: detail.into(),
            run: None,
        };
        let table = serde_json::to_value(&p.rows).map_err(|_| bad("the rows are not JSON"))?;
        let Some(site) = &self.site else {
            return Ok(answer(O::Refused, "your home is not told where site/ is"));
        };
        let committed = match std::fs::read(site.join("nodes.json")) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Ok(answer(
                    O::Refused,
                    &format!(
                        "site/nodes.json cannot be read ({}); it is never replaced",
                        e.kind()
                    ),
                ))
            }
        };
        let bind = p.bind.as_ref().map(nodes_file::Bind::from);
        let plan = match nodes_file::plan_bind(&table, bind.as_ref(), committed.as_deref(), &p.base)
        {
            Ok(plan) => plan,
            Err(Refusal::BindingStale) => {
                return Ok(answer(
                    O::BindingStale,
                    "the binding changed since it was read; nothing was written",
                ))
            }
            Err(Refusal::Invalid) => return Err(bad("the rows do not render a valid nodes.json")),
            Err(Refusal::Committed) => {
                return Ok(answer(
                    O::Refused,
                    "site/nodes.json is malformed or from a newer engine; it is never replaced",
                ))
            }
            Err(Refusal::Stale) => {
                return Ok(answer(
                    O::Stale,
                    "site/nodes.json is not the base the rows were read after",
                ))
            }
        };
        let conflicts = plan
            .conflicts
            .iter()
            .map(|c| wire::NodesAliasConflict {
                alias: c.alias.clone(),
                claims: c
                    .claims
                    .iter()
                    .map(|c| wire::NodesAliasClaim {
                        node: c.node.clone(),
                        kind: c.kind.clone(),
                        model: c.model.clone(),
                    })
                    .collect(),
            })
            .collect();
        let mut out = wire::NodesFileWritten {
            sha256: Some(plan.sha256.clone()),
            conflicts,
            ..answer(O::Unchanged, "unchanged")
        };
        if !plan.changed {
            return Ok(out);
        }
        let payload = serde_json::json!({
            "actor": p.actor,
            "summary": plan.fields.join(", "),
            "base": plan.base,
            "sha256": plan.sha256,
            "file": plan.bytes,
        });
        let ran = self.root_run(wire::RootRun {
            verb: NODES_FILE_VERB.into(),
            selectors: Default::default(),
            payload: Some(payload.to_string()),
            detach: None,
        })?;
        let (outcome, commit) = nodes_file_outcome(ran.outcome, &ran.detail);
        if outcome == O::Committed {
            out.fields = plan.fields;
        }
        out.outcome = outcome;
        out.commit = commit;
        out.detail = ran.detail;
        out.run = Some(ran.run);
        Ok(out)
    }

    /// `root.follow`: a run's lines past `after`, and how it stands.
    fn root_follow(&self, p: wire::RootFollow) -> Result<wire::RootFollowOk, ApiError> {
        let f = self
            .runs
            .follow(&p.run, p.after.unwrap_or(0))
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!(
                        "no run {:?}: your home never ran it, or has forgotten it",
                        p.run.chars().take(64).collect::<String>()
                    ),
                )
            })?;
        Ok(wire::RootFollowOk {
            run: f.summary.into(),
            lines: f
                .lines
                .into_iter()
                .map(|(seq, line)| wire::RootLine { seq, line })
                .collect(),
            next: f.next,
            more: f.more,
            dropped: f.dropped,
        })
    }

    fn system_info(&self) -> SystemInfo {
        let f = &self.shared.facts;
        let os_uptime = crate::node::power::os_uptime_secs();
        SystemInfo {
            api: API_VERSION,
            version: crate::VERSION.into(),
            holds: self.holds.clone(),
            hostname: crate::core::facts::hostname(),
            os: OsInfo {
                os: f.os.clone(),
                name: f.os_name.clone(),
                version: f.os_version.clone(),
                arch: f.arch.clone(),
                cpu: f.cpu.clone(),
                memory_bytes: f.memory_bytes,
            },
            uptime_secs: self.shared.started.elapsed().as_secs(),
            os_uptime_secs: os_uptime,
            booted_at: os_uptime.map(crate::core::state::rfc3339_ago),
            role: self.role,
            telemetry: self.telemetry,
            capabilities: self.capabilities.clone(),
            controller: self.shared.controller.as_ref().map(ControllerParts::info),
        }
    }
}

fn to_value<T: Serialize>(v: &T) -> Result<Box<RawValue>, ApiError> {
    serde_json::value::to_raw_value(v)
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// A node id as a selector: sixteen lowercase hex characters.
fn checked_id(id: &str) -> Result<&str, ApiError> {
    if wire::valid_node_id(id) {
        Ok(id)
    } else {
        Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("a node id is sixteen lowercase hex characters, not {id:?}"),
        ))
    }
}

/// A machine's name as `nodes.set_desired` hands it: not blank, at most
/// `MAX_NODE_NAME` characters, no control character — it becomes a label
/// value in `/nodes/metrics`.
fn checked_name(id: &str, name: &str) -> Result<(), ApiError> {
    let bad = if name.trim().is_empty() {
        "is blank".to_string()
    } else if name.chars().count() > wire::MAX_NODE_NAME {
        format!("is longer than {} characters", wire::MAX_NODE_NAME)
    } else if name.chars().any(char::is_control) {
        "has a control character".to_string()
    } else {
        return Ok(());
    };
    Err(ApiError::new(
        ErrorCode::BadRequest,
        format!("{id}: the name {bad}"),
    ))
}

/// The app's set, every entry checked before any is applied: the id is its
/// key's node id, no id is named twice, and no policy names the session
/// host (the controller fills it, registry.rs `effective`), and a pinned
/// runner release is one of GitHub's (runners/ `check_pin`). An approved
/// entry without a policy gets `Policy::default()`; a revoked one's policy
/// is kept unused.
pub(super) fn desired_entries(
    set: wire::SetDesired,
) -> Result<Vec<crate::controller::link::DesiredEntry>, ApiError> {
    let mut seen = std::collections::HashSet::new();
    set.nodes
        .into_iter()
        .map(|n| {
            checked_id(&n.id)?;
            let key = crate::identity::parse_public_key(&n.public_key)
                .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("{}: {e}", n.id)))?;
            let of_key = crate::identity::node_id_of(&key);
            if of_key != n.id {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    format!(
                        "{} is not the node id of its public_key ({of_key} is)",
                        n.id
                    ),
                ));
            }
            if !seen.insert(n.id.clone()) {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    format!("{} is named twice", n.id),
                ));
            }
            if let Some(name) = &n.name {
                checked_name(&n.id, name)?;
            }
            let (mut policy, offer_lemonade, alert_link) = n.policy.map_or_else(
                || (Policy::default(), false, true),
                |d| (d.policy, d.offer_lemonade, d.alert_link),
            );
            if policy.session_host.is_some() {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    format!("{}: the session host is your home's to name", n.id),
                ));
            }
            policy.claude_workdir = policy.claude_workdir.filter(|w| !w.trim().is_empty());
            if let Some(pin) = &policy.runners.pin {
                crate::node::runners::check_pin(pin)
                    .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("{}: {e}", n.id)))?;
            }
            Ok(crate::controller::link::DesiredEntry {
                id: n.id,
                public_key: key,
                state: n.state,
                policy,
                kind: n.kind.unwrap_or(wire::NodeKind::Agent),
                name: n.name,
                offer_lemonade,
                alert_link,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The app's set: the policy the machine is sent and the offer the
    /// controller keeps; the session host is the controller's to name.
    #[test]
    fn the_desired_set_is_checked_before_it_is_taken() {
        let id = crate::identity::Identity::from_seed([7; 32]);
        let set = |policy: Value| -> Result<Vec<crate::controller::link::DesiredEntry>, ApiError> {
            desired_entries(
                serde_json::from_value(serde_json::json!({"nodes":[{
                    "id": id.node_id(), "public_key": id.public_key_hex(),
                    "state": "approved", "policy": policy
                }]}))
                .unwrap(),
            )
        };
        let e = set(serde_json::json!({
            "policy": {"awake_hold": true, "claude_remote_control": false, "claude_workdir": " ",
                       "providers": {"lemonade": {"port": 8000}}},
            "offer_lemonade": true,
            "alert_link": false
        }))
        .unwrap();
        assert!(e[0].offer_lemonade);
        assert!(!e[0].alert_link);
        assert_eq!(
            e[0].policy.claude_workdir, None,
            "a blank directory is none"
        );
        assert_eq!(
            e[0].policy.providers.lemonade.as_ref().and_then(|l| l.port),
            Some(8000)
        );
        let named = set(serde_json::json!({"policy": {
            "awake_hold": true, "claude_remote_control": true, "santree": true,
            "session_host": {"address": "evil.example:1", "public_key": "00"}
        }}));
        assert_eq!(named.unwrap_err().code, ErrorCode::BadRequest);
    }

    fn controller(extra: &str) -> (Arc<Shared>, Api) {
        let cfg: Config = toml::from_str(&format!("mode = \"controller\"\n{extra}")).unwrap();
        let shared = Arc::new(Shared::new(
            cfg.role(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            cfg.initial_policy(),
            crate::util::Shutdown::new(),
        ));
        let api = Api::new(Arc::clone(&shared), &cfg);
        (shared, api)
    }

    /// `ask_api`, its answer or error as JSON.
    fn ask(api: &Api, m: &str, p: Value) -> Value {
        match ask_api(api, m, p) {
            Ok(raw) => {
                serde_json::json!({ "ok": serde_json::from_str::<Value>(raw.get()).unwrap() })
            }
            Err(e) => serde_json::json!({ "err": e }),
        }
    }

    #[test]
    fn claude_status_and_restart() {
        let (shared, api) = controller("[controller]\nclaude_remote_control = true\n");
        // Nothing reported yet: nothing to restart.
        assert_eq!(
            ask(&api, "claude.status", Value::Null)["ok"],
            serde_json::json!({"reporting":false,"wanted":true,"report":null})
        );
        let early = ask(&api, "claude.restart", Value::Null);
        assert_eq!(early["err"]["code"], "unavailable");
        assert!(early["err"]["msg"].as_str().unwrap().contains("no session"));
        assert!(!shared.claude.instruction_waiting());

        let report = |pid| crate::claude::Report {
            state: crate::claude::ClaudeState::Running,
            pid: Some(pid),
            ..Default::default()
        };
        let policy = shared.settings.policy();
        assert!(!shared.claude.take_report(report(10), &policy).restart);
        assert_eq!(
            ask(&api, "claude.restart", Value::Null)["ok"],
            serde_json::json!({"queued":true})
        );
        assert!(shared.claude.instruction_waiting());
        assert!(
            shared.claude.take_report(report(11), &policy).restart,
            "the restart rides the next report, once"
        );
        assert!(!shared.claude.instruction_waiting());
        let status = ask(&api, "claude.status", Value::Null);
        assert_eq!(status["ok"]["report"]["pid"], 11);
        assert_eq!(status["ok"]["reporting"], true);

        // Off in the config: not offered.
        let (shared, off) = controller("");
        assert_eq!(
            ask(&off, "claude.restart", Value::Null)["err"]["code"],
            "unsupported"
        );
        assert!(!shared.claude.instruction_waiting());
    }

    #[test]
    fn the_roster_and_the_session_verbs() {
        const ID: &str = "abdda3a9-0cb2-43f1-b13e-37f25a755fce";
        let verb = |action: &str, id: &str| serde_json::json!({"action": action, "id": id});
        // Off in the config: neither is offered.
        let (_, off) = controller("");
        for (m, p) in [
            ("claude.roster", Value::Null),
            ("claude.session", verb("resume", ID)),
        ] {
            assert_eq!(ask(&off, m, p)["err"]["code"], "unsupported");
        }

        let (shared, api) = controller("[controller]\nclaude_remote_control = true\n");
        assert_eq!(
            ask(&api, "claude.roster", Value::Null)["ok"],
            serde_json::json!({"reporting":false,"roster":null})
        );
        // No session reports yet: nobody to run it.
        assert_eq!(
            ask(&api, "claude.session", verb("resume", ID))["err"]["code"],
            "unavailable"
        );
        // Selectors and parameters are checked before anything.
        for (m, p) in [
            ("claude.session", verb("resume", "0a1b2c3d")),
            ("claude.session", verb("remove", "../x")),
            (
                "claude.session",
                serde_json::json!({"action":"resume","id":ID,"cwd":"/"}),
            ),
            ("claude.roster", serde_json::json!({"x":1})),
        ] {
            let bad = ask(&api, m, p);
            assert_eq!(bad["err"]["code"], "bad_request", "{bad}");
        }

        let policy = shared.settings.policy();
        shared.claude.take_report(
            crate::claude::Report {
                state: crate::claude::ClaudeState::Running,
                ..Default::default()
            },
            &policy,
        );
        shared.claude.set_roster(crate::claude::Roster {
            reported_at: "t".into(),
            transcript_total: 4,
            ..Default::default()
        });
        let roster = ask(&api, "claude.roster", Value::Null);
        assert_eq!(roster["ok"]["reporting"], true);
        assert_eq!(roster["ok"]["roster"]["transcript_total"], 4);
        let resume = ask(&api, "claude.session", verb("resume", ID));
        assert_eq!(resume["ok"]["queued"], true);
        let request = resume["ok"]["request"].as_str().unwrap();
        assert_eq!(request.len(), 16);
        ask(&api, "claude.session", verb("stop", "0a1b2c3d"));
        assert!(shared.claude.instruction_waiting());
        // Handed to the session once, with the next report.
        let answer = shared.claude.take_report(Default::default(), &policy);
        assert_eq!(answer.sessions.len(), 2);
        assert_eq!(answer.sessions[0].id, ID);
        assert_eq!(answer.sessions[0].request, request);
        assert_eq!(answer.sessions[1].id, "0a1b2c3d");
        assert!(shared
            .claude
            .take_report(Default::default(), &policy)
            .sessions
            .is_empty());
        // A session that is not taking them is not piled on.
        for _ in 0..crate::core::shared::MAX_QUEUED_SESSIONS {
            assert!(shared
                .claude
                .queue_session(crate::claude::SessionAction::Stop, "0a1b2c3d".into())
                .is_some());
        }
        assert_eq!(
            ask(&api, "claude.session", verb("stop", "0a1b2c3d"))["err"]["code"],
            "busy"
        );
    }

    /// A request by its method's name, through the typed parse.
    fn ask_api(api: &Api, m: &str, p: Value) -> Result<Box<RawValue>, ApiError> {
        crate::ipc::rpc::Request {
            id: 1,
            m: m.into(),
            p,
        }
        .typed()
        .and_then(|r| api.call(r))
    }

    /// `root.run` through a fake helper: the progress lands in the run store
    /// under the run's id, the result is the answer, and a helper's refusal
    /// or absence is an error with the helper's words.
    #[cfg(unix)]
    #[test]
    fn root_run_relays_the_helper() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("daedalus-api-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("root.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let helper = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in [
                "{\"t\":\"progress\",\"line\":\"rebooting\"}\n{\"t\":\"result\",\"outcome\":\"done\",\"detail\":\"rebooting\"}\n",
                "{\"t\":\"error\",\"code\":\"unknown_verb\",\"msg\":\"no verb \\\"halt\\\"\"}\n",
            ] {
                let (s, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
                asked.push(line);
                (&s).write_all(answer.as_bytes()).unwrap();
            }
            asked
        });

        let text = format!(
            "mode = \"controller\"\ntelemetry = \"off\"\n[controller]\nroot_socket = {:?}\n",
            sock.display().to_string()
        );
        let cfg: Config = toml::from_str(&text).unwrap();
        let shared = Arc::new(Shared::new(
            cfg.role(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            cfg.initial_policy(),
            crate::util::Shutdown::new(),
        ));
        let api = Api::new(Arc::clone(&shared), &cfg);

        let ok: Value = serde_json::from_str(
            ask_api(&api, "root.run", serde_json::json!({"verb": "reboot"}))
                .unwrap()
                .get(),
        )
        .unwrap();
        assert_eq!(ok["outcome"], "done");
        assert_eq!(ok["detail"], "rebooting");
        assert_eq!(ok["verb"], "reboot");
        let run = ok["run"].as_str().unwrap().to_string();
        let followed: Value = serde_json::from_str(
            ask_api(&api, "root.follow", serde_json::json!({"run": run}))
                .unwrap()
                .get(),
        )
        .unwrap();
        assert_eq!(
            followed["lines"],
            serde_json::json!([{"seq": 1, "line": "rebooting"}])
        );

        let e = ask_api(&api, "root.run", serde_json::json!({"verb": "halt"})).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert!(e.msg.contains("halt"), "{}", e.msg);

        // Nonsense is refused here, before a root process is spent on it.
        for p in [
            serde_json::json!({"verb": "Reboot"}),
            serde_json::json!({"verb": "restart", "selectors": {"app": "a\nb"}}),
            serde_json::json!({"verb": "restart", "selectors": {"app": "-rf"}}),
            serde_json::json!({"verb": "secret", "payload": "x".repeat(crate::controller::root::MAX_PAYLOAD + 1)}),
            serde_json::json!({"verb": "reboot", "unit": "sshd.service"}),
        ] {
            assert_eq!(
                ask_api(&api, "root.run", p.clone()).unwrap_err().code,
                ErrorCode::BadRequest,
                "{p}"
            );
        }
        let asked = helper.join().unwrap();
        assert!(
            asked[0].starts_with("{\"verb\":\"reboot\",\"id\":\""),
            "{}",
            asked[0]
        );

        // The helper gone: unavailable, saying so.
        drop(std::fs::remove_file(&sock));
        let e = ask_api(&api, "root.run", serde_json::json!({"verb": "reboot"})).unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable);
        let _ = std::fs::remove_dir_all(dir);

        // No socket configured: not offered at all.
        let plain: Config = toml::from_str("mode = \"controller\"").unwrap();
        let api = Api::new(shared, &plain);
        assert_eq!(
            ask_api(&api, "root.run", serde_json::json!({"verb": "status"}))
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
    }

    /// `nodes.write_file` renders here and hands the helper the bytes, the
    /// base and the digest; an unchanged file costs no root run, a stale
    /// base none either; the verb is never `root.run`'s.
    #[cfg(unix)]
    #[test]
    fn nodes_write_file_renders_here_and_commits_through_the_helper() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("daedalus-api-nodes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site")).unwrap();
        let sock = dir.join("root.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let helper = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in [
                "{\"t\":\"result\",\"outcome\":\"done\",\"detail\":\"committed 0123456789abcdef0123456789abcdef01234567\"}\n",
                "{\"t\":\"result\",\"outcome\":\"refused\",\"detail\":\"stale: another write landed\"}\n",
                "{\"t\":\"result\",\"outcome\":\"refused\",\"detail\":\"site/nodes.json is dirty\"}\n",
            ] {
                let (s, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
                asked.push(line);
                (&s).write_all(answer.as_bytes()).unwrap();
            }
            asked
        });
        let text = format!(
            "mode = \"controller\"\ntelemetry = \"off\"\n[controller]\nroot_socket = {:?}\n",
            sock.display().to_string()
        );
        let cfg: Config = toml::from_str(&text).unwrap();
        let shared = Arc::new(Shared::new(
            cfg.role(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            cfg.initial_policy(),
            crate::util::Shutdown::new(),
        ));
        let mut api = Api::new(Arc::clone(&shared), &cfg);
        api.site = Some(dir.join("site"));
        let rows = serde_json::json!([{"id":"00000000000000a1","state":"approved","os":"windows",
            "hostname":"GPU","policy":{"name":"gpu","providers":{"lemonade":{"offer":true}}}}]);
        let ask = |base: &str| -> Value {
            serde_json::from_str(
                ask_api(
                    &api,
                    "nodes.write_file",
                    serde_json::json!({"rows": rows, "base": base, "actor": "admin"}),
                )
                .unwrap()
                .get(),
            )
            .unwrap()
        };
        let first = ask("absent");
        assert_eq!(first["outcome"], "committed", "{first}");
        assert_eq!(first["commit"], "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(
            first["fields"],
            serde_json::json!(["gpu joined (offers lemonade)"])
        );
        assert_eq!(ask("absent")["outcome"], "stale");
        assert_eq!(ask("absent")["outcome"], "refused");

        // What the helper was handed: the rendered bytes, never the rows.
        let asked = helper.join().unwrap();
        let req: Value = serde_json::from_str(&asked[0]).unwrap();
        assert_eq!(req["verb"], NODES_FILE_VERB);
        let payload: Value = serde_json::from_str(req["payload"].as_str().unwrap()).unwrap();
        let file = payload["file"].as_str().unwrap();
        assert_eq!(payload["base"], "absent");
        assert_eq!(
            payload["sha256"],
            daedalus_controller_core::nodes_file::sha256_hex(file.as_bytes())
        );
        assert!(file.contains("\"gpu\"") && !file.contains("GPU"));

        // The committed file is what the rows render: unchanged, no run.
        std::fs::write(dir.join("site/nodes.json"), file).unwrap();
        let sha = payload["sha256"].as_str().unwrap().to_string();
        let same = ask(&sha);
        assert_eq!(same["outcome"], "unchanged");
        assert!(same["run"].is_null());
        // A binding chosen from a revision the file does not hold: refused
        // before any run (the file has no binding for `chat`, revision 0).
        let bind = serde_json::json!({"rows": rows, "base": sha, "actor": "admin",
            "bind": {"alias": "chat", "expected": 1, "machine": "00000000000000a1",
                "kind": "lemonade", "model": "Qwen3-8B-GGUF"}});
        let stale: Value =
            serde_json::from_str(ask_api(&api, "nodes.write_file", bind).unwrap().get()).unwrap();
        assert_eq!(stale["outcome"], "binding_stale", "{stale}");
        assert!(stale["run"].is_null());
        // A base older than the file: stale before any run.
        assert_eq!(ask("absent")["outcome"], "stale");
        // A file this engine cannot read is never replaced.
        std::fs::write(dir.join("site/nodes.json"), "{\"schemaVersion\":2}").unwrap();
        let unreadable = daedalus_controller_core::nodes_file::sha256_hex(b"{\"schemaVersion\":2}");
        assert_eq!(ask(&unreadable)["outcome"], "refused");

        let refused = |p: Value| ask_api(&api, "nodes.write_file", p).unwrap_err().code;
        for p in [
            serde_json::json!({"rows": rows, "base": "ABC", "actor": "admin"}),
            serde_json::json!({"rows": rows, "base": "absent", "actor": ""}),
            serde_json::json!({"rows": rows, "base": "absent", "actor": "a\nb"}),
            serde_json::json!({"rows": [{"id":"x"}], "base": "absent", "actor": "admin"}),
            serde_json::json!({"rows": rows, "base": "absent", "actor": "a", "file": "{}"}),
        ] {
            assert_eq!(refused(p.clone()), ErrorCode::BadRequest, "{p}");
        }
        let mut twice = rows.clone();
        twice.as_array_mut().unwrap().push(rows[0].clone());
        twice[1]["id"] = serde_json::json!("00000000000000b2");
        assert_eq!(
            refused(serde_json::json!({"rows": twice, "base": unreadable, "actor": "admin"})),
            ErrorCode::BadRequest
        );
        assert_eq!(
            ask_api(
                &api,
                "root.run",
                serde_json::json!({"verb": "nodes-file", "payload": "{}"})
            )
            .unwrap_err()
            .code,
            ErrorCode::BadRequest
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_nodes_file_verb_says_how_it_ended() {
        assert_eq!(
            daedalus_controller_core::nodes_file::LEMONADE_DEFAULT_PORT,
            crate::node::providers::LEMONADE_DEFAULT_PORT
        );
        use wire::{NodesFileOutcome as O, Outcome};
        let c = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            nodes_file_outcome(Some(Outcome::Done), &format!("committed {c}")),
            (O::Committed, Some(c.into()))
        );
        assert_eq!(
            nodes_file_outcome(Some(Outcome::Done), "unchanged"),
            (O::Unchanged, None)
        );
        assert_eq!(
            nodes_file_outcome(Some(Outcome::Refused), "stale: x"),
            (O::Stale, None)
        );
        for (o, d) in [
            (Some(Outcome::Done), "committed nothing"),
            (Some(Outcome::Done), "committed 0123"),
            (Some(Outcome::Failed), "unchanged"),
            (None, "committed 0123456789abcdef0123456789abcdef01234567"),
            (Some(Outcome::Refused), "dirty"),
        ] {
            assert_eq!(nodes_file_outcome(o, d), (O::Refused, None), "{d}");
        }
    }

    /// A `detach` run answers once the helper says the unit started; its
    /// later lines and its outcome are the store's, read with `root.follow`
    /// from any line. A refusal before the start
    /// is the answer itself.
    #[cfg(unix)]
    #[test]
    fn a_detached_run_answers_at_its_start_and_is_followed() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("daedalus-api-detach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("root.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let helper = std::thread::spawn(move || {
            let accept = || {
                let (s, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(s.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                s
            };
            let s = accept();
            (&s).write_all(b"{\"t\":\"started\",\"unit\":\"daedalus-build@x.service\"}\n{\"t\":\"progress\",\"line\":\"one\"}\n").unwrap();
            wait.recv().unwrap();
            (&s).write_all(b"{\"t\":\"progress\",\"line\":\"two\"}\n{\"t\":\"result\",\"outcome\":\"failed\",\"detail\":\"fence\"}\n").unwrap();
            drop(s);
            let s = accept();
            (&s).write_all(
                b"{\"t\":\"result\",\"outcome\":\"refused\",\"detail\":\"another build runs\"}\n",
            )
            .unwrap();
        });

        let text = format!(
            "mode = \"controller\"\ntelemetry = \"off\"\n[controller]\nroot_socket = {:?}\n",
            sock.display().to_string()
        );
        let cfg: Config = toml::from_str(&text).unwrap();
        let shared = Arc::new(Shared::new(
            cfg.role(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            cfg.initial_policy(),
            crate::util::Shutdown::new(),
        ));
        let api = Api::new(shared, &cfg);
        let call = |m: &str, p: Value| -> Value {
            serde_json::from_str(ask_api(&api, m, p).unwrap().get()).unwrap()
        };

        let ok = call(
            "root.run",
            serde_json::json!({"verb": "restart", "detach": true}),
        );
        assert_eq!(ok["outcome"], Value::Null, "{ok}");
        let run = ok["run"].as_str().unwrap().to_string();
        let followed = call("root.follow", serde_json::json!({"run": run}));
        assert_eq!(followed["run"]["started"], true);
        assert_eq!(followed["run"]["outcome"], Value::Null);
        go.send(()).unwrap();
        // The rest arrives in the store, not on the answered request.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let last = loop {
            let f = call("root.follow", serde_json::json!({"run": run, "after": 1}));
            if f["run"]["outcome"] != Value::Null || std::time::Instant::now() > deadline {
                break f;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(last["run"]["outcome"], "failed");
        assert_eq!(last["run"]["detail"], "fence");
        assert_eq!(
            last["lines"],
            serde_json::json!([{"seq": 2, "line": "two"}])
        );
        assert_eq!(last["next"], 2);

        let refused = call(
            "root.run",
            serde_json::json!({"verb": "restart", "detach": true}),
        );
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["detail"], "another build runs");
        helper.join().unwrap();

        assert_eq!(
            ask_api(&api, "root.follow", serde_json::json!({"run": "nope"}))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
