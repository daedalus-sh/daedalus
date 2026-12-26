//! The service's end of the local socket: the door's policy, each method
//! answered from the shared state, and the socket served (`Door`).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::{
    AllowParams, ApplyParams, LocalRequest, PlanParams, SetAnswer, SetParams, DEADLINE,
    MAX_CONNECTIONS,
};
use crate::core::shared::Shared;
use crate::ipc::door::{Conn, Peer, Policy, MAX_LINE};
use crate::ipc::jsonl::LineReader;
use crate::ipc::rpc::{line_of, ApiError, ErrorCode, Incoming, Response};
use crate::util::Rebinding;

/// Within `DEADLINE`; a home makes a code in at most 11 s.
const CODE_WAIT: Duration = Duration::from_secs(13);

/// The door's policy: `allow` asked per connection, at most `max`
/// connections, each whole exchange within `deadline`.
pub fn policy(allow: crate::ipc::door::Allow, max: usize, deadline: Duration) -> Policy {
    Policy {
        what: "local",
        allow,
        refusal: Arc::new(refusal),
        busy: crate::ipc::door::busy(max),
        max_connections: max,
        first_line: deadline,
        write_timeout: deadline,
        whole: Some(deadline),
        open_to_others: true,
    }
}

/// The service's: the OS's peers of the moment, asked per connection (a
/// Linux install records the session user after the service is up; a Mac's
/// console user changes).
pub fn service_policy() -> Policy {
    policy(
        Arc::new(|peer| crate::ipc::door::peer_allowed(peer, &crate::os::local_allowed())),
        MAX_CONNECTIONS,
        DEADLINE,
    )
}

/// The line a refused peer gets before its connection is closed.
pub fn refusal(peer: Option<&Peer>) -> String {
    crate::ipc::door::refusal(
        "this agent's socket",
        peer,
        "root, the service's own user and the user it runs Claude for",
    )
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, msg)
}

fn value<T: Serialize>(v: &T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// by `peer` (as the door checked it).
pub(super) fn handle(
    shared: &Shared,
    peer: Option<&Peer>,
    req: LocalRequest,
) -> Result<Value, ApiError> {
    use LocalRequest as R;
    match req {
        R::Status => value(&crate::core::status::document(shared)),
        R::Dashboard(p) => value(&crate::core::dashboard::document(shared, &p)),
        R::Claude => value(&shared.claude.report()),
        R::ClaudeReport(r) => value(&shared.claude.take_report(*r, &shared.settings.policy())),
        R::ClaudeRoster(r) => {
            shared.claude.set_roster(*r);
            Ok(Value::Null)
        }
        R::ClaudeRestart => {
            shared.claude.request_restart();
            Ok("restart queued for the session".into())
        }
        R::ToolsReport(r) => value(&shared.tools.take_report(*r, &shared.settings.policy())),
        R::UpdateCheck => {
            shared.update.request_check();
            Ok("checking".into())
        }
        R::UpdateApply(p) => update_apply(shared, peer, &p),
        R::UpdateAuto(p) => {
            node_updates(shared, peer)?;
            shared
                .state
                .edit_saved(|s| s.manual_updates = !p.on)
                .map_err(|e| ApiError::new(ErrorCode::Internal, format!("not kept: {e}")))?;
            if p.on {
                shared.update.request_check();
            }
            Ok(Value::Null)
        }
        R::AllowSet(p) => allow_set(shared, peer, p, &crate::core::paths::config_path()),
        R::ContainersSwitch(p) => {
            containers_here(shared)?;
            let p = AllowParams {
                entry: crate::core::allow::Entry::Apps,
                on: p.on,
            };
            allow_set(shared, peer, p, &crate::core::paths::config_path())
        }
        R::ContainersPlan(p) => containers_plan(shared, peer, &p),
        R::ContainersUndo => containers_ask(shared, peer, crate::node::containers::Ask::Undo),
        // The person's own press: the version is the list's to say, not theirs.
        R::ContainersUpdate(p) => {
            containers_here(shared)?;
            changes(peer)?;
            containers_say(shared, crate::node::containers::Ask::Update(p.app))
        }
        R::ContainersRemove => containers_remove(shared, peer),
        R::ContainersApp(p) => {
            containers_here(shared)?;
            changes(peer)?;
            containers_say(shared, crate::node::containers::Ask::Remove(p))
        }
        R::Removal => removal(peer),
        R::ContainersPlace(p) => {
            containers_ask(shared, peer, crate::node::containers::Ask::Place(p))
        }
        R::FrontNetwork(p) => {
            containers_here(shared)?;
            changes(peer)?;
            (shared.front.set_network(&p.app, p.on))
                .map_err(|e| ApiError::new(ErrorCode::Refused, e))?;
            Ok(Value::Null)
        }
        R::LinkReload => link_reload(shared, &crate::core::paths::config_path()),
        R::JoinView => value(&shared.joins.view()),
        R::JoinBegin(_) | R::JoinAnswer(_) | R::JoinEnd => join(shared, peer, req),
        R::Code(p) => value(&code(shared, peer, p)?),
        R::Inventory => value(&inventory(shared)),
        R::SettingsGet => value(&crate::core::status::settings_view(
            shared,
            Some(may_change(peer)),
        )),
        R::SettingsSet(p) => settings_set(shared, peer, p, &crate::core::paths::config_path()),
        R::ScreenPost(p) => {
            // Not taken where `allow` refuses screenshots (core/allow.rs).
            shared
                .settings
                .check_allowed(crate::core::allow::Entry::Screenshots, "screen.post")?;
            // Nor while the box turned that window's reader off.
            if !crate::integrations::machine::wanted(shared, &p.window) {
                return Err(crate::ipc::rpc::ApiError::new(
                    crate::ipc::rpc::ErrorCode::Refused,
                    "your home turned this window's reader off on this computer",
                ));
            }
            shared.screen.post(*p).map_err(bad)?;
            Ok(Value::Null)
        }
        R::LinkTunnel | R::LinkLeave => enroll(shared, peer, req),
        R::HomeStart | R::HomeDoor => home(shared, peer, &req),
    }
}

/// The one switch decides here too: a PC's service talks to every signed-in
/// user.
fn inventory(shared: &Shared) -> crate::node::inventory::Look {
    use crate::node::inventory::{look, Known, Look};
    let entry = crate::core::allow::Entry::Inventory;
    if !shared.settings.allow().permits(entry) {
        return Look::Off;
    }
    #[cfg(feature = "controller")]
    if !shared.role.link {
        let site = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT").map(std::path::PathBuf::from);
        return Look::Read(look(&Known::server(site.as_deref())));
    }
    Look::Read(look(&Known::here()))
}

/// `allow.set` in the config.toml at `config` (module doc).
pub(super) fn allow_set(
    shared: &Shared,
    peer: Option<&Peer>,
    p: AllowParams,
    config: &Path,
) -> Result<Value, ApiError> {
    if !shared.role.works {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "this computer keeps the home itself",
        ));
    }
    changes(peer)?;
    if cfg!(windows) && p.on {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            format!(
                "an administrator switches it on: `daedalus-agent allow on {}`",
                p.entry
            ),
        ));
    }
    crate::node::permit::switch(shared, config, p.entry, p.on)
        .map_err(|e| ApiError::new(ErrorCode::Refused, format!("{e:#}")))?;
    Ok(Value::Null)
}

/// `link.reload` against the config.toml at `config` (module doc).
pub(super) fn link_reload(shared: &Shared, config: &Path) -> Result<Value, ApiError> {
    if !shared.role.link {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "your home has no link to reload",
        ));
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    crate::node::enroll::drop_stale_tunnel(shared, &crate::node::enroll::Files::here());
    match crate::node::pair::reload(shared, config) {
        Ok(true) => {
            tracing::info!("the link's keys changed in config.toml; connecting under them");
            Ok("the link follows config.toml's new keys now".into())
        }
        Ok(false) => Ok("config.toml's link keys are the ones in use".into()),
        Err(e) => Err(ApiError::new(ErrorCode::Internal, format!("{e:#}"))),
    }
}

/// `join.begin`, `.answer` and `.end` (meeting/join.rs): this computer's key
/// talks, so the operator asks.
fn join(shared: &Shared, peer: Option<&Peer>, req: LocalRequest) -> Result<Value, ApiError> {
    if !shared.role.link {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "this computer keeps the home itself: others join it",
        ));
    }
    changes(peer)?;
    let done = match req {
        LocalRequest::JoinBegin(p) => crate::identity::load_or_create().and_then(|id| {
            let name = crate::core::facts::hostname();
            shared.joins.begin(&p.code, id, name)
        }),
        LocalRequest::JoinAnswer(p) => shared.joins.answer(p.mine),
        _ => {
            shared.joins.end();
            Ok(())
        }
    };
    done.map(|()| Value::Null).map_err(|e| bad(e.to_string()))
}

/// `home.start` and `home.door` (controller/home.rs): the operator's, who gave
/// the administrator's word when Daedalus was installed.
fn home(shared: &Shared, peer: Option<&Peer>, req: &LocalRequest) -> Result<Value, ApiError> {
    changes(peer)?;
    #[cfg(feature = "controller")]
    {
        use crate::controller::home;
        let refused = |e: anyhow::Error| ApiError::new(ErrorCode::Refused, format!("{e:#}"));
        if matches!(req, LocalRequest::HomeDoor) {
            return value(&home::door(shared).map_err(refused)?);
        }
        home::start(shared, &crate::core::paths::config_path()).map_err(refused)?;
        Ok(Value::Null)
    }
    #[cfg(not(feature = "controller"))]
    {
        let _ = (shared, req);
        Err(ApiError::new(
            ErrorCode::Unsupported,
            "this agent cannot keep a home",
        ))
    }
}

/// `code`: the home answers for itself, any other computer asks it.
fn code(
    shared: &Shared,
    peer: Option<&Peer>,
    p: crate::meeting::ShowParams,
) -> Result<crate::meeting::Shown, ApiError> {
    changes(peer)?;
    #[cfg(feature = "controller")]
    if let Some(registry) = shared.nodes() {
        let meetings = registry.meetings();
        return Ok(meetings.map_or_else(Default::default, |m| m.shown(p.show)));
    }
    let unavailable = |why: &str| ApiError::new(ErrorCode::Unavailable, why);
    if !shared.link.linked() {
        return Err(unavailable(
            "this computer is not connected to your home now",
        ));
    }
    let answer = shared.link.request_meeting(p).recv_timeout(CODE_WAIT);
    // Not taken in time: withdrawn, so a later link does not send it.
    shared.link.take_meeting();
    answer
        .map_err(|_| unavailable("your home did not answer in time; try again"))?
        .map_err(|why| unavailable(&why))
}

/// Whether `peer` may change this machine's settings (`settings.set`):
/// on macOS and Linux the operator — root, the service's own uid, the user
/// who installed the agent (`os::operator_allowed`, as santree's socket and
/// a log-out); on Windows every user the socket admits, for the two settings
/// there (neither grants anything on the box).
fn may_change(peer: Option<&Peer>) -> bool {
    #[cfg(unix)]
    return crate::ipc::door::peer_allowed(peer, &crate::os::operator_allowed());
    #[cfg(windows)]
    {
        let _ = peer;
        true
    }
}

/// Refused unless `peer` may change this machine's settings.
fn changes(peer: Option<&Peer>) -> Result<(), ApiError> {
    if may_change(peer) {
        return Ok(());
    }
    let who = peer
        .map(ToString::to_string)
        .unwrap_or_else(|| "a peer whose credentials could not be read".into());
    Err(ApiError::new(
        ErrorCode::Forbidden,
        format!(
            "{who} may not change this machine's settings (root and the user who installed \
             the agent may)"
        ),
    ))
}

/// How this machine is updated is its operator's to say; the controller is
/// updated with its system.
fn node_updates(shared: &Shared, peer: Option<&Peer>) -> Result<(), ApiError> {
    if !shared.role.self_update {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "your home is updated with its system",
        ));
    }
    changes(peer)
}

/// Apps run in containers on a node whose OS the agent runs them on.
fn containers_here(shared: &Shared) -> Result<(), ApiError> {
    let why = if !shared.role.works {
        "your home runs its apps with its system"
    } else if !crate::os::containers::SUPPORTED {
        "this agent runs apps on Linux and on a Mac"
    } else {
        return Ok(());
    };
    Err(ApiError::new(ErrorCode::Unsupported, why))
}

/// What this computer runs is root's to change, or whoever runs a service that
/// is not root's (a development run).
fn root_s(shared: &Shared, peer: Option<&Peer>) -> Result<(), ApiError> {
    containers_here(shared)?;
    match peer {
        Some(Peer::Uid(u)) if *u == 0 || crate::os::own_uid() == Some(*u) => Ok(()),
        _ => Err(ApiError::new(
            ErrorCode::Forbidden,
            "only root may change what this computer runs (sudo)",
        )),
    }
}

/// `removal`: for the window of whoever may change this computer. It has
/// fifteen seconds in all, so a very big folder is not counted to its end.
fn removal(peer: Option<&Peer>) -> Result<Value, ApiError> {
    changes(peer)?;
    if crate::remove::of_the_system() {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "this computer's configuration installs Daedalus, so it is removed there",
        ));
    }
    value(&crate::remove::preview(Some(Duration::from_secs(8))))
}

/// `containers.remove`: off, and nothing the apps kept stays.
fn containers_remove(shared: &Shared, peer: Option<&Peer>) -> Result<Value, ApiError> {
    root_s(shared, peer)?;
    crate::node::containers::remove()
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("not written down: {e}")))?;
    let p = AllowParams {
        entry: crate::core::allow::Entry::Apps,
        on: false,
    };
    shared.containers.switched();
    allow_set(shared, peer, p, &crate::core::paths::config_path())
}

/// `containers.plan`, `.undo` and `.place`: root's, since what a plan names
/// is run as it says and a place opens a folder of this machine to an app. A link's plan will not come this way.
fn containers_ask(
    shared: &Shared,
    peer: Option<&Peer>,
    ask: crate::node::containers::Ask,
) -> Result<Value, ApiError> {
    root_s(shared, peer)?;
    containers_say(shared, ask)
}

fn containers_say(shared: &Shared, ask: crate::node::containers::Ask) -> Result<Value, ApiError> {
    let id = shared
        .containers
        .ask(ask)
        .map_err(|e| ApiError::new(ErrorCode::Refused, e))?;
    value(&id)
}

fn containers_plan(
    shared: &Shared,
    peer: Option<&Peer>,
    p: &PlanParams,
) -> Result<Value, ApiError> {
    use crate::node::containers::Ask;
    let plan = daedalus_plan::document::Plan::read(&p.plan).map_err(bad)?;
    let ask = if p.apply {
        Ask::Apply(plan)
    } else {
        Ask::Check(plan)
    };
    containers_ask(shared, peer, ask)
}

/// `update.apply`: the updater installs that release, as when the box applies
/// it (node/update/): signed, newer, on probation. Never a downgrade.
fn update_apply(shared: &Shared, peer: Option<&Peer>, p: &ApplyParams) -> Result<Value, ApiError> {
    use crate::node::update::{asked_of, running_version};
    node_updates(shared, peer)?;
    match asked_of(Some(&p.version), &running_version()).map_err(bad)? {
        Some(v) => {
            tracing::info!(version = %v, "update asked for on this machine");
            let said = format!("Installing {v}. The service restarts on it by itself.");
            shared.update.request_apply(v);
            Ok(said.into())
        }
        _ => Err(bad(format!("{} is not newer than this agent", p.version))),
    }
}

/// `settings.set`'s parameters: one setting, its value.
/// `settings.set` (settings.rs): checked, then recorded and answered at
/// once — the link sends it, and the status page shows what became of it.
/// `config` is where the app's address is read for santree ON.
pub(super) fn settings_set(
    shared: &Shared,
    peer: Option<&Peer>,
    p: SetParams,
    config: &Path,
) -> Result<Value, ApiError> {
    use crate::node::settings::{Asked, Key};
    if !shared.role.link {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "the settings are kept by your home itself",
        ));
    }
    changes(peer)?;
    if cfg!(windows) && p.key == Key::Santree {
        return Err(ApiError::new(
            ErrorCode::Unsupported,
            "santree has no door on Windows",
        ));
    }
    // santree ON is an admin's, in the browser: the page must exist before
    // anything is recorded.
    let mut confirm = None;
    if p.key == Key::Santree && p.value && !shared.settings.policy().santree {
        let app = crate::core::config::load_at(config)
            .ok()
            .and_then(|c| c.app_url)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::Unsupported,
                    "turn santree on in Computers › Add and manage (your home has not told this computer \
                     its app's address, so it knows no page to open)",
                )
            })?;
        let node = shared
            .node_id()
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "this computer has no key yet"))?;
        confirm = Some(crate::node::settings::confirm_url(&app, &node));
    }
    let answer = match shared.settings.ask(p.key, p.value, shared.link.linked())? {
        Asked::Sent => SetAnswer {
            sent: true,
            ..Default::default()
        },
        Asked::Unchanged => SetAnswer {
            unchanged: true,
            ..Default::default()
        },
        Asked::Confirm => SetAnswer {
            confirm_url: Some(confirm.ok_or_else(|| {
                ApiError::new(ErrorCode::Internal, "santree's page was not named")
            })?),
            ..Default::default()
        },
    };
    tracing::info!(key = ?p.key, value = p.value, ?answer, "settings: asked from this machine");
    value(&answer)
}

/// The operator's two words about this machine's place on the box
/// (enroll.rs).
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn enroll(shared: &Shared, peer: Option<&Peer>, req: LocalRequest) -> Result<Value, ApiError> {
    // One at a time: a tunnel never lands on a machine that is leaving.
    static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = BUSY
        .try_lock()
        .map_err(|_| ApiError::new(ErrorCode::Unavailable, "another change is running"))?;
    if !crate::node::enroll::may_enroll(peer) {
        let who = peer
            .map(ToString::to_string)
            .unwrap_or_else(|| "a peer whose credentials could not be read".into());
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            format!(
                "{who} may not change how this machine reaches the box (root and the user who \
                 installed the agent may)"
            ),
        ));
    }
    let files = crate::node::enroll::Files::here();
    match req {
        LocalRequest::LinkTunnel => crate::node::enroll::tunnel(shared, &files),
        _ => crate::node::enroll::leave(shared, &files),
    }
    .map(Value::from)
}

/// Windows has no tunnel, and leaves by being forgotten on the box.
#[cfg(windows)]
fn enroll(_: &Shared, _: Option<&Peer>, _: LocalRequest) -> Result<Value, ApiError> {
    Err(ApiError::new(
        ErrorCode::Unsupported,
        "not on Windows: this computer reaches it at home only",
    ))
}

/// The answer to one request line from `peer`.
pub(super) fn answer(shared: &Shared, peer: Option<&Peer>, line: &[u8]) -> Response {
    let r = match Incoming::request(line) {
        Ok(r) => r,
        Err(e) => {
            return Response::err(
                crate::ipc::rpc::salvage_id(line),
                bad(format!("not a request: {e}")),
            )
        }
    };
    match r.typed().and_then(|req| handle(shared, peer, req)) {
        Ok(v) => Response::ok(r.id, &v),
        Err(e) => Response::err(Some(r.id), e),
    }
}

/// One connection: the request line, its answer, closed.
pub(super) fn serve_one(shared: &Shared, c: Conn) {
    let mut w = c.writer;
    let response = match LineReader::new(c.reader, MAX_LINE).next_line() {
        Ok(Some(line)) => answer(shared, c.peer.as_ref(), &line),
        Err(e) if crate::ipc::jsonl::is_too_long(&e) => Response::err(
            None,
            ApiError::new(
                ErrorCode::TooLarge,
                format!("a line is at most {MAX_LINE} bytes"),
            ),
        ),
        Ok(None) | Err(_) => {
            tracing::debug!("local: a request that never came");
            (c.close)();
            return;
        }
    };
    let _ = w.write_all(line_of(&response).as_bytes());
    let _ = w.flush();
    (c.close)();
}

/// How often a local socket that could not be made tries again.
pub const BIND_RETRY: Duration = Duration::from_secs(15);

/// The agent's local socket, served now or later: one that cannot be made
/// (a squatter on the pipe's name, a live socket of another agent, a
/// directory that is not ours) does not stop the service — the link, the
/// telemetry and the awake hold go on — and is tried again every
/// `BIND_RETRY`, the reason logged each time it changes.
pub struct Door(Rebinding<crate::os::LocalSocket>);

impl Door {
    pub fn start(shared: Arc<Shared>) -> Self {
        let mut last: Option<String> = None;
        Self(Rebinding::start(
            "local-bind",
            BIND_RETRY,
            move || match serve(Arc::clone(&shared)) {
                Ok(s) => Some(s),
                Err(e) => {
                    let why = format!("{e:#}");
                    if last.as_deref() != Some(why.as_str()) {
                        tracing::error!(
                            error = %why,
                            "the local socket could not be made; the service runs on and tries again"
                        );
                        last = Some(why);
                    }
                    None
                }
            },
        ))
    }

    /// How long the socket has been served; None while it is not.
    pub fn up_for(&self) -> Option<Duration> {
        self.0.up_for()
    }
}

/// Serve the agent's socket at `paths::local_socket()` until the returned
/// handle is dropped (which removes it, where it is a file).
pub fn serve(shared: Arc<Shared>) -> anyhow::Result<crate::os::LocalSocket> {
    let path = crate::core::paths::local_socket();
    let socket = crate::os::serve_local(&path, &service_policy(), move |c| serve_one(&shared, c))?;
    tracing::info!(socket = %path.display(), "local socket answering");
    Ok(socket)
}
