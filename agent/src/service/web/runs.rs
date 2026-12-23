//! Everything that runs (7.7): each container and unit of this machine, the
//! service it belongs to, what kind it is and how it is now. One list, which
//! the verdict, the logs and the copies are read from as well.
//!
//! What runs comes from the host (`os::units`), whose it is from the host's
//! `ownership` export (nix/lib/manifest/ownership.nix), and a container
//! nothing starts from the container snapshot. A row without an owner says so
//! (`owner: null`), and is never left out.
use super::operations::{ignored, output, read_bounded, Context, OpError, Reply};
use crate::os::unit::{Active, Scope, Unit};
use daedalus_queries::loki::viewer::Source;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

const LIMIT: u64 = 1024 * 1024;
/// One read costs the init system most of a second.
const FRESH: Duration = Duration::from_secs(30);

/// What a page and the phone are answered.
#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunList {
    /// Seconds since 1970.
    pub checked_at: i64,
    pub runs: Vec<Run>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// The unit's whole name, or the container's when no unit starts it.
    pub id: String,
    /// The machine it runs on.
    pub server: String,
    /// Whose manager runs it.
    pub scope: Scope,
    /// The container's name, null for what is not one.
    pub container: Option<String>,
    pub says: String,
    pub owner: Option<Owner>,
    pub kind: RunKind,
    pub state: RunState,
    /// Why it is `failed` or `restarting`, in the system's word.
    pub why: Option<String>,
    pub started_at: Option<i64>,
    /// Since when it is in this state.
    pub changed_at: Option<i64>,
    pub next_at: Option<i64>,
    /// By itself, since it was last started on purpose.
    pub restarts: u64,
    /// What the log viewer is asked for, null where it may not show it.
    #[cfg_attr(test, ts(type = "{ container: string } | { unit: string } | null"))]
    pub logs: Option<Source>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub kind: OwnerKind,
    /// The module's or the app's id; `daedalus` and `os` name themselves.
    pub id: String,
    pub name: String,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum OwnerKind {
    App,
    Module,
    Daedalus,
    Os,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    /// Always on.
    Always,
    Scheduled,
    /// Once, when the machine or its service starts.
    Start,
    /// After an own app was deployed.
    Deploy,
    /// When something else needs it.
    Helper,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Running,
    /// Starting or stopping now.
    Working,
    /// Ended well.
    Done,
    /// Has not been needed since the machine started.
    Idle,
    /// Should run, and was stopped.
    Off,
    /// Died, and is about to be started again.
    Restarting,
    Failed,
}

/// The host's `ownership` export.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct Ownership {
    units: BTreeMap<String, String>,
    containers: BTreeMap<String, String>,
    after_deploy: BTreeSet<String>,
    names: BTreeMap<String, String>,
    /// The modules somebody handed keys to.
    #[serde(default)]
    pub(super) keys: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Ownership,
}
impl Ownership {
    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
        let export: Export = serde_json::from_slice(bytes).ok()?;
        (export.domain == "ownership" && export.schema_version == 1).then_some(export.data)
    }
    pub(super) async fn read(ctx: &Context) -> Option<Self> {
        let path = ctx.export.as_ref()?.join("ownership.json");
        Self::parse(&read_bounded(&path, LIMIT).await?)
    }
    pub(super) fn container(&self, name: &str) -> Option<Owner> {
        self.named(self.containers.get(name)?)
    }
    pub(super) fn unit(&self, id: &str) -> Option<Owner> {
        self.named(self.units.get(stem(id))?)
    }
    pub(super) fn named(&self, owner: &str) -> Option<Owner> {
        let (kind, id) = match owner.split_once(':') {
            Some(("module", id)) => (OwnerKind::Module, id),
            Some(("app", id)) => (OwnerKind::App, id),
            None if owner == "daedalus" => (OwnerKind::Daedalus, owner),
            None if owner == "os" => (OwnerKind::Os, owner),
            _ => return None,
        };
        let name = match kind {
            OwnerKind::Daedalus => "Daedalus".into(),
            OwnerKind::Os => "The operating system".into(),
            OwnerKind::App => id.into(),
            OwnerKind::Module => self.names.get(id).cloned().unwrap_or_else(|| id.into()),
        };
        Some(Owner {
            kind,
            id: id.into(),
            name,
        })
    }
    /// One of many made from a template is whose the thing it is made for is
    /// (`mail@backup` is about the backup), or else its template's.
    fn of(&self, unit: &Unit) -> Option<Owner> {
        let name = stem(&unit.id);
        if unit.scope == Scope::User {
            return self.named(match name {
                _ if name.starts_with("daedalus-") || name.starts_with("claude-session-") => {
                    "daedalus"
                }
                _ if unit.installed || name.starts_with("libpod-healthcheck-") => "os",
                _ => return None,
            });
        }
        let said = self.units.get(name).or_else(|| {
            let (template, instance) = name.split_once('@')?;
            self.units
                .get(stem(instance))
                .or_else(|| self.units.get(&format!("{template}@")))
        });
        match said {
            Some(owner) => self.named(owner),
            // The operating system's own, which no module wrote: it is on
            // disk with the rest of the system.
            None if unit.installed && name.starts_with("systemd-") => self.named("os"),
            None if unit.installed && OS_UNITS.contains(&name) => self.named("os"),
            None => None,
        }
    }
}
/// The operating system's units the module system never names.
const OS_UNITS: &[&str] = &["emergency", "rescue", "fstrim"];

pub(super) fn stem(id: &str) -> &str {
    id.strip_suffix(".service").unwrap_or(id)
}

/// A container as the snapshot saw it: only one nothing starts is shown.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stray {
    name: String,
    image: String,
    state: String,
    started_at: Option<i64>,
}
async fn strays(ctx: &Context) -> Vec<Stray> {
    let Some(path) = ctx
        .labels
        .as_ref()
        .and_then(|p| Some(p.parent()?.join("containers.json")))
    else {
        return vec![];
    };
    match read_bounded(&path, LIMIT).await {
        Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        None => vec![],
    }
}

/// The sources the log viewer serves (viewer.rs), empty when it is off.
fn sources() -> BTreeSet<Source> {
    std::env::var("DAEDALUS_VIEWER_SOURCES")
        .ok()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

fn kind(unit: &Unit, own: &Ownership) -> RunKind {
    if own.after_deploy.contains(stem(&unit.id)) {
        RunKind::Deploy
    } else if unit.triggers.iter().any(|t| t.ends_with(".timer")) {
        RunKind::Scheduled
    } else if unit.daemon
        && (unit.wanted || unit.triggers.is_empty() && unit.active == Active::Active)
    {
        RunKind::Always
    } else if !unit.daemon && (unit.remains || unit.wanted) {
        RunKind::Start
    } else {
        RunKind::Helper
    }
}
fn state(unit: &Unit, kind: RunKind, owner: Option<&Owner>) -> RunState {
    // The system skips what this machine has no use for: it was not stopped.
    let skipped = unit.started_at.is_none() && owner.is_some_and(|o| o.kind == OwnerKind::Os);
    match unit.active {
        _ if unit.restarting => RunState::Restarting,
        Active::Failed => RunState::Failed,
        Active::Changing => RunState::Working,
        Active::Active if unit.daemon => RunState::Running,
        Active::Active => RunState::Done,
        Active::Inactive if kind == RunKind::Always && !skipped => RunState::Off,
        Active::Inactive if unit.started_at.is_some() => RunState::Done,
        Active::Inactive => RunState::Idle,
    }
}

fn join(
    server: &str,
    units: &[Unit],
    strays: Vec<Stray>,
    own: &Ownership,
    logs: &BTreeSet<Source>,
) -> Vec<Run> {
    let shown = |source: Source| source.permitted(logs).then_some(source);
    let mut rows: Vec<Run> = units
        .iter()
        .map(|unit| {
            let name = stem(&unit.id);
            let container = name
                .strip_prefix("podman-")
                .filter(|c| unit.scope == Scope::System && own.containers.contains_key(*c))
                .map(str::to_owned);
            let kind = kind(unit, own);
            let owner = own.of(unit);
            let state = state(unit, kind, owner.as_ref());
            let troubled = matches!(state, RunState::Failed | RunState::Restarting);
            Run {
                logs: match (&container, unit.scope) {
                    (Some(c), _) => shown(Source::Container(c.clone())),
                    (None, Scope::System) => shown(Source::Unit(log_unit(&unit.id))),
                    // Claude's sessions share one name in the logs.
                    (None, Scope::User) if name.starts_with("claude-session-") => {
                        shown(Source::Unit("claude-session".into()))
                    }
                    (None, Scope::User) => shown(Source::Unit(unit.id.clone())),
                },
                id: unit.id.clone(),
                server: server.into(),
                scope: unit.scope,
                container,
                says: unit.description.clone(),
                owner,
                kind,
                state,
                why: troubled
                    .then(|| match (&unit.failure, unit.exit_status) {
                        (Some(word), 0) => Some(word.clone()),
                        (Some(word), code) => Some(format!("{word} {code}")),
                        (None, _) => None,
                    })
                    .flatten(),
                started_at: unit.started_at.or(unit.last_at),
                changed_at: unit.changed_at,
                next_at: unit.next_at,
                restarts: unit.restarts,
            }
        })
        .collect();
    let started: BTreeSet<&str> = units
        .iter()
        .filter_map(|u| stem(&u.id).strip_prefix("podman-"))
        .collect();
    rows.extend(
        strays
            .into_iter()
            .filter(|c| !started.contains(c.name.as_str()))
            .map(|c| Run {
                logs: None,
                server: server.into(),
                scope: Scope::User,
                says: c.image,
                owner: own.containers.get(&c.name).and_then(|o| own.named(o)),
                kind: RunKind::Helper,
                state: match c.state.as_str() {
                    "running" => RunState::Running,
                    _ => RunState::Done,
                },
                why: None,
                started_at: c.started_at,
                changed_at: None,
                next_at: None,
                restarts: 0,
                container: Some(c.name.clone()),
                id: c.name,
            }),
    );
    // By owner, one without an owner last, then by name.
    rows.sort_by(|a, b| {
        let key = |r: &Run| (r.owner.is_none(), r.owner.clone(), r.id.clone());
        key(a).cmp(&key(b))
    });
    rows
}
/// The name a run's lines carry in the logs: one of a root verb's many runs,
/// named by its sixteen hex digits, writes under its template's.
fn log_unit(id: &str) -> String {
    match stem(id).split_once('@') {
        Some((verb, run))
            if verb.starts_with("daedalus-")
                && run.len() == 16
                && run.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            format!("{verb}@.service")
        }
        _ => id.into(),
    }
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

type Cached = Mutex<Option<(Instant, Arc<RunList>)>>;
/// The list, read at most twice a minute whoever asks: a second caller waits
/// for the first one's read.
pub(super) async fn list(ctx: &Context) -> Result<Arc<RunList>, OpError> {
    static CACHE: Cached = Mutex::const_new(None);
    let mut cache = CACHE.lock().await;
    if let Some((at, list)) = &*cache {
        if at.elapsed() < FRESH {
            return Ok(list.clone());
        }
    }
    let units = tokio::task::spawn_blocking(crate::os::units::read)
        .await
        .map_err(|_| OpError::Failed)?
        .map_err(|e| {
            tracing::warn!(error = %e, "what runs here was not read");
            OpError::Unavailable
        })?;
    // Without the export every row would say it has no owner, which is false.
    let own = Ownership::read(ctx).await.ok_or(OpError::Unavailable)?;
    let server = crate::os::hostname().unwrap_or_default();
    let list = Arc::new(RunList {
        checked_at: now(),
        runs: join(&server, &units, strays(ctx).await, &own, &sources()),
    });
    *cache = Some((Instant::now(), list.clone()));
    Ok(list)
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&*list(ctx).await?)
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    pub(in crate::service::web) fn ownership() -> Ownership {
        Ownership::parse(
            &serde_json::to_vec(&json!({
                "domain": "ownership", "schemaVersion": 1, "daedalusExport": 1,
                "data": {
                    "units": {
                        "podman-web": "module:web", "podman-app-notes": "app:notes",
                        "podman-chat": "module:chat", "app-notes-deploy": "app:notes",
                        "backup": "os", "mail@": "daedalus", "daedalus-build@": "daedalus",
                        "web-setup": "module:web",
                    },
                    "containers": {"web": "module:web", "app-notes": "app:notes", "chat": "module:chat"},
                    "afterDeploy": ["app-notes-deploy"],
                    "names": {"web": "Web"},
                    "keys": ["module:web", "module:chat"],
                },
            }))
            .unwrap(),
        )
        .unwrap()
    }
    pub(in crate::service::web) fn unit(id: &str) -> Unit {
        Unit {
            id: id.into(),
            scope: Scope::System,
            description: String::new(),
            active: Active::Inactive,
            restarting: false,
            daemon: false,
            remains: false,
            wanted: false,
            triggers: vec![],
            failure: None,
            exit_status: 0,
            restarts: 0,
            started_at: None,
            changed_at: None,
            next_at: None,
            last_at: None,
            installed: true,
        }
    }
    fn daemon(id: &str) -> Unit {
        Unit {
            daemon: true,
            wanted: true,
            active: Active::Active,
            started_at: Some(100),
            ..unit(id)
        }
    }

    #[test]
    fn each_run_has_its_owner_kind_state_and_logs() {
        let logs = BTreeSet::from([
            Source::Container("web".into()),
            Source::Unit("mail@.service".into()),
            Source::Unit("daedalus-build@.service".into()),
            Source::Unit("backup.service".into()),
        ]);
        let rows = join(
            "box",
            &[
                daemon("podman-web.service"),
                daemon("podman-chat.service"),
                Unit {
                    active: Active::Inactive,
                    ..daemon("podman-app-notes.service")
                },
                Unit {
                    triggers: vec!["app-notes-deploy.timer".into()],
                    ..unit("app-notes-deploy.service")
                },
                Unit {
                    triggers: vec!["backup.timer".into()],
                    active: Active::Failed,
                    failure: Some("exit-code".into()),
                    exit_status: 3,
                    next_at: Some(900),
                    ..unit("backup.service")
                },
                unit("mail@backup.service.service"),
                unit("daedalus-build@0123456789abcdef.service"),
                Unit {
                    remains: true,
                    active: Active::Active,
                    started_at: Some(5),
                    ..unit("web-setup.service")
                },
                Unit {
                    installed: false,
                    ..unit("run-by-hand.service")
                },
                unit("systemd-tmpfiles-clean.service"),
                Unit {
                    daemon: true,
                    wanted: true,
                    ..unit("rescue.service")
                },
            ],
            vec![
                Stray {
                    name: "left-over".into(),
                    image: "example.org/tool:1".into(),
                    state: "exited".into(),
                    started_at: Some(7),
                },
                Stray {
                    name: "web".into(),
                    image: "example.org/web:1".into(),
                    state: "running".into(),
                    started_at: Some(100),
                },
            ],
            &ownership(),
            &logs,
        );
        let row = |id: &str| rows.iter().find(|r| r.id == id).unwrap();
        let owner = |id: &str| row(id).owner.clone().map(|o| (o.kind, o.name));

        let web = row("podman-web.service");
        assert_eq!((web.kind, web.state), (RunKind::Always, RunState::Running));
        assert_eq!(owner(&web.id), Some((OwnerKind::Module, "Web".into())));
        assert_eq!(web.logs, Some(Source::Container("web".into())));
        assert_eq!(web.container.as_deref(), Some("web"));
        // One whose logs are private is listed, without them.
        assert_eq!(row("podman-chat.service").logs, None);
        assert_eq!(row("podman-app-notes.service").state, RunState::Off);
        assert_eq!(row("rescue.service").state, RunState::Idle);
        assert_eq!(owner("app-notes-deploy.service").unwrap().0, OwnerKind::App);
        assert_eq!(row("app-notes-deploy.service").kind, RunKind::Deploy);
        let backup = row("backup.service");
        assert_eq!(
            (backup.kind, backup.state),
            (RunKind::Scheduled, RunState::Failed)
        );
        assert_eq!(backup.why.as_deref(), Some("exit-code 3"));
        assert_eq!(backup.next_at, Some(900));
        // The mail about the backup belongs with the backup.
        let mail = row("mail@backup.service.service");
        assert_eq!(owner(&mail.id).unwrap().0, OwnerKind::Os);
        assert_eq!((mail.kind, mail.state), (RunKind::Helper, RunState::Idle));
        assert!(mail.logs.is_some());
        assert_eq!(
            row("daedalus-build@0123456789abcdef.service").logs,
            Some(Source::Unit("daedalus-build@.service".into()))
        );
        let setup = row("web-setup.service");
        assert_eq!((setup.kind, setup.state), (RunKind::Start, RunState::Done));
        assert_eq!(
            owner("systemd-tmpfiles-clean.service").unwrap().0,
            OwnerKind::Os
        );
        // Without an owner, and last.
        let last: Vec<&str> = rows[rows.len() - 2..]
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(last, ["left-over", "run-by-hand.service"]);
        assert!(rows[rows.len() - 2..].iter().all(|r| r.owner.is_none()));
        // A container a unit starts is one row.
        assert_eq!(
            rows.iter()
                .filter(|r| r.container.as_deref() == Some("web"))
                .count(),
            1
        );
    }

    #[test]
    fn a_container_that_keeps_dying_is_restarting() {
        let rows = join(
            "box",
            &[Unit {
                active: Active::Changing,
                restarting: true,
                restarts: 12,
                failure: Some("exit-code".into()),
                exit_status: 1,
                ..daemon("podman-web.service")
            }],
            vec![],
            &ownership(),
            &BTreeSet::new(),
        );
        assert_eq!(rows[0].state, RunState::Restarting);
        assert_eq!(rows[0].why.as_deref(), Some("exit-code 1"));
        assert_eq!(rows[0].restarts, 12);
    }

    #[test]
    fn another_table_is_refused() {
        let other = json!({"domain": "faces", "schemaVersion": 1,
            "data": {"units": {}, "containers": {}, "afterDeploy": [], "names": {}}});
        assert!(Ownership::parse(&serde_json::to_vec(&other).unwrap()).is_none());
    }
}
