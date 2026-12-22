//! One blocking scheduler step. Only the active deployment owner may
//! register, clear the first-image marker or start the narrow setup Apply.
use super::{files, hook, reader, reads};
use crate::{api::wire, controller::api::Api};
use anyhow::Context;
use daedalus_deploy::{
    actions::{self, ActionApp},
    apps::{
        self, App, BuildBrief, Change, FirstImage, ManifestEntry, RegisterHost, RegisterRequest,
        RetryHost, RunStatus, SettleHost, SetupApply, SetupHost, Site,
    },
    desired::{self, PublicClientSettings},
    js::encode_uri_component,
    ledger::{Ledger, RequestKey},
    webhook::owned::Host as _,
};
use daedalus_queries::deploy::{Answer, Ask};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const UNAVAILABLE: &str = "The deployment writer is unavailable or changed.";
const GITHUB: &str = "Could not read the repository through the GitHub App.";

pub(super) struct Host {
    api: Arc<Api>,
    ledger: Ledger,
    policy: PublicClientSettings,
    manifest: Vec<ManifestEntry>,
    records: Vec<App>,
    last_file: Option<[u8; 32]>,
    last_apply: Option<SetupApply>,
    names: Vec<String>,
    /// The digest of the plan those names were read from.
    digest: String,
}

pub(super) fn new() -> anyhow::Result<Host> {
    let api = super::super::machines::api().context(UNAVAILABLE)?;
    let ledger = api
        .deploy_writer()
        .map_err(|_| anyhow::anyhow!(UNAVAILABLE))?;
    let (last_file, last_apply) = ledger.setup_memory()?;
    let records = ledger.owned_apps()?;
    let manifest =
        reads::manifest().map_err(|_| anyhow::anyhow!("Cannot read the applied registry."))?;
    let policy = PublicClientSettings::from_export(
        &files::snapshot(files::export("apps.json"), &[1.])
            .context("Cannot read the application policy.")?
            .value(),
    );
    Ok(Host {
        api,
        ledger,
        policy,
        manifest,
        records,
        last_file,
        last_apply,
        names: vec![],
        digest: String::new(),
    })
}

impl RegisterHost for Host {
    fn public_client_settings(&self) -> PublicClientSettings {
        self.policy.clone()
    }
    fn list_apps(&mut self) -> Vec<App> {
        self.records.clone()
    }
    fn committed_registry(&mut self) -> Option<String> {
        files::committed_registry().map(|(text, _)| text)
    }
    fn commit_switch(&mut self) -> Value {
        self.api
            .registration_commit()
            .map(Value::Bool)
            .unwrap_or(Value::Null)
    }
    fn remember_register(&mut self, text: &str) {
        self.last_file = self
            .ledger
            .remember_registration(text)
            .ok()
            .map(|_| Sha256::digest(text.as_bytes()).into());
    }
    fn start_register(&mut self, request: &RegisterRequest) -> Result<String, String> {
        if !request.commit.is_boolean()
            || self.last_file != Some(Sha256::digest(request.apps_json.as_bytes()).into())
        {
            return Err(UNAVAILABLE.into());
        }
        match self.api.register_owned(request) {
            Ok(r) if r.outcome.is_none() || r.outcome == Some(wire::Outcome::Done) => Ok(r.run),
            _ => Err("The registration did not start. Check the registry and the last run.".into()),
        }
    }
}

fn publication_status(mut status: RunStatus, ended: impl FnOnce(&str) -> bool) -> RunStatus {
    if status.state == "running" && status.id.as_deref().is_some_and(ended) {
        status.state = "failed".into();
        status.error = Some(
            "The host ended without reporting the result. Check the last run before trying again."
                .into(),
        );
    }
    status
}

impl SetupHost for Host {
    fn committed_awaiting(&mut self, name: &str) -> bool {
        files::committed_registry().is_some_and(|(_, apps)| files::awaiting_entry(apps.get(name)))
    }
    fn register_status(&mut self) -> RunStatus {
        publication_status(
            reads::run_status(&files::verb_status("register", files::REGISTER)),
            |id| self.api.publication_ended("register", id),
        )
    }
    fn apply_status(&mut self) -> RunStatus {
        publication_status(
            reads::run_status(&files::verb_status("apply", files::APPLY)),
            |id| self.api.publication_ended("apply", id),
        )
    }
    fn last_live_build(&mut self, app_id: &str) -> Option<BuildBrief> {
        self.ledger
            .recent_builds(app_id, 10)
            .ok()?
            .into_iter()
            .find(|b| b.lane.word() == "main" && b.publish.word() == "live")
            .map(|b| BuildBrief {
                id: b.id,
                state: b.state.word().into(),
                error: b.error,
            })
    }
    fn last_setup_apply(&mut self) -> Option<SetupApply> {
        self.last_apply.clone()
    }
}

impl RetryHost for Host {
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.records.iter().find(|a| a.name == name).cloned()
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        self.manifest.clone()
    }
    fn build_now(&mut self, name: &str, actor: &str) -> Result<(), String> {
        build_now(&self.api, name, actor, None).map(|_| ())
    }
    fn current_changes(&mut self) -> Vec<Change> {
        self.names.clear();
        let Ok(preview) = self.api.setup_preview() else {
            return vec![];
        };
        if preview.blocked.is_some() || !preview.site.is_empty() {
            return vec![];
        }
        self.names = preview.changed.iter().map(|c| c.name.clone()).collect();
        self.digest = preview.digest.unwrap_or_default();
        preview
            .changed
            .into_iter()
            .map(|c| Change {
                name: c.name,
                fields: c.fields,
            })
            .collect()
    }
    fn run_apply(&mut self, actor: &str) -> Result<String, String> {
        let names = std::mem::take(&mut self.names);
        if names.is_empty() || actor != "daedalus" {
            return Err("No setup-only Apply is available.".into());
        }
        let registry =
            desired::export_with_policy(&self.records, &self.policy).map_err(|_| UNAVAILABLE)?;
        let run = self
            .api
            .setup_apply(&names, &registry, std::mem::take(&mut self.digest))
            .map_err(|_| UNAVAILABLE)?;
        if run.outcome == wire::ApplyRunOutcome::Started {
            return run.id.ok_or_else(|| UNAVAILABLE.into());
        }
        Err("Setup could not start an Apply. Check pending changes.".into())
    }
    fn set_setup_apply(&mut self, last: Option<SetupApply>) {
        if self.ledger.remember_setup_apply(last.as_ref()).is_err() {
            tracing::warn!("could not record setup Apply")
        }
        self.last_apply = last;
    }
    fn log(&mut self, line: &str) {
        tracing::info!("{line}")
    }
}

fn presence(answer: Option<Answer>) -> FirstImage {
    match answer.filter(|a| a.error.is_none()).and_then(|a| a.status) {
        Some(200..=299) => FirstImage::Present,
        Some(404) => FirstImage::Missing,
        _ => FirstImage::Unknown,
    }
}

impl SettleHost for Host {
    fn site(&mut self) -> Site {
        super::site()
    }
    fn image_presence(&mut self, repo: &str, reference: &str) -> FirstImage {
        presence(reader::ask(&Ask::ManifestHead {
            path: format!("/v2/{repo}/manifests/{reference}"),
        }))
    }
    fn mark_first_image(&mut self, observed: &App) -> bool {
        if !self.ledger.mark_first_image(observed).unwrap_or(false) {
            return false;
        }
        if let Some(row) = self.records.iter_mut().find(|r| r.id == observed.id) {
            row.awaiting_image = false
        }
        true
    }
    fn remembered_register(&mut self) -> Option<String> {
        let hash = self.last_file?;
        let committed =
            apps::parse_committed_with_policy(&self.committed_registry()?, self.policy.clone())?;
        let file = apps::register_file(&self.records, &committed)?;
        (Sha256::digest(file.text.as_bytes()).as_slice() == hash).then_some(file.text)
    }
}

struct Github<'a> {
    writer: Ledger,
    observed: Option<&'a App>,
    pin: Option<i64>,
}

fn github(path: String) -> Result<Value, String> {
    reader::ask(&Ask::Github {
        path,
        installation: None,
    })
    .filter(|r| r.status == Some(200) && r.error.is_none())
    .and_then(|r| r.json)
    .ok_or_else(|| GITHUB.into())
}

fn repository(body: &Value, id: i64) -> Result<(String, String), String> {
    if body["id"].as_i64() != Some(id) {
        return Err(GITHUB.into());
    }
    let name = body["full_name"].as_str().ok_or(GITHUB)?;
    let branch = body["default_branch"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(GITHUB)?;
    if !name
        .split_once('/')
        .is_some_and(|(o, n)| !o.is_empty() && !n.is_empty() && !n.contains('/'))
    {
        return Err(GITHUB.into());
    }
    Ok((name.into(), branch.into()))
}

impl actions::Github for Github<'_> {
    fn link(&mut self, app: &ActionApp) -> Result<i64, String> {
        if let Some(id) = self.pin {
            return Ok(id);
        }
        let named=hook::Inputs::new().listing().map_err(|_|GITHUB)?.into_iter().find(|r|r.name.eq_ignore_ascii_case(&app.name))
            .ok_or_else(||format!("The GitHub App cannot see a repository named {}. Give the installation access to it on GitHub, then try again.",app.name))?;
        self.writer
            .pin_repository(&app.id, named.id)
            .map_err(|_| UNAVAILABLE)?;
        // A concurrent webhook may have pinned first. Its pin wins.
        self.pin = self
            .writer
            .owned_apps()
            .map_err(|_| UNAVAILABLE)?
            .into_iter()
            .find(|a| a.id == app.id)
            .and_then(|a| a.github_repo_id);
        self.pin.ok_or_else(|| UNAVAILABLE.into())
    }
    fn repo_by_id(&mut self, id: i64) -> Result<(String, String), String> {
        repository(&github(format!("/repositories/{id}"))?, id)
    }
    fn tip(&mut self, name: &str, branch: &str) -> Result<Option<String>, String> {
        let (owner, repo) = name.split_once('/').ok_or(GITHUB)?;
        let path = format!(
            "/repos/{}/{}/commits/{}",
            encode_uri_component(owner),
            encode_uri_component(repo),
            encode_uri_component(branch)
        );
        let tip = github(path)?;
        let mut expected = self.observed.ok_or(UNAVAILABLE)?.clone();
        expected.github_repo_id = self.pin;
        if !self
            .writer
            .owned_apps()
            .map_err(|_| UNAVAILABLE)?
            .contains(&expected)
        {
            return Err(UNAVAILABLE.into());
        }
        Ok(tip["sha"].as_str().map(str::to_owned))
    }
}

/// Called after the adapter has authorized the principal. The writer is
/// fenced again on every mutation. No transaction spans a GitHub read.
pub(super) fn build_now(
    api: &Api,
    name: &str,
    actor: &str,
    key: Option<&RequestKey>,
) -> Result<actions::BuildNow, String> {
    let mut ledger = api.deploy_writer().map_err(|_| UNAVAILABLE)?;
    let observed = ledger
        .owned_apps()
        .map_err(|_| UNAVAILABLE)?
        .into_iter()
        .find(|a| a.name == name);
    let app = observed.as_ref().map(|a| ActionApp {
        id: a.id.clone(),
        name: a.name.clone(),
        managed_in_nix: a.managed_in_nix,
        source_mode: a.source_mode.clone(),
        build_on_box: a.build_on_box,
        build_strategy: a.build_strategy.clone(),
        build_publish: a.build_publish.clone(),
    });
    let mut github = Github {
        writer: api.deploy_writer().map_err(|_| UNAVAILABLE)?,
        observed: observed.as_ref(),
        pin: observed.as_ref().and_then(|a| a.github_repo_id),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| UNAVAILABLE)?
        .as_millis() as i64;
    let queued = actions::build_now(
        &mut ledger,
        &mut github,
        app.as_ref(),
        name,
        actor,
        key,
        now,
        &mut build_id,
    )
    .map_err(|_| UNAVAILABLE)??;
    if !queued.existing {
        crate::service::webhook::wake_scheduler()
    }
    Ok(queued)
}

/// A build row's id: a UUID, as PostgreSQL's `builds.id` and every reader
/// (getBuild, build.cancel, the reverse transfer) require. `util::mint_id`
/// is a request id and once minted 16-hex rows here (6.8.4).
fn build_id() -> String {
    crate::util::mint_uuid()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Gh;
    impl actions::Github for Gh {
        fn link(&mut self, _: &ActionApp) -> Result<i64, String> {
            Ok(1)
        }
        fn repo_by_id(&mut self, _: i64) -> Result<(String, String), String> {
            Ok(("owner/demo".into(), "main".into()))
        }
        fn tip(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(Some("a".repeat(40)))
        }
    }
    /// The id build.now commits is one getBuild, build.cancel, the
    /// delivery-id check and the log reader all take (6.8.4: a 16-hex id
    /// answered "No such build." and could not be cancelled).
    #[test]
    fn a_build_now_id_is_one_every_build_reader_accepts() {
        let mut ledger = Ledger::in_memory().unwrap();
        let app = ActionApp {
            id: "app1".into(),
            name: "demo".into(),
            managed_in_nix: false,
            source_mode: "registry".into(),
            build_on_box: true,
            build_publish: "live".into(),
            build_strategy: "auto".into(),
        };
        let queued = actions::build_now(
            &mut ledger,
            &mut Gh,
            Some(&app),
            "demo",
            "owner",
            None,
            1_800_000_000_000,
            &mut build_id,
        )
        .unwrap()
        .unwrap();
        assert!(!queued.existing);
        let id = queued.id;
        assert!(
            daedalus_deploy::projection::Copy::valid_build_id(&id),
            "{id}"
        );
        assert!(daedalus_deploy::push::is_delivery_id(&id), "{id}");
        assert!(daedalus_deploy::builds::build_log_path(&id, None).is_some());
        assert_eq!(ledger.queued_builds().unwrap()[0].id, id);
        let dir = std::env::temp_dir().join(format!("build-now-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join(format!("{id}.log")), "cloned\n").unwrap();
        let tail = super::super::log_tail_bytes(Some(&dir), &id, 64).compact();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(tail.contains(r#""available":true"#), "{tail}");
        // The shape the old minter made is refused by the same readers.
        let old = crate::util::mint_id();
        assert!(!daedalus_deploy::projection::Copy::valid_build_id(&old));
        assert!(!daedalus_deploy::push::is_delivery_id(&old));
    }
    #[test]
    fn an_unreported_run_stays_busy_without_evidence_it_ended() {
        let status = RunStatus {
            state: "running".into(),
            id: Some("run".into()),
            error: None,
        };
        assert_eq!(publication_status(status.clone(), |_| false), status);
        assert_eq!(
            publication_status(status.clone(), |id| id == "run").state,
            "failed"
        );
        let done = RunStatus {
            state: "done".into(),
            ..status
        };
        assert_eq!(
            publication_status(done.clone(), |_| panic!("terminal run")),
            done
        );
    }
    #[test]
    fn only_a_confirmed_head_clears_the_gate() {
        for (status, expected) in [
            (200, FirstImage::Present),
            (299, FirstImage::Present),
            (301, FirstImage::Unknown),
            (404, FirstImage::Missing),
            (500, FirstImage::Unknown),
        ] {
            assert_eq!(
                presence(Some(Answer {
                    status: Some(status),
                    ..Default::default()
                })),
                expected
            )
        }
        assert_eq!(presence(None), FirstImage::Unknown);
        assert_eq!(
            presence(Some(Answer {
                status: Some(200),
                ..Answer::failed("unreachable")
            })),
            FirstImage::Unknown
        );
    }
    #[test]
    fn a_renamed_repository_keeps_its_pin() {
        let body =
            serde_json::json!({"id":91,"full_name":"owner/new-name","default_branch":"stable/v2"});
        assert_eq!(
            repository(&body, 91).unwrap(),
            ("owner/new-name".into(), "stable/v2".into())
        );
        assert!(repository(&body, 92).is_err());
    }
}
