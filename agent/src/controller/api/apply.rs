//! `apply.preview`, `apply.site` and `apply.run` (wave 6.5.4): the Apply
//! planned, approved and started by the controller, behind
//! `fleet.daedalus.applyOwner = "rust"` (the `apply.runner` capability).
//!
//! What the app once handed over on its socket (`GET
//! /api/controller/apply-inputs`, until wave 6.10.1) is read by this
//! controller, once per call (service web/deploy/apply_inputs.rs): the
//! manifest, the moved secrets, the machines' rows, the nodes export, the
//! status file, the stamp's facts and the running document, decoded as
//! strictly as the app's answer was. The registry's rows and apps.json are
//! the ledger's (apply/publication.rs), whose PostgreSQL fence this
//! controller calls itself; the commit switch is this controller's own
//! preference (`site_edit::commit_switch`). The app's socket keeps no call
//! of the Apply's: only the one-time carry of its preferences. Everything
//! else is read here: site.json, nodes.json and the checkout's HEAD (the
//! base the host rechecks under the rebuild lock), and the draft from the
//! store, which must own it.
//!
//! An Apply is one operation (store `apply_ops`): its intent is written,
//! with the approval's digest, before the helper is asked; the helper's run
//! settles it. One that nobody saw end is reconciled before the next Apply
//! from the status file, or from the commit the host made with the
//! operation's `Daedalus-Operation:` trailer (the `apply-reconcile` verb).
use std::collections::BTreeSet;
use std::io::{Read, Write as _};
use std::path::Path;

use daedalus_controller_core::apply::executor::{self, Base, Binding, Inputs, Refusal};
use daedalus_controller_core::apply::{modules, network};
use daedalus_controller_core::nodes_file::sha256_hex;
use daedalus_controller_core::render::{self, preview};
use daedalus_controller_core::site_modules::Facts;
use daedalus_store::apply_ops::State;
use daedalus_store::draft::Owner;
use daedalus_store::Store;
use serde::Deserialize;
use serde_json::Value;

use super::*;
mod carry;
mod discard;
mod github;
pub(super) mod publication;
pub(crate) mod site_edit;
pub(crate) use carry::{ensure as carry_preferences, theme_preference};
pub(crate) use github::Token;

/// The helper's verb that writes, commits and rebuilds (host/apply.sh).
pub const APPLY_VERB: &str = "apply";
/// The helper's verb that says what became of an operation nobody saw end
/// (host/apply-reconcile.sh).
pub const RECONCILE_VERB: &str = "apply-reconcile";

/// How much of an answer is taken from the app's socket (the one-time carry,
/// apply/carry.rs) or a file.
const INPUTS_MAX: usize = 4 << 20;
const INPUTS_WAIT: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fetched {
    version: u8,
    records: Value,
    registry: String,
    manifest: Value,
    moved: BTreeSet<String>,
    rows: Value,
    nodes: NodesExport,
    status: Status,
    facts: Value,
    site: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodesExport {
    writer: WriterName,
    built: Built,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum WriterName {
    Legacy,
    Core,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Built {
    sha256: Option<String>,
    nodes: Value,
}

/// The status file, as the host wrote it (`{}` is idle).
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Status {
    id: Option<String>,
    state: String,
    phase: String,
    operation: Option<String>,
    commit: Option<String>,
}

fn unavailable(m: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Unavailable, m)
}

/// One GET on the app's socket: HTTP/1.0, so the answer ends with the
/// connection; never chunked, never larger than `INPUTS_MAX`.
fn request(bytes: &[u8]) -> Result<Vec<u8>, ApiError> {
    let socket = std::env::var_os("DAEDALUS_WEB_LEGACY")
        .ok_or_else(|| unavailable("the controller is not told where the app is"))?;
    let mut s = std::os::unix::net::UnixStream::connect(&socket)
        .map_err(|e| unavailable(format!("the app cannot be reached ({})", e.kind())))?;
    if crate::os::peer_uid(&s).is_none() || crate::os::peer_uid(&s) != crate::os::own_uid() {
        return Err(unavailable(
            "the app's socket is not served by this agent's user",
        ));
    }
    s.set_read_timeout(Some(INPUTS_WAIT))
        .and_then(|()| s.set_write_timeout(Some(INPUTS_WAIT)))
        .map_err(|e| unavailable(format!("the app's socket ({})", e.kind())))?;
    s.write_all(bytes)
        .map_err(|e| unavailable(format!("asking the app ({})", e.kind())))?;
    let mut raw = Vec::new();
    s.take(INPUTS_MAX as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|e| unavailable(format!("reading the app ({})", e.kind())))?;
    if raw.len() > INPUTS_MAX {
        return Err(unavailable("the app's inputs are too large"));
    }
    let body = body(&raw).ok_or_else(|| unavailable("the app did not answer its inputs"))?;
    Ok(body.to_vec())
}
/// The inputs, read by this controller (service web/deploy/apply_inputs.rs,
/// wave 6.10.1) where it once asked the app: the same answer, decoded as
/// strictly.
fn fetch() -> Result<Fetched, ApiError> {
    let value = crate::service::apply_inputs().map_err(unavailable)?;
    let mut fetched: Fetched = serde_json::from_value(value)
        .map_err(|_| unavailable("the Apply's inputs do not decode"))?;
    publication::project(&mut fetched)?;
    Ok(fetched)
}

/// The body of a 200 that is not chunked and is as long as it says.
fn body(raw: &[u8]) -> Option<&[u8]> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let body = &raw[end + 4..];
    let mut lines = head.split("\r\n");
    let status = lines.next()?;
    let mut words = status.split(' ');
    if !words.next()?.starts_with("HTTP/1.") || words.next()? != "200" {
        return None;
    }
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length") && value.parse::<usize>().ok()? != body.len()
        {
            return None;
        }
    }
    Some(body)
}

/// What the files under site/ are now: read once, for both the plan and its
/// base.
struct SiteRead {
    committed: Option<Value>,
    /// site.json as read, for the edit's "before" (site_edit.rs).
    site_bytes: Option<Vec<u8>>,
    nodes: Result<Option<Vec<u8>>, ()>,
    /// `modules.json`, for the rosters and hidden lists in force where
    /// site.json is silent (`preview::Snapshot::modules`). None when it is
    /// absent or unreadable, as the app reads it. A move of it moves HEAD.
    modules: Option<Value>,
    /// `network.json`, for a draft that edits it (apply::network): its
    /// bytes, or None when absent; Err when it cannot be read.
    network: Result<Option<Vec<u8>>, ()>,
    /// `modules.json` as bytes, for the module keys' own writer (wave
    /// 6.5.5): None when absent; Err when it cannot be read.
    modules_file: Result<Option<Vec<u8>>, ()>,
    base: Base,
}

/// `modules_writer`: modules.json is a file the Apply writes (wave 6.5.5),
/// so its digest is part of the base the host rechecks under the lock.
fn read_site(site: &Path, modules_writer: bool) -> Result<SiteRead, ApiError> {
    let file = |name: &str| match std::fs::read(site.join(name)) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    };
    let site_bytes =
        file("site.json").map_err(|()| unavailable("site/site.json cannot be read"))?;
    let apps = file("apps.json").map_err(|()| unavailable("site/apps.json cannot be read"))?;
    let nodes = file("nodes.json");
    let network = file("network.json");
    let digest = |b: &Option<Vec<u8>>| b.as_deref().map_or_else(|| "absent".into(), sha256_hex);
    let mut files = std::collections::BTreeMap::new();
    files.insert("site.json", digest(&site_bytes));
    files.insert("apps.json", digest(&apps));
    if let Ok(n) = &nodes {
        files.insert("nodes.json", digest(n));
    }
    if let Ok(n) = &network {
        files.insert("network.json", digest(n));
    }
    let modules_file = file("modules.json");
    if modules_writer {
        if let Ok(m) = &modules_file {
            files.insert("modules.json", digest(m));
        }
    }
    let committed = site_bytes
        .clone()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(render::decodes);
    let modules = modules_file
        .clone()
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    Ok(SiteRead {
        committed,
        site_bytes,
        nodes,
        modules,
        network,
        modules_file,
        base: Base {
            head: site.parent().and_then(head),
            files,
        },
    })
}

/// The checkout's HEAD, read from its files (git is not on this PATH): the
/// branch's loose ref, else its packed one; a detached HEAD as it stands.
fn head(checkout: &Path) -> Option<String> {
    let git = checkout.join(".git");
    let valid = |s: &str| {
        matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    let text = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let text = text.trim();
    let Some(name) = text.strip_prefix("ref: ") else {
        return valid(text).then(|| text.to_string());
    };
    if !name.starts_with("refs/heads/") || name.split('/').any(|p| p.is_empty() || p == "..") {
        return None;
    }
    if let Ok(loose) = std::fs::read_to_string(git.join(name)) {
        let loose = loose.trim();
        return valid(loose).then(|| loose.to_string());
    }
    let packed = std::fs::read_to_string(git.join("packed-refs")).ok()?;
    packed.lines().find_map(|l| {
        let (sha, r) = l.split_once(' ')?;
        (r == name && valid(sha)).then(|| sha.to_string())
    })
}

fn open_store() -> Result<Store, ApiError> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .ok_or_else(|| unavailable("the controller is not told where its store is"))?;
    Store::open(Path::new(&file))
        .map_err(|_| unavailable("the controller's store cannot be opened"))
}

/// The draft the store owns, as a document, and its epoch.
fn draft(store: &Store) -> Result<(Option<Value>, String), ApiError> {
    let d = store
        .draft_read()
        .map_err(|_| unavailable("the site draft cannot be read"))?;
    if d.owner != Owner::Store {
        return Err(unavailable(
            "the site draft is not the controller's yet (site.draft.handoff)",
        ));
    }
    let doc = d
        .document
        .map(|b| serde_json::from_slice::<Value>(&b))
        .transpose()
        .map_err(|_| unavailable("the site draft does not decode"))?;
    Ok((doc, format!("draft {}.{}", d.generation, d.revision)))
}

/// What the running system says, for the module keys' own writer
/// (controller-core `site_modules::Facts`).
struct ModuleFacts {
    /// The web apps `network.json` may set the reach of: the apply export's
    /// `modules.http` (daedalus-site.nix, only while the writer is on).
    http: BTreeSet<String>,
    /// Every declared module and the switch it runs with: the modules export.
    switches: std::collections::BTreeMap<String, bool>,
}

/// An export's `data`, from the directory nix publishes them in
/// (`DAEDALUS_CONTROLLER_EXPORT`): schema version 1 only.
fn export_data(name: &str) -> Option<Value> {
    let dir = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT")?;
    let file = std::fs::File::open(Path::new(&dir).join(name)).ok()?;
    let mut bytes = Vec::new();
    file.take(INPUTS_MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > INPUTS_MAX {
        return None;
    }
    let mut doc: Value = serde_json::from_slice(&bytes).ok()?;
    if doc.get("schemaVersion")?.as_u64()? != 1 {
        return None;
    }
    Some(doc.get_mut("data")?.take())
}

/// None when either export cannot be read: the Apply is blocked then.
fn module_facts() -> Option<ModuleFacts> {
    let switches = export_data("modules.json")?
        .as_object()?
        .iter()
        .map(|(id, on)| Some((id.clone(), on.as_bool()?)))
        .collect::<Option<_>>()?;
    let http = export_data("apply.json")?
        .get("modules")?
        .get("http")?
        .as_array()?
        .iter()
        .map(|n| n.as_str().map(String::from))
        .collect::<Option<_>>()?;
    Some(ModuleFacts { http, switches })
}

/// Everything one call decides from.
struct Gathered {
    fetched: Fetched,
    read: SiteRead,
    /// Some while the module keys go to their own files: the running
    /// system's facts, None inside when they cannot be read.
    modules: Option<Option<ModuleFacts>>,
    draft: Option<Value>,
    /// The model bindings the running generation was built with (the nodes
    /// export's `bindings`, `{}` when it has none); None when the export
    /// cannot be read, and a binding change is then only "model bindings".
    built_bindings: Option<Value>,
    epoch: String,
    /// The phase of an Apply under way, once a status that says `running`
    /// is known not to have ended.
    running: Option<String>,
}

impl Gathered {
    fn inputs(&self) -> Inputs<'_> {
        let f = &self.fetched;
        Inputs {
            committed: self.read.committed.as_ref(),
            running_site: &f.site,
            draft: self.draft.as_ref(),
            records: &f.records,
            registry: &f.registry,
            manifest: &f.manifest,
            secrets_moved: &f.moved,
            machines: &f.rows,
            nodes_file: match &self.read.nodes {
                Ok(Some(b)) => preview::NodesFile::Read(b),
                Ok(None) => preview::NodesFile::Missing,
                Err(()) => preview::NodesFile::Unreadable,
            },
            writer: match f.nodes.writer {
                WriterName::Legacy => preview::Writer::Legacy,
                WriterName::Core => preview::Writer::Core {
                    built_sha: f.nodes.built.sha256.as_deref(),
                    built: &f.nodes.built.nodes,
                    built_bindings: self.built_bindings.as_ref(),
                },
            },
            running: self.running.as_deref(),
            modules: self.read.modules.as_ref(),
            network: match &self.read.network {
                Ok(Some(b)) => network::Committed::Read(b),
                Ok(None) => network::Committed::Missing,
                Err(()) => network::Committed::Unreadable,
            },
            module_keys: match &self.modules {
                None => modules::Writer::Legacy,
                Some(facts) => modules::Writer::Core {
                    modules: match &self.read.modules_file {
                        Ok(Some(b)) => network::Committed::Read(b),
                        Ok(None) => network::Committed::Missing,
                        Err(()) => network::Committed::Unreadable,
                    },
                    facts: facts.as_ref().map(|f| Facts {
                        http: &f.http,
                        switches: &f.switches,
                    }),
                },
            },
        }
    }
}

fn change(c: preview::Change) -> wire::ApplyChange {
    wire::ApplyChange {
        name: c.name,
        fields: c.fields,
    }
}

// The preview is advisory. Compare the actual plan again while holding
// the publication lock and refuse changed registry bytes or extra work.
struct Setup<'a> {
    names: &'a [String],
    registry: &'a [u8],
}
impl Setup<'_> {
    fn allows(&self, registry: &str, changes: &[preview::Change]) -> bool {
        !changes.is_empty()
            && self.registry == registry.as_bytes()
            && changes.len() == self.names.len()
            && self.names.iter().all(|name| {
                changes
                    .iter()
                    .any(|c| c.name == *name && c.fields == [daedalus_deploy::apps::SET_UP])
            })
    }
}
impl Api {
    fn site_dir(&self) -> Result<&Path, ApiError> {
        self.site
            .as_deref()
            .ok_or_else(|| unavailable("the controller is not told where site/ is"))
    }

    fn gather(&self, store: &Store) -> Result<Gathered, ApiError> {
        let site = self.site_dir()?;
        let fetched = fetch()?;
        if fetched.registry.starts_with(render::registry::MANAGED) {
            // Verify against the host's own export, never a declaration from
            // the legacy writer or the app being edited.
            let policy = export_data("apps.json")
                .map(|data| daedalus_deploy::desired::PublicClientSettings::from_export(&data))
                .unwrap_or_default();
            daedalus_deploy::desired::import_with_policy(fetched.registry.as_bytes(), &policy)
                .map_err(|_| {
                    unavailable("the managed apps.json is invalid or its public settings changed")
                })?;
        }
        let read = read_site(site, self.modules_writer)?;
        let (draft, epoch) = draft(store)?;
        let running = (fetched.status.state == "running" && !self.ended(&fetched.status))
            .then(|| fetched.status.phase.clone());
        Ok(Gathered {
            fetched,
            read,
            modules: self.modules_writer.then(module_facts),
            draft,
            built_bindings: export_data("nodes.json").map(|d| {
                d.get("bindings")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default()))
            }),
            epoch,
            running,
        })
    }

    /// Whether the run a `running` status names has ended (the app's
    /// `runEnded`): from the run store, else from whether the verb's unit
    /// runs at all; not ended when neither can say.
    fn ended(&self, status: &Status) -> bool {
        let Some(id) = status.id.as_deref() else {
            return false;
        };
        self.publication_ended(APPLY_VERB, id)
    }

    /// A lost status write must mean the same thing to the page, Retry and
    /// the blocking scheduler. Unknown stays running. This read never clears
    /// the durable publication claim, even for a unit that has stopped.
    pub(crate) fn publication_ended(&self, verb: &str, id: &str) -> bool {
        if !matches!(verb, APPLY_VERB | "register") {
            return false;
        }
        if let Some(f) = self.runs.follow(id, u64::MAX) {
            return f.summary.verb == verb && f.summary.outcome.is_some();
        }
        let Ok(s) = self.root_run(wire::RootRun {
            verb: "status".into(),
            selectors: Default::default(),
            payload: None,
            detach: None,
        }) else {
            return false;
        };
        s.verbs.unwrap_or_default().iter().any(|v| {
            v.verb == verb && matches!(v.active_state.as_deref(), Some("inactive" | "failed"))
        })
    }

    /// `apply.preview`: the app's `applyPreview`.
    pub(super) fn apply_preview(&self) -> Result<wire::ApplyPreviewed, ApiError> {
        let store = open_store()?;
        let g = self.gather(&store)?;
        let p = executor::preview(&g.inputs())
            .ok_or_else(|| unavailable("the inputs do not compare"))?
            .preview;
        let blocked = match &g.running {
            Some(phase) => Some(format!("an apply is already running ({phase})")),
            None => p.blocked,
        };
        Ok(wire::ApplyPreviewed {
            changed: p.changed.into_iter().map(change).collect(),
            site: p.site.iter().map(|s| (*s).to_string()).collect(),
            blocked,
        })
    }

    /// `apply.site`: the desired document (the app's `siteEdit` desired).
    pub(super) fn apply_site(&self) -> Result<wire::ApplySiteDocument, ApiError> {
        let store = open_store()?;
        let site = self.site_dir()?;
        let read = read_site(site, self.modules_writer)?;
        let (draft, _) = draft(&store)?;
        let base = match &read.committed {
            Some(c) => c.clone(),
            // No committed document: the app's running one, which only it reads.
            None => fetch()?.site,
        };
        let desired = executor::desired(&base, draft.as_ref())
            .ok_or_else(|| unavailable("the draft does not lay over the document"))?;
        Ok(wire::ApplySiteDocument {
            desired: serde_json::to_string(&desired)
                .map_err(|_| ApiError::new(ErrorCode::Internal, "the document"))?,
        })
    }

    /// site.get shows the running document. The desired document contributes
    /// only two digests for the "current" column, never its private draft.
    pub(crate) fn mcp_site_snapshot(&self) -> Result<(Value, bool, String, String), ApiError> {
        self.has(Capability::SiteDraft)?;
        self.has(Capability::ApplyRunner)?;
        let f = fetch()?;
        let read = read_site(self.site_dir()?, self.modules_writer)?;
        let (draft, _) = draft(&open_store()?)?;
        let base = read.committed.as_ref().unwrap_or(&f.site);
        let invalid = || unavailable("the site document cannot be rendered");
        let mut desired = executor::desired(base, draft.as_ref()).ok_or_else(invalid)?;
        let readme = render::readme(&desired).ok_or_else(invalid)?;
        if self.modules_writer {
            desired
                .as_object_mut()
                .ok_or_else(invalid)?
                .remove("modules");
        }
        let site = render::site(&desired).ok_or_else(invalid)?;
        Ok((
            f.site,
            site_edit::commit_switch()?,
            sha256_hex(&site),
            sha256_hex(&readme),
        ))
    }

    /// `apply.run`: reconcile the last operation, plan, write the intent,
    /// start the helper's `apply`.
    pub(super) fn apply_run(&self, p: wire::ApplyRun) -> Result<wire::ApplyRan, ApiError> {
        self.apply_run_inner(p, None)
    }
    pub(crate) fn setup_preview(&self) -> Result<wire::ApplyPreviewed, ApiError> {
        self.has(Capability::SiteDraft)?;
        self.apply_preview()
    }
    pub(crate) fn setup_apply(
        &self,
        names: &[String],
        registry: &[u8],
    ) -> Result<wire::ApplyRan, ApiError> {
        self.has(Capability::ApplyRunner)?;
        self.apply_run_inner(
            wire::ApplyRun {
                actor: "daedalus".into(),
            },
            Some(Setup { names, registry }),
        )
    }
    fn apply_run_inner(
        &self,
        p: wire::ApplyRun,
        setup: Option<Setup<'_>>,
    ) -> Result<wire::ApplyRan, ApiError> {
        use wire::ApplyRunOutcome as O;
        if p.actor.is_empty() || p.actor.len() > 200 || p.actor.chars().any(char::is_control) {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "`apply.run`: actor is 1 to 200 characters, none a control character",
            ));
        }
        let refused = |outcome, reason: String| wire::ApplyRan {
            outcome,
            id: None,
            operation: None,
            changed: vec![],
            reason,
        };
        let owner = publication::Owner::configured()?;
        let _guard = owner.as_ref().map(|_| publication::lock()).transpose()?;
        let mut store = open_store()?;
        let g = self.gather(&store)?;
        if let Some(reason) = unreconciled(self.reconcile(&mut store, &g.fetched.status)) {
            return Ok(refused(O::Busy, reason));
        }
        let generation = std::fs::read_link("/run/current-system")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "unknown".into());
        let written_at = written_at();
        // The commit switch as this plan binds it; rechecked under the lock.
        let commit = site_edit::commit_switch()?;
        let binding = Binding {
            actor: &p.actor,
            backend_version: crate::VERSION,
            epoch: &g.epoch,
            base: &g.read.base,
            generation: &generation,
            commit,
            written_at: &written_at,
            facts: &g.fetched.facts,
        };
        let planned = match executor::plan(&g.inputs(), &binding) {
            Ok(planned) => planned,
            Err(Refusal::Noop) => return Ok(refused(O::Noop, "nothing to apply".into())),
            Err(Refusal::Busy(r)) => return Ok(refused(O::Busy, r)),
            Err(Refusal::Unavailable(r)) => return Ok(refused(O::Unavailable, r)),
            Err(Refusal::Invalid(what)) => {
                return Ok(refused(
                    O::Unavailable,
                    format!("the Apply could not be planned ({what})"),
                ))
            }
        };
        if let Some(setup) = setup {
            if owner.as_ref().and_then(publication::Owner::fence).is_none()
                || !setup.allows(&g.fetched.registry, &planned.changed)
            {
                return Ok(refused(
                    O::Unavailable,
                    "setup changed while planning".into(),
                ));
            }
        }
        let operation = crate::util::mint_id();
        let payload = executor::payload(&planned, &binding, &operation)
            .ok_or_else(|| ApiError::new(ErrorCode::Internal, "the Apply's payload"))?;
        let base = serde_json::to_string(&g.read.base)
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the base"))?;
        let lease = publication::Lease::planned(
            owner,
            &operation,
            &mut store,
            &planned.digest,
            &base,
            &p.actor,
            &g.fetched,
            commit,
        )?;
        tracing::info!(operation = %operation, "apply: asking the helper");
        let started = self.root_run_as(
            wire::RootRun {
                verb: APPLY_VERB.into(),
                selectors: Default::default(),
                payload: Some(payload),
                detach: Some(true),
            },
            None,
            lease,
        );
        let changed: Vec<_> = planned.changed.into_iter().map(change).collect();
        match started {
            Ok(r) if r.outcome.is_none() => {
                // Recorded or not, the run is under way: the next Apply
                // reconciles an operation still `intent` from its trailer.
                let _ = store.apply_op_started(&operation, &r.run);
                Ok(wire::ApplyRan {
                    outcome: O::Started,
                    id: Some(r.run),
                    operation: Some(operation),
                    changed,
                    reason: String::new(),
                })
            }
            // The helper refused the run (one already under way), or the
            // verb refused before writing (a stale base): nothing written.
            Ok(r) if r.outcome == Some(wire::Outcome::Refused) => {
                // Unreleased, it stays unsettled for the next Apply's reconcile.
                if publication::release(&operation).is_ok() {
                    let _ = store.apply_op_settle(&operation, State::NotApplied, None);
                }
                let reason = if r.detail.is_empty() {
                    "the apply was refused".into()
                } else {
                    r.detail
                };
                Ok(refused(O::Busy, reason))
            }
            // Ended already, or no answer: whatever it did, the next Apply
            // reconciles it before planning.
            Ok(r) => Ok(wire::ApplyRan {
                outcome: O::Started,
                id: Some(r.run),
                operation: Some(operation),
                changed,
                reason: String::new(),
            }),
            Err(e) => Ok(refused(O::Unavailable, e.msg)),
        }
    }

    /// Settle the last operation if it can be; Some(reason) while it is
    /// still under way.
    fn reconcile(&self, store: &mut Store, status: &Status) -> Result<Option<String>, ApiError> {
        let Some(op) = store
            .apply_op_unsettled()
            .map_err(|_| unavailable("the operations cannot be read"))?
        else {
            return Ok(None);
        };
        // Release, then settle: a lost settle leaves the operation unsettled
        // and the next Apply repeats both, never a settled row whose claim
        // still freezes the registry.
        let owner = publication::Owner::configured()?;
        let settle = |store: &mut Store, state, commit: Option<&str>| {
            publication::settle_released(owner.as_ref(), &op.id, || {
                store
                    .apply_op_settle(&op.id, state, commit)
                    .map_err(|e| unavailable(format!("the operation was not settled: {e}")))
            })
        };
        // An intent can survive a lost start reply. Do not treat a stale or
        // absent status file as proof that the detached root unit has ended.
        if owner.is_some() && !self.apply_idle() {
            return Ok(Some(
                "the Apply helper is running or cannot be verified".into(),
            ));
        }
        let ours = status.operation.as_deref() == Some(op.id.as_str());
        if ours {
            match status.state.as_str() {
                "done" => {
                    let commit = status.commit.as_deref().filter(|c| !c.is_empty());
                    settle(store, State::Applied, commit)?;
                    return Ok(None);
                }
                // Failed, or killed (the reaper's `failed`): what stayed is
                // the checkout's to say, below. A run killed after its commit
                // left it there; a rollback committed the restore beside it.
                "running" if !self.ended(status) => {
                    return Ok(Some(format!(
                        "an apply is already running ({})",
                        status.phase
                    )))
                }
                _ => {}
            }
        } else if let Some(run) = op.run.as_deref() {
            if self
                .runs
                .follow(run, u64::MAX)
                .is_some_and(|f| f.summary.outcome.is_none())
            {
                return Ok(Some("an apply is already running (starting)".into()));
            }
        }
        // Nobody saw it end: ask the checkout what it holds.
        let payload = serde_json::to_string(&serde_json::json!({
            "operation": op.id,
            "base": serde_json::from_str::<Value>(&op.base).unwrap_or(Value::Null),
        }))
        .map_err(|_| ApiError::new(ErrorCode::Internal, "the reconcile payload"))?;
        let answer = self.root_run(wire::RootRun {
            verb: RECONCILE_VERB.into(),
            selectors: Default::default(),
            payload: Some(payload),
            detach: None,
        })?;
        match reconciled(answer.outcome, &answer.detail) {
            Some(Reconciled::Absent) if ours && status.state == "failed" => {
                settle(store, State::Failed, None)?
            }
            Some(Reconciled::Absent) => settle(store, State::NotApplied, None)?,
            Some(Reconciled::Built(c)) => settle(store, State::Applied, Some(&c))?,
            Some(Reconciled::Unbuilt(c)) => settle(store, State::Committed, Some(&c))?,
            None => {
                return Ok(Some(format!(
                    "the last Apply could not be reconciled: {}",
                    answer.detail
                )))
            }
        }
        Ok(None)
    }
}

/// Nothing is planned or started before the last operation settles, so a
/// failed reconcile is a definite refusal. As an error it reached the app as
/// a lost acknowledgement, which keeps the app's own effect record open.
fn unreconciled(r: Result<Option<String>, ApiError>) -> Option<String> {
    r.unwrap_or_else(|e| Some(format!("the last Apply is not settled yet: {}", e.msg)))
}

#[derive(Debug, PartialEq, Eq)]
enum Reconciled {
    /// No commit carries the operation: it wrote nothing that stayed.
    Absent,
    /// Its commit is in the running generation.
    Built(String),
    /// Its commit landed; no generation built from it runs.
    Unbuilt(String),
}

/// The `apply-reconcile` verb's last word.
fn reconciled(outcome: Option<wire::Outcome>, detail: &str) -> Option<Reconciled> {
    if outcome != Some(wire::Outcome::Done) {
        return None;
    }
    let words: Vec<&str> = detail.split(' ').collect();
    let sha = |s: &str| {
        (matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .then(|| s.to_string())
    };
    match words.as_slice() {
        ["absent"] => Some(Reconciled::Absent),
        ["committed", c, "built"] => sha(c).map(Reconciled::Built),
        ["committed", c, "unbuilt"] => sha(c).map(Reconciled::Unbuilt),
        _ => None,
    }
}

/// Now, as the app's `toISOString` writes it.
fn written_at() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = crate::time::rfc3339_of(now.as_secs());
    format!("{}.{:03}Z", secs.trim_end_matches('Z'), now.subsec_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_approval_does_not_cover_a_new_plan() {
        let names = vec!["demo".into()];
        let setup = Setup {
            names: &names,
            registry: b"approved",
        };
        let change = |name: &str, field: &str| preview::Change {
            name: name.into(),
            fields: vec![field.into()],
        };
        assert!(setup.allows("approved", &[change("demo", "set up")]));
        assert!(!setup.allows("other", &[change("demo", "set up")]));
        assert!(!setup.allows("approved", &[change("other", "set up")]));
        assert!(!setup.allows("approved", &[change("demo", "config")]));
        assert!(!setup.allows(
            "approved",
            &[change("demo", "set up"), change("site", "config")]
        ));
        assert!(!setup.allows("approved", &[]));
    }

    #[test]
    fn the_body_is_a_whole_200() {
        assert_eq!(
            body(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}"),
            Some(&b"{}"[..])
        );
        assert_eq!(body(b"HTTP/1.1 200 OK\r\n\r\n{}"), Some(&b"{}"[..]));
        assert_eq!(body(b"HTTP/1.1 403 Forbidden\r\n\r\n{}"), None);
        assert_eq!(
            body(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{}"),
            None
        );
        assert_eq!(
            body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n"),
            None
        );
        assert_eq!(body(b"HTTP/1.1 200 OK"), None);
    }

    #[test]
    fn a_failed_reconcile_is_a_definite_refusal_not_a_lost_answer() {
        assert_eq!(unreconciled(Ok(None)), None);
        assert_eq!(
            unreconciled(Ok(Some("running".into()))).as_deref(),
            Some("running")
        );
        let lost =
            unavailable("the registry publication is paused, changed or awaiting reconciliation");
        assert!(unreconciled(Err(lost))
            .unwrap()
            .starts_with("the last Apply is not settled yet"));
    }

    #[test]
    fn the_reconcile_verb_is_read_strictly() {
        let c = "a".repeat(40);
        let done = Some(wire::Outcome::Done);
        assert_eq!(reconciled(done, "absent"), Some(Reconciled::Absent));
        assert_eq!(
            reconciled(done, &format!("committed {c} built")),
            Some(Reconciled::Built(c.clone()))
        );
        assert_eq!(
            reconciled(done, &format!("committed {c} unbuilt")),
            Some(Reconciled::Unbuilt(c.clone()))
        );
        assert_eq!(reconciled(done, "committed xyz built"), None);
        assert_eq!(reconciled(Some(wire::Outcome::Refused), "absent"), None);
        assert_eq!(reconciled(None, "absent"), None);
    }

    #[test]
    fn head_follows_the_branch() {
        let dir = std::env::temp_dir().join(format!("apply-head-{}", std::process::id()));
        let git = dir.join(".git");
        std::fs::create_dir_all(git.join("refs/heads")).unwrap();
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            git.join("packed-refs"),
            format!("# pack\n{b} refs/heads/main\n"),
        )
        .unwrap();
        assert_eq!(head(&dir), Some(b.clone()));
        std::fs::write(git.join("refs/heads/main"), format!("{a}\n")).unwrap();
        assert_eq!(head(&dir), Some(a.clone()));
        std::fs::write(git.join("HEAD"), format!("{b}\n")).unwrap();
        assert_eq!(head(&dir), Some(b));
        std::fs::write(git.join("HEAD"), "ref: refs/heads/../x\n").unwrap();
        assert_eq!(head(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn written_at_is_iso_with_milliseconds() {
        let w = written_at();
        assert_eq!(w.len(), 24, "{w}");
        assert!(w.ends_with('Z') && w.as_bytes()[19] == b'.', "{w}");
    }
}
