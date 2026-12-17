//! An app's deploy history: lib/apps/deployments.ts `ingestDeployments`
//! (deploy.sh's journal, `<DEPLOY_STATE_DIR>/<app>.log`, into the ledger)
//! and lib/repo/deployments.ts, read back as the Deployments tab's rows.
//!
//! The journal is read by the host, and so is each new digest's image
//! information (the OCI labels zot still holds). What is here is which lines
//! count, which are new and what each row says.

use serde_json::Value;

use crate::builds::iso;
use crate::ledger::Ledger;
use crate::ojson::OJson;

/// A journal line, decoded as Node's `journalLine` decoder does.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalLine {
    pub started_at: String,
    pub finished_at: String,
    pub app: String,
    pub digest: String,
    pub previous_digest: String,
    pub result: String,
    pub duration_ms: f64,
    pub http: String,
}

/// A deploys row. Times in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployment {
    pub id: String,
    pub app_id: String,
    pub digest: String,
    pub previous_digest: Option<String>,
    pub result: String,
    pub http_code: Option<String>,
    pub started_at: i64,
    pub finished_at: i64,
    pub duration_ms: i64,
    pub revision: Option<String>,
    pub source_url: Option<String>,
    pub image_created_at: Option<i64>,
}

/// What the registry says of an image (`imageInfo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageInfo {
    pub revision: Option<String>,
    pub source_url: Option<String>,
    pub created_at: Option<i64>,
}

/// The ingest's reads.
pub trait DeploymentsHost {
    /// `<DEPLOY_STATE_DIR>/<app>.log`, or `None` when it cannot be read.
    fn journal(&mut self, app: &str) -> Option<String>;
    /// The image's labels, as the registry answers for `app@digest`.
    fn image_info(&mut self, app: &str, digest: &str) -> ImageInfo;
    /// A fresh row id.
    fn mint_id(&mut self) -> String;
}

/// `sha256Digest`.
pub fn sha256_digest(d: &str) -> String {
    if d.starts_with("sha256:") {
        d.to_owned()
    } else {
        format!("sha256:{d}")
    }
}

/// `deploymentKey`.
pub fn deployment_key(digest: &str, started_at: i64) -> String {
    format!("{}@{}", sha256_digest(digest), iso(started_at))
}

/// `Date.parse` of the times deploy.sh writes (`date -Is`, RFC 3339), in ms.
pub fn parse_time(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

fn opt_str(o: &serde_json::Map<String, Value>, k: &str) -> Option<String> {
    match o.get(k) {
        None => Some(String::new()),
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => None,
    }
}

/// One line, or `None` when Node's decoder (or its `Date.parse` of
/// `startedAt`) refuses it.
pub fn journal_line(line: &str) -> Option<JournalLine> {
    let v: Value = serde_json::from_str(line).ok()?;
    let o = v.as_object()?;
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
    let result = s("result").filter(|r| r == "ok" || r == "failed")?;
    let duration_ms = match o.get("durationMs") {
        None => 0.0,
        Some(n) => n.as_f64().filter(|f| f.is_finite())?,
    };
    let line = JournalLine {
        started_at: s("startedAt")?,
        finished_at: s("finishedAt")?,
        app: s("app")?,
        digest: sha256_digest(&s("digest")?),
        previous_digest: opt_str(o, "previousDigest")?,
        result,
        duration_ms,
        http: opt_str(o, "http")?,
    };
    parse_time(&line.started_at).map(|_| line)
}

/// Every line Node would keep, in the journal's order.
pub fn journal(raw: &str) -> Vec<JournalLine> {
    raw.split('\n')
        .filter(|l| !crate::js::trim(l).is_empty())
        .filter_map(journal_line)
        .collect()
}

/// `ingestDeployments`: the journal's lines the ledger does not hold yet,
/// each with its image's labels. How many were added.
///
/// One difference from Node, on purpose: a line whose `finishedAt` does not
/// parse is skipped here, where Node hands Postgres an Invalid Date and the
/// tab's whole read fails.
pub fn ingest(
    ledger: &mut Ledger,
    host: &mut impl DeploymentsHost,
    app_id: &str,
    app_name: &str,
) -> rusqlite::Result<usize> {
    let Some(raw) = host.journal(app_name) else {
        return Ok(0);
    };
    let lines = journal(&raw);
    let Some(since) = lines.iter().filter_map(|l| parse_time(&l.started_at)).min() else {
        return Ok(0);
    };
    let known = ledger.deployment_keys_since(app_id, since)?;
    let fresh: Vec<&JournalLine> = lines
        .iter()
        .filter(|l| {
            parse_time(&l.started_at)
                .is_some_and(|t| !known.contains(&deployment_key(&l.digest, t)))
        })
        .collect();
    let mut infos: Vec<(String, ImageInfo)> = Vec::new();
    for l in &fresh {
        if !infos.iter().any(|(d, _)| *d == l.digest) {
            infos.push((l.digest.clone(), host.image_info(app_name, &l.digest)));
        }
    }
    let rows: Vec<Deployment> = fresh
        .iter()
        .filter_map(|l| {
            let info = infos
                .iter()
                .find(|(d, _)| *d == l.digest)
                .map(|(_, i)| i.clone())
                .unwrap_or_default();
            Some(Deployment {
                id: host.mint_id(),
                app_id: app_id.to_owned(),
                digest: l.digest.clone(),
                previous_digest: (!l.previous_digest.is_empty())
                    .then(|| sha256_digest(&l.previous_digest)),
                result: l.result.clone(),
                http_code: (!l.http.is_empty()).then(|| l.http.clone()),
                started_at: parse_time(&l.started_at)?,
                finished_at: parse_time(&l.finished_at)?,
                duration_ms: l.duration_ms.round() as i64,
                revision: info.revision,
                source_url: info.source_url,
                image_created_at: info.created_at,
            })
        })
        .collect();
    ledger.insert_deployments(&rows)?;
    Ok(rows.len())
}

/// `commitUrl`: the commit's page from the image's source label.
pub fn commit_url(source_url: Option<&str>, revision: Option<&str>) -> Option<String> {
    let (src, rev) = (
        source_url.filter(|s| !s.is_empty())?,
        revision.filter(|r| !r.is_empty())?,
    );
    let src = src.strip_suffix(".git").unwrap_or(src);
    let src = src.strip_suffix('/').unwrap_or(src);
    Some(format!("{src}/commit/{rev}"))
}

/// The Deployments tab's row (`DeployRow`). `current` is the digest the
/// deploy record names (`lastDeploy`).
pub fn deploy_row(d: &Deployment, current: Option<&str>) -> OJson {
    let revision = d.revision.as_deref().filter(|r| !r.is_empty());
    OJson::obj(vec![
        ("id", OJson::str(&d.id)),
        ("digest", OJson::str(d.digest.replacen("sha256:", "", 1))),
        ("result", OJson::str(&d.result)),
        ("httpCode", OJson::opt_str(d.http_code.as_deref())),
        ("startedAt", OJson::str(iso(d.started_at))),
        ("durationMs", OJson::int(d.duration_ms)),
        ("revision", OJson::opt_str(d.revision.as_deref())),
        (
            "shortRevision",
            OJson::opt_str(
                revision
                    .map(|r| r.chars().take(8).collect::<String>())
                    .as_deref(),
            ),
        ),
        (
            "commitUrl",
            OJson::opt_str(commit_url(d.source_url.as_deref(), d.revision.as_deref()).as_deref()),
        ),
        (
            "imageCreatedAt",
            d.image_created_at
                .map_or(OJson::Null, |t| OJson::str(iso(t))),
        ),
        ("isCurrent", OJson::Bool(current == Some(d.digest.as_str()))),
    ])
}
