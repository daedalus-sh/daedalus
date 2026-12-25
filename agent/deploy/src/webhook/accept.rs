//! Single-writer acceptance. The controller serializes calls under the
//! current deploy owner, including reconciliation with the machines writer.
use super::{commit, ignored, plan, Answer, Ledger, Plan, PushReads, VerifiedDelivery};
use crate::push::{is_delivery_id, is_event_word};
use chrono::{DateTime, SecondsFormat};
use rusqlite::{Connection, Error, OptionalExtension, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope {
    pub delivery: VerifiedDelivery,
    pub body_sha256: [u8; 32],
    pub job: Option<JobPayload>,
}

impl Envelope {
    pub fn valid(&self) -> bool {
        let d = &self.delivery;
        d.version == 1
            && is_delivery_id(&d.id)
            && is_event_word(&d.event)
            && d.action.as_deref().is_none_or(is_event_word)
            && (d.event == "workflow_job" || self.job.is_none())
            && match &d.push {
                Some(p) => d.event == "push" && d.repository_id == Some(p.repository.id),
                None => d.event != "push",
            }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobPayload {
    #[serde(rename = "ownerId")]
    pub owner_id: i64,
    pub owner: String,
    pub repository: String,
    pub id: i64,
    pub run_id: i64,
    pub name: String,
    pub status: String,
    pub created_at: String,
    pub labels: Vec<String>,
    pub workflow_name: Option<String>,
    pub conclusion: Option<String>,
    pub runner_name: Option<String>,
    pub html_url: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

/// The existing machines writer's runner_job input.
#[derive(Clone, Serialize)]
pub struct RunnerJob {
    pub id: i64,
    /// GitHub's number for the account; `repo` holds its name that day.
    pub owner_id: i64,
    pub repo: String,
    pub run_id: i64,
    pub name: String,
    pub workflow: Option<String>,
    pub labels: Vec<String>,
    pub status: String,
    pub conclusion: Option<String>,
    pub runner_name: Option<String>,
    pub html_url: Option<String>,
    pub queued_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

pub trait Reads: PushReads {
    /// The App owner or a committed trusted account, by number. The name in
    /// a delivery never grants access.
    fn runner_account(&mut self, id: i64) -> bool;
    /// Must use the fenced machines writer. A crash before delivery commit
    /// retries this monotonic write, just like Node.
    fn record_runner_job(&mut self, job: &RunnerJob) -> Result<()>;
    /// Only for a fresh delivery. No I/O beyond this transaction.
    fn finalize(&mut self, _: &Connection, _: &VerifiedDelivery) -> Result<()> {
        Ok(())
    }
}

fn clip(s: &str, units: usize) -> String {
    String::from_utf16_lossy(&s.encode_utf16().take(units).collect::<Vec<_>>())
}

fn when(s: &str) -> Option<String> {
    Some(
        DateTime::parse_from_rfc3339(s)
            .ok()?
            .to_utc()
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    )
}

fn job_plan(job: Option<&JobPayload>, reads: &mut impl Reads) -> Result<Plan> {
    if reads.owner_id().is_none() {
        return Ok(ignored("no-app-identity"));
    }
    let Some(j) = job else {
        return Ok(ignored("bad-payload"));
    };
    if !reads.runner_account(j.owner_id) {
        return Ok(ignored("owner-mismatch"));
    }
    if !crate::github_app::login_ok(&j.owner) {
        return Ok(ignored("bad-payload"));
    }
    if !j
        .labels
        .iter()
        .any(|v| v.eq_ignore_ascii_case("self-hosted"))
    {
        return Ok(ignored("not-self-hosted"));
    }
    let Some(queued_at) = when(&j.created_at)
        .filter(|_| matches!(j.status.as_str(), "queued" | "in_progress" | "completed"))
    else {
        return Ok(ignored("waiting"));
    };
    reads.record_runner_job(&RunnerJob {
        id: j.id,
        owner_id: j.owner_id,
        repo: format!("{}/{}", j.owner, j.repository),
        run_id: j.run_id,
        name: clip(&j.name, 200),
        workflow: j.workflow_name.as_deref().map(|s| clip(s, 200)),
        labels: j.labels.iter().take(16).map(|l| clip(l, 64)).collect(),
        status: j.status.clone(),
        conclusion: j.conclusion.clone(),
        runner_name: j.runner_name.as_deref().map(|r| clip(r, 64)),
        html_url: j
            .html_url
            .clone()
            .filter(|s| s.starts_with("https://github.com/")),
        queued_at,
        started_at: j.started_at.as_deref().and_then(when),
        completed_at: j.completed_at.as_deref().and_then(when),
    })?;
    Ok(Plan::Reply {
        outcome: format!("job:{}", j.status),
        body: json!({"status":"noted","job":j.id}),
        installation_changed: false,
    })
}

fn conflict() -> Answer {
    Answer {
        status: 409,
        body: json!({"error":"delivery conflict"}),
        outcome: "conflict".into(),
        wake: false,
        installation_changed: false,
    }
}

pub(super) fn receipt(
    db: &Connection,
    d: &VerifiedDelivery,
    digest: &[u8; 32],
) -> Result<Option<Answer>> {
    db.query_row(
        "SELECT event,action,outcome,r.intent,r.answer FROM deploy_deliveries d
         LEFT JOIN deploy_delivery_receipts r ON r.id=d.id WHERE d.id=?1",
        [&d.id],
        |row| {
            let event: String = row.get(0)?;
            let action: Option<String> = row.get(1)?;
            let outcome: String = row.get(2)?;
            if event != d.event || action != d.action {
                return Ok(conflict());
            }
            let Some(saved) = row.get::<_, Option<Vec<u8>>>(3)? else {
                // Imported Node rows have neither the original bytes nor
                // the original HTTP answer. Preserve Node's duplicate reply.
                return Ok(Answer {
                    status: 200,
                    body: json!({"status":"ignored","reason":"duplicate"}),
                    outcome,
                    wake: false,
                    installation_changed: false,
                });
            };
            if saved != digest {
                return Ok(conflict());
            }
            let mut answer: Answer =
                serde_json::from_str(&row.get::<_, String>(4)?).map_err(|_| Error::InvalidQuery)?;
            if answer.outcome != outcome {
                return Err(Error::InvalidQuery);
            }
            answer.wake = false;
            answer.installation_changed = false;
            Ok(answer)
        },
    )
    .optional()
}

pub(super) fn save(
    db: &Connection,
    d: &VerifiedDelivery,
    digest: &[u8; 32],
    answer: &Answer,
) -> Result<()> {
    db.execute(
        "INSERT INTO deploy_delivery_receipts(id,intent,answer) VALUES(?1,?2,?3)",
        rusqlite::params![
            d.id,
            digest.as_slice(),
            serde_json::to_string(answer).map_err(|_| Error::InvalidQuery)?
        ],
    )?;
    Ok(())
}

/// A lost answer never causes a second link, runner write, or enqueue.
/// The digest binds even fields discarded by the typed projection.
pub fn accept(
    e: &Envelope,
    reads: &mut impl Reads,
    ledger: &mut Ledger,
    mint: &mut dyn FnMut() -> String,
    now: i64,
) -> Result<Answer> {
    if !e.valid() {
        return Err(Error::InvalidQuery);
    }
    let intent = Sha256::digest(serde_json::to_vec(e).map_err(|_| Error::InvalidQuery)?).into();
    let d = &e.delivery;
    if let Some(answer) = receipt(ledger.delivery_db(), d, &intent)? {
        return Ok(answer);
    }
    let p = if d.event == "workflow_job" {
        job_plan(e.job.as_ref(), reads)?
    } else {
        plan(d, reads, ledger, super::Admission::Live)?
    };
    commit(d, p, ledger, mint, now, Some((intent, reads)))
}

/// Only fresh, committed deliveries reach these callbacks. Refresh and
/// warning failures are best effort as in the previous owner. They must
/// never cause a repository to be unpinned or roll back acceptance.
pub trait Notifications {
    fn wake_scheduler(&mut self);
    fn request_token_refresh(&mut self) -> Result<()>;
    fn pinned_apps(&mut self) -> Result<Vec<crate::push::PinnedApp>>;
    fn warn_repository_move(&mut self, delivery_id: &str, note: &str);
    fn after_commit_error(&mut self, delivery_id: &str);
}

pub fn accept_and_notify(
    e: &Envelope,
    host: &mut (impl Reads + Notifications),
    ledger: &mut Ledger,
    mint: &mut dyn FnMut() -> String,
    now: i64,
) -> Result<Answer> {
    let answer = accept(e, host, ledger, mint, now)?;
    if answer.wake {
        host.wake_scheduler()
    }
    if answer.installation_changed && installation_change(host, &e.delivery).is_err() {
        host.after_commit_error(&e.delivery.id);
    }
    Ok(answer)
}

fn installation_change(host: &mut impl Notifications, d: &VerifiedDelivery) -> Result<()> {
    use crate::push::{apps_pinned_to, repo_move, repo_move_note};
    host.request_token_refresh()?;
    if let (Some(change), Some(repo)) = (repo_move(&d.event, d.action.as_deref()), d.repository_id)
    {
        let pinned = apps_pinned_to(&host.pinned_apps()?, repo);
        if !pinned.is_empty() {
            host.warn_repository_move(&d.id, &repo_move_note(change, &pinned))
        }
    }
    Ok(())
}
