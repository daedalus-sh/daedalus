//! The agent's local door: one socket on the machine for the tray, the
//! session and the verbs (`daedalus-agent status`, `claude restart`) — a
//! unix socket on macOS and Linux, a named pipe on Windows — that knows who
//! is calling. The kernel names the peer and the service decides; nothing
//! listens on TCP for them, so loopback is no longer a credential.
//!
//! **Where.** `paths::local_socket()`: `<data_dir>/run/agent.sock` on
//! macOS and Linux, in a directory the service makes 0711 (root's on a
//! node, the operator's on the controller) with the socket 0666 — the file
//! modes let every local user reach it and the peer check below is the
//! gate; `\\.\pipe\daedalus-agent` on Windows, whose DACL grants SYSTEM and
//! the interactive users read and write-data (never the right to create a
//! second instance of the pipe) and which refuses remote clients. A
//! development run (`DAEDALUS_AGENT_DATA_DIR`) gets a pipe of its own, as
//! it gets its own Claude unit.
//!
//! **Who** (door.rs `peer_allowed`, the OS's `local_allowed`): on macOS and
//! Linux, root, the agent's own uid, and the user the machine runs Claude
//! for — on Linux the session user `install` recorded (`session.json`), on
//! macOS the user at the console (the owner of `/dev/console`); on Windows,
//! SYSTEM and the users logged on interactively (each session's token),
//! read from the client's process token. Anyone else gets one `forbidden`
//! error and a closed connection. The client checks the other end too
//! (door.rs `server_trusted`): root or SYSTEM, or its own user (a
//! development run), so a pipe squatted while the service is down cannot
//! hand the session orders.
//!
//! **Protocol.** The agent's one envelope (rpc.rs), one request per
//! connection, at most `MAX_LINE` bytes a line: `{"id":1,"m":"<method>","p":…}`
//! → `{"id":1,"ok":…}` or `{"id":1,"err":{"code","msg"}}`, then the service
//! closes. The whole exchange has `DEADLINE`; at most `MAX_CONNECTIONS` are
//! served at once. Both ends are this binary, so the envelope moves with it.
//!
//! | method           | takes            | answers                                        |
//! |------------------|------------------|------------------------------------------------|
//! | `status`         | —                | the status document (status.rs)                 |
//! | `claude`         | —                | the session's full report, or null             |
//! | `claude.report`  | a `Report`       | the `ReportAnswer` (the session's poll)        |
//! | `claude.roster`  | a `Roster`       | null                                           |
//! | `claude.restart` | —                | a sentence; the session restarts the server    |
//! | `tools.report`   | a `ToolsReport`  | the `ToolsAnswer` (the keeper's poll, tools/)  |
//! | `update.check`   | —                | a sentence; the updater looks now              |
//! | `allow.set`      | `{entry, on}`    | null; one switch of what the server may have here (node/permit.rs, the operator; on Windows only off) |
//! | `containers.switch` | `{on}`       | null; `allow.set` of `apps`                  |
//! | `containers.plan` | `{plan, apply}` | its ID in the report's `last`; the plan checked, or run (root) |
//! | `containers.undo` | —               | its ID; the plan before it runs again (root)   |
//! | `containers.update` | `{app}`       | its ID; an app on its newer tested version (the operator) |
//! | `containers.remove` | —             | null; apps off and all they kept gone (root) |
//! | `containers.app` | `{app, data}`  | its ID; an app gone, `data` whether what it kept too; null only says what would go |
//! | `removal`      | —               | what removing Daedalus here would do; nothing is done (remove/) |
//! | `containers.place` | `{app, folder, at}` | its ID; where an app's folder is kept (root) |
//! | `front.network`  | `{app, on}`      | null; an app of this computer is open on the home network, or not (the operator) |
//! | `link.reload`    | —                | a sentence; the link reads config.toml again   |
//! | `link.tunnel`    | —                | a sentence; the link goes through its own tunnel |
//! | `link.leave`     | —                | a sentence; logged out                         |
//! | `join.begin`     | `{code}`         | null; the talk with the home that shows that code starts (the operator) |
//! | `join.view`      | —                | how far it is and whose home it is, or null    |
//! | `join.answer`    | `{mine}`         | null; the person's answer (the operator)       |
//! | `join.end`       | —                | null; the talk stops, or is put away (the operator) |
//! | `home.start`     | —                | null; this computer keeps a home of its own from now on (controller/home.rs, the operator) |
//! | `home.door`      | —                | `{url}`: the home's page, or the one where its owner is made (the operator) |
//! | `code`           | `{show}`         | the home's code, or whether it can show one (the operator) |
//! | `inventory`      | —                | what this computer has (node/inventory/), where its owner switched that on |
//! | `settings.get`   | —                | the settings, and whether this peer may change them |
//! | `settings.set`   | `{key, value}`   | `{sent}`, `{unchanged}` or `{confirm_url}` (the operator) |
//! | `dashboard`      | `{log_after}`    | the window's document (core/dashboard.rs)         |
//! | `screen.post`    | a `ScreenPart`   | null; the newest picture of an integration's window, one part (integrations/screen/) |
//!
//! The report and the roster are the session's to post; any peer the gate
//! lets through may, since each of those is a user the machine runs Claude
//! for (or root). Nothing on this socket names the controller a machine
//! trusts: pairing is `pair` run as an administrator (pair.rs) — the tray
//! runs it elevated, behind the OS's own prompt — which writes config.toml
//! itself and asks `link.reload`, harmless to anyone (it reads a file only
//! root or SYSTEM can write, and changes nothing unless the keys did). A
//! pairing method here would let any user the socket serves hand a fresh
//! machine, and with it the service's privileges, to a controller of their
//! own. `join.*` is not one: it only finds out, by a code a person typed, the
//! key and the address `pair` then writes as an administrator.
//!
//! A machine's own settings (settings.rs) are read by any peer the gate
//! admits, and changed only by the operator — the user santree's socket
//! serves (`os::operator_allowed`) — on macOS and Linux; on Windows, by
//! the users the socket admits, for the two settings there. Changing one
//! asks the box; santree ON sends nothing and answers the page where an
//! admin confirms it, which the caller opens.
//!
//! What the server may have of a machine (`allow.set`) is the operator's to
//! switch the same way. On Windows, where the socket admits every signed-in
//! user, it only switches off: on is `daedalus-agent allow on NAME` as an
//! administrator, which writes config.toml itself and asks `link.reload`.

mod client;
mod server;

pub use client::{call, call_at, call_within, CallError};
pub use server::{policy, refusal, serve, service_policy, Door, BIND_RETRY};

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::claude::{Report, Roster};
use crate::ipc::rpc::methods;

/// The whole exchange, from connect to the answer: room for the slowest
/// method, a tunnel made by the box (enroll.rs `TUNNEL_WAIT`).
pub const DEADLINE: Duration = Duration::from_secs(15);
/// A client's whole exchange: short, since the session asks every poll
/// and a tray's clicks wait behind it.
pub const CLIENT_DEADLINE: Duration = Duration::from_secs(2);
/// Connections served at once.
pub const MAX_CONNECTIONS: usize = 16;

methods! {
    /// The local socket's methods (module doc's table): a unit variant takes
    /// no parameters. The service reads a request as this, and a client
    /// writes one (`call`).
    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub enum LocalRequest {
        "status" => Status,
        "claude" => Claude,
        "claude.report" => ClaudeReport(Box<Report>),
        "claude.roster" => ClaudeRoster(Box<Roster>),
        "claude.restart" => ClaudeRestart,
        "tools.report" => ToolsReport(Box<crate::tools::ToolsReport>),
        "update.check" => UpdateCheck,
        "update.apply" => UpdateApply(ApplyParams),
        "update.auto" => UpdateAuto(SwitchParams),
        "allow.set" => AllowSet(AllowParams),
        "containers.switch" => ContainersSwitch(SwitchParams),
        "containers.plan" => ContainersPlan(Box<PlanParams>),
        "containers.undo" => ContainersUndo,
        "containers.update" => ContainersUpdate(AppParams),
        "containers.remove" => ContainersRemove,
        "containers.app" => ContainersApp(crate::node::containers::RemoveAsk),
        "containers.place" => ContainersPlace(crate::node::containers::PlaceAsk),
        "front.network" => FrontNetwork(NetworkParams),
        "removal" => Removal,
        "link.reload" => LinkReload,
        "link.tunnel" => LinkTunnel,
        "link.leave" => LinkLeave,
        "join.begin" => JoinBegin(crate::meeting::join::CodeParams),
        "join.view" => JoinView,
        "join.answer" => JoinAnswer(crate::meeting::join::AnswerParams),
        "join.end" => JoinEnd,
        "home.start" => HomeStart,
        "home.door" => HomeDoor,
        "code" => Code(crate::meeting::ShowParams),
        "inventory" => Inventory,
        "settings.get" => SettingsGet,
        "settings.set" => SettingsSet(SetParams),
        "dashboard" => Dashboard(crate::core::dashboard::DashboardParams),
        "screen.post" => ScreenPost(Box<crate::link::wire::ScreenPart>),
    }
}

/// One method for the service's shared state (module doc's table), asked

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetParams {
    pub key: crate::node::settings::Key,
    pub value: bool,
}

/// `update.apply`'s parameters: the release to install, as the page showed it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyParams {
    pub version: String,
}

/// A machine's own switch: `update.auto`, whether releases are installed by
/// themselves; `containers.switch`, whether it runs apps.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchParams {
    pub on: bool,
}

/// `allow.set`'s parameters: one entry of `allow` (core/allow.rs).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowParams {
    pub entry: crate::core::allow::Entry,
    pub on: bool,
}

/// `containers.update`'s parameters.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppParams {
    pub app: String,
}

/// `front.network`'s parameters.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkParams {
    pub app: String,
    pub on: bool,
}

/// `containers.plan`'s parameters: a machine's plan (plan/src/document.rs), and
/// whether to run it or only say if it could.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanParams {
    pub plan: serde_json::Value,
    pub apply: bool,
}

/// `settings.set`'s answer: exactly one of the three is present.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SetAnswer {
    /// Recorded; the link asks the box now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
    /// The box already holds that value.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unchanged: bool,
    /// santree ON: the page where an admin confirms it, for the caller to
    /// open (the service opens no browser).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_url: Option<String>,
}

#[cfg(test)]
mod tests;
