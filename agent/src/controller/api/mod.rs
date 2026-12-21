//! The local API: the one door the Daedalus app uses to reach the
//! controller — a unix socket on the box, mounted into the app's container
//! (PLAN, feature 13). Served only where the role says so (role.rs
//! `api_socket`: the controller); a node never listens on one.
//!
//! **Who may connect.** Every connection is checked by its peer's
//! credentials (`SO_PEERCRED`): the agent's own uid is always served, and
//! so are the HOST uids config.toml lists in `[controller]
//! api_allowed_uids` (`peer_allowed`); anyone else gets a `forbidden` line
//! and a closed connection. Under rootless podman a container's uid 0 is
//! the operator's uid on the host — the controller's own — but the
//! published app image runs as `node` (container uid 1000, host uid
//! 100999), so the app's container passes only if nix lists that uid or
//! runs the container with `--userns=keep-id` (which maps the operator in
//! as itself); the agent supports both and chooses neither. The socket is
//! 0600 in a directory made 0700 (os `serve_local_socket`); with uids
//! listed, 0666 in one made 0711 — the kernel would refuse their connect
//! to a 0600 socket before the peer check ran, so the check is the gate.
//!
//! **Limits.** At most `MAX_CONNECTIONS` connections at once (one more gets
//! `busy` and is closed); `hello` must arrive within `HELLO_DEADLINE` or
//! the connection is closed; a write that cannot complete within
//! `WRITE_TIMEOUT` — a peer that stopped reading — breaks the connection
//! and tears it down, so no peer can pin a thread. Each connection is a
//! few threads and two descriptors: the unit nix writes should give the
//! process room (`LimitNOFILE`).
//!
//! **Framing.** Newline-delimited JSON, one object per line, a line at most
//! `MAX_LINE` bytes. A request is `{"id":<u64>,"m":"<method>","p":{…}}`,
//! answered by `{"id":…,"ok":…}` or `{"id":…,"err":{"code","msg"}}`; an
//! event is `{"e":"<name>","p":{…}}`. Requests are handled concurrently
//! (up to `MAX_IN_FLIGHT` per connection), so answers can come back in
//! another order than asked — match them by `id`. wire.rs has every type
//! and pins each one's JSON.
//!
//! **Versioned.** The first request on a connection must be
//! `hello` `{"api":1,"client":"<name/version>"}`; its answer says the
//! agent's version, mode, hostname and capabilities. A client asking for
//! another API version gets a `version` error carrying the one this agent
//! speaks (`API_VERSION`) — the version is read before anything else in
//! `hello`, and unknown fields there and in the envelope are ignored, so a
//! newer client always gets that answer (wire.rs); anything before a
//! `hello` gets `bad_request`.
//! The app and the controller ship from one engine rev, but the app moves
//! on save (dev mode) and the controller with a lock bump: the app compares
//! `hello`'s version with the release its engine builds and says so when
//! they differ, rather than reading a contract it does not share.
//!
//! **Fixed verbs.** The "no shell" rule: each method is a fixed verb with
//! typed parameters (wire.rs `ApiRequest`, one list with each method's
//! answer). None takes a command, a path or a flag from the caller, and
//! none ever will.
//!
//! | method             | answers                                               | needs                   |
//! |--------------------|-------------------------------------------------------|-------------------------|
//! | `hello`            | `HelloOk`                                              | first on the connection |
//! | `events.subscribe` | `{}`, then the events below                           | —                       |
//! | `system.info`      | `SystemInfo`: version, mode, OS, uptime, role, capabilities | —                  |
//! | `claude.status`    | `ClaudeStatus`: the session's last report              | `claude.remote_control` |
//! | `claude.restart`   | `Queued`; the session restarts the server (`unavailable` while off or no session reports) | `claude.remote_control` |
//! | `claude.roster`    | `ClaudeRosterGet`: the session's roster of Claude sessions (claude/roster/) | `claude.sessions` |
//! | `claude.session`   | `SessionQueued`: one verb `{action, id}` queued for the session; its roster's `actions` reports it under `request` | `claude.sessions` |
//! | `telemetry.get`    | `TelemetryGet`: the document at the configured level   | —                       |
//! | `actions.get`      | `ActionOutcome` or null: how one verb request `{request, node?}` stands — the roster's `actions` (a session verb) or the providers' (a provider verb) of that machine, or of the controller's own session | `nodes`, or `claude.sessions` without `node` |
//! | `nodes.list`       | `NodesList`: every machine known, its standing, connection, shape and status document | `nodes` |
//! | `nodes.get`        | `NodeDetail`: one machine's key and hello; with `full`, its telemetry and providers document too `{id, full?}` | `nodes` |
//! | `nodes.providers`  | `NodeProviders`: its providers document `{id}`        | `nodes`                 |
//! | `nodes.claude`     | `NodeClaude`: its full Claude report `{id}`            | `nodes`                 |
//! | `nodes.claude_roster` | `NodeClaudeRoster`: its roster of Claude sessions `{id}` | `nodes`             |
//! | `nodes.claude_session` | `ClaudeSessionSent`: one verb `{id, action, session}` delivered and acknowledged | `nodes` |
//! | `nodes.provider_model` | `ProviderModelSent`: one residency verb `{id, kind, action, model, pinned?, replacing?}` delivered and acknowledged | `nodes` |
//! | `nodes.provider_install` | `ProviderInstallSent`: one install or update `{id, kind, version, url, size, sha256}` delivered and acknowledged; it runs on, its phases in the providers document | `nodes` |
//! | `nodes.provider_power` | `ProviderPowerSent`: start or stop `{id, kind, wanted}` delivered and acknowledged | `nodes` |
//! | `nodes.runners`    | `NodeRunners`: its runners document `{id}` — whether a GitHub runner can start there, the release it holds, its runs | `nodes` |
//! | `nodes.runner_start` | `RunnerSent`: one just-in-time GitHub runner `{id, name, repo, jitconfig}` delivered and acknowledged; it runs one job, its phases in the runners document under `name` | `nodes` |
//! | `nodes.runner_stop` | `RunnerSent`: end the runner `{id, name}`, delivered and acknowledged | `nodes` |
//! | `nodes.set_desired`| `SetDesiredOk`: the app's complete approved/revoked set with policies and names `{nodes:[…]}` | `nodes` |
//! | `nodes.command`    | `CommandOk`: delivered, or queued `{id, command}`      | `nodes`                 |
//! | `controller.rotate`| `ControllerInfo` with its `rotation`: a new controller key, the old one retired after `{grace_secs?}` (controller/rotation.rs) | `controller` |
//! | `apply.compare` | Compare an in-memory preview or registry candidate. Only a result category leaves this call. | `controller` |
//! | `nodes.write_file` | `NodesFileWritten`: site/nodes.json rendered here from the app's rows `{rows, base, actor}` and committed by the root helper's `nodes-file` under the rebuild lock, with one model binding changed when `bind` names it: `committed`, `unchanged`, `stale` (the file is not `base`), `binding_stale` (the binding is not at `bind.expected`) or `refused` | `nodes.file` |
//! | `enrollment.device` | `DeviceDecision`: current grant for one authenticated phone operation | `controller` |
//! | `enrollment.phone` | `PhoneDecision`: existing phone token digest and approved machine under the current witness | `controller` |
//! | `machines.write` | `MachinesWritten`: one of Node's own writes to a machine's row `{kind, input}` (`observed`, `policy_request`, `device`, `approve`, `restore`, `pair_facts`; decisions/exec/door.rs), on the registry while Rust owns the machines (wave 6.3.4), `unavailable` otherwise; `value` is what the repository function answers | `controller` |
//! | `machines.unknown` | `MachinesUnknownRuns`: the machines' runs that ended `unknown` (sent without an answer, nothing to inspect: neither applied nor cancelled, never sent again), newest first; empty unless Rust owns the machines | `controller` |
//! | `machines.rows` | `MachineRows`: every row of `{table}` (`nodes`, `runners`, `runner_jobs`, and the game loop's `league_latest`, `league_games`, `league_frames`, `aoe_clients`, `aoe_games`, `aoe_ops`, `aoe_names`) the controller holds, each the image its passive copy is fed, so the app reads them here while Rust owns the machines (wave 6.3.5); a game table takes `{only: {column, value}}`, `{omit: [column]}` (each answered `true` or `null`) and `{sizeOnly}`, and answers its `size`; `unavailable` otherwise | `controller` |
//! | `gateway.sync` | `GatewaySynced`: the gateway sync while Rust owns the machines (wave 6.3.4, decisions/exec/gateway.rs) `{mode}`: `last` (the last run's summary), `request` (a run soon), `now` (the next run's summary, waiting up to five minutes); `unavailable` otherwise | `controller` |
//! | `site.draft.read` | `SiteDraft`: the site draft in the store and its owner (wave 6.5.3, draft.rs) | `site.draft` |
//! | `site.draft.write` | `SiteDraftWritten`: replace or drop the draft `{expected, document, actor}` at the revision read: `written`, `conflict` or `not_owner` | `site.draft` |
//! | `site.draft.handoff` | `SiteDraftHandedOff`: one step of moving the draft between the app's setting and the store `{step, generation?, document?, sha256?, actor?}` | `site.draft` |
//! | `apply.preview` | `ApplyPreviewed`: what the next Apply would carry, planned here (wave 6.5.4, apply.rs): the app's `applyPreview` `{changed, site, blocked}` | `site.draft` |
//! | `apply.site` | `ApplySiteDocument`: the desired site document, the store's draft over the committed one | `site.draft` |
//! | `apply.discard` | `ApplyDiscarded`: discard pending edits as `{actor}`, only with the Rust registry writer | `apply.runner` and `site.draft` |
//! | `apply.run` | `ApplyRan`: reconcile the last operation, plan and approve the Apply as `{actor}`, record its intent and start the helper's `apply`: `started` (with the run and the operation), `noop`, `busy` or `unavailable` | `apply.runner` |
//! | `updates.queue.read` | `UpdatesQueue`: the update queue in the store and the family's owner (wave 6.7.3, updates.rs) | `updates.store` |
//! | `updates.queue.write` | `UpdatesQueueWritten`: replace the queue `{expected, queue, actor}` at the revision read: `written`, `conflict` or `not_owner` | `updates.store` |
//! | `updates.queue.run` | `RootRunOk`: the queue as one detached `image-update` run `{actor, sha256}`, its batch claimed in the store if it is the queue the caller read | `updates.store` |
//! | `updates.handoff` | `UpdatesHandedOff`: one step of moving the update family between the app and the store `{step, generation?, queue?, actor?}` | `updates.store` |
//! | `updates.runs` | `UpdatesRunList`: the update runs after `{after?}`: pending, running, uncertain, applied or cancelled | `updates.store` |
//! | `updates.list.read` / `.write` | `UpdatesList` / `UpdatesListWritten`: a list as last computed `{name}` / kept `{name, body, checked_at}` | `updates.store` |
//! | `root.run`         | `RootRunOk`: one root verb `{verb, selectors?, payload?, detach?}` run by the root helper to its end — `done`, `refused` or `failed` with a detail; with `detach`, answered once its unit has started (outcome null); `status` lists the verbs (root/) | `root` |
//! | `root.follow`      | `RootFollowOk`: a run's lines past `{run, after?}` and how it stands, from the controller's run store (root/runs.rs); `not_found` for a run it does not hold | `root` |
//! | `root.runs`        | `RootRunsOk`: the runs of `{verb}` the store holds, newest first | `root` |
//! | `modules.call`     | `ModuleCalled`: one call a module declares `{module, call, inputs}` (D19), made by the modules reader and cut to its declared fields; `null` when unanswered; `bad_request` for one not declared (calls.rs) | `controller` |
//! | `santree.status`   | `SantreeStatus`: the session host from its status file — `running`, `stale`, `stopped` or `missing`, its version, whether a restart would apply a newer build, its live PTYs and connections by machine, and why the controller cannot read it or write its allow-list (session_host.rs) | `santree` |
//!
//! `root.run` answers when the verb's unit has finished, which can be
//! minutes: a client gives it a timeout of its own, or asks `detach` and
//! reads the rest with `root.follow`, so a long verb holds neither a
//! request slot nor a client's wait. Every run's lines and outcome are kept
//! for an hour after it ends, whoever asked (root/runs.rs). It is the only
//! door to the root helper — the app never connects to that socket.
//!
//! The `nodes.*` methods read and steer the machines connected to the
//! controller (controller/link/). Their selector is a node id — sixteen
//! lowercase hex characters, checked before anything else — and their
//! parameters are exact; `command` is one of `check_update`,
//! `claude_update`, `claude_restart`. A session verb (`claude.session`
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
//! `claude.update` where the role lets the agent update Claude Code — never
//! on the controller, whose Claude nix pins; `telemetry.full` or
//! `telemetry.minimal` as `telemetry` says (nothing at `off`); `nodes` where
//! the controller listens for machines (`[controller] listen`); `root`
//! where `[controller] root_socket` names the helper; `santree` where it
//! follows a session host; `controller` where it holds its link key. A
//! method whose capability is absent answers `unsupported`.
//!
//! **Events** (wire.rs `ApiEvent`) are what the app must act on: `nodes.left`
//! `{id}` when an approved machine logs out (the link's `leave`: the app
//! forgets it and deletes its wg-easy client); `nodes.policy_request` `{id,
//! changes}` when an approved machine's user asks for one of its settings
//! (the link's `policy_request`: the app writes the keys `changes` names and
//! sends the set again; never santree on). The machine that asked is
//! answered only once a subscriber took the event. A subscriber that does
//! not read fills its queue (`EVENT_QUEUE`) and loses the events after
//! that, never the connection. Everything else is read when it is wanted.

pub(crate) mod apply;
mod builds;
mod calls;
pub mod conn;
mod deploy_effect;
mod draft;
mod phone;
mod updates;
pub(crate) use updates::recover as recover_updates;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::api::wire::{
    self, ApiRequest, Capability, ClaudeStatus, OsInfo, Queued, SystemInfo, TelemetryGet,
};
use crate::api::{capabilities, Serves, API_VERSION};
use crate::core::config::{Config, TelemetryLevel};
use crate::core::role::Role;
use crate::core::shared::{ControllerParts, Shared};
use crate::ipc::rpc::{ApiError, ErrorCode, Events};
use crate::link::wire::Policy;

/// Requests one connection may have in flight before `busy`.
pub const MAX_IN_FLIGHT: usize = 32;
/// Connections served at once.
pub const MAX_CONNECTIONS: usize = 16;
/// How long a new connection has to send `hello`.
pub const HELLO_DEADLINE: Duration = Duration::from_secs(10);
/// How long one write may block before the peer is taken for gone.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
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

/// `machines.write` (wave 6.3.4, dormant): one of Node's own writes to a
/// machine's row, on the controller's registry (decisions/exec/door.rs),
/// then the journal into the `nodes` copy Node reads back. `unavailable`
/// while the machines are not Rust's, or paused in a handoff: Node writes
/// nothing then. Two kinds are the runner pass's (wave 6.3.4): `runner_job`,
/// one job GitHub delivered (Node's webhook, `recordJob`), into the
/// controller's `runner_jobs` and a pass woken; `runner_notes`, what the last
/// pass said, for the Runners tab.
fn machines_write(p: wire::MachinesWrite) -> Result<wire::MachinesWritten, ApiError> {
    use crate::controller::decisions::exec::{door, mirror};
    use daedalus_store::{ownership::Executor, Store};
    use rand_core::{OsRng, RngCore};
    const RUNNERS: [&str; 2] = ["runner_job", "runner_notes"];
    if !door::KINDS.contains(&p.kind.as_str()) && !RUNNERS.contains(&p.kind.as_str()) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("`machines.write`: no kind `{}`", p.kind),
        ));
    }
    let unavailable = |m: &str| ApiError::new(ErrorCode::Unavailable, m.to_owned());
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .ok_or_else(|| unavailable("the controller keeps no store"))?;
    let failed = |e: anyhow::Error| {
        tracing::warn!(error = %format!("{e:#}"), "a machine row not written");
        ApiError::new(ErrorCode::Internal, format!("`machines.write`: {e:#}"))
    };
    let mut store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    let owner = store.machines_owner().map_err(failed)?;
    let Some(owner) = owner.filter(|o| o.executor == Executor::Rust && !o.paused) else {
        return Err(unavailable("Rust does not own the machines now"));
    };
    if p.kind == "runner_notes" {
        let value = crate::service::runners::last_pass();
        return Ok(wire::MachinesWritten { value });
    }
    let mut key = [0u8; 16];
    OsRng.fill_bytes(&mut key);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let call = door::Call {
        fence: owner.fence(),
        principal: "node",
        key: &hex::encode(key),
        now: &now,
    };
    let value = if p.kind == "runner_job" {
        crate::service::runners::record_job(&mut store, owner.fence(), &p.input).map_err(failed)?;
        serde_json::Value::Null
    } else {
        door::write(&mut store, &call, &p.kind, &p.input).map_err(failed)?
    };
    // Node reads the copy straight after; the owner's loop catches up on
    // what this could not push. With replication stopped (6.3.5) Node
    // reads `machines.rows` instead, and the journal waits for the way back.
    if !mirror::passive() {
        return Ok(wire::MachinesWritten { value });
    }
    match mirror::Psql::from_env() {
        Some(mut sql) => loop {
            match mirror::push(&mut store, &mut sql, 256) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "the nodes copy is behind a write");
                    break;
                }
            }
        },
        None => tracing::warn!("no psql for the machines: the nodes copy is behind a write"),
    }
    Ok(wire::MachinesWritten { value })
}

/// `machines.rows` (wave 6.3.5): one table's rows as the registry holds
/// them, the images the passive copy is fed, so the app's reads come here
/// instead of the copy once replication stops. The game tables (6.3.5,
/// continued) are the Gaming tab's first paint: a game's rows by its id
/// or key, the large bodies left out of a list, and each table's size as
/// `league.history` and `aoe.history` report it. Answered while Rust owns the
/// machines, paused or not (nothing writes them in a pause); `unavailable`
/// otherwise, and Node, whose switch says the controller owns them, then
/// reads nothing rather than a copy of unknown age.
fn machines_rows(p: wire::MachinesRowsAsk) -> Result<wire::MachineRows, ApiError> {
    use daedalus_store::{history::Table, ownership::Executor, Store};
    use wire::MachineRowsTable as T;
    let unavailable = |m: &str| ApiError::new(ErrorCode::Unavailable, m.to_owned());
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .ok_or_else(|| unavailable("the controller keeps no store"))?;
    let failed =
        |e: anyhow::Error| ApiError::new(ErrorCode::Internal, format!("`machines.rows`: {e:#}"));
    let store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    if !store
        .machines_owner()
        .map_err(failed)?
        .is_some_and(|o| o.executor == Executor::Rust)
    {
        return Err(unavailable("Rust does not own the machines now"));
    }
    let raw =
        |text: String| serde_json::value::RawValue::from_string(text).map_err(|e| failed(e.into()));
    let game = match p.table {
        T::Nodes | T::Runners | T::RunnerJobs => None,
        T::LeagueLatest => Some(Table::LeagueLatest),
        T::LeagueGames => Some(Table::LeagueGames),
        T::LeagueFrames => Some(Table::LeagueFrames),
        T::AoeClients => Some(Table::AoeClients),
        T::AoeGames => Some(Table::AoeGames),
        T::AoeOps => Some(Table::AoeOps),
        T::AoeNames => Some(Table::AoeNames),
    };
    let Some(table) = game else {
        if p.only.is_some() || p.omit.is_some() || p.size_only.is_some() {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "`machines.rows`: only a game table is picked from, cut or sized".to_owned(),
            ));
        }
        let rows = match p.table {
            T::Nodes => store
                .machines()
                .map_err(failed)?
                .into_iter()
                .map(|row| raw(serde_json::Value::Object(row).to_string()))
                .collect::<Result<_, _>>()?,
            T::Runners => store
                .game_images(Table::Runners)
                .map_err(failed)?
                .into_iter()
                .map(raw)
                .collect::<Result<_, _>>()?,
            _ => store
                .game_images(Table::RunnerJobs)
                .map_err(failed)?
                .into_iter()
                .map(raw)
                .collect::<Result<_, _>>()?,
        };
        return Ok(wire::MachineRows { rows, size: None });
    };
    let (count, bytes) = store.game_size(table).map_err(failed)?;
    let size = Some(wire::MachineRowsSize { rows: count, bytes });
    if p.size_only == Some(true) {
        return Ok(wire::MachineRows { rows: vec![], size });
    }
    let omit: Vec<&str> = p.omit.iter().flatten().map(String::as_str).collect();
    let only = p.only.as_ref().map(|o| (o.column.as_str(), &o.value));
    let rows = store
        .game_rows(table, only, &omit)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("`machines.rows`: {e:#}")))?
        .into_iter()
        .map(raw)
        .collect::<Result<_, _>>()?;
    Ok(wire::MachineRows { rows, size })
}

/// `gateway.sync` (wave 6.3.4): the app's gateway sync, forwarded here
/// while Rust owns the machines; refused otherwise, so two writers never
/// share the gateway's model list.
pub(crate) fn gateway_sync(p: wire::GatewaySyncAsk) -> Result<wire::GatewaySynced, ApiError> {
    use crate::controller::decisions::exec::gateway as slot;
    use daedalus_store::{ownership::Executor, Store};
    let unavailable =
        || ApiError::new(ErrorCode::Unavailable, "Rust does not own the machines now");
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE") else {
        return Err(unavailable());
    };
    let failed =
        |e: anyhow::Error| ApiError::new(ErrorCode::Internal, format!("`gateway.sync`: {e:#}"));
    let store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    let rust = store
        .machines_owner()
        .map_err(failed)?
        .is_some_and(|o| o.executor == Executor::Rust && !o.paused);
    drop(store);
    if !rust {
        return Err(unavailable());
    }
    let summary = match p.mode {
        wire::GatewaySyncMode::Last => slot::last(),
        wire::GatewaySyncMode::Request => {
            slot::request();
            None
        }
        wire::GatewaySyncMode::Now => slot::sync_now(),
    };
    Ok(wire::GatewaySynced {
        summary: summary.map(|s| wire::GatewaySyncSummary {
            at: s.at as f64,
            created: s.created,
            updated: s.updated,
            deleted: s.deleted,
            kept: s.kept,
            skipped: s
                .skipped
                .into_iter()
                .map(|k| wire::GatewaySkipped {
                    alias: k.alias,
                    why: k.why,
                })
                .collect(),
            error: s.error,
        }),
    })
}

/// `machines.unknown` (wave 6.3.4): the runs that may or may not have run,
/// for Settings › Machines. Empty while the machines are not Rust's: no
/// such run exists then.
pub(crate) fn machines_unknown() -> Result<wire::MachinesUnknownRuns, ApiError> {
    use daedalus_store::{ownership::Executor, Store};
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE") else {
        return Ok(wire::MachinesUnknownRuns { runs: vec![] });
    };
    let failed =
        |e: anyhow::Error| ApiError::new(ErrorCode::Internal, format!("`machines.unknown`: {e:#}"));
    let store = Store::open(std::path::Path::new(&file)).map_err(failed)?;
    let rust = store
        .machines_owner()
        .map_err(failed)?
        .is_some_and(|o| o.executor == Executor::Rust);
    if !rust {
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

/// The door's policy (door.rs), what the socket enforces before a
/// connection reaches `conn`: the peer's uid, as the kernel states it, is
/// this agent's own or one config.toml lists (`peer_allowed`, a peer whose
/// credentials could not be read refused); `hello` within its deadline;
/// the file modes opened to others when uids are listed.
/// Whom the API serves: this agent's own uid and the listed ones — root
/// only when it is the agent's own.
fn allowed(own_uid: u32, listed: &[u32]) -> crate::ipc::door::Allowed {
    crate::ipc::door::Allowed {
        peers: std::iter::once(own_uid)
            .chain(listed.iter().copied())
            .map(crate::ipc::door::Peer::Uid)
            .collect(),
    }
}

pub fn policy(cfg: &Config) -> crate::ipc::door::Policy {
    let listed = &cfg.controller.api_allowed_uids;
    let allowed = allowed(crate::os::own_uid().unwrap_or(u32::MAX), listed);
    crate::ipc::door::Policy {
        what: "api",
        allow: Arc::new(move |p| crate::ipc::door::peer_allowed(p, &allowed)),
        refusal: Arc::new(refusal),
        busy: crate::ipc::door::busy(MAX_CONNECTIONS),
        max_connections: MAX_CONNECTIONS,
        first_line: HELLO_DEADLINE,
        write_timeout: WRITE_TIMEOUT,
        whole: None,
        open_to_others: !listed.is_empty(),
    }
}

/// What the methods read: the service's shared state and what this agent
/// is.
#[derive(Clone)]
pub struct Api {
    shared: Arc<Shared>,
    role: Role,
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
    /// The module keys go to their own files in the Apply (wave 6.5.5).
    modules_writer: bool,
    /// `MAX_IN_FLIGHT`, except in the tests of the `busy` answer.
    max_in_flight: usize,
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
            telemetry: cfg.telemetry,
            root_socket: cfg.controller.root_socket.clone(),
            runs: Arc::default(),
            site: std::env::var_os("DAEDALUS_CONTROLLER_SITE").map(Into::into),
            updates_verbs: cfg
                .controller
                .updates
                .as_ref()
                .map(|u| u.verbs_dir.to_path_buf()),
            modules_writer: cfg.controller.modules_writer,
            max_in_flight: MAX_IN_FLIGHT,
        }
    }

    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight
    }

    #[cfg(test)]
    pub fn with_max_in_flight(mut self, n: usize) -> Self {
        self.max_in_flight = n;
        self
    }

    pub fn hello(&self) -> wire::HelloOk {
        wire::HelloOk {
            api: API_VERSION,
            version: crate::VERSION.into(),
            mode: self.role.mode,
            hostname: crate::core::facts::hostname(),
            capabilities: self.capabilities.clone(),
        }
    }

    pub fn events(&self) -> &Events {
        &self.shared.events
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

    /// One method, after `hello` (conn.rs answers `hello` and
    /// `events.subscribe`, which belong to the connection).
    pub fn call(&self, req: ApiRequest) -> Result<Box<RawValue>, ApiError> {
        use ApiRequest as R;
        match req {
            R::Hello(_) | R::EventsSubscribe => Err(ApiError::new(
                ErrorCode::BadRequest,
                "`hello` and `events.subscribe` belong to the connection",
            )),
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
                        "Claude remote control is off on this machine; there is nothing to restart",
                    ));
                }
                // Queued for nobody, a restart would fire whenever a
                // session next came up — long after anyone asked.
                if self.shared.claude.report().is_none() {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "no session is reporting on this machine; there is nothing to restart",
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
                        "Claude is off on this machine; no session verb runs",
                    ));
                }
                if self.shared.claude.report().is_none() {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        "no session is reporting on this machine; there is nobody to run it",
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
            R::TelemetryGet => to_value(&TelemetryGet {
                level: self.telemetry,
                telemetry: match self.telemetry {
                    TelemetryLevel::Off => None,
                    _ => self.shared.telemetry.get(),
                },
            }),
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
                    .start(grace)
                    .map_err(|e| ApiError::new(ErrorCode::Unavailable, e))?;
                to_value(&c.info())
            }
            R::ModulesCall(p) => {
                self.has(Capability::Controller)?;
                to_value(&calls::call(p)?)
            }
            R::SantreeStatus => {
                self.has(Capability::Santree)?;
                let host = self
                    .shared
                    .controller
                    .as_ref()
                    .and_then(|c| c.session_host.as_ref())
                    .ok_or_else(|| {
                        ApiError::new(ErrorCode::Unsupported, "no session host on this box")
                    })?;
                to_value(&host.status())
            }
            R::ApplyCompare(p) => {
                self.has(Capability::Controller)?;
                use daedalus_controller_core::render::shadow::{compare, Difference};
                use wire::ApplyComparison as Answer;
                to_value(&match compare(&p.snapshot) {
                    Ok(()) => Answer::Match,
                    Err(Difference::Invalid) => Answer::Invalid,
                    Err(Difference::Changed) => Answer::Changed,
                    Err(Difference::Site) => Answer::Site,
                    Err(Difference::Blocked) => Answer::Blocked,
                    Err(Difference::Files) => Answer::Files,
                    Err(Difference::Summary) => Answer::Summary,
                })
            }
            R::NodesWriteFile(p) => {
                self.has(Capability::NodesFile)?;
                to_value(&self.nodes_write_file(p)?)
            }
            R::EnrollmentDevice(p) => {
                self.has(Capability::Controller)?;
                to_value(&wire::DeviceDecision {
                    id: phone::device(&p).ok(),
                })
            }
            R::EnrollmentPhone(p) => {
                self.has(Capability::Controller)?;
                to_value(&wire::PhoneDecision {
                    allowed: phone::allowed(&p).unwrap_or(false),
                })
            }
            R::MachinesWrite(p) => {
                self.has(Capability::Controller)?;
                to_value(&machines_write(p)?)
            }
            R::MachinesUnknown => {
                self.has(Capability::Controller)?;
                to_value(&machines_unknown()?)
            }
            R::MachinesRows(p) => {
                self.has(Capability::Controller)?;
                to_value(&machines_rows(p)?)
            }
            R::GatewaySync(p) => {
                self.has(Capability::Controller)?;
                to_value(&gateway_sync(p)?)
            }
            R::SiteDraftRead => {
                self.has(Capability::SiteDraft)?;
                to_value(&draft::read()?)
            }
            R::SiteDraftWrite(p) => {
                self.has(Capability::SiteDraft)?;
                to_value(&draft::write(p)?)
            }
            R::SiteDraftHandoff(p) => {
                self.has(Capability::SiteDraft)?;
                to_value(&draft::handoff(p)?)
            }
            // Reads, beside the app's own Apply too: only the draft must be
            // the store's, since they plan from it.
            R::ApplyPreview => {
                self.has(Capability::SiteDraft)?;
                to_value(&self.apply_preview()?)
            }
            R::ApplySite => {
                self.has(Capability::SiteDraft)?;
                to_value(&self.apply_site()?)
            }
            R::ApplyDiscard(p) => to_value(&self.apply_discard(&p.actor, &crate::util::mint_id())?),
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
            R::UpdatesHandoff(p) => {
                self.has(Capability::UpdatesStore)?;
                self.updates_reconcile();
                to_value(&updates::handoff(p)?)
            }
            R::UpdatesRuns(p) => {
                self.has(Capability::UpdatesStore)?;
                self.updates_reconcile();
                to_value(&updates::runs(p)?)
            }
            R::UpdatesListRead(p) => {
                self.has(Capability::UpdatesStore)?;
                to_value(&updates::list_read(p)?)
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
            R::RootRuns(p) => {
                self.has(Capability::Root)?;
                let runs = self
                    .runs
                    .of_verb(&p.verb)
                    .into_iter()
                    .map(Into::into)
                    .collect();
                to_value(&wire::RootRunsOk { runs })
            }
            R::NodesList => to_value(&wire::NodesList {
                nodes: self.nodes()?.list(),
            }),
            R::NodesGet(p) => to_value(&self.nodes()?.get(checked_id(&p.id)?, p.full)?),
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
    /// while its kind is held or the family is moving.
    fn root_run(&self, p: wire::RootRun) -> Result<wire::RootRunOk, ApiError> {
        if matches!(
            p.verb.as_str(),
            "secret-set" | "task-run" | "workspace-clone" | "deploy"
        ) && !builds::legacy()
        {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the deployment writer owns this verb",
            ));
        }
        if matches!(p.verb.as_str(), "build" | "build-cancel") && !builds::legacy() {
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
                .map(|a| a.id)
            }
            _ => None,
        };
        self.root_run_as(p, admitted, None)
    }

    /// Settle the update runs this controller lost (wave 6.7.3) from the
    /// status files their verbs left, before anything is admitted or moved.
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
        )?
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                "the app holds the update queue: it runs the queue itself",
            )
        })?;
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
        let publication = match publication {
            Some(l) => Some(l),
            None => apply::publication::Lease::direct(&p, &run, false)?,
        };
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
                if let (Some((api, lease)), Ok(answer)) = (publisher, r) {
                    lease.completed(&api, answer);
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
            return Ok(answer(
                O::Refused,
                "the controller is not told where site/ is",
            ));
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
                        "no run {:?}: this controller never ran it, or has forgotten it",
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
            mode: self.role.mode,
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
                    format!("{}: the session host is the controller's to name", n.id),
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

/// Serve the API on the socket config.toml names (`Config::api_socket`)
/// until the returned handle is dropped, which removes the socket.
pub fn serve(cfg: &Config, shared: Arc<Shared>) -> Result<crate::os::LocalSocket> {
    let path = cfg.api_socket();
    let api = Arc::new(Api::new(shared, cfg));
    let socket = crate::os::serve_local(&path, &policy(cfg), move |c| {
        conn::serve_connection(Arc::clone(&api), c);
    })?;
    tracing::info!(
        socket = %path.display(),
        api = API_VERSION,
        allowed_uids = ?cfg.controller.api_allowed_uids,
        "local API answering"
    );
    Ok(socket)
}

/// The line a refused peer gets before its connection is closed.
pub fn refusal(peer: Option<&crate::ipc::door::Peer>) -> String {
    crate::ipc::door::refusal(
        "this socket",
        peer,
        "the agent's own uid and controller.api_allowed_uids",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_agents_own_uid_and_the_listed_ones_are_served() {
        use crate::ipc::door::{peer_allowed, Peer};
        let served = |peer: Option<u32>, own: u32, listed: &[u32]| {
            peer_allowed(peer.map(Peer::Uid).as_ref(), &allowed(own, listed))
        };
        assert!(served(Some(1000), 1000, &[]));
        // Another user on the machine, root included.
        assert!(!served(Some(1001), 1000, &[]));
        assert!(!served(Some(0), 1000, &[]));
        // Credentials that could not be read are no credentials.
        assert!(!served(None, 1000, &[]));
        assert!(!served(None, 1000, &[100999]));
        // An agent run as root serves root and nobody else.
        assert!(served(Some(0), 0, &[]));
        assert!(!served(Some(1000), 0, &[]));
        // The published app image's `node` user, when nix lists it; the
        // agent's own uid stays served whatever the list says.
        assert!(served(Some(100999), 1000, &[100999]));
        assert!(served(Some(1000), 1000, &[100999]));
        assert!(!served(Some(100998), 1000, &[100999]));
        // A SID is never a uid.
        assert!(!peer_allowed(
            Some(&Peer::Sid("S-1-5-18".into())),
            &allowed(1000, &[])
        ));
    }

    #[test]
    fn the_lines_a_closed_connection_gets() {
        assert_eq!(
            refusal(Some(&crate::ipc::door::Peer::Uid(1001))),
            "{\"id\":null,\"err\":{\"code\":\"forbidden\",\"msg\":\"uid 1001 may not use this socket \
             (the agent's own uid and controller.api_allowed_uids may)\"}}\n"
        );
        assert_eq!(
            crate::ipc::door::busy(16),
            "{\"id\":null,\"err\":{\"code\":\"busy\",\"msg\":\"at most 16 connections at once\"}}\n"
        );
    }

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

    /// A request as the app writes it, through the typed door.
    #[cfg(unix)]
    fn ask_api(api: &Api, m: &str, p: Value) -> Result<Box<RawValue>, ApiError> {
        crate::ipc::rpc::Request {
            id: 1,
            m: m.into(),
            p,
        }
        .typed()
        .and_then(|r| api.call(r))
    }

    #[cfg(unix)]
    #[test]
    fn apply_comparison_requires_controller_and_never_echoes_input() {
        let cfg: Config = toml::from_str("mode = \"controller\"").unwrap();
        let shared = Arc::new(Shared::new(
            cfg.role(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            cfg.initial_policy(),
            crate::util::Shutdown::new(),
        ));
        let mut api = Api::new(shared, &cfg);
        let snapshot = "private-sentinel";
        let params = serde_json::json!({"snapshot":snapshot});
        api.capabilities.retain(|c| *c != Capability::Controller);
        assert_eq!(
            ask_api(&api, "apply.compare", params.clone())
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
        api.capabilities.push(Capability::Controller);
        assert_eq!(
            ask_api(&api, "apply.compare", params).unwrap().get(),
            r#""invalid""#
        );
        assert_eq!(
            ask_api(
                &api,
                "apply.compare",
                serde_json::json!({"snapshot":"{}", "extra":1})
            )
            .unwrap_err()
            .code,
            ErrorCode::BadRequest
        );
        assert!(!format!(
            "{:?}",
            wire::ApplyCompare {
                snapshot: snapshot.into()
            }
        )
        .contains(snapshot));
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
            serde_json::json!({"verb": "deploy", "selectors": {"app": "a\nb"}}),
            serde_json::json!({"verb": "deploy", "selectors": {"app": "-rf"}}),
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
    /// base none either; the verb is never `root.run`'s; without
    /// `nodes_file` the method is not offered.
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
            "mode = \"controller\"\ntelemetry = \"off\"\n[controller]\nroot_socket = {:?}\nnodes_file = true\n",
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

        let off: Config = toml::from_str(&text.replace("nodes_file = true\n", "")).unwrap();
        let api = Api::new(shared, &off);
        assert_eq!(
            ask_api(
                &api,
                "nodes.write_file",
                serde_json::json!({"rows": [], "base": "absent", "actor": "admin"})
            )
            .unwrap_err()
            .code,
            ErrorCode::Unsupported
        );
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
    /// from any line and listed by `root.runs`. A refusal before the start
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
            serde_json::json!({"verb": "build", "detach": true}),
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
            serde_json::json!({"verb": "build", "detach": true}),
        );
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["detail"], "another build runs");
        helper.join().unwrap();

        let runs = call("root.runs", serde_json::json!({"verb": "build"}));
        let listed: Vec<&str> = runs["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["outcome"].as_str().unwrap())
            .collect();
        assert_eq!(listed, ["refused", "failed"], "newest first");
        assert_eq!(
            ask_api(&api, "root.follow", serde_json::json!({"run": "nope"}))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
