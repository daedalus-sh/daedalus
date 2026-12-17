//! The builds pages' reads: server/builds.ts (`fetchBuilds`, `fetchBuild`,
//! `fetchBuildApp`, `fetchBuildCommit`, `fetchBuilderNow`) over
//! lib/repo/build-views.ts and lib/build-display.ts. Rows come from the
//! ledger; the log tail, the deployment of a digest, the report failure and
//! GitHub's commit are host reads.

use serde_json::{Map, Value};

use crate::apps::{effective_hostname, App, Site};
use crate::builds::{iso, BuildState, Publish};
use crate::ojson::OJson;
use crate::queue::BuildRow;

fn opt_str(s: &Option<String>) -> OJson {
    OJson::opt_str(s.as_deref())
}

/// `summarizeBuild`: the row as the lists show it.
pub fn summarize(row: &BuildRow) -> Vec<(&'static str, OJson)> {
    vec![
        ("id", OJson::str(&row.id)),
        ("sha", OJson::str(&row.sha)),
        ("state", OJson::str(row.state.word())),
        ("phase", OJson::str(&row.phase)),
        ("requestedBy", OJson::str(row.requested_by.word())),
        ("actor", opt_str(&row.actor)),
        ("strategy", OJson::str(row.strategy.word())),
        (
            "resolvedStrategy",
            row.resolved_strategy
                .map_or(OJson::Null, |s| OJson::str(s.word())),
        ),
        ("publish", OJson::str(row.publish.word())),
        ("error", opt_str(&row.error)),
        ("createdAt", OJson::str(iso(row.created_at))),
        (
            "startedAt",
            row.started_at.map_or(OJson::Null, |t| OJson::str(iso(t))),
        ),
        ("updatedAt", OJson::str(iso(row.updated_at))),
    ]
}

fn timings(t: &Map<String, Value>) -> OJson {
    OJson::from(&Value::Object(t.clone()))
}

/// `fetchBuilds`: None for an app the registry does not know.
pub fn recent(app: Option<&App>, rows: &[BuildRow]) -> OJson {
    match app {
        None => OJson::Null,
        Some(_) => OJson::Array(rows.iter().map(|r| OJson::obj(summarize(r))).collect()),
    }
}

/// `builderNow`: every queued and running build, with its app and timings.
pub fn builder_now(rows: &[BuildRow]) -> OJson {
    OJson::Array(
        rows.iter()
            .map(|r| {
                let mut s = summarize(r);
                s.push(("app", OJson::str(&r.app)));
                s.push(("timings", timings(&r.timings)));
                OJson::obj(s)
            })
            .collect(),
    )
}

/// `fetchBuildApp`: the app around a build page.
pub fn build_app(site: &Site, app: Option<&App>) -> OJson {
    let Some(r) = app else { return OJson::Null };
    OJson::obj(vec![
        ("name", OJson::str(&r.name)),
        ("stage", OJson::str(&r.stage)),
        (
            "effectiveHostname",
            OJson::str(effective_hostname(site, &r.name, r.hostname.as_deref())),
        ),
        ("postgres", OJson::Bool(r.postgres)),
        ("egressContainer", opt_str(&r.egress_container)),
        ("buildOnBox", OJson::Bool(r.build_on_box)),
    ])
}

/// The deploy of a digest, as `deploymentOfDigest` reads it.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub result: String,
    pub started_at: String,
    pub http_code: Option<String>,
}

/// `deployOutcome`: what became of a build's image.
pub fn deploy_outcome(
    state: BuildState,
    publish: Publish,
    deploy_enable: bool,
    image_override: Option<&str>,
    deployment: Option<&Deployment>,
) -> OJson {
    let kind = |k: &str| ("kind", OJson::str(k));
    if state != BuildState::Succeeded {
        return OJson::obj(vec![kind("none")]);
    }
    if publish == Publish::Candidate {
        return OJson::obj(vec![kind("candidate")]);
    }
    if let Some(d) = deployment {
        return OJson::obj(vec![
            kind("deployed"),
            ("result", OJson::str(&d.result)),
            ("at", OJson::str(&d.started_at)),
            ("httpCode", opt_str(&d.http_code)),
        ]);
    }
    if !deploy_enable {
        return OJson::obj(vec![kind("pinned"), ("why", OJson::str("frozen"))]);
    }
    if image_override.is_some_and(|i| !i.is_empty()) {
        return OJson::obj(vec![kind("pinned"), ("why", OJson::str("image-override"))]);
    }
    OJson::obj(vec![kind("waiting")])
}

/// What `fetchBuild` reads beside the row.
pub struct BuildPageFacts<'a> {
    pub app: Option<&'a App>,
    pub log: OJson,
    /// Read only for a succeeded build with a digest.
    pub deployment: Option<Deployment>,
    /// The reporter's failure record (`reportFailureOf`), for an unreported build.
    pub report_failure: OJson,
    /// `detectionFromStatus(row.detected)`, decoded by the host: the one
    /// part of this page not ported (lib/build-detect.ts `readDetection`).
    pub detection: OJson,
}

/// Whether `fetchBuild` reads the deployment of the row's digest.
pub fn wants_deployment(row: &BuildRow) -> bool {
    row.state == BuildState::Succeeded && row.digest.is_some()
}

fn value(v: &Option<Value>) -> OJson {
    v.as_ref().map_or(OJson::Null, OJson::from)
}

/// `fetchBuild`: one build as its page shows it; None for an unknown id or
/// another app's build under this app's URL.
pub fn build_page(app: &str, row: Option<&BuildRow>, facts: BuildPageFacts) -> OJson {
    let Some(row) = row.filter(|r| r.app == app) else {
        return OJson::Null;
    };
    let mut out = summarize(row);
    out.extend([
        ("app", OJson::str(&row.app)),
        ("reportFailure", facts.report_failure),
        ("detection", facts.detection),
        ("warnings", value(&row.warnings)),
        (
            "checks",
            row.checks.as_ref().map_or(OJson::Null, |c| {
                OJson::from(&serde_json::to_value(c).unwrap_or(Value::Null))
            }),
        ),
        ("digest", opt_str(&row.digest)),
        ("imageRef", opt_str(&row.image_ref)),
        (
            "sizeBytes",
            row.size_bytes
                .and_then(serde_json::Number::from_f64)
                .map_or(OJson::Null, OJson::Number),
        ),
        ("facts", value(&row.facts)),
        ("timings", timings(&row.timings)),
        (
            "checkRunId",
            row.check_run_id.map_or(OJson::Null, OJson::int),
        ),
        (
            "deploymentId",
            row.deployment_id.map_or(OJson::Null, OJson::int),
        ),
        (
            "deploy",
            deploy_outcome(
                row.state,
                row.publish,
                facts.app.is_none_or(|a| a.deploy_enable),
                facts.app.and_then(|a| a.image.as_deref()),
                facts.deployment.as_ref().filter(|_| wants_deployment(row)),
            ),
        ),
        ("log", facts.log),
    ]);
    OJson::obj(out)
}

/// `fetchBuildCommit`'s reading of GitHub's commit: None unless GitHub
/// answered 200 with a body.
pub fn build_commit(status: Option<u16>, body: Option<&Value>) -> OJson {
    let Some(b) = body.filter(|_| status == Some(200)) else {
        return OJson::Null;
    };
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let author = text(&b["author"]["login"]).or_else(|| text(&b["commit"]["author"]["name"]));
    OJson::obj(vec![
        (
            "message",
            OJson::str(text(&b["commit"]["message"]).unwrap_or_default()),
        ),
        ("author", opt_str(&author)),
        ("authoredAt", opt_str(&text(&b["commit"]["author"]["date"]))),
        ("htmlUrl", opt_str(&text(&b["html_url"]))),
    ])
}
