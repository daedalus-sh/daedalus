//! The deploy platform's page reads beside Node (wave 6.8.2): the registry
//! from the copy, everything else from the files Node's container reads
//! (`files`), the root verbs' runs from the controller itself, and the
//! metrics left pending for the composer to fill (web/daily.rs
//! `DEPLOY_COMPOSED`), exactly as Node leaves them under the same challenge.
//!
//! Sources no reader of the controller's carries yet answer through
//! [`Unsourced`] as their source failing: GitHub as the App installation,
//! Vercel, and the icon probes. Node's answer for a failing source is what
//! the decisions then produce, so a comparison differs only where Node's
//! source answered.

use std::collections::HashMap;

use daedalus_deploy::apps::{
    self, App, BuildBrief, DetailHost, ListHost, ManifestEntry, RunStatus, SetupApply, SetupHost,
    Site,
};
use daedalus_deploy::github_app::{Installation, Snapshot};
use daedalus_deploy::offbox::{self, Got, OffboxHost};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::projection::Copy;
use daedalus_deploy::sweep::GhAnswer;
use serde_json::{json, Value};

use super::files;
use super::{field, from_copy, site, Boxed};
use crate::api::wire::{ApiRequest, RootFollow, RootRun};
use crate::ipc::rpc::ErrorCode;

use super::super::daily;
use super::super::machines::call;
use super::super::operations::{Context, OpError};

// ── the root verbs' runs (host/root-verb.ts `readStatus`) ───────────────────

/// lib/reboot-required.ts `REBOOT_REQUIRED`: the phase of an Apply that
/// staged a generation for the next boot.
const REBOOT_REQUIRED: &str = "reboot-required";

/// `Number.MAX_SAFE_INTEGER`: `root.follow` past every line.
const PAST_EVERY_LINE: u64 = 9_007_199_254_740_991;

/// `runEnded`: the run's detail once it has ended, from the controller's
/// run store, else from whether the verb's unit runs at all. None when
/// neither can say.
pub(in super::super) async fn run_ended(verb: &str, id: &str) -> Option<String> {
    let followed = call(ApiRequest::RootFollow(RootFollow {
        run: id.to_owned(),
        after: Some(PAST_EVERY_LINE),
    }))
    .await
    .ok()?;
    match followed {
        Ok(raw) => {
            let v: Value = serde_json::from_str(raw.get()).ok()?;
            return match &v["run"]["outcome"] {
                Value::Null => None,
                _ => Some(v["run"]["detail"].as_str().unwrap_or_default().to_owned()),
            };
        }
        Err(e) if e.code == ErrorCode::NotFound => {}
        Err(_) => return None,
    }
    let status = call(ApiRequest::RootRun(RootRun {
        verb: "status".into(),
        selectors: Default::default(),
        payload: None,
        detach: None,
    }))
    .await
    .ok()?
    .ok()?;
    let v: Value = serde_json::from_str(status.get()).ok()?;
    let state = v["verbs"]
        .as_array()?
        .iter()
        .find(|e| e["verb"] == verb)?
        .get("active_state")?
        .as_str()?;
    matches!(state, "inactive" | "failed").then(String::new)
}

/// What each verb says when its run ended without reporting.
fn ended_text(verb: &str, phase: &str) -> String {
    match verb {
        "apply" => format!(
            "The host agent ended during \"{phase}\" without reporting a result. \
             The rebuild may or may not have completed — check `journalctl -u 'daedalus-apply@*'` \
             and `git log` in the configuration checkout before applying again."
        ),
        "image-update" => format!(
            "The host agent ended during \"{phase}\" without reporting a result. \
             The rebuild may or may not have completed — check `journalctl -u 'daedalus-image-update@*'` \
             and `git log` in the configuration checkout before retrying."
        ),
        _ => format!(
            "The host agent ended during \"{phase}\" without reporting a result. \
             Check `journalctl -u 'daedalus-register@*'` and `git status` in the configuration checkout."
        ),
    }
}

fn set(v: &mut OJson, key: &str, value: OJson) {
    if let OJson::Object(pairs) = v {
        match pairs.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => pairs.push((key.to_owned(), value)),
        }
    }
}

/// `verb.readStatus`: the file, with a run that ended unreported as failed.
pub(super) async fn verb_status(verb: &str, shape: files::Shape) -> OJson {
    let mut s = files::verb_status(verb, shape);
    let running = files::str_of(s.get("state")) == Some("running");
    let Some(id) = files::str_of(s.get("id"))
        .filter(|_| running)
        .map(str::to_owned)
    else {
        return s;
    };
    let Some(detail) = run_ended(verb, &id).await else {
        return s;
    };
    let why = if detail.is_empty() {
        String::new()
    } else {
        format!(" ({detail})")
    };
    let phase = files::str_of(s.get("phase")).unwrap_or_default().to_owned();
    set(&mut s, "state", OJson::str("failed"));
    set(
        &mut s,
        "error",
        OJson::str(format!("{}{why}", ended_text(verb, &phase))),
    );
    s
}

/// `readApplyStatus`: a `reboot-required` Apply says whether the box has
/// booted since. Shared with the phone's Apply bar (`pendingApply`).
pub(in crate::service::web) async fn apply_status() -> OJson {
    let mut s = verb_status("apply", files::APPLY).await;
    if files::str_of(s.get("state")) == Some("done")
        && files::str_of(s.get("phase")) == Some(REBOOT_REQUIRED)
    {
        let finished =
            files::str_of(s.get("finishedAt")).and_then(daedalus_deploy::deployments::parse_time);
        let pending = match (finished, files::uptime()) {
            (Some(finished), Some(up)) => {
                let now = chrono::Utc::now().timestamp_millis() as f64;
                now - up * 1000.0 < finished as f64
            }
            _ => true,
        };
        set(&mut s, "rebootPending", OJson::Bool(pending));
    }
    s
}

pub(super) fn run_status(s: &OJson) -> RunStatus {
    RunStatus {
        state: files::str_of(s.get("state")).unwrap_or("idle").to_owned(),
        id: files::str_of(s.get("id")).map(str::to_owned),
        error: files::str_of(s.get("error")).map(str::to_owned),
    }
}

// ── the manifest (host/nix-manifest.ts `manifestEntries`) ───────────────────

const REGISTRY_SCHEMA_VERSION: f64 = 2.0;

/// The applied registry and the nix-declared apps, sorted by name; an error
/// where Node's read throws (a missing or malformed applied registry, a
/// malformed export).
pub(super) fn manifest() -> Result<Vec<ManifestEntry>, OpError> {
    let failed = |what: &str| {
        tracing::warn!(file = what, "deploy read: the manifest cannot be read");
        OpError::Failed
    };
    let registry: Value = files::export("applied.json")
        .and_then(|p| files::text(&p))
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| failed("applied.json"))?;
    let version = match registry.get("schemaVersion") {
        None => 1.0,
        Some(v) => v.as_f64().ok_or_else(|| failed("applied.json"))?,
    };
    if version != REGISTRY_SCHEMA_VERSION {
        return Err(failed("applied.json"));
    }
    let declared = registry["apps"]
        .as_object()
        .ok_or_else(|| failed("applied.json"))?;
    let (nix, secrets) = nix_apps().map_err(|()| failed("apps.json"))?;
    let mut entries = Vec::new();
    for (managed, apps) in [(false, declared), (true, &nix)] {
        for (name, a) in apps {
            let mut a = a.clone();
            let o = a.as_object_mut().ok_or_else(|| failed("manifest entry"))?;
            o.insert("name".into(), json!(name));
            o.insert("managedInNix".into(), json!(managed));
            o.insert("operatorSecrets".into(), json!(secrets.contains(name)));
            entries.push(serde_json::from_value::<ManifestEntry>(a).map_err(|_| failed(name))?);
        }
    }
    entries.sort_by(|a, b| offbox::locale_compare(&a.name, &b.name));
    Ok(entries)
}

/// `registeredAppNames` (host/registered-apps.ts): the applied registry's
/// apps by name, the hand-declared (nix) ones not among them; an app saved
/// and not yet applied is absent, as from everything the box runs.
pub(in crate::service::web) fn registered_app_names() -> Result<Vec<String>, OpError> {
    Ok(manifest()?
        .into_iter()
        .filter(|e| !e.managed_in_nix)
        .map(|e| e.name)
        .collect())
}

/// `registeredApps()` (host/registered-apps.ts): the applied registry's apps
/// with whether each holds a gateway key and whether it sends mail, by name.
pub(in crate::service::web) fn registered_apps() -> Result<Vec<(String, bool, bool)>, OpError> {
    Ok(manifest()?
        .into_iter()
        .filter(|e| !e.managed_in_nix)
        .map(|e| (e.name, e.litellm, e.mail))
        .collect())
}

/// `nixApps()`: the hand-declared apps and the operator-secret apps; the
/// fallback when the export is missing, an error when it is malformed.
fn nix_apps() -> Result<(serde_json::Map<String, Value>, Vec<String>), ()> {
    let Some(path) = files::export("apps.json") else {
        return Ok(Default::default());
    };
    if !path.exists() {
        return Ok(Default::default());
    }
    let data = files::snapshot(Some(path), &[1.0]).ok_or(())?.value();
    let nix = data["nixManaged"].as_object().cloned().ok_or(())?;
    let secrets = match data.get("operatorSecretApps") {
        None => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|s| s.as_str().map(str::to_owned).ok_or(()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(()),
    };
    Ok((nix, secrets))
}

/// `nixApps().data.operatorSecretApps`: none when the export is missing or
/// malformed (the snapshot's fallback).
pub(super) fn operator_secret_apps() -> Vec<String> {
    nix_apps().map(|(_, s)| s).unwrap_or_default()
}

// ── the sources no reader carries yet ───────────────────────────────────────

/// GitHub as the App installation and Vercel, answering as unreachable, and
/// no installation file read: the off-box platforms then read as not
/// connected, as Node reads them with no token. Each comparison that
/// depends on them differs where Node's source answered; logged once a
/// process.
pub(super) struct Unsourced;

impl Unsourced {
    pub(super) fn note(source: &'static str) {
        static SEEN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
        let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        if !seen.contains(&source) {
            seen.push(source);
            tracing::info!(
                source,
                "deploy read: a source no controller reader carries yet"
            );
        }
    }
}

impl OffboxHost for Unsourced {
    fn now(&mut self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
    fn owner_installation(&mut self) -> Snapshot {
        Self::note("github-installation");
        Snapshot {
            available: false,
            stale: false,
            data: Installation {
                version: 1,
                state: "missing".into(),
                reason: None,
                installation_id: None,
                account: None,
                repository_selection: None,
                token: None,
                expires_at: None,
                missing_permissions: Vec::new(),
                minted_at: String::new(),
            },
        }
    }
    fn other_installations(&mut self) -> Vec<Installation> {
        Vec::new()
    }
    fn gh(&mut self, _: &str, _: Option<i64>) -> GhAnswer {
        Self::note("github");
        GhAnswer {
            status: 0,
            body: None,
            error: Some("unreachable".into()),
            retry_after_ms: None,
        }
    }
    fn app_names(&mut self) -> Option<Vec<String>> {
        None
    }
    fn vercel_configured(&mut self) -> bool {
        Self::note("vercel");
        false
    }
    fn vercel(&mut self, _: &str) -> Got {
        Err(offbox::Failure {
            status: None,
            error: Some("unreachable".into()),
        })
    }
}

/// A value as Node writes it: a struct's fields in their declared order
/// (serde_json's `Value` would sort them, and a comparison is byte-exact).
pub(super) fn ordered(v: &impl serde::Serialize) -> OJson {
    serde_json::to_string(v)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(OJson::Null)
}

/// `appIcon` / `siteIcon` with no deploy reader: no icon.
pub(super) fn no_icon() -> bool {
    Unsourced::note("icon-probe");
    false
}

// ── the hosts ───────────────────────────────────────────────────────────────

/// What a page read takes beside the copy, read before it.
pub(super) struct Facts {
    site: Site,
    pub(super) manifest: Vec<ManifestEntry>,
    apply: OJson,
    register: OJson,
    selected: bool,
}

impl Facts {
    pub(super) async fn read(id: &str, input: &Value) -> Result<Self, OpError> {
        let manifest = tokio::task::spawn_blocking(manifest)
            .await
            .map_err(|_| OpError::Failed)??;
        Ok(Self {
            site: site(),
            manifest,
            apply: apply_status().await,
            register: verb_status("register", files::REGISTER).await,
            selected: daily::selected(id, input),
        })
    }
}

pub(super) struct Host<'a> {
    pub(super) copy: &'a Copy,
    pub(super) facts: Facts,
}

impl SetupHost for Host<'_> {
    fn committed_awaiting(&mut self, name: &str) -> bool {
        files::committed_registry().is_some_and(|(_, apps)| files::awaiting_entry(apps.get(name)))
    }
    fn register_status(&mut self) -> RunStatus {
        run_status(&self.facts.register)
    }
    fn last_live_build(&mut self, app_id: &str) -> Option<BuildBrief> {
        let builds = self.copy.ledger.recent_builds(app_id, 10).ok()?;
        builds
            .into_iter()
            .find(|b| b.lane.word() == "main" && b.publish.word() == "live")
            .map(|b| BuildBrief {
                id: b.id,
                state: b.state.word().to_owned(),
                error: b.error,
            })
    }
    fn apply_status(&mut self) -> RunStatus {
        run_status(&self.facts.apply)
    }
    /// The passive comparison cannot see Node's process memory. The
    /// active owner records its setup run across controller restarts.
    fn last_setup_apply(&mut self) -> Option<SetupApply> {
        super::super::machines::api()?
            .deploy_writer()
            .ok()?
            .setup_memory()
            .ok()?
            .1
    }
}

// Probe in small batches and collect in input order. The socket budget is
// enforced by the reader across batches and concurrent requests.
fn parallel_icons<T: Sync>(rows: &[T], probe: impl Fn(&T) -> bool + Sync) -> Vec<bool> {
    let mut results = Vec::with_capacity(rows.len());
    for chunk in rows.chunks(4) {
        std::thread::scope(|scope| {
            let work: Vec<_> = chunk.iter().map(|r| scope.spawn(|| probe(r))).collect();
            results.extend(work.into_iter().map(|task| task.join().unwrap_or(false)));
        });
    }
    results
}

impl ListHost for Host<'_> {
    fn assets(&mut self, records: &[App], site: &Site) -> apps::ListAssets {
        let (loaded, icons) = std::thread::scope(|scope| {
            let platforms = scope.spawn(super::sites::cached);
            let icons = parallel_icons(records, |r| {
                let h = apps::effective_hostname(site, &r.name, r.hostname.as_deref());
                super::reader::app_has_icon(&r.name, &h, apps::reachable(r))
            });
            (platforms.join().expect("platform reader"), icons)
        });
        let site_icons = parallel_icons(&loaded.sites, |s| {
            super::reader::site_has_icon(&s.id, &s.host)
        });
        apps::ListAssets {
            sites: loaded.sites.iter().map(ordered).collect(),
            status: ordered(&loaded.status),
            icons,
            site_icons,
        }
    }
    fn site(&mut self) -> Site {
        self.facts.site.clone()
    }
    fn list_apps(&mut self) -> Vec<App> {
        self.copy.apps.clone()
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        self.facts.manifest.clone()
    }
    fn offbox(&mut self) -> (Vec<OJson>, OJson) {
        let loaded = super::sites::cached();
        let sites = loaded.sites.iter().map(ordered).collect();
        (sites, ordered(&loaded.status))
    }
    fn metrics_selected(&mut self) -> bool {
        self.facts.selected
    }
    /// Only ever asked for none: the composer fills the metrics.
    fn statuses(&mut self, _: &[String]) -> HashMap<String, OJson> {
        HashMap::new()
    }
    fn apply_status(&mut self) -> OJson {
        self.facts.apply.clone()
    }
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool {
        super::reader::app_has_icon(name, hostname, reachable)
    }
    fn site_icon(&mut self, id: &str, host: &str) -> bool {
        super::reader::site_has_icon(id, host)
    }
    fn workspaces(&mut self) -> (String, Vec<OJson>) {
        files::workspaces()
    }
    fn latest_deploy(&mut self, name: &str) -> OJson {
        files::latest_deploy(name)
    }
    fn deploy_shot(&mut self, name: &str) -> OJson {
        files::deploy_shot(name)
    }
}

impl DetailHost for Host<'_> {
    fn site(&mut self) -> Site {
        self.facts.site.clone()
    }
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.copy.app(name).cloned()
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        self.facts.manifest.clone()
    }
    fn metrics_selected(&mut self) -> bool {
        self.facts.selected
    }
    fn statuses(&mut self, _: &[String]) -> HashMap<String, OJson> {
        HashMap::new()
    }
    fn apply_status_answer(&mut self) -> OJson {
        self.facts.apply.clone()
    }
    fn last_deploy(&mut self, name: &str) -> OJson {
        files::last_deploy(name)
    }
    fn pull_failing(&mut self, name: &str) -> OJson {
        OJson::Bool(files::pull_failing(name))
    }
    fn publishing(&mut self) -> (Vec<String>, OJson) {
        files::publishing()
    }
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool {
        super::reader::app_has_icon(name, hostname, reachable)
    }
    fn workspaces(&mut self) -> (String, Vec<OJson>) {
        files::workspaces()
    }
    fn deploy_shot(&mut self, name: &str) -> OJson {
        files::deploy_shot(name)
    }
    fn workspace_root_env(&mut self) -> Option<String> {
        files::path("DAEDALUS_DEPLOY_WORKSPACE_ROOT").map(|p| p.to_string_lossy().into_owned())
    }
}

// ── the handlers ────────────────────────────────────────────────────────────

/// `apps.list` (`loadAppList`): input null.
pub(in super::super) fn apps_list_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let facts = Facts::read("apps.list", &input).await?;
        from_copy(move |copy| Ok(apps::list(&mut Host { copy, facts }))).await
    })
}

/// `apps.get` (`loadAppDetail`): `{ name: appNameField }`; null for a name
/// the registry does not know.
pub(in super::super) fn apps_get_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let name = match field(&input, "name") {
            Value::String(s) if daedalus_deploy::builds::is_app_name(s) => s.clone(),
            _ => return Err(OpError::Invalid),
        };
        let facts = Facts::read("apps.get", &input).await?;
        from_copy(move |copy| {
            Ok(apps::detail(&mut Host { copy, facts }, &name).unwrap_or(OJson::Null))
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_batches_keep_their_row_order() {
        let rows = [true, false, true, false, false, true, true];
        let first = std::sync::Barrier::new(4);
        let probes = std::sync::atomic::AtomicUsize::new(0);
        let result = parallel_icons(&rows, |row| {
            if probes.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 4 {
                first.wait();
            }
            *row
        });
        assert_eq!(result, rows);
    }

    #[tokio::test]
    async fn an_app_name_is_checked_before_anything_is_read() {
        let ctx = Context::configured();
        for input in [
            json!(null),
            json!({}),
            json!({"name": "Bad Name"}),
            json!({"name": 3}),
        ] {
            assert!(matches!(
                apps_get_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
    }

    #[test]
    fn the_unsourced_platforms_read_as_node_reads_them_with_no_token() {
        let loaded = offbox::load(&mut Unsourced);
        assert!(loaded.sites.is_empty());
        let platforms: Vec<_> = loaded.status.iter().map(|s| s.platform.as_str()).collect();
        assert_eq!(platforms, [offbox::PAGES, offbox::VERCEL]);
    }

    #[test]
    fn a_run_status_reads_the_decoded_file() {
        let s = files::obj(&OJson::Object(Vec::new()), files::APPLY).unwrap();
        assert_eq!(
            run_status(&s),
            RunStatus {
                state: "idle".into(),
                id: None,
                error: Some(String::new()),
            }
        );
    }
}
